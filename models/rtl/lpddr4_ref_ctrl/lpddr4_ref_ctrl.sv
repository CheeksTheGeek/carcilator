// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Reference LPDDR4 controller + test sequencer for the E2E-LPDDR4 gate (docs/design/lpddr4.md), written from JESD209-4E. One instance drives one
// channel of the die: initialization (RESET_n, CKE, MRW, ZQ calibration with MPC), command bus training, write leveling, RD DQ calibration,
// the DQS interval oscillator, then random traffic (closed page, two banks interleaved, refresh by REFab and REFpb, a scoreboard checks every
// read), power-down, self refresh with data retention, and a frequency set point switch. +NEG=<n> instead runs one deliberate violation of one rule
// after the initialization (the gate expects the device to report exactly that rule).
//
// Timing: one "slot" is one CK rising edge. A command is set up in slot k, launched on the following CK falling edge and sampled by the device at the
// rising edge k+1. `cyc()` is the edge number; a command's stamp is the edge of its last cycle. Write data is centred on the DQS edge (DQ changes a
// quarter period before it); read data is sampled a quarter period after the device's edge-aligned strobe.
`timescale 1ps/1ps
module lpddr4_ref_ctrl #(
  parameter int NTXN = 400,
  parameter int SEED = 1,
  parameter int PRIMARY = 1,        // owns RESET_n and the power-up sequence
  parameter int SKEW = 0,           // 0 = tCK * 3/16: the board delay of the write strobe and data (write leveling finds it)
  parameter int PD_EVERY = 97,
  parameter int SR_EVERY = 151,
  parameter int FSP_AT = 200,       // transaction after which the frequency set point is switched (0 = never)
  parameter int T1_PS = 100000,     // RESET_n low time (the shell's T_INIT1_PS)
  parameter int T3_PS = 200000,     // CKE low time after RESET_n (the shell's T_INIT3_PS)
  parameter int TRAIN = 1,
  parameter int RFM = 0             // RAAIMT of the die (0 = the die does not require refresh management); RAAMMT = 2 x RAAIMT, RAADEC = x1.5
) (
  input  logic        ck,
  input  logic        peer_done,   // the other channel's controller has finished (1 when there is none): until then this one keeps the refresh going
  output logic        reset_n,
  output logic        cke,
  output logic        cs,
  output logic [5:0]  ca,
  output logic        odt_ca,
  inout  wire  [15:0] dq,
  inout  wire  [1:0]  dqs_t,
  inout  wire  [1:0]  dqs_c,
  inout  wire  [1:0]  dmi,
  input  wire  [63:0] odt_state,     // the die's termination states (po2 of the shell): [49:48] DQ, [51:50] DQS; 0 Hi-Z, 1 turning on, 2 on, 3 turning off
  output logic [7:0]  temp_c,
  output logic        done,
  output int          n_fail,
  output int          n_checks,
  output int          n_reads,
  output int          n_writes,
  output int          n_refs
);
`include "lpddr4_params.svh"
  localparam int TCK = P_TCK_PS;
  localparam int Q = TCK / 4;
  localparam int LO = TCK / 2;
  localparam int NB = 8;
  localparam int SKW = (SKEW != 0) ? SKEW : TCK * 3 / 16;

  // ------------------------------------------------------------------ pins
  logic        n_cs = 0, n_cke = 0;
  logic [5:0]  n_ca = 0;
  logic [15:0] dq_r = 0;
  logic [1:0]  dqs_t_r = 0, dqs_c_r = 2'b11, dmi_r = 0;
  logic [15:0] dq_en = 0;
  logic [1:0]  dqs_en = 0, dmi_en = 0;
  genvar gi;
  generate for (gi = 0; gi < 16; gi++) begin : g_dq
    assign dq[gi] = dq_en[gi] ? dq_r[gi] : 1'bz;
  end endgenerate
  generate for (gi = 0; gi < 2; gi++) begin : g_dqs
    assign dqs_t[gi] = dqs_en[gi] ? dqs_t_r[gi] : 1'bz;
    assign dqs_c[gi] = dqs_en[gi] ? dqs_c_r[gi] : 1'bz;
    assign dmi[gi]   = dmi_en[gi] ? dmi_r[gi] : 1'bz;
  end endgenerate
  initial begin
    reset_n = 0; cke = 0; cs = 0; ca = 0; odt_ca = 0; temp_c = 8'd255; done = 0;
    n_fail = 0; n_checks = 0; n_reads = 0; n_writes = 0; n_refs = 0;
  end
  always @(negedge ck) begin
    cs <= n_cs; ca <= n_ca; cke <= n_cke;
  end

  // ------------------------------------------------------------------ bookkeeping
  int  neg = 0;
  int  ntxn = NTXN;
  int  trace = 0;
  logic [63:0] rng = 64'h9E3779B97F4A7C15 ^ (SEED * 64'h1234567);
  initial begin   // +SEED=<n> replaces the SEED parameter (the default stimulus is unchanged without it); the secondary controller keeps its +7 offset
    int v;
    if ($value$plusargs("SEED=%d", v)) rng = 64'h9E3779B97F4A7C15 ^ ((v + (PRIMARY ? 0 : 7)) * 64'h1234567);
  end
  int  wl_adj = 0;                         // trained write strobe advance (ps)
  int  rl = P_RL, wl = P_WL;
  function automatic int cyc();
    return int'((longint'($time) - LO) / TCK);   // 64-bit time: int'($time) wrapped at 2^31 ps (2.147 ms), after which every stamp was garbage and refresh stalled
  endfunction
  function automatic logic [63:0] nxt(input logic [63:0] s);
    logic [63:0] x = s;
    x ^= x << 13; x ^= x >> 7; x ^= x << 17;
    return x;
  endfunction
  function automatic int rnd(input int n);
    rng = nxt(rng);
    return int'(rng[40:8] % n);
  endfunction
  function automatic int mx(input int a, input int b);
    return a > b ? a : b;
  endfunction
  task automatic say(input string s);
    if (trace != 0) $display("%0t cyc %0d: %s", $time, cyc(), s);
  endtask
  task automatic chk(input bit ok, input string what);
    n_checks++;
    if (!ok) begin
      n_fail++;
      if (n_fail <= 20) $display("LPDDR4: CHECK FAILED at %0t: %s", $time, what);
    end
  endtask

  task automatic put(input logic c, input logic [5:0] a);
    n_cs = c; n_ca = a;
    @(posedge ck);
  endtask
  task automatic idle(input int n);
    for (int i = 0; i < n; i++) put(0, 0);
  endtask
  // DES until the next command's first cycle is sampled at edge `fs` (the next edge is cyc()+1)
  task automatic go(input int ncycles, input int earliest_stamp);
    int fs = earliest_stamp - (ncycles - 1);
    while (cyc() + 1 < fs) put(0, 0);
  endtask

  function automatic logic [5:0] cv(input logic b0, input logic b1, input logic b2, input logic b3, input logic b4, input logic b5);
    return {b5, b4, b3, b2, b1, b0};
  endfunction

  // per bank and global history (stamps)
  int act_c [0:NB-1], pre_c [0:NB-1], rd_cc [0:NB-1], wr_cc [0:NB-1], refpb_c [0:NB-1];
  int last_act = -1000, last_col = -1000, last_rd = -1000, last_wr = -1000, last_refab = -1000, last_pre = -1000, last_refpb = -1000;
  int act_hist [0:3];
  bit open_b [0:NB-1];
  initial for (int b = 0; b < NB; b++) begin
    act_c[b] = -1000; pre_c[b] = -1000; rd_cc[b] = -1000; wr_cc[b] = -1000; refpb_c[b] = -1000; open_b[b] = 0;
  end
  initial for (int i = 0; i < 4; i++) act_hist[i] = -1000;
  int stamp = 0;

  // refresh management (JESD209-4E §4.47): a mirror of the die's rolling accumulated ACT counters. An RFM is issued when a bank reaches RAAIMT.
  localparam int RAADEC = RFM * 3 / 2;
  int raa [0:NB-1], rfmpb_c [0:NB-1];
  int last_rfm = -1000, rfm_n = 0;
  bit dqsc_stuck = 0;                       // +NEG=30: DQS_c does not follow DQS_t at beat 3 of a write
  initial for (int b = 0; b < NB; b++) begin raa[b] = 0; rfmpb_c[b] = -1000; end

  // ------------------------------------------------------------------ command tasks (each returns its stamp in `stamp`)
  task automatic c_act(input int b, input int row, input int at);
    int e;
    e = mx(at, mx(act_c[b] + P_TRAS + P_TRPPB, mx(pre_c[b] + P_TRPPB, mx(last_act + P_TRRD, mx(act_hist[0] + P_TFAW, mx(last_refab + P_TRFCAB, mx(refpb_c[b] + P_TRFCPB,
        mx(last_rfm + P_TRFMAB, rfmpb_c[b] + P_TRFMPB))))))));
    go(4, e);
    put(1, cv(1, 0, row[12], row[13], row[14], row[15]));
    put(0, cv(b[0], b[1], b[2], row[16], row[10], row[11]));
    put(1, cv(1, 1, row[6], row[7], row[8], row[9]));
    put(0, cv(row[0], row[1], row[2], row[3], row[4], row[5]));
    stamp = cyc();
    act_c[b] = stamp; last_act = stamp; open_b[b] = 1; raa[b]++;
    act_hist[0] = act_hist[1]; act_hist[1] = act_hist[2]; act_hist[2] = act_hist[3]; act_hist[3] = stamp;
    say($sformatf("ACT b%0d row %0d", b, row));
  endtask

  task automatic c_pre(input int b, input int at);
    int e;
    e = mx(at, mx(act_c[b] + P_TRAS, mx(rd_cc[b] + P_RD2PRE, mx(wr_cc[b] + P_WR2PRE, last_pre + P_TPPD))));
    go(2, e);
    put(1, cv(0, 0, 0, 0, 1, 0));
    put(0, cv(b[0], b[1], b[2], 0, 0, 0));
    stamp = cyc(); pre_c[b] = stamp; last_pre = stamp; open_b[b] = 0;
  endtask

  task automatic c_prea(input int at);
    int e;
    e = at;
    for (int b = 0; b < NB; b++) e = mx(e, mx(act_c[b] + P_TRAS, mx(rd_cc[b] + P_RD2PRE, wr_cc[b] + P_WR2PRE)));
    e = mx(e, last_pre + P_TPPD);
    go(2, e);
    put(1, cv(0, 0, 0, 0, 1, 1));
    put(0, 0);
    stamp = cyc(); last_pre = stamp;
    for (int b = 0; b < NB; b++) begin pre_c[b] = stamp - (P_TRPAB - P_TRPPB); open_b[b] = 0; end
  endtask

  task automatic c_cas2(input int col);
    put(1, cv(0, 1, 0, 0, 1, col[8]));
    put(0, col[7:2]);
  endtask

  // a BL16 write command; the data follows from `wr_data`
  task automatic c_wr(input int b, input int col, input int at);
    int e;
    e = mx(at, mx(act_c[b] + P_TRCD, mx(last_col + 8, last_rd + P_RD2WR)));
    go(4, e);
    put(1, cv(0, 0, 1, 0, 0, 0));
    put(0, cv(b[0], b[1], b[2], 0, col[9], 0));
    c_cas2(col);
    stamp = cyc(); last_col = stamp; last_wr = stamp; wr_cc[b] = stamp;
  endtask

  task automatic c_rd(input int b, input int col, input int at);
    int e;
    e = mx(at, mx(act_c[b] + P_TRCD, mx(last_col + 8, last_wr + P_WR2RD)));
    go(4, e);
    put(1, cv(0, 1, 0, 0, 0, 0));
    put(0, cv(b[0], b[1], b[2], 0, col[9], 0));
    c_cas2(col);
    stamp = cyc(); last_col = stamp; last_rd = stamp; rd_cc[b] = stamp;
  endtask

  task automatic c_mrw(input int ma, input int op);
    put(1, cv(0, 1, 1, 0, 0, op[7]));
    put(0, ma[5:0]);
    put(1, cv(0, 1, 1, 0, 1, op[6]));
    put(0, op[5:0]);
    stamp = cyc();
  endtask

  task automatic c_mrr(input int ma);
    put(1, cv(0, 1, 1, 1, 0, 0));
    put(0, ma[5:0]);
    c_cas2(0);
    stamp = cyc(); last_rd = stamp; last_col = stamp;
  endtask

  task automatic c_mpc(input int op, input bit cas);
    put(1, cv(0, 0, 0, 0, 0, op[6]));
    put(0, op[5:0]);
    if (cas) c_cas2(0);
    stamp = cyc();
  endtask

  task automatic c_ref(input int b, input bit all);
    put(1, cv(0, 0, 0, 1, 0, all));
    put(0, cv(b[0], b[1], b[2], 0, 0, 0));
    stamp = cyc();
    if (all) for (int i = 0; i < NB; i++) raa[i] = mx(raa[i] - RFM, 0);
    else raa[b] = mx(raa[b] - RFM, 0);
  endtask

  // REFab / REFpb with the RFM bit (CA3 of the second cycle): an RFMab / RFMpb on a die that requires refresh management
  task automatic c_rfm(input int b, input bit all);
    put(1, cv(0, 0, 0, 1, 0, all));
    put(0, cv(b[0], b[1], b[2], 1, 0, 0));
    stamp = cyc();
    if (all) for (int i = 0; i < NB; i++) raa[i] = mx(raa[i] - RAADEC, 0);
    else raa[b] = mx(raa[b] - RAADEC, 0);
  endtask

  // ------------------------------------------------------------------ data
  logic [15:0] rdb [0:31];
  logic [1:0]  rdm [0:31];
  logic [15:0] wrb [0:31];

  // write data of a burst whose command stamp is now: DQS strobes from WL + 1 clocks after it, DQ centred on the edges
  task automatic wr_data(input int n);
    #((wl + 1) * TCK + wl_adj + SKW - 2 * TCK);
    dqs_en = 2'b11; dqs_t_r = 2'b00; dqs_c_r = 2'b11; dmi_en = 2'b11; dmi_r = 0;
    #(2 * TCK - Q);
    for (int i = 0; i < n; i++) begin
      dq_en = 16'hffff; dq_r = wrb[i];
      #(Q);
      dqs_t_r = (i % 2 == 0) ? 2'b11 : 2'b00;
      if (!(dqsc_stuck && i == 3)) dqs_c_r = ~dqs_t_r;
      #(TCK / 2 - Q);
    end
    dq_en = 0; dmi_en = 0;
    #(TCK / 2 + Q);
    dqs_en = 0;
    @(posedge ck);
  endtask

  // capture the beats of a read whose command stamp is now (device DQS/DQ edge aligned at CK edges)
  task automatic rd_data(input int n);
    #(rl * TCK + Q);
    for (int i = 0; i < n; i++) begin
      rdb[i] = dq; rdm[i] = dmi;
      #(TCK / 2);
    end
    @(posedge ck);
  endtask

  // ------------------------------------------------------------------ scoreboard
  logic [15:0] sb [bit [31:0]];
  function automatic bit [31:0] key(input int b, input int row, input int col);
    return {b[2:0], row[7:0], col[9:0]};
  endfunction
  task automatic fill(input int b, input int row, input int col);
    for (int i = 0; i < 16; i++) begin
      rng = nxt(rng);
      wrb[i] = rng[31:16];
      sb[key(b, row, col + i)] = wrb[i];
    end
  endtask
  task automatic compare(input int b, input int row, input int col, input string what);
    for (int i = 0; i < 16; i++)
      if (sb.exists(key(b, row, col + i)))
        chk(rdb[i] === sb[key(b, row, col + i)], $sformatf("%s b%0d row %0d col %0d beat %0d: read %h expected %h", what, b, row, col + i, i, rdb[i], sb[key(b, row, col + i)]));
    n_reads++;
  endtask

  // ------------------------------------------------------------------ sequences
  task automatic wait_ps(input int ps);
    int n = (ps + TCK - 1) / TCK;
    idle(n);
  endtask
  task automatic wait_to(input int c);
    while (cyc() < c) put(0, 0);
  endtask

  task automatic mrr_check(input int ma, input int exp_v, input string what);
    int e = mx(last_rd + 8, last_wr + P_WR2RD);
    go(4, e);
    c_mrr(ma);
    rd_data(16);
    chk(rdb[0][7:0] === exp_v[7:0] && rdb[7][7:0] === exp_v[7:0], $sformatf("MRR %s (MR%0d): read %h expected %h", what, ma, rdb[0][7:0], exp_v[7:0]));
  endtask

  task automatic power_up();
    if (PRIMARY != 0) begin
      reset_n = 0; n_cke = 0;
      #(T1_PS);
      reset_n = 1;
      #(T3_PS);
    end else begin
      #(T1_PS + T3_PS);
    end
    @(posedge ck);
    idle(8);
    n_cke = 1;
    idle(1);
    wait_ps(int'(P_TINIT5_PS) + 2 * TCK);
  endtask

  task automatic mr_setup();
    c_mrw(1, P_MR1); wait_to(stamp + mx(P_TMRD, P_TMRW) + 1);
    c_mrw(2, P_MR2); wait_to(stamp + mx(P_TMRD, P_TMRW) + 1);
    c_mrw(11, 8'h06); wait_to(stamp + mx(P_TMRD, P_TMRW) + 1);  // DQ ODT RZQ/6 (recorded, not simulated electrically)
    c_mrw(3, 8'h31); wait_to(stamp + mx(P_TMRD, P_TMRW) + 1);
    c_mrw(12, 8'h4D); wait_to(stamp + mx(P_TMRD, P_TMRW) + 1);
    c_mrw(14, 8'h4D); wait_to(stamp + mx(P_TMRD, P_TMRW) + 1);
    wait_ps(300000);                                            // VREF settling (tVREFCA_LONG covers tVREF_DQ)
    mrr_check(8, 8'(((P_DENS == 1) ? 4'b1100 : (P_DENS == 2) ? 4'b0000 : (P_DENS == 3) ? 4'b0001 : (P_DENS == 4) ? 4'b0010 :
                      (P_DENS == 6) ? 4'b0011 : (P_DENS == 8) ? 4'b0100 : (P_DENS == 12) ? 4'b0101 : 4'b0110) << 2), "density");
    mrr_check(1, P_MR1, "MR1");
    mrr_check(2, P_MR2, "MR2");
  endtask

  task automatic zq_cal();
    c_mpc(7'b1001111, 0); idle(3);
    wait_to(stamp + P_TZQCAL + 1);
    c_mpc(7'b1010001, 0); idle(3);
    wait_to(stamp + P_TZQLAT + 1);
  endtask

  // command bus training (x16, mode 1): VREF(CA) training through DQ[6:0] / DQS_t[0], CA patterns returned on DQ[13:8]
  task automatic cbt();
    int pat;
    int codes [0:2] = '{8'h4E, 8'h50, 8'h4D};
    c_mrw(13, 8'h01);
    wait_to(stamp + P_TMRWCKEL + 4);
    dqs_en = 2'b01; dqs_t_r = 0; dqs_c_r = 2'b11;
    wait_ps(15000);
    n_cke = 1'b0;
    idle(1);
    wait_ps(260000);                                  // tCAENT
    for (int k = 0; k < 3; k++) begin
      dq_en = 16'h007f; dq_r = {9'b0, codes[k][6:0]};
      #(4000);
      dqs_t_r = 2'b01; dqs_c_r = 2'b10;               // DQS_t[0] rises: DQ[6:0] set VREF(CA)
      #(300);
      dqs_t_r = 2'b00; dqs_c_r = 2'b11;
      #(4000);
      dq_en = 0;
      @(posedge ck);
      wait_ps(P_TVREFCA_LONG * TCK + 1000);
      for (int j = 0; j < 4; j++) begin
        pat = rnd(64);
        put(1, pat[5:0]);
        put(0, 0);
        idle(4);
        chk(dq[13:8] === pat[5:0], $sformatf("CBT: CA %b returned as DQ[13:8] = %b", pat[5:0], dq[13:8]));
        idle(8);
      end
    end
    dqs_en = 0;
    wait_ps(10000);
    n_cke = 1'b1;
    idle(1);
    wait_ps(P_TVREFCA_LONG * TCK + 2000);
    c_mrw(13, 8'h00);
    wait_to(stamp + P_TXCBT_SHORT + 2);
  endtask


  // ------------------------------------------------------------------ termination (JESD209-4E §4.41.2, Table 168, Figure 147)
  // wait to the absolute time `t_abs` (ps) and compare the die's DQ / DQS termination state (0 Hi-Z, 1 turning on, 2 on, 3 turning off)
  task automatic odt_at(input longint t_abs, input int dq_exp, input int dqs_exp, input string what);
    if ($time < t_abs) #(t_abs - $time);
    chk(odt_state[49:48] === dq_exp[1:0] && odt_state[51:50] === dqs_exp[1:0],
        $sformatf("ODT %s at %0t: DQ state %0d (want %0d), DQS state %0d (want %0d)", what, $time, odt_state[49:48], dq_exp, odt_state[51:50], dqs_exp));
  endtask

  // after a write: Hi-Z before ODTLon + tODTon(min), on after ODTLon + tODTon(max), on until ODTLoff + tODToff(min), Hi-Z after ODTLoff + tODToff(max);
  // every check is a clock period (+ 200 ps) away from the edge it tests (the die publishes a change at its next evaluation)
  task automatic odt_check();
    longint e, on, off;
    int m = TCK + 200;
    c_act(0, 2, cyc() + 6);
    fill(0, 2, 0);
    c_wr(0, 0, cyc() + 6);
    e = LO + stamp * TCK;
    fork
      wr_data(16);
      begin
        if (P_ODTLON < 0) begin
          odt_at(e + 4 * TCK, 0, 0, "(no ODT latency in this band) Hi-Z");
        end else begin
          on = e + P_ODTLON * TCK; off = e + P_ODTLOFF * TCK;
          odt_at(on + P_TODTON_MIN_PS - m, 0, 0, "before ODTLon + tODTon(min)");
          if (TCK <= 700) odt_at(on + (P_TODTON_MIN_PS + P_TODTON_MAX_PS) / 2, 1, 1, "turning on");
          odt_at(on + P_TODTON_MAX_PS + m, 2, 2, "after ODTLon + tODTon(max)");
          odt_at(off + P_TODTOFF_MIN_PS - m, 2, 2, "before ODTLoff + tODToff(min)");
          if (TCK <= 700) odt_at(off + (P_TODTOFF_MIN_PS + P_TODTOFF_MAX_PS) / 2, 3, 3, "turning off");
          odt_at(off + P_TODTOFF_MAX_PS + m, 0, 0, "after ODTLoff + tODToff(max)");
        end
      end
    join
    n_writes++;
    c_pre(0, cyc() + 4);
  endtask

  // ------------------------------------------------------------------ command bus training mode 2 of a byte mode die (§4.28.2.2, Table 138)
  localparam longint W2_PS = P_TADR_PS + P_TAD2DQ7_PS + P_TADSPW_PS + P_TDQ7SH_PS;   // end of the read data after a CS sample (the model's worst case)
  longint t_cs2 = 0;                                                            // time of the last CS sample of training
  longint t_last_pulse = 0;                                                     // time of the last DQS_t rising edge of a VREF(CA) update
  task automatic cbt2_enter();
    c_mrw(13, 8'h40); wait_to(stamp + mx(P_TMRD, P_TMRW) + 1);                   // FSP-WR = 1
    c_mrw(12, 8'h80 | 8'h4D); wait_to(stamp + mx(P_TMRD, P_TMRW) + 1);          // MR12 OP7 = 1: mode 2, VREF(CA) range 1
    c_mrw(11, 8'h06); wait_to(stamp + mx(P_TMRD, P_TMRW) + 1);                   // DQ ODT of the training set point
    c_mrw(13, 8'h00); wait_to(stamp + mx(P_TMRD, P_TMRW) + 1);
    c_mrw(13, 8'h01);
    wait_to(stamp + P_TMRWCKEL + 4);
    dqs_en = 2'b01; dqs_t_r = 0; dqs_c_r = 2'b11;
    wait_ps(15000);
    n_cke = 1'b0;
    idle(1);
    wait_ps(260000);                                                             // tCAENT
  endtask
  // a VREF(CA) update: `n` DQS_t pulses `gap` ps apart (first rising 4 ns after DQ[6:0] = code)
  task automatic cbt2_vref(input int code, input int n, input int gap);
    dq_en = 16'h007f; dq_r = {9'b0, code[6:0]};
    #(4000);
    for (int i = 0; i < n; i++) begin
      dqs_t_r = 2'b01; dqs_c_r = 2'b10;
      t_last_pulse = $time;
      #(300);
      dqs_t_r = 2'b00; dqs_c_r = 2'b11;
      #(gap - 300);
    end
    dq_en = 0;
    @(posedge ck);
  endtask
  // one CA training sample: CS high with `pat`, the die returns it on DQ[5:0], strobed by DQ7 (rises, falls; the data holds after the fall)
  task automatic cbt2_ca(input int pat, input bit check_odt);
    bit up = 0, got = 0;
    put(1, pat[5:0]);
    t_cs2 = $time;
    put(0, 0);
    fork
      begin
        for (int k = 0; k < 1500 && !got; k++) begin
          #(100);
          if (dq[7] === 1'b1) up = 1;
          if (up && dq[7] === 1'b0) begin
            got = 1;
            chk(dq[5:0] === pat[5:0], $sformatf("CBT2: CA %b returned as DQ[5:0] = %b", pat[5:0], dq[5:0]));
          end
        end
        chk(got, "CBT2: DQ7 never pulsed after the CS sample");
      end
      begin
        if (check_odt) begin
          odt_at(t_cs2 + 20000 + TCK + 200, 0, 2, "CBT2 DQ off after CS + tODToffCBT");
          odt_at(t_cs2 + W2_PS - TCK - 200, 0, 2, "CBT2 DQ off during the read data");
          odt_at(t_cs2 + W2_PS + 10000 + TCK + 200, 2, 2, "CBT2 DQ on after the read data + tODTonCBT");
        end
      end
    join
  endtask
  task automatic cbt2_run();
    int codes [0:2] = '{8'h4E, 8'h50, 8'h4D};
    int pat;
    cbt2_enter();
    odt_at($time, 2, 2, "CBT2 on after tCKELODTon");
    for (int k = 0; k < 3; k++) begin
      cbt2_vref(codes[k], 2, 6000);
      wait_ps(P_TVREFCA2_LONG_PS + 1000);
      for (int j = 0; j < 4; j++) begin
        pat = rnd(64);
        if (k == 0 && j == 0) odt_at($time, 2, 2, "CBT2 DQ on before the first CS sample");
        cbt2_ca(pat, k == 0 && j == 0);
        wait_ps(P_TCACD2_PS);
      end
    end
    // the read data of the last sample is over tCBTRTW before CKE goes high; the strobe ODT goes off within tCKEHODToff
    wait_ps(int'(W2_PS) + P_TCBTRTW_PS + 5000);
    dqs_en = 0;
    n_cke = 1'b1;
    idle(1);
    odt_at($time + 20000 + TCK + 200, 0, 0, "CBT2 off after CKE high + tCKEHODToff");
    wait_ps(P_TVREFCA_LONG * TCK + 2000);
    c_mrw(13, 8'h00);
    wait_to(stamp + P_TXCBT_SHORT + 2);
  endtask

  // write leveling: sweep the DQS_t rising edge across CK_t and find where the returned level flips (the board skew of the write path)
  task automatic wl_train();
    int step = 25;
    int first1 = 0;
    bit seen0 = 0, found = 0;
    int off;
    c_mrw(2, P_MR2 | 8'h80);
    wait_to(stamp + P_TWLMRD + 4);
    dqs_en = 2'b11; dqs_t_r = 2'b00; dqs_c_r = 2'b11;
    wait_ps(20000);
    for (off = -(TCK / 2); off < TCK / 2; off += step) begin
      @(posedge ck);
      #(4 * TCK + off + SKW);
      dqs_t_r = 2'b11; dqs_c_r = 2'b00;
      #(150);
      dqs_t_r = 2'b00; dqs_c_r = 2'b11;
      #(100);
      if (dq[0] === 1'b0) seen0 = 1;
      if (dq[0] === 1'b1 && seen0 && !found) begin found = 1; first1 = off; end
      chk(dq[7:0] === {8{dq[0]}}, "write leveling: the byte returns one level on every DQ");
    end
    dqs_en = 0;
    @(posedge ck);
    chk(found, "write leveling: the CK level was never seen to flip");
    wl_adj = first1 - 0;
    c_mrw(2, P_MR2);
    wait_to(stamp + mx(P_TMRD, P_TMRW) + 2);
    say($sformatf("write leveling: strobe advance %0d ps (board skew %0d ps, step %0d)", wl_adj, SKW, step));
    chk(wl_adj + SKW >= -step && wl_adj + SKW <= step, $sformatf("write leveling found %0d ps for a board skew of %0d ps", wl_adj, SKW));
  endtask

  task automatic rd_cal_check(input int p0, input int p1, input int inv_lo, input int inv_hi);
    bit [15:0] e;
    go(4, mx(last_rd + 8, last_wr + P_WR2RD));
    c_mpc(7'b1000011, 1);
    last_rd = stamp; last_col = stamp;
    rd_data(16);
    for (int k = 0; k < 16; k++) begin
      for (int p = 0; p < 16; p++)
        e[p] = ((k < 8) ? p0[k] : p1[k - 8]) ^ ((p < 8) ? inv_lo[p] : inv_hi[p - 8]);
      chk(rdb[k] === e, $sformatf("RD DQ calibration beat %0d: %h expected %h", k, rdb[k], e));
      chk(rdm[k] === {2{(k < 8) ? p0[k] : p1[k - 8]}}, $sformatf("RD DQ calibration DMI beat %0d", k));
    end
  endtask

  task automatic osc_test();
    int n = 3000;
    int s, e, c;
    c_mpc(7'b1001011, 0); s = stamp; idle(n);
    c_mpc(7'b1001101, 0); e = stamp; idle(3);
    wait_to(stamp + P_TOSCO + 2);
    go(4, mx(last_rd + 8, last_wr + P_WR2RD));
    c_mrr(18); rd_data(16); c = rdb[0][7:0];
    go(4, mx(last_rd + 8, last_wr + P_WR2RD));
    c_mrr(19); rd_data(16); c += int'(rdb[0][7:0]) * 256;
    // the model's oscillator period is 1000 ps (defined in docs/ref/lpddr4/features.md)
    chk(c >= ((e - s) * TCK / 1000) - 3 && c <= ((e - s) * TCK / 1000) + 3, $sformatf("DQS oscillator count %0d for %0d ps", c, (e - s) * TCK));
  endtask

  // ------------------------------------------------------------------ traffic
  longint next_ref_t = 0;
  int ref_n = 0;
  int pbr_next = 0;
  task automatic refresh_if_due();
    if ($time >= next_ref_t) begin
      if (ref_n % 5 == 4) begin
        // eight per bank refreshes in bank order, then the all bank refresh accounting continues
        for (int b = 0; b < NB; b++) begin
          int e = mx(pre_c[b] + P_TRPPB, mx(last_refpb + P_TPBR2PBR, mx(refpb_c[b] + P_TRFCPB, mx(last_refab + P_TRFCAB, last_act + P_TRRD))));
          go(2, e);
          c_ref(b, 0);
          refpb_c[b] = stamp; last_refpb = stamp; last_act = stamp;
          act_hist[0] = act_hist[1]; act_hist[1] = act_hist[2]; act_hist[2] = act_hist[3]; act_hist[3] = stamp;
        end
        wait_to(stamp + P_TRFCPB + 1);
      end else begin
        for (int b = 0; b < NB; b++) pre_c[b] = mx(pre_c[b], 0);
        c_prea(cyc() + 2);
        go(2, mx(stamp + P_TRPAB, mx(last_refab + P_TRFCAB, last_refpb + P_TRFCPB)));
        c_ref(0, 1);
        last_refab = stamp;
        wait_to(stamp + P_TRFCAB + 1);
      end
      n_refs++; ref_n++;
      next_ref_t += P_TREFI_PS;
    end
  endtask

  // an RFMab (after a precharge of all banks) or, alternately, an RFMpb of the busiest bank, when a bank reached RAAIMT
  task automatic rfm_if_needed();
    int hi = 0;
    if (RFM == 0) return;
    for (int b = 1; b < NB; b++) if (raa[b] > raa[hi]) hi = b;
    if (raa[hi] >= RFM) begin
      if (rfm_n % 2 == 0) begin
        c_prea(cyc() + 2);
        go(2, mx(stamp + P_TRPAB, mx(last_refab + P_TRFCAB, mx(last_refpb + P_TRFCPB, last_rfm + P_TRFMAB))));
        c_rfm(0, 1);
        last_rfm = stamp;
        wait_to(stamp + P_TRFMAB + 1);
      end else begin
        int e = mx(pre_c[hi] + P_TRPPB, mx(last_refpb + P_TPBR2PBR, mx(refpb_c[hi] + P_TRFCPB, mx(rfmpb_c[hi] + P_TRFMPB,
                mx(last_refab + P_TRFCAB, mx(last_rfm + P_TRFMAB, last_act + P_TRRD))))));
        go(2, e);
        c_rfm(hi, 0);
        rfmpb_c[hi] = stamp; last_refpb = stamp; last_act = stamp;
        act_hist[0] = act_hist[1]; act_hist[1] = act_hist[2]; act_hist[2] = act_hist[3]; act_hist[3] = stamp;
        wait_to(stamp + P_TRFMPB + 1);
      end
      rfm_n++;
    end
  endtask

  task automatic txn(input bit pair);
    int b1 = rnd(NB), b2 = (b1 + 1 + rnd(NB - 1)) % NB;
    int row1 = rnd(16), row2 = rnd(16), col1 = 16 * rnd(8), col2 = 16 * rnd(8);
    bit w1 = (rnd(3) != 0), w2 = (rnd(2) == 0);
    c_act(b1, row1, cyc() + 6);
    if (pair) c_act(b2, row2, cyc() + 6);
    // first bank
    if (w1) begin fill(b1, row1, col1); c_wr(b1, col1, cyc() + 6); wr_data(16); n_writes++; end
    else begin c_rd(b1, col1, cyc() + 6); rd_data(16); compare(b1, row1, col1, "read"); end
    if (pair) begin
      if (w2) begin fill(b2, row2, col2); c_wr(b2, col2, cyc() + 6); wr_data(16); n_writes++; end
      else begin c_rd(b2, col2, cyc() + 6); rd_data(16); compare(b2, row2, col2, "read"); end
    end
    // read the first bank's data back from the open row, then close
    if (w1) begin c_rd(b1, col1, cyc() + 6); rd_data(16); compare(b1, row1, col1, "read back"); end
    c_pre(b1, cyc() + 4);
    if (pair) c_pre(b2, cyc() + 4);
  endtask

  task automatic power_down(input int low);
    c_prea(cyc() + 2);
    idle(P_TCMDCKE + 6);
    n_cke = 0;
    idle(low);
    n_cke = 1;
    idle(P_TCKEHCS + 2);
    wait_to(stamp + P_TXP + 4);
  endtask

  task automatic self_refresh();
    c_prea(cyc() + 2);
    wait_to(stamp + P_TRPAB + 2);
    put(1, cv(0, 0, 0, 1, 1, 0)); put(0, 0);
    stamp = cyc();
    idle(P_TESCKE + 2);
    n_cke = 0;
    idle(P_TSR + P_TCKE + 8);
    n_cke = 1;
    idle(P_TCKEHCS + 2);
    put(1, cv(0, 0, 1, 0, 1, 0)); put(0, 0);
    stamp = cyc();
    wait_to(stamp + P_TXSR + 2);
    // one refresh is required after the exit before the next self refresh
    go(2, cyc() + 2);
    c_ref(0, 1);
    last_refab = stamp;
    wait_to(stamp + P_TRFCAB + 1);
    next_ref_t = $time + P_TREFI_PS;
  endtask

  // frequency set point: program set 1, switch, run, switch back
  task automatic fsp_switch();
    c_prea(cyc() + 2);
    wait_to(stamp + P_TRPAB + 2);
    c_mrw(13, 8'h40); wait_to(stamp + mx(P_TMRD, P_TMRW) + 1);                       // FSP-WR = 1
    c_mrw(1, P_MR1); wait_to(stamp + mx(P_TMRD, P_TMRW) + 1);
    c_mrw(2, P_MR2); wait_to(stamp + mx(P_TMRD, P_TMRW) + 1);
    c_mrw(3, 8'h29); wait_to(stamp + mx(P_TMRD, P_TMRW) + 1);                         // a different output drive strength in set 1
    c_mrw(13, 8'hC0); wait_to(stamp + P_TFC_SHORT + 2);                               // FSP-OP = 1
    mrr_check(3, 8'h29, "MR3 of set 1");
    c_mrw(13, 8'h00); wait_to(stamp + P_TFC_SHORT + 2);                               // FSP-OP = 0, FSP-WR = 0
    mrr_check(3, 8'h31, "MR3 of set 0");
  endtask

  // ------------------------------------------------------------------ deliberate violations: +NEG=<n>
  // each case violates one rule by one clock (tools/lpddr4/run_all.sh lists the rules the device must report); the raw_* tasks do not wait
  task automatic raw_act(input int b, input int row);
    put(1, cv(1, 0, row[12], row[13], row[14], row[15]));
    put(0, cv(b[0], b[1], b[2], row[16], row[10], row[11]));
    put(1, cv(1, 1, row[6], row[7], row[8], row[9]));
    put(0, cv(row[0], row[1], row[2], row[3], row[4], row[5]));
    stamp = cyc(); act_c[b] = stamp;
  endtask
  task automatic raw_col(input bit wr, input int b, input int col);
    put(1, wr ? cv(0, 0, 1, 0, 0, 0) : cv(0, 1, 0, 0, 0, 0));
    put(0, cv(b[0], b[1], b[2], 0, col[9], 0));
    c_cas2(col);
    stamp = cyc();
    if (wr) last_wr = stamp; else last_rd = stamp;
  endtask
  task automatic raw_pre(input int b, input bit all);
    put(1, cv(0, 0, 0, 0, 1, all));
    put(0, cv(b[0], b[1], b[2], 0, 0, 0));
    stamp = cyc();
  endtask

  task automatic negative(input int n);
    int s;
    case (n)
      1: begin raw_act(0, 1); go(4, stamp + P_TRCD - 1); raw_col(0, 0, 0); end
      2: begin raw_act(0, 1); go(2, stamp + P_TRAS + 6); raw_pre(0, 0); go(4, stamp + P_TRPPB - 1); raw_act(0, 2); end
      3: begin raw_act(0, 1); go(2, stamp + P_TRAS - 1); raw_pre(0, 0); end
      4: begin raw_act(0, 1); go(4, stamp + P_TRRD - 1); raw_act(1, 1); end
      5: begin raw_act(0, 1); go(4, stamp + P_TRCD); raw_col(0, 0, 0); s = stamp; go(4, s + 7); raw_col(0, 0, 16); end
      6: begin raw_act(0, 1); go(4, stamp + P_TRCD); fill(0, 1, 0); raw_col(1, 0, 0); wr_data(16); go(4, last_wr + P_WR2RD - 1); raw_col(0, 0, 0); end
      7: begin c_ref(0, 1); go(4, stamp + P_TRFCAB - 1); raw_act(0, 1); end
      9: begin raw_act(0, 1); go(4, stamp + P_TRCD); fill(0, 1, 0); raw_col(1, 0, 0); wr_data(16); go(2, last_wr + P_WR2PRE - 1); raw_pre(0, 0); end
      11: begin c_mrw(1, P_MR1); go(4, stamp + P_TMRD - 1); raw_act(0, 1); end
      12: begin c_mrw(1, P_MR1); go(4, stamp + P_TMRW - 1); c_mrw(1, P_MR1); end
      13: begin c_mpc(7'b1001111, 0); idle(3); go(2, stamp + P_TZQCAL - 1); c_mpc(7'b1010001, 0); end
      14: begin c_mpc(7'b1001111, 0); idle(3); go(2, stamp + P_TZQCAL); c_mpc(7'b1010001, 0); go(4, stamp + P_TZQLAT - 1); raw_act(0, 1); end
      15: begin c_mrw(10, 1); go(4, stamp + P_TZQRESET - 1); raw_act(0, 1); end
      16: begin c_mrr(8); go(4, stamp + 7); c_mrr(8); end
      17: begin raw_col(0, 0, 0); end
      18: begin put(1, cv(1, 0, 0, 0, 0, 0)); put(0, 0); put(0, 0); put(0, 0); end
      19: begin c_mrw(1, P_MR1 | 3); end
      20: begin raw_pre(0, 0); go(2, stamp + P_TPPD - 1); raw_pre(1, 0); end
      21: begin c_ref(0, 0); go(4, stamp + P_TRFCPB - 1); raw_act(0, 1); end
      22: begin c_ref(0, 0); go(2, stamp + P_TPBR2PBR - 1); c_ref(1, 0); end
      23: begin c_mrw(13, 8'h40); wait_to(stamp + P_TMRD + 1); c_mrw(13, 8'hC0); go(4, stamp + P_TFC_SHORT - 1); raw_act(0, 1); end
      24: begin c_mrw(13, 8'h08); go(4, stamp + P_TVRCG_EN - 1); raw_act(0, 1); end
      25: begin power_down(P_TCKE - 1); end
      26: begin
        idle(4);
        put(1, cv(0, 0, 0, 1, 1, 0)); put(0, 0); stamp = cyc();
        idle(P_TESCKE + 2); n_cke = 0; idle(P_TSR + P_TCKE + 8); n_cke = 1; idle(P_TCKEHCS + 2);
        put(1, cv(0, 0, 1, 0, 1, 0)); put(0, 0); stamp = cyc();
        go(4, stamp + P_TXSR - 1); raw_act(0, 1);
      end
      27: begin raw_act(0, 1); go(4, stamp + P_TRAS); raw_col(0, 0, 0); go(2, stamp + P_RD2PRE - 1); raw_pre(0, 0); end
      28: begin raw_act(0, 1); go(2, stamp + P_TRAS + 6); raw_pre(0, 1); go(4, stamp + P_TRPAB - 1); raw_act(0, 2); end
      30: begin raw_act(0, 1); go(4, stamp + P_TRCD); fill(0, 1, 0); dqsc_stuck = 1; raw_col(1, 0, 0); wr_data(16); dqsc_stuck = 0; end
      31: begin c_rfm(0, 1); go(4, stamp + P_TRFMAB - 1); raw_act(0, 1); end
      32: begin c_rfm(0, 0); go(4, stamp + P_TRFMPB - 1); raw_act(0, 1); end
      33: begin
        for (int i = 0; i < 2 * RFM; i++) begin c_act(0, 1 + i, cyc() + 4); c_pre(0, cyc() + 4); end
        go(4, mx(stamp + P_TRPPB, act_c[0] + P_TRAS + P_TRPPB)); raw_act(0, 99);
      end
      29: begin raw_act(0, 1); go(4, stamp + P_TRCD); raw_col(0, 0, 0); go(4, last_rd + P_RD2WR - 1); fill(0, 1, 0); raw_col(1, 0, 16); wr_data(16); end
      default: $display("LPDDR4 NEG-UNKNOWN %0d: no such deliberate violation", n);
    endcase
    idle(300);
  endtask


  // deliberate violations of CBT mode 2 (a byte mode build): +NEG=40..45
  task automatic negative2(input int n);
    int k;
    longint tl;
    cbt2_enter();
    case (n)
      40: begin                                                 // tCACD: one clock short
        put(1, 6'b101010); put(0, 0);
        k = (P_TCACD2_PS + TCK - 1) / TCK;
        idle(k - 3);
        put(1, 6'b010101); put(0, 0);
      end
      41: cbt2_vref(8'h4E, 2, 4999);                            // tDQSICYC: pulses 1 ps closer than the minimum period
      42: begin cbt2_vref(8'h4E, 2, P_TDQSICYC_MAX_PS + 1); wait_ps(140000); end   // tDQSICYC(max): the second pulse is a new, lone one
      43: begin                                                 // tHZ2VREF: the first pulse 1 ps early
        put(1, 6'b101010); t_cs2 = $time; put(0, 0);
        tl = t_cs2 + W2_PS + P_THZ2VREF_PS - 1;
        #(tl - 4000 - $time);
        dq_en = 16'h007f; dq_r = 16'h004E;
        #(4000);
        dqs_t_r = 2'b01; dqs_c_r = 2'b10; #(300); dqs_t_r = 2'b00; dqs_c_r = 2'b11;
        #(5700);
        dqs_t_r = 2'b01; dqs_c_r = 2'b10; #(300); dqs_t_r = 2'b00; dqs_c_r = 2'b11;
        #(5700);
        dq_en = 0;
        @(posedge ck);
      end
      44: begin                                                 // tCBTRTW: CKE high one clock early
        put(1, 6'b101010); t_cs2 = $time; put(0, 0);
        tl = t_cs2 + W2_PS + P_TCBTRTW_PS;
        while ($time + TCK / 2 + TCK < tl) @(posedge ck);
        dqs_en = 0;
        n_cke = 1'b1;
        idle(4);
      end
      45: begin                                                 // VREF(CA) settling: CS one clock early after a range change
        cbt2_vref(8'h0D, 2, 6000);
        tl = t_last_pulse + P_TVREFCA2_LONG_PS;
        while ($time + 2 * TCK < tl) put(0, 0);
        put(1, 6'b101010); put(0, 0);
      end
      default: $display("LPDDR4 NEG-UNKNOWN %0d: no such deliberate violation", n);
    endcase
    idle(300);
  endtask

  // ------------------------------------------------------------------ main
  initial begin : main
    int t0;
    if ($value$plusargs("NEG=%d", neg)) ;
    if ($value$plusargs("NTXN=%d", ntxn)) ;
    if ($test$plusargs("TRACE")) trace = 1;
    @(posedge ck);
    power_up();
    mr_setup();
    zq_cal();
    if (P_BYTE != 0) begin
      if (neg != 0) negative2(neg); else cbt2_run();
      done = 1;
    end else if (neg != 0) begin
      negative(neg);
      done = 1;
    end else begin
      if (TRAIN != 0) begin
        cbt();
        wl_train();
        rd_cal_check(8'h5A, 8'h3C, 8'h55, 8'h55);
        c_mrw(32, 8'hA7); wait_to(stamp + mx(P_TMRD, P_TMRW) + 1);
        c_mrw(15, 8'h0F); wait_to(stamp + mx(P_TMRD, P_TMRW) + 1);
        rd_cal_check(8'hA7, 8'h3C, 8'h0F, 8'h55);
        osc_test();
        odt_check();
      end
      next_ref_t = $time + P_TREFI_PS;
      for (int i = 0; i < ntxn; i++) begin
        refresh_if_due();
        rfm_if_needed();
        txn(rnd(3) == 0);
        if (PD_EVERY != 0 && i % PD_EVERY == PD_EVERY - 1) power_down(40);
        if (SR_EVERY != 0 && i % SR_EVERY == SR_EVERY - 1) self_refresh();
        if (FSP_AT != 0 && i == FSP_AT) fsp_switch();
      end
      // every written word must still read back after the power-down / self refresh rounds
      for (int b = 0; b < NB; b++) begin
        c_act(b, 3, cyc() + 6);
        fill(b, 3, 0);
        c_wr(b, 0, cyc() + 6); wr_data(16); n_writes++;
        c_rd(b, 0, cyc() + 6); rd_data(16); compare(b, 3, 0, "final");
        c_pre(b, cyc() + 4);
      end
      idle(50);
      done = 1;
      // the other channel may still be running (its power-down / self refresh cadence differs, so it ends later by an amount that grows with the run):
      // this die still needs its refreshes, 9 x tREFI without one is a violation of the die
      // (refreshes are postponed here up to 6 x tREFI, as the die allows 8: a short run, where the other channel ends within a few tREFI, is unchanged)
      while (!peer_done) begin
        if ($time >= next_ref_t + 6 * P_TREFI_PS) refresh_if_due();
        idle(4);
      end
    end
  end
endmodule
