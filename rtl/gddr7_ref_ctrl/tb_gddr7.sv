// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// E2E-GDDR7 testbench and reference controller (docs/design/gddr7.md): one GDDR7 channel (module `gddr7_chan`, tools/gddr7/gen_shell.py) driven
// pin by pin, one WCK cycle at a time, by the tasks below. Phases:
//   1. power-up per JESD239F section 3.1: RESET_n and straps, WCK at 1 GHz (<= 2 GHz), CA training, CATX, CSP, MR1-4, MR12, MR15 (CAPAR), MR0 (PAM3,
//      read and write CRC), then WCK at the operating rate;
//   2. data training: LDFF x 32 + RDTR through the read FIFO, compared symbol by symbol;
//   2b. LFSR data training (PRBS15 / PRBS11, per-lane shift / inversion / mask, eye mask, burst error counters, RDWTEC; reference generator of
//       lfsr_ref.svh) and the Info Read table;
//   3. one "limit sequence" per controller rule (ids 1-16 and 21-33 the command pairs at EXACTLY the rule's limit, ids 17-20 the LFSR rules); +NEG=<id>
//      shortens that one wait by one nCK4 (or breaks that one rule);
//   4. random traffic (NTXN transactions) with a scoreboard over every read burst, auto precharge, REFab / REFpb, power-down and self refresh
//      excursions, write CRC and CA parity with one injected error each (the device must report exactly the injected ones, on ERR).
// Prints `GDDR7: PASS (...)` or `GDDR7: FAIL ...`; the channel prints `GDDR7 VIOLATIONS: <n>`.
// The PAM3 burst codec and the command frame composer are the crate's own (module gddr7_codec_core): the controller does not re-implement them.
`timescale 1ps/1ps
module tb;
`include "gddr7_params.svh"
  parameter int NTXN = 1500;
  parameter int SEED = 1;
  parameter int NEG = 0;
  parameter int RESET_PS = 100000;
  parameter int PD_EVERY = 400;
  parameter int SR_EVERY = 700;
  parameter int MAXCYC = 20000000;
  parameter int NRZ = 0;         // 1: NRZ data (tWCK <= 2 GHz): the traffic, training and Info Read run on 32 beat bursts, no PAM3 limit sequences
  localparam int BL8 = NRZ ? 4 : 2;
  localparam int NUI = NRZ ? 32 : 16;

  // ------------------------------------------------------------------------------------------------------------------ pins
  logic reset_n = 0, wck_t = 0, wck_c = 1;
  logic [4:0] ca = 5'b11111;
  logic [21:0] dq_drv = '0;
  logic [10:0] dq_en = '0;
  wire [19:0] DQ_LV;
  wire [1:0] DQE_LV, ERR_LV;
  wire RCK_t, RCK_c;
  genvar gp;
  generate for (gp = 0; gp < 10; gp = gp + 1) begin : g_drv
    assign DQ_LV[2*gp +: 2] = dq_en[gp] ? dq_drv[2*gp +: 2] : 2'bzz;
  end endgenerate
  assign DQE_LV = dq_en[10] ? dq_drv[21:20] : 2'bzz;

  gddr7_chan #(.TWCK_PS(P_TWCK_PS), .DENSITY_GB(P_DENSITY_GB), .FAST_INIT_PS(RESET_PS)) dut (
    .RESET_n(reset_n), .WCK_t(wck_t), .WCK_c(wck_c), .CA(ca), .RCK_t(RCK_t), .RCK_c(RCK_c), .DQ_LV(DQ_LV), .DQE_LV(DQE_LV), .ERR_LV(ERR_LV));

  // codec (the crate's PAM3 encoder / decoder and command frame composer)
  logic [255:0] enc_d = '0;
  logic [1:0] enc_md = '0;
  logic enc_crc = 0;
  logic [1:0] enc_md_user = 2'b00;      // severity / poison the codec encodes into write bursts (the DPP scenario)
  logic [1:0] enc_dpp = 2'b00;          // DPP coding of the codec (bit 0) and the parity inversion (bit 1)
  wire [351:0] enc_w;
  logic [351:0] dec_w = '0;
  wire [255:0] dec_d;
  wire [7:0] dec_f;
  wire [575:0] enc_nw;
  logic [575:0] dec_nw = '0;
  wire [255:0] dec_nd;
  wire [7:0] dec_nf;
  logic [4:0] fr_row_kind = 0, fr_col_kind = 0;
  logic [31:0] fr_row_a0 = 0, fr_row_a1 = 0, fr_col_a0 = 0, fr_col_a1 = 0;
  logic fr_cabi = 1, fr_par = 0;
  wire [39:0] fr_out;
  wire [1:0] fr_n;
  gddr7_codec_core cdc (.enc_d(enc_d), .enc_md(enc_md), .enc_crc(enc_crc), .enc_dpp(enc_dpp), .enc_w(enc_w), .dec_w(dec_w), .dec_d(dec_d), .dec_f(dec_f), .enc_nw(enc_nw), .dec_nw(dec_nw), .dec_nd(dec_nd), .dec_nf(dec_nf),
    .fr_row_kind(fr_row_kind), .fr_row_a0(fr_row_a0), .fr_row_a1(fr_row_a1), .fr_col_kind(fr_col_kind), .fr_col_a0(fr_col_a0), .fr_col_a1(fr_col_a1),
    .fr_cabi(fr_cabi), .fr_par(fr_par), .fr_out(fr_out), .fr_n(fr_n));

  // ------------------------------------------------------------------------------------------------------------------ clocking
  int tw = 1000;                 // WCK period in use (ps)
  longint rise_ps [16384];       // time of the rising WCK edge of cycle n (n modulo 16384)
  int ntxn_i = NTXN;             // +NTXN=<n> overrides (declared here: the WCK watchdog below uses it)
  int n = 0;                     // WCK cycles issued (rising edge of cycle n is half cycle 2n)
  int cyc_no = 0;                // next CK4 frame
  localparam int RING = 2048;
  int plan_h [RING];
  logic [21:0] plan_v [RING];
  logic [10:0] plan_e [RING];
  int log_h [RING];
  logic [21:0] log_v [RING];
  logic [1:0] err_v [RING];
  int viol_expect = 0;
  bit hppr_done = 0;
  int n_fail = 0;

  task automatic say(input string s);
    $display("GDDR7 TB: %s", s);
  endtask

  task automatic chk(input bit ok, input string what);
    if (!ok) begin n_fail++; $display("GDDR7 TB CHECK FAILED: %s (t=%0t cyc=%0d)", what, $time, cyc_no); end
  endtask

  task automatic apply_plan(input int h);
    if (plan_h[h % RING] == h) begin dq_drv = plan_v[h % RING]; dq_en = plan_e[h % RING]; plan_h[h % RING] = -1; end
    else dq_en = '0;
  endtask

  task automatic wcyc(input logic [4:0] cav);
    int q, hr;
    q = tw / 4;
    hr = 2 * n;
    ca = cav;
    apply_plan(hr);
    #(q);
    wck_t = 1; wck_c = 0;
    rise_ps[n % 16384] = $time;
    #(tw / 8);
    log_h[hr % RING] = hr; log_v[hr % RING] = {DQE_LV, DQ_LV}; err_v[hr % RING] = ERR_LV;
    #(tw / 2 - q - tw / 8);
    apply_plan(hr + 1);
    #(q);
    wck_t = 0; wck_c = 1;
    #(tw / 8);
    log_h[(hr + 1) % RING] = hr + 1; log_v[(hr + 1) % RING] = {DQE_LV, DQ_LV}; err_v[(hr + 1) % RING] = ERR_LV;
    #(tw - 3 * q - tw / 8);
    n++;
    // the limit scales with a longer +NTXN run (ntxn_i is NTXN until the main block has read the plusarg)
    if (n > longint'(MAXCYC) * ((ntxn_i > NTXN) ? ntxn_i / NTXN + 1 : 1)) begin $display("GDDR7: FAIL watchdog"); $finish; end
  endtask

  task automatic plan_set(input int h, input logic [21:0] v, input logic [10:0] e);
    plan_h[h % RING] = h; plan_v[h % RING] = v; plan_e[h % RING] = e;
  endtask

  function automatic logic [21:0] logv(input int h);
    if (log_h[h % RING] == h) return log_v[h % RING];
    return 22'bxxxxxxxxxxxxxxxxxxxxxx;
  endfunction

  function automatic logic [1:0] errv(input int h);
    if (log_h[h % RING] == h) return err_v[h % RING];
    return 2'b10;
  endfunction

  // ------------------------------------------------------------------------------------------------------------------ frames and commands
  logic [19:0] nopf;
  int last_c;          // last frame index of the most recent command
  bit tb_trace = 0;    // +TB_TRACE prints every command

  task automatic frame(input logic [19:0] f);
    for (int c = 0; c < 4; c++) wcyc(f[5*c +: 5]);
    cyc_no++;
  endtask

  task automatic idle_to(input int c);
    while (cyc_no < c) frame(nopf);
  endtask

  function automatic int nfr(input int rk, input int ck);
    if (rk == 1 || rk == 2 || rk == 3 || ck != 0) return 2;
    return 1;
  endfunction

  // row kinds: 1 ACT(bank,row) 2 MRS(mr,op) 3 LDFF(b,d) 4 PREpb(bank) 5 PREab 6 REFpb(bank) 7 REFab 10 PDE 11 SLE 12 SRE 14 PDX/SRX 15 CATE
  // column kinds: 1 IRD 2 RDTR 4 WRTR 7 RD 8 RDA 9 WR 10 WRA (a0 = bank, a1 = column)
  task automatic cmd_at(input int c_last, input int rk, input int ra0, input int ra1, input int ck, input int ca0, input int ca1, input bit badpar = 0);
    int nf, st;
    logic [39:0] fo;
    fr_row_kind = rk; fr_row_a0 = ra0; fr_row_a1 = ra1; fr_col_kind = ck; fr_col_a0 = ca0; fr_col_a1 = ca1;
    #1;
    fo = fr_out;
    nf = fr_n;
    st = c_last + 1 - nf;
    if (st < cyc_no) begin
      $display("GDDR7 TB: command (%0d,%0d) wanted at %0d but the bus is at %0d", rk, ck, c_last, cyc_no);
      n_fail++;
      st = cyc_no;
    end
    idle_to(st);
    if (tb_trace) $display("GDDR7 TB CMD row %0d col %0d a0 %0d/%0d last frame %0d", rk, ck, ra0, ca0, c_last);
    if (nf == 2) begin
      frame(fo[19:0]);
      frame(badpar ? (fo[39:20] ^ 20'h80000) : fo[39:20]);
    end else begin
      frame(badpar ? (fo[19:0] ^ 20'h80000) : fo[19:0]);
    end
    last_c = cyc_no - 1;
  endtask

  task automatic row_at(input int c, input int rk, input int a0, input int a1);
    cmd_at(c, rk, a0, a1, 0, 0, 0);
  endtask

  task automatic col_at(input int c, input int ck, input int a0, input int a1);
    cmd_at(c, 0, 0, 0, ck, a0, a1);
  endtask

  task automatic mrs_at(input int c, input int mr, input int op);
    row_at(c, 2, mr, op);
  endtask

  // ------------------------------------------------------------------------------------------------------------------ data
  task automatic encode(input logic [255:0] d);
    enc_d = d; enc_md = enc_md_user; enc_crc = 1;
    #1;
  endtask

  // plan a PAM3 burst whose first symbol is at CK4 cycle `start`; `corrupt` flips one CRC symbol (DQE UI 5)
  task automatic plan_burst(input int start, input logic [255:0] d, input bit corrupt);
    logic [351:0] w;
    logic [575:0] nw;
    logic [21:0] v;
    encode(d);
    w = enc_w;
    nw = enc_nw;
    if (NRZ) begin
      // NRZ: DQ0..DQ7 and DQE carry the 32 beats, DQ8 / DQ9 are driven high like the bench of the crate does; `corrupt` flips CRC beat 10 of DQE
      if (corrupt) nw[2*(32*8+10) +: 2] = (nw[2*(32*8+10) +: 2] == 2'b11) ? 2'b00 : 2'b11;
      for (int u = 0; u < 32; u++) begin
        v = '0;
        for (int p = 0; p < 8; p++) v[2*p +: 2] = nw[2*(32*p+u) +: 2];
        v[17:16] = 2'b11; v[19:18] = 2'b11;
        v[21:20] = nw[2*(32*8+u) +: 2];
        plan_set(8 * start + u, v, 11'h7ff);
      end
    end else begin
      if (corrupt) w[2*(16*10+5) +: 2] = (w[2*(16*10+5) +: 2] == 2'b11) ? 2'b00 : 2'b11;
      for (int u = 0; u < 16; u++) begin
        for (int p = 0; p < 11; p++) v[2*p +: 2] = w[2*(16*p+u) +: 2];
        plan_set(8 * start + u, v, 11'h7ff);
      end
    end
  endtask

  // gather the 16 UIs of a read burst that started at cycle `start` (DQE `dqerl` cycles later) and decode
  task automatic capture(input int start, output logic [255:0] d, output logic [7:0] f);
    logic [21:0] a, b;
    for (int u = 0; u < NUI; u++) begin
      a = logv(8 * start + u);
      b = logv(8 * (start + P_DQERL) + u);
      if (NRZ) begin
        for (int p = 0; p < 8; p++) dec_nw[2*(32*p+u) +: 2] = a[2*p +: 2];
        dec_nw[2*(32*8+u) +: 2] = b[21:20];
      end else begin
        for (int p = 0; p < 10; p++) dec_w[2*(16*p+u) +: 2] = a[2*p +: 2];
        dec_w[2*(16*10+u) +: 2] = b[21:20];
      end
    end
    #1;
    d = NRZ ? dec_nd : dec_d;
    f = NRZ ? dec_nf : dec_f;
  endtask

  function automatic logic [31:0] rnd(input logic [31:0] s);
    logic [31:0] x;
    x = s;
    x ^= x << 13; x ^= x >> 17; x ^= x << 5;
    return x;
  endfunction

  logic [31:0] rs = SEED * 32'h9e3779b9 + 1;
  function automatic logic [255:0] rnd_data(input logic [31:0] s);
    logic [255:0] d;
    logic [31:0] x;
    x = s | 1;
    for (int i = 0; i < 8; i++) begin x = rnd(x); d[32*i +: 32] = x; end
    return d;
  endfunction

  // ------------------------------------------------------------------------------------------------------------------ bring-up
  task automatic power_up();
    int tcsp;
    reset_n = 0; wck_t = 0; wck_c = 1; ca = 5'b11111; tw = ($test$plusargs("HPPR") && neg_i == 54) ? 5200 : 1000;
    #(RESET_PS + 20000);
    reset_n = 1;
    #(RESET_PS + 5000);
    repeat (408) wcyc(5'b11111);
    for (int i = 0; i < 24; i++) begin
      logic [4:0] x;
      x = 5'b00000;
      x[i % 5] = 1; x[(i + 2) % 5] = 1;
      wcyc(x);
    end
    repeat (16) wcyc(5'b00000);
    repeat (4 * T_CATX + 8) wcyc(5'b11111);
    while (n % 4 != 0) wcyc(5'b11111);
    wcyc(5'b10101); wcyc(5'b11111); wcyc(5'b11111); wcyc(5'b11111);
    cyc_no = n / 4;
    fr_row_kind = 0; fr_col_kind = 0; fr_par = 0;
    #1;
    nopf = fr_out[19:0];
    repeat (T_CSP_POST + 2) frame(nopf);
    mrs_at(cyc_no + 1, 1, MR1_OP);  repeat (T_MOD + 2) frame(nopf);
    mrs_at(cyc_no + 1, 2, MR2_OP);  repeat (T_MOD + 2) frame(nopf);
    mrs_at(cyc_no + 1, 3, MR3_OP);  repeat (T_MOD + 2) frame(nopf);
    mrs_at(cyc_no + 1, 4, MR4_OP);  repeat (T_MOD + 2) frame(nopf);
    mrs_at(cyc_no + 1, 12, MR12_OP); repeat (T_MOD + 2) frame(nopf);
    // MR15: CAPAR on, CAPAR2ERR = 3; from the next frame on every frame carries even parity
    mrs_at(cyc_no + 1, 15, 1 | (3 << 8));
    fr_row_kind = 0; fr_col_kind = 0; fr_par = 1; #1; nopf = fr_out[19:0];
    repeat (2 * T_MOD + 2) frame(nopf);       // a CAPAR update takes tMOD15 = 2 x tMOD (Table 150)
    // MR0: PAM3 (OP8, not in the NRZ build), RDCRC (OP3), WRCRC (OP4); SLX2CAT = 1 (OP5): the sleep exit below goes straight to the CSP
    mrs_at(cyc_no + 1, 0, (NRZ ? 0 : (1 << 8)) | (1 << 3) | (1 << 4) | (1 << 5));
    repeat (T_MOD + 2) frame(nopf);
    if ($test$plusargs("HPPR") && !hppr_done) begin
      // hPPR needs WCK within 200 - 2000 MHz: run it now (at the initialisation rate), then RESET_n and a new power-up (the e-fuse stays used)
      hppr_done = 1;
      hppr_sequences();
      power_up();
      return;
    end
    // the operating WCK rate (3.1 step 14, 6.17): the MR12 code is programmed, the channel sleeps (SLE), WCK is stopped and restarted at the operating rate, the CA0 low pulse
    // exits the sleep, RNOP2 / CNOP2 run for tCSP_PRE + tSLXFC (the MR12 frequency code changed), then the CSP
    row_at(cyc_no + 2, 11, 0, 0);
    repeat (24) frame(nopf);
    #(T_SLEEP * 4 * tw + 4 * tw);
    tw = P_TWCK_PS;
    ca[0] = 0;
    #(T_SLX * 4 * tw + 4 * tw);
    ca[0] = 1;
    repeat (T_CSP_PRE * 4 + T_TSLXFC_PS / tw + 8) wcyc(5'b11111);
    while (n % 4 != 0) wcyc(5'b11111);
    wcyc(5'b10101); wcyc(5'b11111); wcyc(5'b11111); wcyc(5'b11111);
    cyc_no = n / 4;
    repeat (T_CSP_POST + 2) frame(nopf);
    mrs_at(cyc_no + 1, 0, (NRZ ? 0 : (1 << 8)) | (1 << 3) | (1 << 4));
    repeat (T_MOD + 2) frame(nopf);
    repeat (4) frame(nopf);
    say("initialised");
  endtask

  // ------------------------------------------------------------------------------------------------------------------ bank / timing tracker
  int open_row [16];
  int e_act [16];       // earliest ACT / REFpb per bank (tRP, tRFC)
  int e_pre [16];       // earliest PRE per bank (tRAS, tRTPSB, tWR)
  int e_rd [16];        // earliest RD per bank (tRCDRD, tWTRSB, tCCDSB)
  int e_wr [16];        // earliest WR per bank (tRCDWR, tCCDSB)
  int act_c [16];
  int e_any_act, e_rd_any, e_wr_any, e_cmd, last_pre_c, e_all, e_preab, e_pdx;   // e_pdx: earliest PDE / SRE / REFab after the last burst (tRDPDE, tWRPDE)
  logic [255:0] smem [4096];
  bit sval [4096];
  int n_reads, n_writes, n_refab, n_refpb, n_pd, n_sr, n_mism, n_crc_inj, n_par_inj, n_ap, n_ird;

  task automatic trk_reset();
    for (int b = 0; b < 16; b++) begin
      open_row[b] = -1; e_act[b] = 0; e_pre[b] = 0; e_rd[b] = 0; e_wr[b] = 0; act_c[b] = -1000000;
    end
    e_any_act = 0; e_rd_any = 0; e_wr_any = 0; e_cmd = 0; last_pre_c = -1000; e_all = 0; e_preab = 0; e_pdx = 0;
  endtask

  function automatic int mx(input int a, input int b);
    return a > b ? a : b;
  endfunction

  // the earliest legal last-frame cycle of the next command: after the bus and after the global quiet window
  function automatic int bus_c(input int nf);
    return mx(cyc_no + nf, e_all);
  endfunction

  // the earliest last-frame cycle of a command that needs every bank precharged and idle: auto precharges (RDA / WRA) have run their tRP, no REFpb is
  // running, and the last burst is over (tRDPDE / tWRPDE; JESD239F Table 150)
  function automatic int all_idle_c();
    int c;
    c = e_pdx;
    for (int b = 0; b < 16; b++) c = mx(c, e_act[b]);
    return c;
  endfunction

  task automatic t_act(input int b, input int row);
    int c;
    c = mx(bus_c(2), mx(e_act[b], mx(e_any_act, last_pre_c + 2)));      // tRPD = tPPD after a PREpb to another bank
    row_at(c, 1, b, row);
    open_row[b] = row; act_c[b] = last_c;
    e_pre[b] = last_c + T_RASMIN;
    e_rd[b] = last_c + T_RCDRD; e_wr[b] = last_c + T_RCDWR;
    e_any_act = last_c + T_RRD;
  endtask

  task automatic t_pre(input int b);
    int c;
    c = mx(bus_c(1), mx(e_pre[b], last_pre_c + 2));
    row_at(c, 4, b, 0);
    open_row[b] = -1; e_act[b] = mx(e_act[b], last_c + T_RP); last_pre_c = last_c;
  endtask

  task automatic t_preab();
    int c;
    c = bus_c(1);
    for (int b = 0; b < 16; b++) if (open_row[b] >= 0) c = mx(c, e_pre[b]);
    c = mx(c, mx(e_preab, last_pre_c + 2));
    row_at(c, 5, 0, 0);
    for (int b = 0; b < 16; b++) begin open_row[b] = -1; e_act[b] = mx(e_act[b], last_c + T_RP); end
    last_pre_c = last_c;
  endtask

  // a read burst: command, then capture and compare with the scoreboard entry `si`
  task automatic t_rd(input int b, input int col, input int si, input bit ap);
    int c, cs;
    logic [255:0] d;
    logic [7:0] f;
    c = mx(bus_c(2), mx(e_rd[b], e_rd_any));
    col_at(c, ap ? 8 : 7, b, col);
    cs = last_c;
    e_rd_any = cs + BL8;
    e_rd[b] = cs + 4;
    e_pre[b] = mx(e_pre[b], cs + T_RTPSB);
    e_wr_any = mx(e_wr_any, cs + P_RL + P_DQERL + BL8 + 3 - P_WL);
    e_pdx = mx(e_pdx, cs + P_RL + P_DQERL + BL8 + 2);          // tRDPDE = RL + DQERL + BL/8 + 2
    if (ap) begin
      open_row[b] = -1;
      e_act[b] = mx(act_c[b] + P_RAS, cs + P_RTPSB) + T_RP;
      e_preab = mx(e_preab, cs + T_RTPSB);
      n_ap++;
    end
    idle_to(cs + P_RL + P_DQERL + 4);
    capture(cs + P_RL, d, f);
    n_reads++;
    if (si >= 0) begin
      chk(f[0], "read burst is not a valid 11b7S codeword set");
      chk(f[1], "read CRC does not match");
      if (d !== smem[si]) begin n_mism++; $display("GDDR7 TB: read mismatch si=%0d got %h want %h", si, d, smem[si]); end
    end
  endtask

  task automatic t_wr(input int b, input int col, input logic [255:0] d, input bit ap, input bit corrupt);
    int c, cs;
    c = mx(bus_c(2), mx(e_wr[b], e_wr_any));
    col_at(c, ap ? 10 : 9, b, col);
    cs = last_c;
    plan_burst(cs + P_WL, d, corrupt);
    e_wr_any = cs + BL8;
    e_wr[b] = cs + 4;
    e_pdx = mx(e_pdx, cs + P_WL + BL8 + P_WRCRC2ERR);           // tWRPDE = WL + BL/8 + WRCRC2ERR
    e_pre[b] = mx(e_pre[b], cs + P_WL + BL8 + T_WRNS);
    e_rd_any = mx(e_rd_any, cs + P_WL + BL8 + T_WTR);
    e_rd[b] = mx(e_rd[b], cs + P_WL + BL8 + T_WTRSB);
    if (ap) begin
      open_row[b] = -1;
      e_act[b] = mx(act_c[b] + P_RAS, cs + P_WL + BL8 + P_WR) + T_RP;
      e_preab = mx(e_preab, cs + P_WL + BL8 + T_WRNS);
      n_ap++;
    end
    n_writes++;
    if (corrupt) begin
      // the device reports a write CRC error on ERR (level 0) WRCRC2ERR nCK4 after the command
      idle_to(cs + P_WRCRC2ERR + 3);
      chk(errv(8 * (cs + P_WRCRC2ERR) + 2) == 2'b01, "ERR must show 0 (write CRC error) at WRCRC2ERR");
      chk(errv(8 * (cs + P_WRCRC2ERR) - 2) == 2'b11, "ERR must be idle (+1) before the pulse");
    end
  endtask

  task automatic close_all();
    bit any;
    any = 0;
    for (int b = 0; b < 16; b++) if (open_row[b] >= 0) any = 1;
    if (any) t_preab();
    idle_to(cyc_no + 2);
    e_all = mx(e_all, 0);
  endtask

  task automatic quiet(input int k);
    repeat (k) frame(nopf);
  endtask

  // ------------------------------------------------------------------------------------------------------------------ data training
  task automatic fifo_training();
    int c;
    logic [10:0] pat [32];
    logic [255:0] dummy;
    int ok;
    ok = 0;
    t_act(0, 1);
    c = mx(e_rd[0], bus_c(2)) + 4;
    for (int i = 0; i < 32; i++) begin
      pat[i] = (i * 37 + 5) & 11'h7ff;
      row_at(c, 3, i, pat[i]);
      c = last_c + T_LTLTR;
    end
    c = last_c + T_LTRTR;
    col_at(c, 2, 0, 0);
    idle_to(last_c + P_RL + P_DQERL + 4);
    for (int u = 0; u < NUI; u++) begin
      logic [21:0] a, b;
      a = logv(8 * (last_c + P_RL) + u);
      b = logv(8 * (last_c + P_RL + P_DQERL) + u);
      for (int p = 0; p < 11; p++) begin
        logic [1:0] want, got;
        // PAM3: symbol u = {entry 2u + 1, entry 2u} bit p; NRZ: beat u = entry u bit p
        want = NRZ ? {2{pat[u][p]}} : {pat[2*u+1][p], pat[2*u][p]};
        got = (p == 10) ? b[21:20] : a[2*p +: 2];
        if (got === want) ok++;
      end
    end
    chk(ok == NUI * 11, "read FIFO training pattern differs from the LDFF pattern");
    t_preab();
    quiet(T_RP + 4);
    say("FIFO data training done");
  endtask

  // ------------------------------------------------------------------------------------------------------------------ limit sequences
  int neg_i = NEG;
  function automatic int d_of(input int id);
    return (neg_i == id) ? -1 : 0;
  endfunction

  int last_ref_c;

  // a clean slate for a limit sequence: let every earlier constraint expire, precharge everything, refresh when one is due
  task automatic fresh();
    quiet(220);
    row_at(cyc_no + 2, 5, 0, 0);
    quiet(T_RP + 6);
    // REFab also resets the per-bank refresh counter that a limit sequence with REFpb left part way
    row_at(cyc_no + 2, 7, 0, 0);
    last_ref_c = last_c;
    quiet(T_RFCAB + 6);
    trk_reset();
    e_all = cyc_no;
  endtask

  task automatic limit_sequences();
    int c, a0, rdc;
    logic [255:0] d;
    d = rnd_data(7);
    // 1 tRCDRD
    fresh(); c = cyc_no + 4; row_at(c, 1, 0, 5); col_at(last_c + T_RCDRD + d_of(1), 7, 0, 3); t_rd_wait(last_c);
    // 2 tRCDWR
    fresh(); c = cyc_no + 4; row_at(c, 1, 0, 5); col_at(last_c + T_RCDWR + d_of(2), 9, 0, 3); plan_burst(last_c + P_WL, d, 0);
    // 3 tRAS
    fresh(); c = cyc_no + 4; row_at(c, 1, 0, 5); row_at(last_c + T_RASMIN + d_of(3), 4, 0, 0);
    // 4 tRP
    fresh(); c = cyc_no + 4; row_at(c, 1, 0, 5); row_at(last_c + T_RASMIN + 20, 4, 0, 0); row_at(last_c + T_RP + d_of(4), 1, 0, 6);
    // 5 tRRD
    fresh(); c = cyc_no + 4; row_at(c, 1, 0, 5); row_at(last_c + T_RRD + d_of(5), 1, 1, 5);
    // 6 tRTPSB
    fresh(); c = cyc_no + 4; row_at(c, 1, 0, 5); col_at(last_c + T_RASMIN, 7, 0, 3); a0 = last_c; row_at(a0 + T_RTPSB + d_of(6), 4, 0, 0);
    // 7 tWR
    fresh(); c = cyc_no + 4; row_at(c, 1, 0, 5); col_at(last_c + T_RASMIN, 9, 0, 3); plan_burst(last_c + P_WL, d, 0); a0 = last_c;
    row_at(a0 + P_WL + 2 + T_WRNS + d_of(7), 4, 0, 0);
    // 8 tWTRSB
    fresh(); c = cyc_no + 4; row_at(c, 1, 0, 5); col_at(last_c + T_RCDWR, 9, 0, 3); plan_burst(last_c + P_WL, d, 0); a0 = last_c;
    col_at(a0 + P_WL + 2 + T_WTRSB + d_of(8), 7, 0, 3); t_rd_wait(last_c);
    // 9 tRTW
    fresh(); c = cyc_no + 4; row_at(c, 1, 0, 5); row_at(last_c + T_RRD, 1, 1, 5); col_at(last_c + T_RCDRD + 2, 7, 0, 3); a0 = last_c;
    col_at(a0 + P_RL + P_DQERL + 2 + 3 - P_WL + d_of(9), 9, 1, 3); plan_burst(last_c + P_WL, d, 0); t_rd_wait(a0);
    // 10 tRFCab
    fresh(); c = cyc_no + 4; row_at(c, 7, 0, 0); row_at(last_c + T_RFCAB + d_of(10), 1, 0, 5);
    // 11 tRFCpb
    fresh(); c = cyc_no + 4; row_at(c, 6, 3, 0); row_at(last_c + T_RFCPB + d_of(11), 1, 3, 5);
    // 12 tCCDSB
    fresh(); c = cyc_no + 4; row_at(c, 1, 0, 5); col_at(last_c + T_RCDRD + 2, 7, 0, 3); a0 = last_c; col_at(a0 + 4 + d_of(12), 7, 0, 4); t_rd_wait(last_c);
    // 13 tMRD
    fresh(); c = cyc_no + 4; mrs_at(c, 5, 0); mrs_at(last_c + T_MRD + d_of(13), 5, 0);
    // 14 tXP
    fresh(); c = cyc_no + 4; row_at(c, 10, 0, 0); row_at(last_c + 6, 14, 0, 0); row_at(last_c + T_XP + d_of(14), 1, 0, 5);
    // 15 tXS
    fresh(); c = cyc_no + 4; row_at(c, 12, 0, 0); row_at(last_c + T_SR + 14, 14, 0, 0); row_at(last_c + T_RFCAB + d_of(15), 1, 0, 5);
    // 16 tRREFD
    fresh(); c = cyc_no + 4; row_at(c, 6, 1, 0); row_at(last_c + T_RREFD + d_of(16), 6, 2, 0);
    fresh();
    rck_sequences();
    if (!NRZ) rck_wave_sequences();
    say("limit sequences done");
  endtask

  // let the burst of a read issued with last frame `c` pass (no scoreboard: the data of these sequences are not the point)
  task automatic t_rd_wait(input int c);
    idle_to(c + P_RL + P_DQERL + 8);
  endtask


  // ------------------------------------------------------------------------------------------------------------------ Info Read (JESD239F 6.6)
  // one IRD: DQ[7:0] hold one static level each for the whole burst (+1 / -1, H / L), DQ[9:8] and DQE drive +1 / H, no CRC; returns the byte
  task automatic ird_read(input int ira, output logic [7:0] byte_v);
    int c, cs;
    logic [21:0] a, b;
    bit ok;
    c = bus_c(2) + 2;
    col_at(c, 1, ira, 0);
    cs = last_c;
    idle_to(cs + P_RL + P_DQERL + 4);
    ok = 1;
    byte_v = '0;
    for (int u = 0; u < NUI; u++) begin
      a = logv(8 * (cs + P_RL) + u);
      b = logv(8 * (cs + P_RL + P_DQERL) + u);
      for (int p = 0; p < 8; p++) begin
        if (u == 0) byte_v[p] = a[2*p];
        if (a[2*p +: 2] !== (byte_v[p] ? 2'b11 : 2'b00)) ok = 0;
      end
      if (a[19:16] !== 4'b1111) ok = 0;
      if (b[21:20] !== 2'b11) ok = 0;
    end
    chk(ok, $sformatf("IRD of IRA %0d: DQ[7:0] must hold one level per pin for the whole burst, DQ[9:8] and DQE +1", ira));
    quiet(P_RL + P_DQERL + BL8 + 4);
  endtask

  task automatic ird_expect(input int ira, input logic [7:0] want);
    logic [7:0] v;
    ird_read(ira, v);
    chk(v === want, $sformatf("IRA %0d reads %h, Tables 76-87 give %h", ira, v, want));
    n_ird++;
  endtask

  function automatic logic [7:0] ird_density();
    case (P_DENSITY_GB)
      4: return 8'd1;
      6: return 8'd2;
      8: return 8'd3;
      12: return 8'd4;
      16: return 8'd5;
      default: return 8'd0;
    endcase
  endfunction

  // the Info Read table of the default device (the generic profile of the model: Tables 76-87)
  task automatic ird_check();
    quiet(40);
    ird_expect(0, 8'h00);                                  // revision 0, manufacturer 0 (generic)
    ird_expect(1, ($test$plusargs("ECS") ? 8'h00 : 8'h18) | ird_density());                  // PAM3 FIFO depth 8, NRZ same, ECS UE count / column not supported, density (4 channels)
    ird_expect(2, 8'b1101_0010);                           // ERR offset / CTLE / DCC / DFE not supported, DQE_HZ, 32-bit scramble, ECC_ENG_CE, SEV2ERR supported
    ird_expect(3, $test$plusargs("DPP") ? 8'b0111_1101 : 8'b1111_1101);                           // DPP, TS range 1, half-CK4 ERR training, 2-channel ECC test not supported; implicit CAPARBLK_LAT; CSP feedback; BRC 2/3/4
    ird_expect(4, $test$plusargs("RFM") ? 8'hc0 : 8'h40);   // RFM required (RAAIMT 16, RAAMMT 6 x, RAADEC 1.0 x), ARFM only in the +RFM run
    ird_expect(5, 8'hc0);
    ird_expect(7, $test$plusargs("RFM") ? 8'hde : 8'hc0);  // ARFM level C of the +RFM run: RAAIMT 40, RAAMMT 12 x, RAADEC 1.0 x
    ird_expect(8, 8'hff);                                  // RFU reads 1
    ird_expect(15, 8'h7f);
    ird_expect(16, 8'd40);                                 // 40 C: code (40 + 40) / 2
    ird_expect(17, 8'h80 | 8'd40);                         // maximum temperature log (RFU bit 7 = 1), reset by the readout
    ird_expect(23, $test$plusargs("ECS") ? 8'h80 : 8'hff);      // UE column address (not supported: 11111111B; the ECS run logs it: nothing logged yet)
    ird_expect(24, $test$plusargs("ECS") ? 8'h10 : 8'h1f);      // no ECS flags, RFU 1, UE count (not supported: 1111B; the ECS run logs it: 0)
    if ($test$plusargs("HPPR")) begin ird_expect(25, 8'hdf); ird_expect(26, 8'hfd); end   // hPPR resources (mask fdff): bank 5 used by the repair, bank 9 never had one
    ird_expect(32, 8'h00);                                 // serial ID (vendor specific)
    ird_expect(43, 8'b1111_1110);                          // extended coding off, sleep during refresh not supported
    ird_expect(96, 8'h00);
    // back-to-back IRD to the same IRA (IRA 1: supported) after BL/8, to different IRAs after tIRD2IRD: no rule may fire
    col_at(bus_c(2) + 2, 1, 1, 0);
    col_at(last_c + BL8, 1, 1, 0);
    col_at(last_c + T_IRD2IRD, 1, 16, 0);
    quiet(P_RL + P_DQERL + BL8 + 10);
    say("Info Read table done");
  endtask

  // ------------------------------------------------------------------------------------------------------------------ LFSR data training (5.4.1.4, 5.4.3.4-6)
`include "lfsr_ref.svh"
  bit lf_p11, lf_dual, lf_manual;
  logic [14:0] lf_cur [3];
  logic [1:0] lf_eye;
  logic [1:0] ln_sh [11];
  bit ln_inv [11];
  bit ln_msk [11];
  int cnt12 [11];
  int cntU [11];
  int cntL [11];
  logic [31:0] lf_tx [11];

  function automatic logic [31:0] lf_word(input int lane);
    logic [41:0] b;
    logic [55:0] sy;
    int g;
    g = (lane < 4) ? 0 : (lane < 8) ? 1 : 2;
    b = lf_stream(lf_cur[g], lf_p11);
    sy = lf_sym56(b);
    return lf_lane(sy, ln_sh[lane], ln_inv[lane], ln_msk[lane], NRZ ? 2'b00 : lf_eye);
  endfunction

  task automatic lf_advance();
    logic [41:0] b;
    for (int g = 0; g < 3; g++) begin
      b = lf_stream(lf_cur[g], lf_p11);
      lf_cur[g] = b[38:24];
    end
  endtask

  task automatic lf_clear_counters();
    for (int l = 0; l < 11; l++) begin cnt12[l] = 0; cntU[l] = 0; cntL[l] = 0; end
  endtask

  task automatic mrs_wait(input int mr, input int op);
    mrs_at(cyc_no + 1, mr, op);
    quiet(T_MOD + 2);
  endtask

  // MR24 / MR25 of the three groups; `omit`: the high half of group 2 is left out (NEG 17)
  task automatic lf_seeds(input logic [14:0] s0, input logic [14:0] s1, input logic [14:0] s2, input bit omit);
    logic [14:0] sd [3];
    sd[0] = s0; sd[1] = s1; sd[2] = s2;
    for (int g = 0; g < 3; g++) begin
      mrs_wait(24, (g << 10) | sd[g][9:0]);
      if (!(omit && g == 2)) mrs_wait(25, (g << 10) | sd[g][14:10]);
      lf_cur[g] = sd[g];
    end
  endtask

  // MR26 of the 11 lanes: shifts 1 0 3 2 1 0 3 2 ..., DQ1 / DQ4 / DQ7 / DQE inverted, DQ6 masked
  task automatic lf_lanes();
    for (int l = 0; l < 11; l++) begin
      ln_sh[l] = (l * 3 + 1) % 4;
      ln_inv[l] = (l % 3 == 1);
      ln_msk[l] = (l == 6);
      mrs_wait(26, (l << 8) | (int'(ln_msk[l]) << 3) | (int'(ln_inv[l]) << 2) | int'(ln_sh[l]));
    end
  endtask

  task automatic lf_check_rd(input int cs);
    logic [21:0] a, b;
    logic [31:0] w;
    logic [1:0] want, got;
    int bad;
    bad = 0;
    for (int u = 0; u < NUI; u++) begin
      a = logv(8 * (cs + P_RL) + u);
      b = logv(8 * (cs + P_RL + P_DQERL) + u);
      for (int p = 0; p < 11; p++) begin
        if (!(NRZ && (p == 8 || p == 9))) begin
          w = lf_word(p);
          want = NRZ ? {2{w[u]}} : w[2*u +: 2];
          got = (p == 10) ? b[21:20] : a[2*p +: 2];
          if (got !== want) bad++;
        end
      end
    end
    chk(bad == 0, $sformatf("RDTR LFSR burst: %0d lane symbols differ from the reference generator", bad));
  endtask

  task automatic lf_rdtr(input bit check);
    int cs;
    col_at(bus_c(2) + 2, 2, 0, 0);
    cs = last_c;
    idle_to(cs + P_RL + P_DQERL + 4);
    if (check) lf_check_rd(cs);
    lf_advance();
    quiet(P_RL + P_DQERL + BL8 + 6);
  endtask

  // a WRTR burst: the reference pattern with one wrong symbol / beat in the lanes where (k + lane) % 4 == 1; the counters of the model follow
  task automatic lf_wrtr(input int k);
    int cs, sy;
    logic [21:0] v;
    logic [1:0] code, ncode;
    col_at(bus_c(2) + 2, 4, 0, 0);
    cs = last_c;
    for (int l = 0; l < 11; l++) begin
      lf_tx[l] = lf_word(l);
      if (((k + l) % 4 == 1) && !(NRZ && (l == 8 || l == 9))) begin
        sy = (k * 3 + l) % NUI;
        if (NRZ) begin
          lf_tx[l][sy] = ~lf_tx[l][sy];
        end else begin
          code = lf_tx[l][2*sy +: 2];
          ncode = (code == 2'b00) ? 2'b01 : (code == 2'b01) ? 2'b11 : 2'b00;
          lf_tx[l][2*sy +: 2] = ncode;
          if (cntU[l] < 63 && (code ^ ncode) & 2'b10) cntU[l]++;
          if (cntL[l] < 63 && (code ^ ncode) & 2'b01) cntL[l]++;
        end
        if (cnt12[l] < 4095) cnt12[l]++;
      end
    end
    for (int u = 0; u < NUI; u++) begin
      v = '0;
      for (int p = 0; p < 11; p++) begin
        if (NRZ && (p == 8 || p == 9)) v[2*p +: 2] = 2'b11;
        else v[2*p +: 2] = NRZ ? {2{lf_tx[p][u]}} : lf_tx[p][2*u +: 2];
      end
      plan_set(8 * (cs + P_WL) + u, v, 11'h7ff);
    end
    lf_advance();
    quiet(P_WL + BL8 + P_WRCRC2ERR + 6);
  endtask

  // RDWTEC: 12 bits per lane, least significant first (+1 = 1, 0 = 0; NRZ H / L), the rest of the burst +1 / H; dual mode: upper eye 6 bits, lower eye 6 bits
  task automatic lf_rdwtec();
    int cs, val, want, bad;
    logic [21:0] a, b;
    logic [1:0] code;
    col_at(bus_c(2) + 2, 3, 0, 0);
    cs = last_c;
    idle_to(cs + P_RL + P_DQERL + 4);
    bad = 0;
    for (int p = 0; p < 11; p++) begin
      if (!(NRZ && (p == 8 || p == 9))) begin
        val = 0;
        for (int u = 0; u < NUI; u++) begin
          a = logv(8 * (cs + P_RL) + u);
          b = logv(8 * (cs + P_RL + P_DQERL) + u);
          code = (p == 10) ? b[21:20] : a[2*p +: 2];
          if (u < 12) begin
            if (code === 2'b11) val |= 1 << u;
            else if (code !== (NRZ ? 2'b00 : 2'b01)) bad++;
          end else if (code !== 2'b11) bad++;
        end
        want = lf_dual ? ((cntU[p] & 63) | ((cntL[p] & 63) << 6)) : cnt12[p];
        if (val != want) begin bad++; $display("GDDR7 TB: RDWTEC lane %0d reads %0d, the reference counted %0d", p, val, want); end
      end
    end
    chk(bad == 0, "RDWTEC burst error counters differ from the reference count");
    if (!lf_manual) lf_clear_counters();
    quiet(P_RL + P_DQERL + BL8 + 6);
  endtask

  task automatic lfsr_training();
    lf_p11 = 0; lf_eye = 0; lf_dual = 0; lf_manual = 0;
    lf_clear_counters();
    t_act(0, 1);
    quiet(T_RCDTR + 6);
    mrs_wait(23, 1);                                      // DT_LFSR = 1, PRBS15, automatic counter reset, one 12-bit counter per lane
    lf_seeds(15'h21ff, 15'h2d17, 15'h3a73, 0);
    lf_lanes();
    for (int k = 0; k < 3; k++) lf_rdtr(1);
    for (int k = 0; k < 6; k++) lf_wrtr(k);
    lf_rdwtec();                                          // counts, then the automatic reset
    lf_rdwtec();                                          // all zero
    mrs_wait(23, 1 | (1 << 3)); lf_manual = 1;            // LFSR_RST_MODE = 1: only LFSR_CNT_RESET clears the counters
    for (int k = 6; k < 9; k++) lf_wrtr(k);
    lf_rdwtec();
    lf_rdwtec();                                          // unchanged
    mrs_wait(23, 1 | (1 << 3) | (1 << 2));                // LFSR_CNT_RESET (self clearing)
    lf_clear_counters();
    lf_rdwtec();
    lf_manual = 0;
    mrs_wait(23, 1);
    if (!NRZ) begin
      mrs_wait(23, 1 | (1 << 7)); lf_dual = 1;            // two 6-bit counters per lane
      for (int k = 9; k < 14; k++) lf_wrtr(k);
      lf_rdwtec();
      lf_dual = 0;
      mrs_wait(23, 1 | (1 << 4)); lf_eye = 2'b01; lf_rdtr(1);   // upper eye active: -1 reads as 0
      mrs_wait(23, 1 | (2 << 4)); lf_eye = 2'b10; lf_rdtr(1);   // lower eye active: +1 reads as 0
      mrs_wait(23, 1); lf_eye = 0;
    end
    // PRBS11 (the type change invalidates the seeds); NEG 17 leaves the high half of the group 2 seed unprogrammed
    mrs_wait(23, 1 | 2); lf_p11 = 1;
    lf_seeds(15'h01ff, 15'h02d1, 15'h03a7, neg_i == 17);
    lf_rdtr(neg_i != 17);
    lf_rdtr(neg_i != 17);
    // 18: RDWTEC needs DT_LFSR = 1; 19: LDFF needs DT_LFSR = 0; 20: dual 6-bit counters need DT_EYE_MASK = 00B
    mrs_wait(23, (neg_i == 18) ? 0 : 1);
    col_at(bus_c(2) + 2, 3, 0, 0);
    quiet(P_RL + P_DQERL + BL8 + 6);
    mrs_wait(23, (neg_i == 19) ? 1 : 0);
    row_at(bus_c(2) + 2, 3, 0, 5);
    quiet(T_LTLTR + 8);
    mrs_wait(23, (neg_i == 20) ? ((1 << 7) | (1 << 4)) : (1 << 7));
    mrs_wait(23, 0);
    t_preab();
    quiet(T_RP + 6);
    say("LFSR data training done");
  endtask

  // ------------------------------------------------------------------------------------------------------------------ RCK sequences (6.9)
  int RCKEN_N = (4 + T_RCK2LZ > 6) ? 4 + T_RCK2LZ : 6;   // RCKEN of the sequences: the tRCK_ST limit (+3 under +GDDR7_RCK_DEFECT: a late drive must not also eat the static preamble)
  localparam int RSTOP = 12;                                       // RCKSTOP_LAT (MR9 OP[11:9] = 001B)
  localparam int RLS = 2;                                          // RCK_LS (MR9 OP2)
  localparam int RSP2ST = RSTOP - T_RCK2LZ_FLOOR;   // tRCKSP2ST(min), Figure 87 notes 2 / 3 (defined here): the static postamble of the stopped RCK meets the static preamble of the next start

  function automatic int mr9v(input int mode, input int rcken);
    return mode | (1 << 2) | ((rcken - 6) << 3) | (1 << 9);
  endfunction

  task automatic rck_set(input int mode, input int rcken);
    mrs_at(cyc_no + 1, 9, mr9v(mode, rcken));
    quiet(T_MOD + 2);
  endtask

  // MR9 back to 0 after the RCKSTOP at c_stop (tRCKSTOP2MR9_12 = RCKSTOP_LAT + 4 + tRCK2HZ(max))
  task automatic rck_clear(input int c_stop);
    mrs_at(mx(c_stop + RSTOP + 4 + T_RCK2HZ + 2, cyc_no + 1), 9, 0);
    quiet(T_MOD + 2);
  endtask

  task automatic rck_sequences();
    int cs, rv, c_rd, c_st;
    // 21 tRCKST2SP: RCKSTRT to RCKSTOP = RCKEN + RCK_LS + tRCK_HS(min)
    fresh(); rck_set(2, RCKEN_N);
    col_at(cyc_no + 2, 5, 0, 0);
    col_at(last_c + RCKEN_N + RLS + T_RCK_HS_MIN + d_of(21), 6, 0, 0);
    rck_clear(last_c);
    // 22 tRD2RCKSTOP: Read to RCKSTOP = RL + DQERL + BL/8 + tRCKPST(min) - RCKSTOP_LAT (mode 01B: the Read starts the RCK)
    fresh(); rck_set(1, RCKEN_N);
    col_at(cyc_no + 2, 1, 1, 0);
    c_rd = last_c;
    col_at(last_c + P_RL + P_DQERL + BL8 + 2 - RSTOP + d_of(22), 6, 0, 0);
    c_st = last_c;
    rck_clear(last_c);
    mon_cmd_run(c_rd, c_rd, c_st);
    // 23 tRCKSP2ST: RCKSTOP to the next RCKSTRT
    fresh(); rck_set(2, RCKEN_N);
    col_at(cyc_no + 2, 5, 0, 0);
    col_at(last_c + RCKEN_N + RLS + T_RCK_HS_MIN + 4, 6, 0, 0);
    cs = last_c;
    col_at(cs + RSP2ST + d_of(23), 5, 0, 0);
    col_at(last_c + RCKEN_N + RLS + T_RCK_HS_MIN + 4, 6, 0, 0);
    rck_clear(last_c);
    // 24 tRCKSTOP2MRS: RCKSTOP to any MRS = RCKSTOP_LAT + 2
    fresh(); rck_set(2, RCKEN_N);
    col_at(cyc_no + 2, 5, 0, 0);
    col_at(last_c + RCKEN_N + RLS + T_RCK_HS_MIN + 4, 6, 0, 0);
    cs = last_c;
    mrs_at(cs + RSTOP + 2 + d_of(24), 5, 0);
    rck_clear(cs);
    // 25 tRCKSTRT2MRS: RCKSTRT to any MRS = RCKEN + 2
    fresh(); rck_set(2, RCKEN_N);
    col_at(cyc_no + 2, 5, 0, 0);
    cs = last_c;
    mrs_at(cs + RCKEN_N + 2 + d_of(25), 5, 0);
    col_at(last_c + T_MOD + RCKEN_N + RLS + T_RCK_HS_MIN, 6, 0, 0);
    rck_clear(last_c);
    // 26 tRCKSTOP2PDE: RCKSTOP to PDE = RCKSTOP_LAT + 2
    fresh(); rck_set(2, RCKEN_N);
    col_at(cyc_no + 2, 5, 0, 0);
    col_at(last_c + RCKEN_N + RLS + T_RCK_HS_MIN + 4, 6, 0, 0);
    cs = last_c;
    row_at(cs + RSTOP + 2 + d_of(26), 10, 0, 0);
    repeat (6) frame(nopf);
    row_at(cyc_no + 1, 14, 0, 0);
    quiet(T_XP + 4);
    rck_clear(cs);
    // 27 tRCKSTRT2PDE: RCKSTRT to PDE = RCKEN + RCK_LS + 2
    fresh(); rck_set(2, RCKEN_N);
    col_at(cyc_no + 2, 5, 0, 0);
    cs = last_c;
    row_at(cs + RCKEN_N + RLS + 2 + d_of(27), 10, 0, 0);
    repeat (6) frame(nopf);
    row_at(cyc_no + 1, 14, 0, 0);
    quiet(T_XP + 4);
    col_at(cyc_no + 2, 6, 0, 0);
    rck_clear(last_c);
    // 28 tRCKSTOP2MR9_12: RCKSTOP to an MR9 / MR12 write = RCKSTOP_LAT + 4 + tRCK2HZ(max)
    fresh(); rck_set(2, RCKEN_N);
    col_at(cyc_no + 2, 5, 0, 0);
    col_at(last_c + RCKEN_N + RLS + T_RCK_HS_MIN + 4, 6, 0, 0);
    cs = last_c;
    mrs_at(cs + RSTOP + 4 + T_RCK2HZ + d_of(28), 9, 0);
    quiet(T_MOD + 2);
    // 29 tRCK_ST: RCKEN - tRCK2LZ >= 4 nCK4 (checked at RCKSTRT)
    rv = RCKEN_N + d_of(29);
    fresh(); rck_set(2, (rv < 6) ? 6 : rv);
    col_at(cyc_no + 2, 5, 0, 0);
    col_at(last_c + rv + RLS + T_RCK_HS_MIN + 4, 6, 0, 0);
    rck_clear(last_c);
    // 30 tRCK_HS: RL - RCKEN - RCK_LS >= tRCK_HS(min) at the Read that starts the RCK (mode 01B)
    rv = P_RL - RLS - T_RCK_HS_MIN - d_of(30);
    fresh(); rck_set(1, rv);
    col_at(cyc_no + 2, 1, 1, 0);
    col_at(last_c + P_RL + P_DQERL + BL8 + 2 - RSTOP + 4, 6, 0, 0);
    rck_clear(last_c);
    // 31 tMODRCK: RCKMODE 00B -> 11B settles in tMODRCK (any command earlier is reported)
    fresh();
    mrs_at(cyc_no + 1, 9, mr9v(3, RCKEN_N));
    mrs_at(last_c + T_MODRCK + d_of(31), 5, 0);
    mrs_at(last_c + T_MODRCK + 2, 9, mr9v(0, RCKEN_N));
    quiet(T_MODRCK + 2);
    // 32 tMOD15: an MR15 CAPAR2ERR update settles in 2 x tMOD (any command earlier is reported)
    // (FD_FLAG = 1B: with FD_FLAG = 0B the MR15 write is postponed to the next sleep and costs no tMOD15; CAPARBLK is the field that may change with CAPAR on)
    fresh();
    mrs_at(cyc_no + 1, 0, (NRZ ? 0 : (1 << 8)) | (1 << 3) | (1 << 4) | (1 << 11)); quiet(T_MOD + 2);
    mrs_at(cyc_no + 1, 15, 1 | (1 << 1) | (3 << 8));
    mrs_at(last_c + 2 * T_MOD + d_of(32), 5, 0);
    mrs_at(last_c + 2 * T_MOD + 2, 15, 1 | (3 << 8));
    quiet(2 * T_MOD + 2);
    mrs_at(cyc_no + 1, 0, (NRZ ? 0 : (1 << 8)) | (1 << 3) | (1 << 4)); quiet(T_MOD + 2);
    // 33 tRPD: PREpb to REFpb (other bank) = tPPD
    fresh();
    row_at(cyc_no + 4, 1, 0, 5);
    row_at(last_c + T_RASMIN, 4, 0, 0);
    row_at(last_c + 2 + d_of(33), 6, 1, 0);
    // at the limit where one nCK4 early cannot be driven (the CA bus is busy): tIRD2IRDSA (checked in ird_check) and tRCKSTRT2RD
    fresh(); rck_set(2, RCKEN_N);
    col_at(cyc_no + 2, 5, 0, 0);
    cs = last_c;
    col_at(cs + 2, 1, 1, 0);
    col_at(mx(cs + RCKEN_N + RLS + T_RCK_HS_MIN, last_c + P_RL + P_DQERL + BL8 + 2 - RSTOP) + 4, 6, 0, 0);
    rck_clear(last_c);
    fresh();
    say("RCK sequences done");
  endtask



  // ------------------------------------------------------------------------------------------------------------------ host-side RCK monitor
  // The controller's own view of the RCK pins (6.9, 5.2): it sees only RCK_t and the times of the commands it issued itself, never the model's
  // internals. The pins change at the evaluation instants of the model (WCK edges), so every comparison has a tolerance of one WCK period; the
  // limits come from the specification's formulas (gddr7_params). A violation prints `GDDR7 TB-RCK <rule> violated`.
  localparam int RN = 65536;
  longint r_t [RN];
  logic [1:0] r_v [RN];          // {RCK_t is Hi-Z, RCK_t is high}
  int r_n = 0;
  int mon_fails = 0;
  always @(RCK_t) begin
    r_t[r_n % RN] = $time;
    r_v[r_n % RN] = {RCK_t === 1'bz, RCK_t === 1'b1};
    r_n++;
  end

  task automatic mon_fail(input string rule, input string what);
    mon_fails++; n_fail++;
    $display("GDDR7 TB-RCK %s violated: %s", rule, what);
  endtask

  function automatic longint rt_at(input int cyc);          // opening rising edge of CK4 cycle `cyc`
    return rise_ps[(4 * cyc) % 16384];
  endfunction

  function automatic int m_lo();
    return (r_n > RN) ? r_n - RN : 0;
  endfunction

  // first transition out of High-Z at or after t0 (-1: none)
  function automatic longint m_first_drive(input longint t0);
    for (int i = m_lo(); i < r_n; i++) if (r_t[i % RN] >= t0 && !r_v[i % RN][1]) return r_t[i % RN];
    return -1;
  endfunction

  // first transition into High-Z strictly after t0 (-1: none)
  function automatic longint m_first_hiz(input longint t0);
    for (int i = m_lo(); i < r_n; i++) if (r_t[i % RN] > t0 && r_v[i % RN][1]) return r_t[i % RN];
    return -1;
  endfunction

  // first level change of a driven pin strictly after t0 (-1: none)
  function automatic longint m_next_edge(input longint t0);
    for (int i = m_lo() + 1; i < r_n; i++) if (r_t[i % RN] > t0 && !r_v[i % RN][1] && !r_v[(i - 1) % RN][1]) return r_t[i % RN];
    return -1;
  endfunction

  // last level change of a driven pin in [t0, t1] (-1: none)
  function automatic longint m_last_edge(input longint t0, input longint t1);
    longint r;
    r = -1;
    for (int i = m_lo() + 1; i < r_n; i++) if (r_t[i % RN] >= t0 && r_t[i % RN] <= t1 && !r_v[i % RN][1] && !r_v[(i - 1) % RN][1]) r = r_t[i % RN];
    return r;
  endfunction

  // first pair of consecutive edges after t0 closer than 3/4 WCK period (WCK rate toggles every half period, the half rate and the CK4 rate slower)
  function automatic longint m_first_fast(input longint t0);
    for (int i = m_lo() + 2; i < r_n; i++)
      if (r_t[i % RN] > t0 && !r_v[i % RN][1] && !r_v[(i - 1) % RN][1] && !r_v[(i - 2) % RN][1] && (r_t[i % RN] - r_t[(i - 1) % RN]) * 4 < 3 * tw) return r_t[(i - 1) % RN];
    return -1;
  endfunction

  // the half rate preamble: high pulses of a whole WCK period (4 RCK cycles for RCK_LS = 2 CK4); returns their number and the start of the first narrow pulse
  task automatic m_pulses(input longint t_first, output int n_wide, output longint t_hs);
    int i;
    n_wide = 0; t_hs = -1;
    for (i = m_lo(); i < r_n; i++) if (r_t[i % RN] >= t_first) break;
    for (; i + 1 < r_n; i++) begin
      if (r_v[i % RN][0] && !r_v[i % RN][1]) begin
        if ((r_t[(i + 1) % RN] - r_t[i % RN]) * 4 >= 3 * tw) n_wide++;
        else begin t_hs = r_t[i % RN]; break; end
      end
    end
  endtask

  // a command run started by the command in CK4 cycle c_open, with a Read in c_rd and the RCKSTOP in c_stop (mode 01B / 10B)
  task automatic mon_cmd_run(input int c_open, input int c_rd, input int c_stop);
    longint t_open, t_d, t_e, t_drive, t_first, t_hs, t_last, t_hiz;
    int n_wide, tck4;
    if (neg_i != 0) return;
    tck4 = 4 * tw;
    t_open = rt_at(c_open);
    t_d = rt_at(c_rd + P_RL);
    t_e = rt_at(c_rd + P_RL + BL8 + P_DQERL);
    t_drive = m_first_drive(t_open);
    if (t_drive < 0 || t_drive - t_open > T_RCK2LZ_PS + tw) mon_fail("tRCK2LZ", $sformatf("RCK left High-Z %0d ps after the start command, limit %0d", t_drive - t_open, T_RCK2LZ_PS));
    t_first = m_next_edge(t_drive);
    if (t_first - t_drive < 4 * tck4 - tw) mon_fail("tRCK_ST", $sformatf("static preamble %0d ps, min %0d", t_first - t_drive, 4 * tck4));
    m_pulses(t_first, n_wide, t_hs);
    if (n_wide != 2 * RLS) mon_fail("RCK(ls)", $sformatf("%0d half rate RCK cycles, RCK_LS = %0d CK4 cycles", n_wide, RLS));
    if (t_d - t_hs < T_RCK_HS_MIN * tck4 - tw) mon_fail("tRCK_HS", $sformatf("high-speed preamble %0d ps before the first data, min %0d", t_d - t_hs, T_RCK_HS_MIN * tck4));
    t_hiz = m_first_hiz(t_e);
    t_last = m_last_edge(t_e, t_hiz);
    // the last edge is the falling one half a WCK period before the stop edge: the static postamble starts there + tw / 2
    if (t_last + tw / 2 - t_e < 2 * tck4 - tw) mon_fail("tRCKPST", $sformatf("postamble %0d ps after the last data, min %0d", t_last + tw / 2 - t_e, 2 * tck4));
    if (t_hiz - (t_last + tw / 2) > T_RCK2HZ_PS + tw || t_hiz - (t_last + tw / 2) < T_RCK2HZ_PS - tw)
      mon_fail("tRCK2HZ", $sformatf("static postamble %0d ps, tRCK2HZ = %0d", t_hiz - (t_last + tw / 2), T_RCK2HZ_PS));
  endtask

  // CA training entered at t_cate and left at t_catx; mode = the RCK mode (0 disabled, 3 always on)
  task automatic mon_cat(input int mode, input longint t_cate, input longint t_catx);
    longint t_drive, t_last, t_on;
    if (neg_i != 0) return;
    t_drive = m_first_drive(t_cate);
    if (t_drive < 0 || t_drive - t_cate > T_CATE2RCK_PS + tw) mon_fail("tCATE2RCK", $sformatf("CK4 rate RCK %0d ps after CATE, limit %0d", t_drive - t_cate, T_CATE2RCK_PS));
    if (mode == 0) begin
      t_last = m_last_edge(t_catx, t_catx + 100000000);
      if (t_last >= 0 && t_last - t_catx > T_CATX_STOP_PS + tw) mon_fail("RCK(catx_stop)", $sformatf("RCK still toggling %0d ps after CATX, limit %0d", t_last - t_catx, T_CATX_STOP_PS));
    end else begin
      t_on = m_first_fast(t_catx);
      if (t_on < 0 || t_on - t_catx > T_AON_CATX_PS + tw) mon_fail("tRCK_AON_CATX", $sformatf("WCK rate RCK %0d ps after CATX, limit %0d", t_on - t_catx, T_AON_CATX_PS));
    end
  endtask

  // sleep entry at t_sle (RCK always on), exit at t_exit with (slx2cat) or without CA training
  task automatic mon_sleep(input bit slx2cat, input longint t_sle, input longint t_exit);
    longint t_last, t_on;
    if (neg_i != 0) return;
    t_last = m_last_edge(t_sle, t_exit);
    if (t_last >= 0 && t_last - t_sle > 40 * tw + tw) mon_fail("RCK(sleep)", $sformatf("RCK still toggling %0d ps after SLE, limit tCPDED = %0d", t_last - t_sle, 40 * tw));
    if (slx2cat) begin
      t_on = m_first_drive(t_exit);
      if (t_on < 0 || t_on - t_exit > T_SLXCAT2RCK_PS + tw) mon_fail("tSLXCAT2RCK", $sformatf("CK4 rate RCK %0d ps after the sleep exit, limit %0d", t_on - t_exit, T_SLXCAT2RCK_PS));
    end else begin
      t_on = m_first_fast(t_exit);
      if (t_on < 0 || t_on - t_exit > T_AON_SLX_PS + tw) mon_fail("tRCK_AON_SLX", $sformatf("WCK rate RCK %0d ps after the sleep exit, limit %0d", t_on - t_exit, T_AON_SLX_PS));
    end
  endtask


  // ------------------------------------------------------------------------------------------------------------------ RCK waveform sequences (6.9, 5.2)
  // CA training after CATE / a sleep exit: `n_train` cycles of CA activity (a CA pin high at least every 12 cycles), CATX, NOP2 for tCATX, CSP.
  // The device's RCK waveform checks (tCATE2RCK, tSLXCAT2RCK, RCK(catx_stop), tRCK_AON_CATX) run during it; the controller needs only the pins.
  int n_catx;
  longint t_catx_g;
  bit dqe_test = 0;                // CA training with a DQE change (JESD239F 5.2: CA must stay valid for tDQE_POST after it)
  task automatic ca_train_exit(input int n_train);
    for (int i = 0; i < n_train; i++) begin
      logic [4:0] x;
      x = 5'b00000;
      x[i % 5] = 1; x[(i + 2) % 5] = 1;
      if (dqe_test && i >= 10 && i < 100) begin
        // DQE high for 10 cycles, low from cycle 20 on (NRZ, always unterminated in CA training)
        plan_set(2 * n, (i < 20) ? 22'h300000 : 22'h0, 11'h400);
        plan_set(2 * n + 1, (i < 20) ? 22'h300000 : 22'h0, 11'h400);
      end
      // NEG 35: CA unknown one WCK cycle inside tDQE_POST = MAX(10 ns, 10 nCK4) after the first sample that saw DQE low
      if (dqe_test && neg_i == 35 && i == 20 + (T_DQE_POST_PS - 1) / tw) wcyc(5'bxxxxx);
      else wcyc(x);
    end
    repeat (16) wcyc(5'b00000);
    n_catx = n;
    wcyc(5'b11111);
    t_catx_g = rise_ps[n_catx % 16384];
    repeat (4 * T_CATX + 7) wcyc(5'b11111);
    while (n % 4 != 0) wcyc(5'b11111);
    wcyc(5'b10101); wcyc(5'b11111); wcyc(5'b11111); wcyc(5'b11111);
    cyc_no = n / 4;
    repeat (T_CSP_POST + 2) frame(nopf);
    trk_reset();
    e_all = cyc_no;
  endtask

  // CATE with the RCK mode `mode` (0 = disabled, 3 = always on): the CK4-rate RCK of CA training, the stop (mode 0) or the restart (mode 3) at CATX
  task automatic cat_round_trip(input int mode);
    longint t_cate;
    dqe_test = (mode == 0);
    fresh();
    if (mode != 0) begin rck_set(mode, RCKEN_N); quiet(T_MODRCK + 2); end
    row_at(cyc_no + 2, 15, 0, 0);
    t_cate = rise_ps[(4 * last_c + 3) % 16384];
    ca_train_exit(160);
    mon_cat(mode, t_cate, t_catx_g);
    dqe_test = 0;
    fresh();
    if (mode != 0) begin mrs_at(cyc_no + 1, 9, mr9v(0, RCKEN_N)); quiet(T_MODRCK + 2); end
  endtask

  // SLE with the RCK always on and the exit with (slx2cat = 1) or without CA training (MR0 OP5 = 1 skips it)
  task automatic sleep_round_trip(input bit slx2cat);
    longint t_sle, t_exit;
    fresh();
    rck_set(3, RCKEN_N); quiet(T_MODRCK + 2);
    if (!slx2cat) begin mrs_at(cyc_no + 1, 0, (1 << 8) | (1 << 3) | (1 << 4) | (1 << 5)); quiet(T_MOD + 2); end
    row_at(cyc_no + 2, 11, 0, 0);
    t_sle = rise_ps[(4 * last_c + 3) % 16384];
    repeat (12) frame(nopf);
    #(T_SLEEP * 4 * tw + 4 * tw);
    ca[0] = 0;
    #(T_SLX * 4 * tw + 4 * tw);
    ca[0] = 1;
    t_exit = $time;
    if (slx2cat) begin
      ca_train_exit(160);
    end else begin
      #(T_CSP_PRE * 4 * tw);
      while (n % 4 != 0) wcyc(5'b11111);
      wcyc(5'b10101); wcyc(5'b11111); wcyc(5'b11111); wcyc(5'b11111);
      cyc_no = n / 4;
      repeat (T_CSP_POST + 40) frame(nopf);
      trk_reset();
      e_all = cyc_no;
    end
    mon_sleep(slx2cat, t_sle, t_exit);
    fresh();
    mrs_at(cyc_no + 1, 9, mr9v(0, RCKEN_N)); quiet(T_MODRCK + 2);
    if (!slx2cat) begin mrs_at(cyc_no + 1, 0, (1 << 8) | (1 << 3) | (1 << 4)); quiet(T_MOD + 2); end
  endtask

  // 34 tDCC: MR8 OP[6:5] = 01B (DCC start) then 11B (hold) at least tDCC nCK4 later (§5.6 Table 72)
  task automatic dcc_sequence();
    fresh();
    mrs_at(cyc_no + 1, 8, 12'h020);
    mrs_at(last_c + T_DCC + d_of(34), 8, 12'h060);
    mrs_at(last_c + T_MOD + 4, 8, 12'h000);
    quiet(T_MOD + 2);
    fresh();
  endtask

  task automatic rck_wave_sequences();
    dcc_sequence();
    cat_round_trip(0);
    cat_round_trip(3);
    sleep_round_trip(0);
    sleep_round_trip(1);
    say("RCK waveform sequences done");
  endtask

  // ------------------------------------------------------------------------------------------------------------------ random traffic
  int next_ref, next_pb;

  task automatic do_refresh();
    close_all();
    if (rs[3]) begin
      int c;
      c = mx(bus_c(1), 0);
      for (int b = 0; b < 16; b++) c = mx(c, e_pre[b]);
      row_at(mx(mx(c, last_pre_c + T_RP), all_idle_c()), 7, 0, 0);
      for (int b = 0; b < 16; b++) e_act[b] = mx(e_act[b], last_c + T_RFCAB);
      e_all = mx(e_all, last_c + T_RFCAB);
      n_refab++;
    end else begin
      int c;
      for (int b = 0; b < 16; b++) begin
        c = mx(bus_c(1), mx(e_act[b], mx(e_any_act, last_pre_c + 2)));
        row_at(c, 6, b, 0);
        e_act[b] = mx(e_act[b], last_c + T_RFCPB);
        e_preab = mx(e_preab, last_c + T_RFCPB);       // PREab (close_all) waits tRFCpb after the last REFpb
        e_any_act = last_c + T_RREFD;
        n_refpb++;
      end
    end
    last_ref_c = cyc_no;
    next_ref = cyc_no + T_REFI * 3 / 4;
  endtask

  task automatic do_pd();
    close_all();
    row_at(mx(mx(bus_c(1), mx(last_pre_c + T_RP, 0)), all_idle_c()), 10, 0, 0);
    repeat (6) frame(nopf);
    row_at(cyc_no + 1, 14, 0, 0);
    e_all = mx(e_all, last_c + T_XP);
    n_pd++;
  endtask

  task automatic do_sr();
    close_all();
    row_at(mx(mx(bus_c(1), mx(last_pre_c + T_RP, 0)), all_idle_c()), 12, 0, 0);
    repeat (T_SR + 16) frame(nopf);
    row_at(cyc_no + 1, 14, 0, 0);
    e_all = mx(e_all, last_c + T_RFCAB);
    for (int b = 0; b < 16; b++) e_act[b] = mx(e_act[b], e_all);
    n_sr++;
    last_ref_c = cyc_no;
    next_ref = cyc_no + T_REFI * 3 / 4;
  endtask

  task automatic traffic();
    int b, row, col, si, rsel, bsel;
    bit isw;
    logic [255:0] d;
    next_ref = cyc_no + T_REFI * 3 / 4;
    next_pb = 0;
    for (int t = 0; t < ntxn_i; t++) begin
      rs = rnd(rs);
      bsel = rs[2:0];
      b = bsel * 2 + rs[3];
      rs = rnd(rs);
      rsel = rs[0];
      row = 16'h100 + rsel * 3 + b;
      col = rs[4:2];
      si = ((b * 4 + rsel) * 64 + col) % 4096;
      isw = rs[9] | ~sval[si];
      if (cyc_no >= next_ref) do_refresh();
      else if (PD_EVERY != 0 && t % PD_EVERY == PD_EVERY - 1) do_pd();
      else if (SR_EVERY != 0 && t % SR_EVERY == SR_EVERY - 1) do_sr();
      if (open_row[b] >= 0 && open_row[b] != row) t_pre(b);
      if (open_row[b] < 0) t_act(b, row);
      if (isw) begin
        rs = rnd(rs);
        d = rnd_data(rs);
        // one injected write CRC error (the burst is written wrong: the scoreboard forgets the address)
        if (t >= ntxn_i / 3 && n_crc_inj == 0) begin
          t_wr(b, col, d, 0, 1);
          sval[si] = 0; n_crc_inj++;
        end else begin
          smem[si] = d; sval[si] = 1;
          t_wr(b, col, d, rs[12] & rs[13], 0);
        end
      end else begin
        t_rd(b, col, si, rs[14] & rs[15]);
      end
      if (rs[20:18] == 0 && open_row[b] >= 0) t_pre(b);
      // one injected CA parity error (a PREab on idle banks: the device must ignore it and answer on ERR)
      if (t >= (2 * ntxn_i) / 3 && n_par_inj == 0) begin
        close_all();
        cmd_at(mx(bus_c(1), last_pre_c + T_RP), 5, 0, 0, 0, 0, 0, 1);
        idle_to(last_c + 8);
        chk(errv(8 * (last_c + 3) + 2) == 2'b00, "ERR must show -1 (CA parity error) at CAPAR2ERR");
        n_par_inj++;
      end
    end
    close_all();
  endtask

  // ------------------------------------------------------------------------------------------------------------------ hPPR (7.7), run with +HPPR
  // Run at the initialisation rate (WCK 1 GHz, inside fWCKPGM = 200 - 2000 MHz) right after the mode register programming of power_up; the device is started with
  // +GDDR7_FEAT=hppr=<mask>,hppr_tpgm=<ps> (the tPGM of 2 s scaled to 10 us for the simulation) and the testbench with +HPPR +HPPR_TPGM_PS=<ps>. Guard key (Table 126), ACT with the
  // failing address (bank 5, row 0x123), tPGM, PREab, tPGM_Exit, MR31 OP11 = 0, tPGMPST, a further guard key, then RESET_n and a new power-up: IRA 25 shows the used resource.
  // NEG 46 tPGM, 47 tPGM_Exit, 48 tPGMPST, 49 hPPR(guard), 50 hPPR(seq), 51 hPPR(state), 52 hPPR(resource), 53 hPPR(reset), 54 fWCKPGM.
  int hppr_tpgm_ps = 10000000;
  task automatic hppr_sequences();
    int m, bank;
    int tw_save;
    tw_save = tw;
    if (!$value$plusargs("HPPR_TPGM_PS=%d", hppr_tpgm_ps)) hppr_tpgm_ps = 10000000;
    bank = (neg_i == 52) ? 9 : 5;
    // NEG 54: the whole power-up runs at 5200 ps (192 MHz, below fWCKPGM(min) = 200 MHz; above 2 GHz would break INIT(WCK) too); see power_up
    quiet(20);
    if (neg_i == 51) begin rck_set(3, RCKEN_N); quiet(T_MODRCK + 2); end             // RCK running at the entry
    mrs_at(cyc_no + 1, 31, 12'h8cf);
    if (neg_i == 49) begin row_at(last_c + T_MOD, 7, 0, 0); quiet(T_RFCAB + 2); mrs_at(cyc_no + 1, 31, 12'h873); return; end
    mrs_at(last_c + T_MRD, 31, 12'h873);
    mrs_at(last_c + T_MRD, 31, 12'h8bb);
    mrs_at(last_c + T_MRD, 31, 12'h83b);
    if (neg_i == 50) begin row_at(last_c + T_MOD, 7, 0, 0); quiet(T_RFCAB + 2); return; end   // a REFab after the guard key
    row_at(last_c + T_MOD, 1, bank, 12'h123);
    m = (hppr_tpgm_ps + 4 * tw - 1) / (4 * tw) + ((neg_i == 46) ? -1 : 0);   // whole frames, rounded up (exact at the 1 GHz initialisation rate)
    row_at(last_c + m, 5, 0, 0);
    mrs_at(last_c + (T_RP_PS + 4 * tw - 1) / (4 * tw) + ((neg_i == 47) ? -1 : 0), 31, 12'h000);   // tPGM_Exit = tRP in time (the frames here are 4 ns)
    m = (500000000 + 4 * tw - 1) / (4 * tw) + ((neg_i == 48) ? -1 : 0);
    if (neg_i == 53) row_at(last_c + m, 1, 3, 4);               // an ACT after the exit without RESET_n
    else mrs_at(last_c + m, 31, 12'h8cf);                       // a further guard key is legal
    quiet(8);
    tw = tw_save;
  endtask

  // ------------------------------------------------------------------------------------------------------------------ Refresh management (6.13), run with +RFM
  // The device is started with +GDDR7_FEAT=arfm=0:0:0+3:1:1+6:3:0 (adaptive levels A - C; the default level is the generic RFM-required device: RAAIMT 16, RAAMMT 6 x 16 = 96,
  // RAADEC 1.0 x). The sequences bring the RAA count of bank 3 to RAAMMT and back with RFMpb / RFMab / REFab, change the ARFM level with the counts at 0, sample a row with PREpb (DRFM bit 0B)
  // and service it with a DRFMpb (tDRFM), issue 1024 DRFMpb to one bank / row, and keep REFab away for just under tABREF = 1 ms.
  // NEG 61 RAAMMT, 62 RAA(arfm), 63 tDRFM, 64 DRFM(rate), 65 tABREF.
  longint t_last_refab = 0;
  task automatic rfm_act_pre(input int b, input int row, input bit drfm_bit);
    t_act(b, row);
    row_at(mx(bus_c(1), e_pre[b]), 4, b, drfm_bit);          // PREpb: a1 = 1 (DRFM bit 1B, a normal PRE) / 0 (DRFM bit 0B: sample the row when DRFM is enabled)
    open_row[b] = -1; e_act[b] = mx(e_act[b], last_c + T_RP); last_pre_c = last_c;
  endtask

  // a refresh / RFM command (row kind 6 REFpb, 7 REFab, 8 RFMpb, 9 RFMab) on idle banks; `a1` = the DRFM bit of an RFMpb (1 = plain RFMpb, 0 = DRFMpb); `wait_c` the busy time
  task automatic rfm_cmd(input int kind, input int bank, input int a1, input int wait_c);
    int c;
    close_all();
    c = bus_c(1);
    for (int b = 0; b < 16; b++) c = mx(c, mx(e_act[b], e_pre[b]));
    c = mx(mx(c, last_pre_c + T_RP), all_idle_c());
    if (kind == 7) begin row_at(c, 7, 1, 0); t_last_refab = $time; end        // REFab with TR = H: refresh and calibration, no ECS
    else row_at(c, kind, bank, a1);
    for (int b = 0; b < 16; b++) e_act[b] = mx(e_act[b], last_c + wait_c);
    e_all = mx(e_all, last_c + wait_c);
    e_any_act = mx(e_any_act, last_c + 2);
  endtask

  task automatic rfm_acts(input int n, input int bank, input int row0);
    for (int i = 0; i < n; i++) rfm_act_pre(bank, row0 + i, 1);
  endtask

  task automatic rfm_sequences();
    int i, up;
    fresh();
    t_last_refab = $time;
    ird_expect(4, 8'hc0);                                  // ARFM supported, RFM required, level 0 codes 0 (RAAIMT 16, RAAMMT 6 x, RAADEC 1.0 x)
    ird_expect(5, 8'hc0);                                  // level A: 0, 0, 0
    ird_expect(6, 8'hc0 | 8'h20 | 8'h08 | 8'd3);           // level B: RAAIMT 28, RAAMMT 8 x, RAADEC 0.5 x
    ird_expect(7, 8'hc0 | 8'h18 | 8'd6);                   // level C: RAAIMT 40, RAAMMT 12 x
    // bank 3: 96 ACTs reach RAAMMT, RFMpb (-16) allows 16 more, REFab (-16) 16 more, RFMab (-16)
    rfm_acts(96, 3, 0);
    rfm_cmd(8, 3, 1, T_RFMPB);
    rfm_acts(16, 3, 100);
    rfm_cmd(7, 0, 0, T_RFCAB);
    rfm_acts(16, 3, 200);
    rfm_cmd(9, 0, 0, T_RFMAB);
    rfm_acts(16, 3, 300);
    if (neg_i == 61) rfm_acts(1, 3, 400);                  // the 97th ACT
    // ARFM level B needs all RAA counts at 0: 6 RFMab (96 -> 0), NEG 62 changes the level while the count is 96
    if (neg_i == 62) begin
      mrs_at(bus_c(1), 8, 12'h002); quiet(T_MOD + 2);
      mrs_at(cyc_no + 1, 8, 12'h000); quiet(T_MOD + 2);
    end else begin
      for (i = 0; i < 6; i++) rfm_cmd(9, 0, 0, T_RFMAB);
      mrs_at(bus_c(1), 8, 12'h002); quiet(T_MOD + 2);    // level B: RAAIMT 28, RAAMMT 224
      mrs_at(cyc_no + 1, 8, 12'h000); quiet(T_MOD + 2);
    end
    quiet(T_RFMAB + 2);
    fresh();
    // DRFM (MR8 OP2): PREpb with the DRFM bit 0B samples the row, the DRFMpb (RFMpb with DRFM bit 0B) services it and runs tDRFM = 2 x BRC x tRRF
    mrs_at(cyc_no + 1, 8, 12'h004); quiet(T_MOD + 2);
    rfm_act_pre(6, 12'h042, 0);
    rfm_cmd(8, 6, 0, T_DRFM);
    row_at(last_c + T_DRFM + ((neg_i == 63) ? -1 : 0), 1, 1, 5);                // ACT to another bank at tDRFM (NEG 63: one nCK4 early)
    row_at(last_c + T_RASMIN + 2, 4, 1, 1);
    trk_reset(); e_all = cyc_no;
    // 1024 DRFMpb to one bank / row (NEG 64: 1025 in all with the first one); every 8th a plain RFMpb keeps the RAA count of the bank below RAAMMT
    for (i = 0; i < ((neg_i == 64) ? 1024 : 1023); i++) begin
      rfm_act_pre(6, 12'h042, 0);
      rfm_cmd(8, 6, 0, T_DRFM);
      if (i % 8 == 7) rfm_cmd(8, 6, 1, T_RFMPB);
      if (i % 16 == 15) rfm_cmd(7, 0, 0, T_RFCAB);               // keeps tREFI
    end
    mrs_at(bus_c(1), 8, 12'h000); quiet(T_MOD + 2);
    // tABREF: REFpb sets only (they keep tREFI) for just under 1 ms after the last REFab, then a REFab (NEG 65: 2 frames later than 1 ms)
    while ($time - t_last_refab < ((neg_i == 65) ? 1000000000 + 8 * tw : 1000000000 - 50000000)) begin
      for (i = 0; i < 16; i++) begin
        rfm_cmd(6, i, 0, T_RFCPB);
      end
      repeat (T_REFI / 2) frame(nopf);
    end
    rfm_cmd(7, 0, 0, T_RFCAB);
    quiet(T_RFCAB + 2);
    fresh();
    say("refresh management done");
  endtask

  // ------------------------------------------------------------------------------------------------------------------ SEV2ERR / DQE_HZ (2.11, MR5 notes 5 and 7) and CSP feedback (7.6)
  // +SEV2ERR (NRZ build, device +GDDR7_FEAT=inject=7:48:2:2): a code word with an uncorrectable error is read with SEV2ERR + DQE_HZ on: ERR shows 0 (trit 0) at tSEV2ERR = RL after the read, DQE is
  // High-Z; a clean code word gives +1. NEG 71 SEV2ERR with CRC on, NEG 72 DQE_HZ with Severity on and SEV2ERR off (both MR(combination)).
  // +CSPFB (PAM3 build): MR15 OP2, a sleep exit waiting for the CSP: ERR = 0 from tCSP_ACK_PRE after the exit until tCSP_ACK_POST after the CSP; a CSP with a CA parity error is not recognised
  // (ERR -1 after CAPAR2ERR) and may be retried after max(CAPAR2ERR + 1 tCK4, tCSP_ACK_POST) (NEG 73 retries one frame later: CSP(retry)).
  longint err_t0 = 0, err_t1 = 0;
  bit err_mon = 0;
  always @(ERR_LV) begin
    if (err_mon) begin
      if (ERR_LV === 2'b01 && err_t0 == 0) err_t0 = $time;
      else if (ERR_LV === 2'b11 && err_t0 != 0 && err_t1 == 0) err_t1 = $time;
    end
  end

  task automatic sev2err_sequences();
    logic [255:0] d;
    int cs, c;
    fresh();
    d = rnd_data(55);
    t_act(7, 12'h30); t_wr(7, 2, d, 0, 0); t_wr(7, 5, d, 0, 0); close_all();
    quiet(T_WRNS + 4);
    if (neg_i != 71) begin mrs_at(bus_c(1), 0, 12'h200); quiet(T_MOD + 2); end          // NRZ: Severity only (no RDCRC / WRCRC / Poison)
    mrs_at(bus_c(1), 5, (neg_i == 72) ? 12'h400 : 12'h600); quiet(T_MOD + 2);          // SEV2ERR + DQE_HZ (72: DQE_HZ alone)
    if (neg_i == 71 || neg_i == 72) begin
      mrs_at(bus_c(1), 5, 12'h000); quiet(T_MOD + 2);
      mrs_at(bus_c(1), 0, (1 << 3) | (1 << 4)); quiet(T_MOD + 2);
      return;
    end
    t_act(7, 12'h30);
    c = mx(bus_c(2), e_rd[7]); col_at(c, 7, 7, 2); cs = last_c;
    idle_to(cs + P_RL + P_DQERL + 4);
    chk(errv(8 * (cs + P_RL) + 2) == 2'b01, "SEV2ERR: ERR shows 0 (severity) at tSEV2ERR = RL after the read");
    chk(logv(8 * (cs + P_RL + P_DQERL) + 2) === 22'bzzzzzzzzzzzzzzzzzzzzzz || logv(8 * (cs + P_RL + P_DQERL) + 2)[21:20] === 2'bzz, "DQE_HZ: DQE is High-Z during the read burst");
    quiet(BL8 + 8);
    c = mx(bus_c(2), mx(e_rd[7], e_rd_any)); col_at(c, 7, 7, 5); cs = last_c;
    idle_to(cs + P_RL + P_DQERL + 4);
    chk(errv(8 * (cs + P_RL) + 2) == 2'b11, "SEV2ERR: no severity pulse for a clean code word");
    close_all();
    mrs_at(bus_c(1), 5, 12'h000); quiet(T_MOD + 2);
    mrs_at(bus_c(1), 0, (1 << 3) | (1 << 4)); quiet(T_MOD + 2);
    say("SEV2ERR done");
  endtask

  task automatic cspfb_sequences();
    longint t_exit, t_csp, t_fail;
    fresh();
    mrs_at(cyc_no + 1, 15, 1 | (1 << 2) | (3 << 8)); quiet(2 * T_MOD + 2);                 // CAPAR + CSP feedback
    mrs_at(cyc_no + 1, 0, (1 << 8) | (1 << 3) | (1 << 4) | (1 << 5)); quiet(T_MOD + 2);   // SLX2CAT = 1: wait for the CSP after the sleep exit
    row_at(cyc_no + 2, 11, 0, 0);
    repeat (12) frame(nopf);
    #(T_SLEEP * 4 * tw + 4 * tw);
    ca[0] = 0;
    #(T_SLX * 4 * tw + 4 * tw);
    ca[0] = 1;
    t_exit = $time;
    err_t0 = 0; err_t1 = 0; err_mon = 1;
    #(T_CSP_PRE * 4 * tw);
    while (n % 4 != 0) wcyc(5'b11111);
    // a NOP2 frame with a CA parity error while waiting for the CSP (ERR -1 after CAPAR2ERR): the CSP is recognised for sure CAPAR2ERR + 2 tCK4 later (tCAPAR2CSP; NEG 74 sends it at once)
    wcyc(5'b11111); wcyc(5'b11111); wcyc(5'b11111); wcyc(5'b01111);
    n_par_inj++;
    if (neg_i != 74) repeat (6 * 4) wcyc(5'b11111);
    // the first CSP carries a CA parity error (CA4 low in the last cycle): not recognised, ERR -1 after CAPAR2ERR
    t_fail = $time + tw / 4;
    wcyc(5'b10101); wcyc(5'b11111); wcyc(5'b11111); wcyc(5'b01111);
    n_par_inj++;
    // the retry: after max(CAPAR2ERR + 1 tCK4, tCSP_ACK_POST) (NEG 73: one frame after the failed CSP)
    if (neg_i == 73) begin
      repeat (0) wcyc(5'b11111);
    end else begin
      repeat ((T_CSP_ACK_POST_PS + 4 * tw - 1) / tw + 4) wcyc(5'b11111);
    end
    while (n % 4 != 0) wcyc(5'b11111);
    t_csp = $time + tw / 4;
    wcyc(5'b10101); wcyc(5'b11111); wcyc(5'b11111); wcyc(5'b11111);
    cyc_no = n / 4;
    repeat (T_CSP_POST + 2) frame(nopf);
    quiet((T_CSP_ACK_POST_PS / (4 * tw)) + 8);
    err_mon = 0;
    chk(err_t0 >= t_exit + T_CSP_ACK_PRE_PS && err_t0 <= t_exit + T_CSP_ACK_PRE_PS + 4 * tw + T_CSP_PRE * 4 * tw, "CSP feedback: ERR goes to 0 tCSP_ACK_PRE after the sleep exit");
    chk(err_t1 >= t_csp + T_CSP_ACK_POST_PS && err_t1 <= t_csp + T_CSP_ACK_POST_PS + 4 * tw, "CSP feedback: ERR returns to +1 tCSP_ACK_POST after the acknowledged CSP");
    trk_reset();
    e_all = cyc_no;
    mrs_at(cyc_no + 1, 15, 1 | (3 << 8)); quiet(2 * T_MOD + 2);
    mrs_at(cyc_no + 1, 0, (1 << 8) | (1 << 3) | (1 << 4)); quiet(T_MOD + 2);
    say("CSP feedback done");
  endtask

  // ------------------------------------------------------------------------------------------------------------------ ECC engine test mode (7.3), run with +ECCTM
  // MR30 OP0 enters the mode (Severity on, Poison and DPP off), a WR is an error vector (CW0: 1 = error bit, CW1: 0 = error bit; OP[7:2] injects one parity bit error) and the RD
  // of the same address returns the engine outcome: the code word and NE / CE / UE severity (CE = trit 0 = the 2b1S "poison" symbol, Table 115). NEG 81 ECC_TM(cmd) (an ACT),
  // 82 ECC_TM(seq) (a RD without a WR), 83 ECC_TM(addr) (the RD of another column).
  task automatic ecctm_pair(input int b, input int wcol, input int rcol, input logic [255:0] vec, output logic [255:0] dout, output logic [7:0] f);
    int cs, cr;
    col_at(bus_c(2) + 2, 9, b, wcol); cs = last_c;
    plan_burst(cs + P_WL, vec, 0);
    col_at(cs + P_WL + BL8 + T_WTRSB + 4, 7, b, rcol); cr = last_c;
    idle_to(cr + P_RL + P_DQERL + 4);
    capture(cr + P_RL, dout, f);
    quiet(BL8 + 6);
  endtask

  task automatic ecctm_check(input string what, input logic [255:0] vec, input logic [255:0] want, input bit sev, input bit psn, input int rcol);
    logic [255:0] dout;
    logic [7:0] f;
    ecctm_pair(2, 3, rcol, vec, dout, f);
    chk(dout === want, {"ECC engine test: ", what, ": the read data is the corrected code word / the input pattern"});
    chk(f[3] === sev && f[4] === psn, {"ECC engine test: ", what, ": severity (UE = -1, CE = 0, NE = +1)"});
  endtask

  task automatic ecctm_sequences();
    logic [255:0] z, o, v;
    logic [255:0] dout;
    logic [7:0] f;
    z = '0; o = '1;
    fresh();
    mrs_at(bus_c(1), 0, (1 << 8) | (1 << 3) | (1 << 4) | (1 << 9)); quiet(T_MOD + 2);     // Severity on
    mrs_at(bus_c(1), 30, 12'h001); quiet(T_MOD + 2);                                      // enter, CW0
    if (neg_i == 81) begin row_at(bus_c(2), 1, 1, 1); row_at(last_c + T_RASMIN, 4, 1, 1); quiet(T_RP + 4); end   // an ACT in the mode (and its PRE)
    else if (neg_i == 82) begin col_at(bus_c(2) + 2, 7, 2, 3); idle_to(last_c + P_RL + P_DQERL + 6); end   // a RD without a WR
    else if (neg_i == 83) ecctm_pair(2, 3, 4, z, dout, f);                                // the RD of another column
    if (neg_i >= 81) begin
      mrs_at(bus_c(1), 30, 12'h000); quiet(T_MOD + 2);
      mrs_at(bus_c(1), 0, (1 << 8) | (1 << 3) | (1 << 4)); quiet(T_MOD + 2);
      return;
    end
    ecctm_check("NE", z, z, 0, 0, 3);
    v = z; v[77] = 1;
    ecctm_check("one data bit error: CE", v, z, 0, 1, 3);
    v = z; v[0] = 1; v[3 * 32 + 2] = 1;
    ecctm_check("two data bit errors: UE", v, v, 1, 0, 3);
    mrs_at(bus_c(1), 30, 12'h001 | (6'b010101 << 2)); quiet(T_MOD + 2);                  // parity bit 5 error injection
    ecctm_check("parity bit error only: CE", z, z, 0, 1, 3);
    v = z; v[255] = 1;
    ecctm_check("parity bit error and a data bit error: UE", v, v, 1, 0, 3);
    mrs_at(bus_c(1), 30, 12'h003); quiet(T_MOD + 2);                                      // CW1
    ecctm_check("CW1 NE", o, o, 0, 0, 3);
    v = o; v[130] = 0;
    ecctm_check("CW1 one error bit: CE", v, o, 0, 1, 3);
    v = o; v[1] = 0; v[255] = 0;
    ecctm_check("CW1 two error bits: UE", v, v, 1, 0, 3);
    mrs_at(bus_c(1), 30, 12'h000); quiet(T_MOD + 2);
    mrs_at(bus_c(1), 0, (1 << 8) | (1 << 3) | (1 << 4)); quiet(T_MOD + 2);
    say("ECC engine test mode done");
  endtask

  // ------------------------------------------------------------------------------------------------------------------ CA interval oscillator (5.5.2), run with +CAOSC
  // MR23 OP6 starts / stops the oscillator; the count (elapsed time / the oscillator period, vendor specific: defined here) is read through IRA 40 - 42 (IRA 42 DQ7 = valid) at
  // tCAOSCO = MAX(40 ns, 8 nCK4) after the stop; a new start needs tCAOSCINT (the same time) after the stop. NEG 91 tCAOSCO (the IRD one nCK4 early), 92 tCAOSCINT.
  task automatic caosc_sequences();
    int c_start, c_stop, c;
    longint cnt;
    logic [7:0] v;
    fresh();
    ird_expect(40, 8'h00); ird_expect(41, 8'h00); ird_expect(42, 8'h00);              // no run yet: not valid
    mrs_at(bus_c(1), 23, 12'h040); c_start = last_c;
    quiet(1500);
    mrs_at(bus_c(1), 23, 12'h000); c_stop = last_c;
    // the device times the commands at the rising WCK edge of their last cycle
    cnt = (rise_ps[(4 * c_stop + 3) % 16384] - rise_ps[(4 * c_start + 3) % 16384]) / P_CAOSC_PERIOD_PS;
    if (neg_i == 92) begin
      mrs_at(last_c + T_CAOSC - 1, 23, 12'h040);
      quiet(40);
      mrs_at(bus_c(1), 23, 12'h000); quiet(T_CAOSC + 4);
      return;
    end
    if (neg_i == 91) begin
      col_at(last_c + T_CAOSC - 1, 1, 40, 0);
      quiet(P_RL + P_DQERL + BL8 + 10);
      return;
    end
    quiet(T_CAOSC);
    ird_expect(40, cnt[7:0]);
    ird_expect(41, cnt[15:8]);
    ird_expect(42, 8'h80 | cnt[22:16]);
    // restart: the count is not valid while the oscillator runs
    mrs_at(bus_c(1), 23, 12'h040); c_start = last_c;
    quiet(40);
    ird_expect(42, 8'h00);
    mrs_at(bus_c(1), 23, 12'h000); quiet(T_CAOSC + 4);
    say("CAOSC done");
  endtask

  // ------------------------------------------------------------------------------------------------------------------ Hibernate, sleep exit refinements, DVS, frequency change (6.15, 6.18), run with +SLEEPX
  // A Self Refresh Sleep with the exit "wait for the CSP" (MR0 OP6 = 1): plain (tSRFSLP), as Hibernate Self Refresh Sleep (MR8 OP11: tHSLEEP, the exit pulse of tXHP, tXSH, the Self Refresh
  // Sleep exit pulse of tSLX), with a WCK frequency change (MR12 OP[8:4]: tSLXFC, the device retunes to the new clock) and with a supply range change (MR12 OP[3:0]: tVS).
  // NEG 101 tHSLEEP, 102 tXHP, 103 tXSH, 104 tSRFSLP, 105 tSLXFC, 106 tVS (each shortens that one wait by one step).
  task automatic sleepx_csp(input longint t_pre_wait);
    #(t_pre_wait);
    while (n % 4 != 0) wcyc(5'b11111);
    wcyc(5'b10101); wcyc(5'b11111); wcyc(5'b11111); wcyc(5'b11111);
    cyc_no = n / 4;
    repeat (T_CSP_POST + 2) frame(nopf);
    trk_reset();
    e_all = cyc_no;
  endtask

  // one sleep: hib = 1 Hibernate; fc = 1 change the WCK frequency to P_ALT_TWCK_PS; vs = 1 change the VDD range
  task automatic sleepx_one(input bit hib, input bit fc, input bit vs, input bit dvs, input int neg_here);
    longint t_enter, hs, srf, tvs;
    int tw_old;
    tw_old = tw;
    fresh();
    mrs_at(cyc_no + 1, 0, (1 << 8) | (1 << 3) | (1 << 4) | (1 << 6)); quiet(T_MOD + 2);        // SRSLX2CAT = 1: wait for the CSP
    if (fc) begin mrs_at(cyc_no + 1, 12, P_ALT_MR12_OP); quiet(T_MOD + 2); end
    if (vs) begin mrs_at(cyc_no + 1, 12, (fc ? P_ALT_MR12_OP : MR12_OP) | 1); quiet(T_MOD + 2); end      // VDD range 01B (the supply changes in the sleep)
    if (hib) begin mrs_at(cyc_no + 1, 8, 12'h800); quiet(T_MOD + 2); end
    row_at(cyc_no + 2, 13, 0, 0);                                                              // SRSE
    t_enter = rise_ps[(4 * last_c + 3) % 16384];
    repeat (12) frame(nopf);
    if (fc) tw = P_ALT_TWCK_PS;
    if (hib) begin
      hs = T_THSLEEP_PS + ((neg_here == 101) ? -4 * tw_old : 0);
      #(t_enter + hs - $time);
      ca[0] = 0;
      #(T_TXHP_PS + ((neg_here == 102) ? -1000 : 0));
      ca[0] = 1;
      #(T_TXSH_PS + ((neg_here == 103) ? -4000 : 0));
    end else begin
      srf = T_TSRFSLP_PS + ((neg_here == 104) ? -4 * tw_old : 0);
      tvs = dvs ? (T_TCPDED_PS + T_TVS_PS + ((neg_here == 106) ? -4 * tw_old : 0)) : 0;
      #(t_enter + (srf > tvs ? srf : tvs) - $time);
    end
    ca[0] = 0;
    #(T_SLX * 4 * tw_old + 4 * tw_old);
    ca[0] = 1;
    sleepx_csp(T_CSP_PRE * 4 * tw_old + ((fc && neg_here != 105) ? T_TSLXFC_PS + 4 * tw : 0));
    mrs_at(cyc_no + 1, 0, (1 << 8) | (1 << 3) | (1 << 4)); quiet(T_MOD + 2);
    row_at(cyc_no + 2, 14, 0, 0);                                                              // SRX: a Self Refresh Sleep exit returns to Self Refresh (6.15), tXS follows
    quiet(T_RFCAB + 6);
  endtask

  task automatic sleepx_sequences();
    logic [7:0] v;
    if (neg_i == 104) begin sleepx_one(0, 0, 0, 0, 104); return; end
    if (neg_i == 106) begin sleepx_one(0, 0, 1, 1, 106); return; end
    if (neg_i >= 101 && neg_i <= 103) begin sleepx_one(1, 0, 0, 0, neg_i); return; end
    if (neg_i == 105) begin sleepx_one(0, 1, 0, 0, 105); return; end
    sleepx_one(0, 0, 0, 0, 0);                                 // plain Self Refresh Sleep
    sleepx_one(1, 0, 0, 0, 0);                                 // Hibernate Self Refresh Sleep
    sleepx_one(0, 0, 1, 1, 0);                                 // DVS: the VDD range changes (MR12 OP[1:0] = 01B), tVS in the sleep
    sleepx_one(0, 1, 0, 1, 0);                                 // the supply returns (range 00B) and the WCK frequency changes: the device retunes to the new clock
    ird_expect(1, ird_density() | (($test$plusargs("ECS")) ? 8'h00 : 8'h18));
    ird_expect(4, 8'h40);
    // back to the build rate through another sleep with the frequency change
    begin
      int tw_alt;
      tw_alt = tw;
      fresh();
      mrs_at(cyc_no + 1, 0, (1 << 8) | (1 << 3) | (1 << 4) | (1 << 6)); quiet(T_MOD + 2);
      mrs_at(cyc_no + 1, 12, MR12_OP); quiet(T_MOD + 2);
      row_at(cyc_no + 2, 13, 0, 0);
      repeat (12) frame(nopf);
      tw = P_TWCK_PS;
      #(T_TSRFSLP_PS + 8 * tw_alt);
      ca[0] = 0;
      #(T_SLX * 4 * tw + 4 * tw);
      ca[0] = 1;
      sleepx_csp(T_CSP_PRE * 4 * tw + T_TSLXFC_PS + 4 * tw);
      mrs_at(cyc_no + 1, 0, (1 << 8) | (1 << 3) | (1 << 4)); quiet(T_MOD + 2);
      row_at(cyc_no + 2, 14, 0, 0);                                                              // SRX: a Self Refresh Sleep exit returns to Self Refresh (6.15), tXS follows
      quiet(T_RFCAB + 6);
    end
    ird_expect(1, ird_density() | (($test$plusargs("ECS")) ? 8'h00 : 8'h18));
    say("sleep refinements done");
  endtask

  // ------------------------------------------------------------------------------------------------------------------ Data Path Protection (7.8), run with +DPP (device +GDDR7_FEAT=dpp=1; PAM3 build and NRZ build)
  // MR8 OP8 on, with Severity and Poison: the codec adds the DPP parity bit to every write (enc_dpp[0]) and the read decode returns the received parity bit and whether it
  // matches the data (dec_f[7:6]). A write with the parity bit inverted (enc_dpp[1]) is reported on ERR (0 after WRCRC2ERR) and flagged in IRA 15 DQ7, DPP test mode (MR5 OP11)
  // returns the read parity inverted. NEG 111 DPP test mode without DPP, NEG 112 DPP on a device without it (run without dpp=1): MR(combination).
  task automatic dpp_pair(input logic [255:0] vec, input bit rd_only, output logic [255:0] dout, output logic [7:0] f);
    int cs, cr;
    if (!rd_only) begin
      col_at(mx(bus_c(2) + 2, act_c[3] + T_RCDWR + 2), 9, 3, 5); cs = last_c;
      plan_burst(cs + P_WL, vec, 0);
      col_at(cs + P_WL + BL8 + T_WTRSB + 4, 7, 3, 5);
    end else col_at(mx(bus_c(2) + 2, act_c[3] + T_RCDRD + 2), 7, 3, 5);
    cr = last_c;
    idle_to(cr + P_RL + P_DQERL + 4);
    capture(cr + P_RL, dout, f);
    quiet(BL8 + 6);
  endtask

  task automatic dpp_sequences();
    logic [255:0] v, dout;
    logic [7:0] f;
    int cs;
    v = rnd_data(77);
    fresh();
    if (neg_i == 111) begin
      mrs_at(bus_c(1), 5, 12'h800); quiet(T_MOD + 2);
      mrs_at(bus_c(1), 5, 12'h000); quiet(T_MOD + 2);
      return;
    end
    mrs_at(bus_c(1), 0, (NRZ ? 0 : (1 << 8)) | (1 << 3) | (1 << 4) | (1 << 9) | (1 << 10)); quiet(T_MOD + 2);     // Severity and Poison on
    mrs_at(bus_c(1), 8, 12'h100); quiet(T_MOD + 2);                                                            // DPP
    if (neg_i == 112) begin
      mrs_at(bus_c(1), 8, 12'h000); quiet(T_MOD + 2);
      mrs_at(bus_c(1), 0, (NRZ ? 0 : (1 << 8)) | (1 << 3) | (1 << 4)); quiet(T_MOD + 2);
      return;
    end
    enc_dpp = 2'b01;
    t_act(3, 12'h20);
    enc_md_user = 2'b00;
    dpp_pair(v, 0, dout, f);
    chk(dout === v && f[7], "DPP: a write with the parity bit reads back with a matching parity bit");
    chk(errv(8 * (last_c - 8) + 2) !== 2'b01, "DPP: no ERR report for a correct parity bit");
    enc_md_user = 2'b10;                                                                                        // poison
    dpp_pair(v, 0, dout, f);
    chk(f[4] === 1'b1 && f[7], "DPP: poison is transmitted (remainder pair / DQE beat 2) and covered by the parity bit");
    enc_md_user = 2'b00;
    enc_dpp = 2'b11;                                                                                            // inverted parity bit
    col_at(bus_c(2) + 2, 9, 3, 7); cs = last_c;
    plan_burst(cs + P_WL, v, 0);
    idle_to(cs + P_WRCRC2ERR + 4);
    chk(errv(8 * (cs + P_WRCRC2ERR) + 2) == 2'b01, "DPP: ERR shows 0 for a write DPP parity error at WRCRC2ERR");
    n_crc_inj++;                                                                                                // the device counts it with the write CRC errors
    enc_dpp = 2'b01;
    ird_expect(15, 8'hff);                                                                                      // Write DPP Parity Error Flag
    ird_expect(15, 8'h7f);                                                                                      // cleared by the read-out
    mrs_at(bus_c(1), 5, 12'h800); quiet(T_MOD + 2);                                                            // DPP test mode: the parity bit is read inverted
    dpp_pair(v, 1, dout, f);
    chk(!f[7], "DPP test mode: the read returns the parity bit inverted");
    mrs_at(bus_c(1), 5, 12'h000); quiet(T_MOD + 2);
    dpp_pair(v, 1, dout, f);
    chk(f[7], "DPP: the parity bit is correct again after the test mode");
    close_all();
    mrs_at(bus_c(1), 8, 12'h000); quiet(T_MOD + 2);
    mrs_at(bus_c(1), 0, (NRZ ? 0 : (1 << 8)) | (1 << 3) | (1 << 4)); quiet(T_MOD + 2);
    enc_dpp = 2'b00;
    say("DPP done");
  endtask

  // ------------------------------------------------------------------------------------------------------------------ Auto ECS (7.2.6), run with +ECS
  // The device is started with +GDDR7_FEAT=ecs_ue_count=1,ecs_ue_col=1,ecs_scan=6x4,ecs_interval=<ps>,inject=5:0:0:1+...+5:0:8:1+5:1:5:2+5:2:9:2 and the testbench with
  // +ECS +ECS_INT_PS=<ps> (tools/gddr7/run_all.sh): the scrub covers banks 0-5, rows 0-3 (one tECS period = 6 x 4 x 64 code words); in bank 5 row 0 holds 9 code words with one
  // bit error (CEAL: more than 8), rows 1 and 2 one code word with two bit errors each (UEAL / UECL). The scenario enables ECS, shows that REFab with TR = H gives no ECS
  // credit and TR = L does (tECSint), the power-down entry after REFab TR = L (tREF_ECS_PDE), lets a self refresh run 3 operations, completes the period with REFab TR = L,
  // reads the logs back through IRA 16 / 18-24 and runs a self refresh sleep exit with the CSP at tSLX_ECS and the log read-out at tCSP2IRD_ECS.
  // NEG 41 tECSint, 42 ECS(mr), 43 tSLX_ECS, 44 tCSP2IRD_ECS, 45 tREFPDE (tREF_ECS_PDE).
  int ecs_int_ps = 20000000;
  task automatic ecs_refab(input bit tr);
    int c;
    close_all();
    c = mx(bus_c(1), 0);
    for (int b = 0; b < 16; b++) c = mx(c, e_pre[b]);
    row_at(mx(mx(c, last_pre_c + T_RP), all_idle_c()), 7, tr, 0);
    for (int b = 0; b < 16; b++) e_act[b] = mx(e_act[b], last_c + T_RFCAB);
    e_all = mx(e_all, last_c + T_RFCAB);
    last_ref_c = cyc_no;
  endtask

  task automatic ecs_write_cells();
    logic [255:0] d;
    for (int k = 0; k < 3; k++) begin
      t_act(5, k);
      if (k == 0) begin
        for (int c = 0; c < 9; c++) begin d = rnd_data(100 + c); t_wr(5, c, d, 0, 0); end
      end else begin
        d = rnd_data(200 + k); t_wr(5, k == 1 ? 5 : 9, d, 0, 0);
      end
      t_pre(5);
    end
    close_all();
  endtask

  // REFab with TR = H every 3/4 tREFI (keeps tREFI, gives no ECS credit) until `ps` after `t0`
  task automatic ecs_hold(input longint t0, input longint ps);
    while ($time - t0 < ps) begin
      ecs_refab(1);
      repeat (T_REFI * 3 / 4) frame(nopf);
    end
  endtask

  task automatic ecs_sleep(input int mode);   // 0 legal, 1 CSP one nCK4 before tSLX_ECS (NEG 43), 2 IRD one frame before tCSP2IRD_ECS (NEG 44)
    longint t_low, target, goal, t_csp, guard;
    int k;
    logic [7:0] v;
    mrs_at(cyc_no + 1, 0, (1 << 8) | (1 << 3) | (1 << 4) | (1 << 6)); quiet(T_MOD + 2);    // SRSLX2CAT = 1: wait for the CSP
    row_at(cyc_no + 2, 13, 0, 0);                                                             // SRSE
    repeat (12) frame(nopf);
    #(T_TSRFSLP_PS + 4 * tw);
    ca[0] = 0; t_low = $time;
    #(T_SLX * 4 * tw + 4 * tw);
    ca[0] = 1;
    target = t_low + T_SLX_ECS_PS;
    goal = (mode == 1) ? target - 4 * tw : target;
    #(goal - 8 * tw - $time);
    while (!(n % 4 == 0 && $time + tw / 4 >= goal)) wcyc(5'b11111);
    t_csp = $time + tw / 4;
    wcyc(5'b10101); wcyc(5'b11111); wcyc(5'b11111); wcyc(5'b11111);
    cyc_no = n / 4;
    repeat (T_CSP_POST + 2) frame(nopf);
    trk_reset();
    e_all = cyc_no;
    guard = t_csp + T_CSP2IRD_ECS_PS;
    // the IRD command is processed 4 frames after the idle_to target (its own 2 frames + the 2 frame gap of ird_read): margin of 2 frames on either side of the guard
    k = (guard - $time) / (4 * tw) + ((mode == 2) ? -6 : 3);
    if (k > 4) idle_to(cyc_no + k - 4);
    ird_read(24, v);
    quiet(8);
    mrs_at(cyc_no + 1, 0, (1 << 8) | (1 << 3) | (1 << 4)); quiet(T_MOD + 2);
    row_at(cyc_no + 2, 14, 0, 0);                                                              // SRX: a Self Refresh Sleep exit returns to Self Refresh (6.15), tXS follows
    quiet(T_RFCAB + 6);
  endtask

  task automatic ecs_sequences();
    longint t_on;
    logic [7:0] v;
    fresh();
    ecs_write_cells();
    fresh();
    if (!$value$plusargs("ECS_INT_PS=%d", ecs_int_ps)) ecs_int_ps = 20000000;
    mrs_at(cyc_no + 1, 22, 12'h800); t_on = $time; quiet(T_MOD + 2);    // Auto ECS on (MR22 OP11)
    e_all = cyc_no;
    if (neg_i == 41) begin
      ecs_hold(t_on, 9 * ecs_int_ps + 2 * 4 * tw * T_REFI);
      mrs_at(cyc_no + 1, 22, 12'h400); quiet(T_MOD + 2);
      return;
    end
    ecs_hold(t_on, 8 * ecs_int_ps);
    ecs_refab(0);                                           // ECS operation 1; the credit restarts the window
    // power-down entry T_REF_ECS_PDE after the REFab with TR = L (NEG 45: one nCK4 early)
    row_at(last_c + T_REF_ECS_PDE + ((neg_i == 45) ? -1 : 0), 10, 0, 0);
    repeat (6) frame(nopf);
    row_at(cyc_no + 1, 14, 0, 0);
    e_all = mx(e_all, last_c + T_XP);
    // self refresh with TR = L for 3.5 tECSint: 3 operations (2 - 4)
    close_all();
    row_at(mx(mx(bus_c(1), last_pre_c + T_RP), all_idle_c()), 12, 0, 0);
    repeat ((7 * ecs_int_ps / 2) / (4 * tw)) frame(nopf);
    row_at(cyc_no + 1, 14, 0, 0);
    e_all = mx(e_all, last_c + T_RFCAB);
    for (int b = 0; b < 16; b++) e_act[b] = mx(e_act[b], e_all);
    // the other operations of the period (6 x 256 = 1536 in all)
    repeat (1536 - 4) ecs_refab(0);
    quiet(T_RFCAB + 4);
    ird_expect(16, 8'h80 | 8'd40);                          // ECS error flag, 40 C
    ird_expect(18, 8'h55);                                  // CE row bank 5, UE bank 5
    ird_expect(19, 8'h00); ird_expect(20, 8'h00);           // CE row 0
    ird_expect(21, 8'h00); ird_expect(22, 8'h01);           // UE row 1 (maintain: the first uncorrected error)
    ird_expect(23, 8'h85);                                  // UE column 5
    ird_expect(24, 8'hf2);                                  // CE, UE, UE count flags, RFU, 2 rows with an uncorrected error
    ird_expect(24, 8'h12);                                  // the read-out cleared the flags, the count stays
    ird_expect(16, 8'd40);
    ecs_sleep((neg_i == 43) ? 1 : (neg_i == 44) ? 2 : 0);
    fresh();
    mrs_at(cyc_no + 1, 22, (neg_i == 42) ? 12'h000 : 12'h400); quiet(T_MOD + 2);    // ECS off: only legal with the ECS reset (NEG 42 without it)
    fresh();
    say("Auto ECS done");
  endtask


  // ------------------------------------------------------------------------------------------------------------------ Self Refresh with TR = H (6.14 Table 103), run with +SRTR
  // SRE with TR = H, then MRS, Info Read, FIFO data training (LDFF x 32, RDTR with the read back checked), CATE and the CA training round trip (the CSP returns the channel to Self
  // Refresh), SRX. NEG 131 SR(TR): an MRS in a Self Refresh entered with TR = L; NEG 132 / 133 / 134: the first LDFF / RDTR / WRTR one nCK4 before tSRE2LDFF / tSRE2RDTR / tSRE2WRTR.
  task automatic sr_enter(input bit tr);
    close_all();
    row_at(mx(mx(bus_c(1), mx(last_pre_c + T_RP, 0)), all_idle_c()), 12, tr ? 1 : 0, 0);
  endtask

  task automatic sr_exit(input int t0);
    if (last_c < t0 + T_SR + 2) idle_to(t0 + T_SR + 2);
    row_at(cyc_no + 1, 14, 0, 0);
    e_all = mx(e_all, last_c + T_RFCAB);
    for (int b = 0; b < 16; b++) e_act[b] = mx(e_act[b], e_all);
    last_ref_c = cyc_no;
    next_ref = cyc_no + T_REFI * 3 / 4;
    quiet(T_RFCAB + 4);
  endtask

  task automatic srtr_sequences();
    int t0, c, cs;
    logic [10:0] pat [32];
    logic [7:0] v;
    int bad;
    fresh();
    if (neg_i == 131) begin
      sr_enter(0); t0 = last_c;
      mrs_at(t0 + 14, 3, MR3_OP); quiet(T_MOD + 2);
      sr_exit(t0);
      return;
    end
    if (neg_i == 132) begin
      sr_enter(1); t0 = last_c;
      row_at(t0 + T_SRE2LDFF - 1, 3, 0, 5); quiet(T_LTLTR + 4);
      sr_exit(t0);
      return;
    end
    if (neg_i == 133) begin
      sr_enter(1); t0 = last_c;
      col_at(t0 + T_SRE2RDTR - 1, 2, 0, 0); quiet(P_RL + P_DQERL + BL8 + 6);
      sr_exit(t0);
      return;
    end
    if (neg_i == 134) begin
      sr_enter(1); t0 = last_c;
      col_at(t0 + T_SRE2WRTR - 1, 4, 0, 0);
      plan_burst(last_c + P_WL, rnd_data(5), 0);
      quiet(P_WL + BL8 + P_WRCRC2ERR + 6);
      sr_exit(t0);
      return;
    end
    // the legal flow: MRS, IRD, FIFO training with the read back, CATE round trip, SRX
    sr_enter(1); t0 = last_c;
    mrs_at(t0 + 14, 3, MR3_OP); quiet(T_MOD + 2);
    ird_read(1, v);
    c = mx(t0 + T_SRE2LDFF, bus_c(2)) + 2;
    for (int i = 0; i < 32; i++) begin
      pat[i] = (i * 41 + 9) & 11'h7ff;
      row_at(c, 3, i, pat[i]);
      c = last_c + T_LTLTR;
    end
    c = mx(last_c + T_LTRTR, t0 + T_SRE2RDTR);
    col_at(c, 2, 0, 0);
    cs = last_c;
    idle_to(cs + P_RL + P_DQERL + 4);
    bad = 0;
    for (int u = 0; u < NUI; u++) begin
      logic [21:0] a, b;
      a = logv(8 * (cs + P_RL) + u);
      b = logv(8 * (cs + P_RL + P_DQERL) + u);
      for (int p = 0; p < 11; p++) begin
        logic [1:0] want, got;
        want = NRZ ? {2{pat[u][p]}} : {pat[2*u+1][p], pat[2*u][p]};
        got = (p == 10) ? b[21:20] : a[2*p +: 2];
        if (got !== want) bad++;
      end
    end
    chk(bad == 0, $sformatf("RDTR in Self Refresh (TR = H): %0d symbols differ from the LDFF pattern", bad));
    quiet(P_RL + P_DQERL + BL8 + 6);
    c = mx(bus_c(2) + 2, t0 + T_SRE2WRTR);              // WRTR (writes the FIFO) after tSRE2WRTR
    col_at(c, 4, 0, 0);
    plan_burst(last_c + P_WL, rnd_data(5), 0);
    quiet(P_WL + BL8 + P_WRCRC2ERR + 6);
    row_at(cyc_no + 2, 15, 0, 0);                       // CATE regardless of TR; the CSP after the CATX returns the channel to Self Refresh
    ca_train_exit(160);
    sr_exit(t0);
    say("Self Refresh TR = H done");
  endtask


  // ------------------------------------------------------------------------------------------------------------------ FD_FLAG and the WCK frequency (4, 3.1 step 7, 6.17), run with +FDWCK
  // The WCK period may deviate by tWCK / 32 (defined here) outside sleep; MR10 - MR15 writes with FD_FLAG = 0B are postponed to the next sleep (and cancelled by the old code),
  // FD_FLAG goes to 1B only without pending changes, MR12 is written with FD_FLAG = 0B, with FD_FLAG = 1B CAPAR2ERR stays while CAPAR is on.
  // NEG 121 WCK(fchange): one WCK period tolerance + 1 ps long; 122 FD_FLAG(pending); 123 FD_FLAG(MR12); 124 FD_FLAG(CAPAR).
  task automatic wcyc_glitch(input logic [4:0] cav, input int extra);
    int q, hr;
    q = tw / 4;
    hr = 2 * n;
    ca = cav;
    apply_plan(hr);
    #(q + extra);
    wck_t = 1; wck_c = 0;
    rise_ps[n % 16384] = $time;
    #(tw / 8);
    log_h[hr % RING] = hr; log_v[hr % RING] = {DQE_LV, DQ_LV}; err_v[hr % RING] = ERR_LV;
    #(tw / 2 - q - tw / 8);
    apply_plan(hr + 1);
    #(q);
    wck_t = 0; wck_c = 1;
    #(tw / 8);
    log_h[(hr + 1) % RING] = hr + 1; log_v[(hr + 1) % RING] = {DQE_LV, DQ_LV}; err_v[(hr + 1) % RING] = ERR_LV;
    #(tw - 3 * q - tw / 8);
    n++;
  endtask

  task automatic fdwck_sequences();
    int mr0v, tol;
    mr0v = (NRZ ? 0 : (1 << 8)) | (1 << 3) | (1 << 4);
    tol = tw / 32;
    fresh();
    // WCK(fchange): one period tolerance (legal) or tolerance + 1 ps long (NEG 121)
    wcyc_glitch(nopf[4:0], tol + ((neg_i == 121) ? 1 : 0));
    wcyc(nopf[9:5]); wcyc(nopf[14:10]); wcyc(nopf[19:15]);
    cyc_no++;
    quiet(8);
    if (neg_i == 121) return;
    // FD_FLAG(pending): MR14 changed and not cancelled, then FD_FLAG = 1B (NEG 122); cancelled by writing the old code back (legal)
    mrs_at(cyc_no + 1, 14, 12'h030); quiet(T_MOD + 2);
    if (neg_i != 122) begin mrs_at(cyc_no + 1, 14, 12'h02f); quiet(T_MOD + 2); end
    mrs_at(cyc_no + 1, 0, mr0v | (1 << 11)); quiet(T_MOD + 2);
    if (neg_i == 122) return;
    // FD_FLAG = 1B: MR12 may not be written (NEG 123), CAPAR2ERR may not change while CAPAR is on (NEG 124), the same code is no change
    if (neg_i == 123) begin mrs_at(cyc_no + 1, 12, MR12_OP); quiet(T_MOD + 2); return; end
    if (neg_i == 124) begin mrs_at(cyc_no + 1, 15, 1 | (4 << 8)); quiet(2 * T_MOD + 2); return; end
    mrs_at(cyc_no + 1, 15, 1 | (3 << 8)); quiet(2 * T_MOD + 2);
    mrs_at(cyc_no + 1, 14, 12'h030); quiet(T_MOD + 2);          // an immediate FDMR write (FD_FLAG = 1B)
    mrs_at(cyc_no + 1, 14, 12'h02f); quiet(T_MOD + 2);
    mrs_at(cyc_no + 1, 0, mr0v); quiet(T_MOD + 2);
    say("FD_FLAG / WCK done");
  endtask

  // ------------------------------------------------------------------------------------------------------------------ main
  initial begin
    if (!$value$plusargs("NEG=%d", neg_i)) neg_i = NEG;
    tb_trace = $test$plusargs("TB_TRACE");
    if ($test$plusargs("GDDR7_RCK_DEFECT")) RCKEN_N += 3;
    if (!$value$plusargs("NTXN=%d", ntxn_i)) ntxn_i = NTXN;
    begin : seed_arg   // +SEED=<n> replaces the SEED parameter (the default stimulus is unchanged without it)
      int v;
      if ($value$plusargs("SEED=%d", v)) rs = v * 32'h9e3779b9 + 1;
    end
    for (int i = 0; i < RING; i++) begin plan_h[i] = -1; log_h[i] = -1; end
    for (int i = 0; i < 4096; i++) sval[i] = 0;
    n_reads = 0; n_writes = 0; n_refab = 0; n_refpb = 0; n_pd = 0; n_sr = 0; n_mism = 0; n_crc_inj = 0; n_par_inj = 0; n_ap = 0; n_ird = 0;
    trk_reset();
    power_up();
    last_ref_c = cyc_no;
    trk_reset();
    e_all = cyc_no;
    fifo_training();
    ird_check();
    lfsr_training();
    if (!NRZ) limit_sequences();
    if ($test$plusargs("ECS")) ecs_sequences();
    if ($test$plusargs("RFM")) rfm_sequences();
    if ($test$plusargs("SEV2ERR")) sev2err_sequences();
    if ($test$plusargs("ECCTM")) ecctm_sequences();
    if ($test$plusargs("CAOSC")) caosc_sequences();
    if ($test$plusargs("SLEEPX")) sleepx_sequences();
    if ($test$plusargs("SRTR")) srtr_sequences();
    if ($test$plusargs("FDWCK")) fdwck_sequences();
    if ($test$plusargs("DPP")) dpp_sequences();
    if ($test$plusargs("CSPFB")) cspfb_sequences();
    if (neg_i == 0) begin
      trk_reset();
      e_all = cyc_no;
      traffic();
    end
    quiet(20);
    if (n_fail == 0 && n_mism == 0)
      $display("GDDR7: PASS (%0d reads checked, %0d writes, %0d REFab, %0d REFpb sets, %0d power-down, %0d self refresh, %0d auto precharge, %0d CRC / %0d parity injected, %0d Info Read registers%s)",
        n_reads, n_writes, n_refab, n_refpb / 16, n_pd, n_sr, n_ap, n_crc_inj, n_par_inj, n_ird, NRZ ? ", NRZ" : "");
    else
      $display("GDDR7: FAIL (%0d checks failed, %0d read mismatches)", n_fail, n_mism);
    $display("GDDR7 BFM EXPECTED-DETECTIONS: CRC(error) %0d PARITY(error) %0d", n_crc_inj, n_par_inj);
    $finish;
  end
endmodule
