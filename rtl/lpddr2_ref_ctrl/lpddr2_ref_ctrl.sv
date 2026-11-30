// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Reference LPDDR2 controller for the E2E-LPDDR2 gate (docs/design/lpddr2.md), written from JESD209-2F (not from the device model): one
// S2 / S4 / NVM component (x8 / x16 / x32), 1 command per clock. Every limit comes from the generated include lpddr2_params.svh
// (crates/lpddr2-carc/src/bin/lpddr2_params.rs: resolved nCK at the bin and clock); the formulas that combine them (Tables 51 / 52 / 53,
// 5.3 - 5.9) are written out here.
//
//  * Power-up (3.4.1): CKE low, a 20 ns boot clock (tCKb), CKE high, tINIT3 of NOPs, MRW Reset (MR63), tINIT4, Device Auto-Initialization
//    polling by MRR of MR0 (DAI), the clock change to the target period during CKE low (5.16), ZQ initialization (S4 / NVM), MR1 / MR2 / MR3
//    (BL, nWR, RL / WL, drive strength), then checks of MR0 / MR4 / MR8 (and MR20 / MR21 for NVM) and of the DQ calibration patterns.
//  * Traffic: a transaction generator over a small footprint (8 row addresses per bank, up to 256 columns) with open-page policy: ACT / RD /
//    WR (BL 4 / 8 / 16 per phase), auto precharge, BST truncation, DM masks, REFab or a full round of REFpb every tREFI, power-down
//    (idle and active) and self-refresh excursions (with PASR masks), MR4 temperature and the de-rated timings at MR4 = 110, ZQ short /
//    long. A four-state scoreboard checks every read beat (`===`: X for never-written data).
//  * NVM: PREACT + ACT + RD, the overlay window (MR24 - MR27, query string, program buffer geometry), block unlock / erase / single word
//    and buffered program / lock / lock-down with status polling, read back through the Row Data Buffers.
//  * NEG (parameter, or +NEG=<n> at run time): instead of the traffic, one deliberate one-step violation of exactly one rule
//    (lpddr2_ctrl_neg.svh lists them) on a freshly initialized device.
`timescale 1ps/1ps
module lpddr2_ref_ctrl #(
  parameter int NTXN = 1500,
  parameter int SEED = 1,
  parameter int NEG = 0,
  parameter int TRACE = 0,
  parameter int TDQSS_PCT = 100,       // first latching DQS edge: WL clocks + this percent of a clock after the command edge (75 .. 125)
  parameter int PD_EVERY = 300,
  parameter int SR_EVERY = 500,
  parameter int MAXCYC = 400000000
) (
  input  logic        ck,
  output logic        cke,
  output logic        cs_n,
  output logic [9:0]  ca,
  inout  wire  [31:0] dq,
  inout  wire  [3:0]  dqs_t,
  inout  wire  [3:0]  dqs_c,
  inout  wire  [3:0]  dm,
  output logic [7:0]  temp_c,
  output int          ck_hi,
  output int          ck_lo,
  output logic        done,
  output int          n_fail,
  output int          n_checks,
  output int          n_reads,
  output int          n_writes,
  output int          n_refs,
  output int          n_pds,
  output int          n_srs,
  output int          n_beats,
  output int          n_neg_done,
  output int          rd_bad,
  output int          rd_pend,
  output int          rd_checked
);
`include "lpddr2_params.svh"
  localparam int W = P_DQ_BITS;
  localparam int LANES = P_LANES;
  localparam int BYTES = P_DQ_BITS / 8;
  localparam int NB = P_NVM ? (P_RB8 ? 8 : 4) : P_BANKS;
  localparam int BOOT_PS = 20000;
  localparam logic [31:0] WMASK = (W == 32) ? 32'hFFFFFFFF : ((32'h1 << W) - 1);
  localparam int NRI = P_PARTIAL_ROWS ? 6 : 8;
  localparam int NCOLS = ((1 << P_COL_BITS) < 256) ? (1 << P_COL_BITS) : 256;
  localparam int ROWLO = P_NVM ? 12 : P_ROW_BITS - 3;

  // ------------------------------------------------------------------ the PHY (pins)
  logic n_cke = 0, n_cs = 1;
  logic [9:0] n_car = 10'h3ff, n_caf = 10'h000;
  logic wq_tgl = 0, rq_tgl = 0, rq_mrr = 0;
  longint wq_t0 = 0;
  int wq_bl = 0, rq_bl = 0;
  logic [32*16-1:0] wq_d = 0, rq_exp = 0, rq_msk = 0;
  logic [4*16-1:0] wq_m = 0;
  int tck = BOOT_PS;
  int phy_beats, phy_bad_first, phy_mrr_cnt;
  logic [7:0] phy_mrr_val;
  logic phy_mrr_unk;
  lpddr2_phy #(.LANES(LANES)) phy (
    .ck(ck), .tck(tck), .n_cke(n_cke), .n_cs(n_cs), .n_car(n_car), .n_caf(n_caf), .cke(cke), .cs_n(cs_n), .ca(ca),
    .wq_tgl(wq_tgl), .wq_t0(wq_t0), .wq_bl(wq_bl), .wq_d(wq_d), .wq_m(wq_m),
    .rq_tgl(rq_tgl), .rq_bl(rq_bl), .rq_mrr(rq_mrr), .rq_exp(rq_exp), .rq_msk(rq_msk),
    .rd_checked(rd_checked), .rd_bad(rd_bad), .rd_pend(rd_pend), .mrr_val(phy_mrr_val), .mrr_unk(phy_mrr_unk), .mrr_cnt(phy_mrr_cnt),
    .beats_total(phy_beats), .bad_first(phy_bad_first),
    .dq(dq[8*LANES-1:0]), .dqs_t(dqs_t[LANES-1:0]), .dqs_c(dqs_c[LANES-1:0]), .dm(dm[LANES-1:0]));
  assign n_beats = phy_beats;

  // ------------------------------------------------------------------ state
  int neg = NEG, ntxn = NTXN, tmask = -1, trace = TRACE, tdqss_pct = TDQSS_PCT;
  logic [63:0] rs = 64'h9e3779b97f4a7c15;
  int cyc = 0;
  int cur_rl = 3, cur_wl = 1, cur_bl = 4, cur_nwr = 3;
  bit neg_mode = 0;
  bit mr4_der = 0;                       // MR4 = 110 seen: the de-rated timings (JESD209-2F MR4 note 7) are in effect
  // timings in effect (nominal or MR4 de-rated)
  int v_trcd = P_TRCD, v_trppb = P_TRPPB, v_trpab = P_TRPAB, v_tras = P_TRAS, v_trc_pb = P_TRC_PB, v_trc_ab = P_TRC_AB, v_trrd = P_TRRD;
  int v_ru_dqsck = P_RU_DQSCK;
  int v_trcd_n = P_TRCD_NVM, v_trrd_n = P_TRRD_NVM, v_trc_n = P_TRC_NVM, v_tras_n = P_TRAS_NVM;

  // bank / row buffer trackers (cycle numbers: the cycle at which the device samples the command)
  int  b_act_c [0:NB-1];
  int  b_col_ok [0:NB-1];
  int  b_pre_ok [0:NB-1];
  int  b_pre_done [0:NB-1];
  int  b_rc_ok [0:NB-1];
  int  b_ref_ok [0:NB-1];
  int  b_rdy [0:NB-1];                    // NVM: earliest ACT after a read / write of this row buffer (RD_ACT, tWRA)
  int  b_preact_c [0:NB-1];
  bit  b_open [0:NB-1];
  int  b_ri [0:NB-1];
  longint b_nvaddr [0:NB-1];              // NVM: the row buffer's base address
  int  act_ring [0:3];
  int  act_n = 0;
  int  g_cmd_ok = 0;
  int  g_act_c = -1000000;
  int  g_col_c = -1000000, g_col_bl = 4;
  int  g_rd_c = -1000000, g_rd_bl = 4, g_wr_c = -1000000, g_wr_bl = 4;
  bit  g_wr_ap = 0;
  int  g_mrr_c = -1000000, g_mrw_c = -1000000, g_refpb_c = -1000000, g_zq_end = 0;
  int  rr_ctr = 0;                        // REFpb round-robin bank counter (reset by RESET, REFab and self refresh exit)
  bit  ref_since_sr = 1;
  int  next_ref = 0;
  int  sr_exit_c = -1000000;
  int  n_mrr_chk = 0;

  // scoreboard (SDRAM): 32-bit words, four-state, X until written; sdc = not retained (do not compare)
  logic [31:0] smem [0:NB*8*NCOLS-1];
  bit sdc [0:NB*8*NCOLS-1];
  logic [31:0] wd_buf [0:15];
  logic [3:0]  wm_buf [0:15];
  logic [31:0] exp_buf [0:15];
  logic [31:0] msk_buf [0:15];
  logic [31:0] uninit_word = 32'hxxxxxxxx;
  int n_mism_sb = 0;

  initial begin
    done = 0; n_fail = 0; n_checks = 0; n_reads = 0; n_writes = 0; n_refs = 0; n_pds = 0; n_srs = 0; n_neg_done = 0;
    temp_c = 8'd255;
    ck_hi = BOOT_PS - BOOT_PS / 2; ck_lo = BOOT_PS / 2;
    for (int b = 0; b < NB; b++) begin
      b_act_c[b] = -1000000; b_col_ok[b] = 0; b_pre_ok[b] = 0; b_pre_done[b] = 0; b_rc_ok[b] = 0; b_ref_ok[b] = 0; b_rdy[b] = 0;
      b_preact_c[b] = -1000000; b_open[b] = 0; b_ri[b] = 0; b_nvaddr[b] = 0;
    end
    for (int i = 0; i < 4; i++) act_ring[i] = -1000000;
  end

  // ------------------------------------------------------------------ small helpers
  function automatic int mx(input int a, input int b);
    return a > b ? a : b;
  endfunction
  function automatic int mn(input int a, input int b);
    return a < b ? a : b;
  endfunction
  function automatic int rnd();
    rs = rs ^ (rs << 13);
    rs = rs ^ (rs >> 7);
    rs = rs ^ (rs << 17);
    return int'(rs[62:32]);
  endfunction
  function automatic logic [31:0] rnd32();
    rs = rs ^ (rs << 13);
    rs = rs ^ (rs >> 7);
    rs = rs ^ (rs << 17);
    return rs[47:16];
  endfunction
  function automatic int cdiv(input longint a, input int b);
    return int'((a + b - 1) / b);
  endfunction

  task automatic say(input string s);
    $display("LPDDR2 CTRL [%0d] %s", cyc, s);
  endtask
  task automatic chk(input bit ok, input string what);
    n_checks = n_checks + 1;
    if (!ok) begin
      n_fail = n_fail + 1;
      if (n_fail <= 40) $display("LPDDR2 CTRL FAIL [cyc %0d t=%0t]: %s", cyc, $time, what);
    end
  endtask

  // ------------------------------------------------------------------ slots and commands
  task automatic slot();
    @(posedge ck);
    cyc = cyc + 1;
    if (cyc > MAXCYC) begin
      $display("LPDDR2 CTRL TIMEOUT: MAXCYC %0d clocks", MAXCYC);
      n_fail = n_fail + 1;
      $finish;
    end
  endtask

  task automatic idle(input int n);
    repeat (n) slot();
  endtask

  // idle until the next command emitted will be sampled at cycle `x`
  task automatic at(input int x);
    while (cyc + 1 < x) slot();
  endtask

  // one command: CS_n low for one slot, CA rising / falling words (Table 60), then CS_n high again
  task automatic emit(input logic [19:0] w);
    n_cs = 0; n_car = w[9:0]; n_caf = w[19:10];
    slot();
    n_cs = 1; n_car = 10'h3ff; n_caf = 10'h000;
  endtask

  // Table 60 encodings: bit i of a word is CAi
  function automatic logic [19:0] e_mrw(input int ma, input int op);
    logic [9:0] r, f;
    r = {ma[5:0], 4'b0000};
    f = {op[7:0], ma[7:6]};
    return {f, r};
  endfunction
  function automatic logic [19:0] e_mrr(input int ma);
    logic [9:0] r, f;
    r = {ma[5:0], 4'b1000};
    f = {8'h00, ma[7:6]};
    return {f, r};
  endfunction
  // SDRAM: CA2..CA6 = R8..R12, BA at CA7..CA9; falling: CA0..CA7 = R0..R7, CA8 = R13, CA9 = R14
  function automatic logic [19:0] e_act(input int ba, input int row);
    logic [9:0] r, f;
    r = {ba[2:0], row[12:8], 2'b10};
    f = {row[14:13], row[7:0]};
    return {f, r};
  endfunction
  // NVM: the row is a[19:5]: R8..R12 = a15..a19 (lower[14:10]), R13 / R14 = a13 / a14 (lower[9:8]), R0..R7 = a5..a12
  function automatic logic [19:0] e_act_nvm(input int ba, input int lower);
    logic [9:0] r, f;
    r = {ba[2:0], lower[14:10], 2'b10};
    f = {lower[9:8], lower[7:0]};
    return {f, r};
  endfunction
  // CA5 = C1, CA6 = C2; falling: CA0 = AP, CA1..CA9 = C3..C11
  function automatic logic [19:0] e_wr(input int ba, input int col, input bit ap);
    logic [9:0] r, f;
    r = {ba[2:0], col[2:1], 5'b00001};
    f = {col[11:3], ap};
    return {f, r};
  endfunction
  function automatic logic [19:0] e_rd(input int ba, input int col, input bit ap);
    logic [9:0] r, f;
    r = {ba[2:0], col[2:1], 5'b00101};
    f = {col[11:3], ap};
    return {f, r};
  endfunction
  function automatic logic [19:0] e_pre(input int ba, input bit all);
    logic [9:0] r;
    r = {ba[2:0], 2'b00, all, 4'b1011};
    return {10'h000, r};
  endfunction
  // NVM Preactive: CA4..CA6 = a30..a32, falling CA0..CA9 = a20..a29
  function automatic logic [19:0] e_preact(input int ba, input int upper);
    logic [9:0] r, f;
    r = {ba[2:0], upper[12:10], 4'b1011};
    f = upper[9:0];
    return {f, r};
  endfunction

  // ------------------------------------------------------------------ PHY queues
  task automatic phy_wr(input longint t0, input int bl);
    wq_t0 = t0;
    wq_bl = bl;
    wq_d = 0;
    wq_m = 0;
    for (int j = 0; j < bl; j++) begin
      wq_d[32 * j +: 32] = wd_buf[j];
      wq_m[4 * j +: 4] = wm_buf[j];
    end
    #1;                                    // the payload reaches the PHY before the toggle that announces it
    wq_tgl = ~wq_tgl;
  endtask
  task automatic phy_rd(input int bl, input bit mrr);
    rq_bl = bl;
    rq_mrr = mrr;
    rq_exp = 0;
    rq_msk = 0;
    for (int j = 0; j < bl; j++) begin
      rq_exp[32 * j +: 32] = exp_buf[j];
      rq_msk[32 * j +: 32] = msk_buf[j];
    end
    #1;
    rq_tgl = ~rq_tgl;
  endtask
  task automatic ignore_buf();
    for (int j = 0; j < 16; j++) begin exp_buf[j] = 0; msk_buf[j] = 0; end
  endtask

  // ------------------------------------------------------------------ raw commands (no waiting; the trackers follow what was issued)
  int ic;                                 // the cycle the last command was sampled at

  function automatic int rd_off(input int bl);       // read to precharge (Tables 51 / 52)
    if (P_KIND == 2) return bl / 2 + P_TRTP - 1;
    return bl / 2 + mx(2, P_TRTP) - 2;
  endfunction

  task automatic act_note(input int b);
    act_ring[act_n % 4] = ic;
    act_n = act_n + 1;
    g_act_c = ic;
  endtask

  task automatic x_mrw(input int ma, input int op);
    emit(e_mrw(ma, op));
    ic = cyc;
    g_mrw_c = ic;
    g_cmd_ok = mx(g_cmd_ok, ic + P_TMRW);
  endtask

  task automatic x_mrr(input int ma);
    emit(e_mrr(ma));
    ic = cyc;
    g_mrr_c = ic;
    g_cmd_ok = mx(g_cmd_ok, ic + P_TMRR);
  endtask

  task automatic x_act(input int b, input int row);
    emit(e_act(b, row));
    ic = cyc;
    b_open[b] = 1; b_act_c[b] = ic; b_col_ok[b] = ic + v_trcd; b_pre_ok[b] = ic + v_tras;
    act_note(b);
  endtask

  task automatic x_pre(input int b);
    emit(e_pre(b, 0));
    ic = cyc;
    b_open[b] = 0;
    b_pre_done[b] = ic + v_trppb;
    b_rc_ok[b] = b_act_c[b] + v_trc_pb;
  endtask

  task automatic x_prea();
    emit(e_pre(0, 1));
    ic = cyc;
    for (int b = 0; b < NB; b++) begin
      b_open[b] = 0;
      b_pre_done[b] = mx(b_pre_done[b], ic + v_trpab);
      b_rc_ok[b] = mx(b_rc_ok[b], b_act_c[b] + v_trc_ab);
    end
  endtask

  task automatic x_refab();
    emit({10'h000, 10'h00c});
    ic = cyc;
    g_cmd_ok = mx(g_cmd_ok, ic + P_TRFCAB);
    rr_ctr = 0;
    ref_since_sr = 1;
    n_refs = n_refs + 1;
  endtask

  task automatic x_refpb();
    emit({10'h000, 10'h004});
    ic = cyc;
    b_ref_ok[rr_ctr] = ic + P_TRFCPB;
    g_refpb_c = ic;
    act_note(rr_ctr);
    rr_ctr = (rr_ctr + 1) % 8;
    if (rr_ctr == 0) ref_since_sr = 1;
    n_refs = n_refs + 1;
  endtask

  task automatic x_bst();
    emit({10'h000, 10'h003});
    ic = cyc;
  endtask

  // a read command: the caller has filled exp_buf / msk_buf for the `bl` beats expected
  task automatic x_rd(input int b, input int col, input bit ap, input int bl, input int nbeats);
    emit(e_rd(b, col, ap));
    ic = cyc;
    g_col_c = ic; g_col_bl = bl; g_rd_c = ic; g_rd_bl = bl;
    if (trace > 1) $display("LPDDR2 CTRL RD c%0d t=%0t b%0d col%0d ap%0d bl%0d n%0d exp0=%h msk0=%h", ic, $time, b, col, ap, bl, nbeats, exp_buf[0], msk_buf[0]);
    phy_rd(nbeats, 0);
    n_reads = n_reads + 1;
    if (!P_NVM) begin
      b_pre_ok[b] = mx(b_pre_ok[b], ic + rd_off(bl));
      if (ap) begin
        b_open[b] = 0;
        // auto precharge waits for tRAS(min) of the activate (Tables 51 / 52)
        b_pre_done[b] = mx(ic + rd_off(bl), b_act_c[b] + v_tras) + v_trppb;
        b_rc_ok[b] = b_act_c[b] + v_trc_pb;
      end
    end else begin
      b_rdy[b] = mx(b_rdy[b], ic + bl / 2);
    end
  endtask

  // a write command: the caller has filled wd_buf / wm_buf for the `bl` beats
  task automatic x_wr(input int b, input int col, input bit ap, input int bl, input int nbeats);
    longint t0;
    emit(e_wr(b, col, ap));
    ic = cyc;
    t0 = longint'($time) + longint'(cur_wl) * tck + (longint'(tck) * tdqss_pct) / 100;
    g_col_c = ic; g_col_bl = bl; g_wr_c = ic; g_wr_bl = bl; g_wr_ap = ap;
    if (trace > 1) $display("LPDDR2 CTRL WR c%0d t=%0t b%0d col%0d ap%0d bl%0d n%0d d0=%h m0=%h t0=%0d", ic, $time, b, col, ap, bl, nbeats, wd_buf[0], wm_buf[0], t0);
    phy_wr(t0, nbeats);
    n_writes = n_writes + 1;
    if (!P_NVM) begin
      b_pre_ok[b] = mx(b_pre_ok[b], ic + cur_wl + bl / 2 + P_TWR + 1);
      if (ap) begin
        b_open[b] = 0;
        b_pre_done[b] = mx(ic + cur_wl + bl / 2 + P_TWR + 1, b_act_c[b] + v_tras) + v_trppb;
        b_rc_ok[b] = b_act_c[b] + v_trc_pb;
      end
    end else begin
      b_rdy[b] = mx(b_rdy[b], ic + cur_wl + bl / 2 + 1 + P_TWRA);
    end
  endtask

  // NVM
  task automatic x_preact(input int b, input int upper);
    emit(e_preact(b, upper));
    ic = cyc;
    b_open[b] = 0;
    b_preact_c[b] = ic;
  endtask
  task automatic x_act_nvm(input int b, input int lower);
    emit(e_act_nvm(b, lower));
    ic = cyc;
    b_open[b] = 1; b_act_c[b] = ic; b_col_ok[b] = ic + v_trcd_n; b_pre_ok[b] = ic + v_tras_n; b_rdy[b] = 0;
    g_act_c = ic;
  endtask

  // ------------------------------------------------------------------ scheduling: the earliest cycle each command may be sampled at
  function automatic int e_col(input bit is_wr, input int b);
    int e;
    e = mx(g_cmd_ok, b_col_ok[b]);
    e = mx(e, g_col_c + mx(P_TCCD, g_col_bl / 2));
    if (!is_wr) e = mx(e, g_wr_c + cur_wl + g_wr_bl / 2 + P_TWTR + 1);
    else e = mx(e, g_rd_c + cur_rl + g_rd_bl / 2 + v_ru_dqsck + 1 - cur_wl);
    if (is_wr) e = mx(e, g_mrr_c + cur_rl + v_ru_dqsck + 3 - cur_wl);
    return e;
  endfunction

  function automatic int e_act_t(input int b);
    int e;
    e = mx(g_cmd_ok, mx(b_pre_done[b], mx(b_rc_ok[b], b_ref_ok[b])));
    e = mx(e, g_act_c + v_trrd);
    if (NB == 8 && !P_NVM && act_n >= 4) e = mx(e, act_ring[act_n % 4] + P_TFAW);
    return e;
  endfunction

  function automatic int e_pre_t(input int b);
    return mx(g_cmd_ok, b_pre_ok[b]);
  endfunction

  // the data of the last read / write has crossed the bus (plus a clock), for commands that need a quiet device (MRW, REFab, ZQ, entries)
  function automatic int data_quiet();
    return mx(g_rd_c + cur_rl + v_ru_dqsck + g_rd_bl / 2 + 3, g_wr_c + cur_wl + g_wr_bl / 2 + mx(P_TWR, P_TWTR + 1) + 3);
  endfunction

  task automatic c_act(input int b, input int ri);
    at(e_act_t(b));
    x_act(b, row_of(b, ri));
    b_ri[b] = ri;
  endtask
  task automatic c_pre(input int b);
    at(e_pre_t(b));
    x_pre(b);
  endtask
  task automatic c_prea();
    int e;
    e = g_cmd_ok;
    // a bank still closing by auto precharge is part of the command too (Tables 51 / 52 note 2: nothing inside its minimum delay)
    for (int b = 0; b < NB; b++) if (b_open[b] || b_pre_done[b] > cyc) e = mx(e, b_pre_ok[b]);
    at(e);
    x_prea();
  endtask

  // all banks precharged (and the precharge finished), no data in flight, no command still busy
  task automatic quiesce();
    int e;
    bit any;
    any = 0;
    for (int b = 0; b < NB; b++) if (b_open[b]) any = 1;
    if (any && !P_NVM) c_prea();       // LPDDR2-N has no precharge: open row buffers stay open
    e = mx(g_cmd_ok, data_quiet());
    for (int b = 0; b < NB; b++) e = mx(e, b_pre_done[b]);
    e = mx(e, g_refpb_c + P_TRFCPB);
    at(e);
  endtask

  // ------------------------------------------------------------------ address mapping and the scoreboard
  function automatic int row_of(input int b, input int ri);
    return (ri << ROWLO) | ((b * 53 + 17 + ri * 7) & ((1 << ROWLO) - 1));
  endfunction
  function automatic int skey(input int b, input int ri, input int col);
    return (b * 8 + ri) * NCOLS + col;
  endfunction

  // expected data of a read burst of `bl` beats at (bank, row index, column): from the scoreboard
  task automatic exp_from_sb(input int b, input int ri, input int col, input int bl);
    for (int j = 0; j < bl; j++) begin
      exp_buf[j] = smem[skey(b, ri, col + j)];
      msk_buf[j] = sdc[skey(b, ri, col + j)] ? 32'h0 : WMASK;
    end
    for (int j = bl; j < 16; j++) begin exp_buf[j] = 0; msk_buf[j] = 0; end
  endtask

  // write data of `bl` beats: random words, random DM (when dm_on) per byte lane
  task automatic gen_wdata(input int bl, input bit dm_on);
    for (int j = 0; j < bl; j++) begin
      wd_buf[j] = rnd32() & WMASK;
      wm_buf[j] = 0;
      if (dm_on) begin
        for (int l = 0; l < LANES; l++) if ((rnd() % 4) == 0) wm_buf[j][l] = 1;
      end
    end
    for (int j = bl; j < 16; j++) begin wd_buf[j] = 0; wm_buf[j] = 0; end
  endtask
  // the scoreboard sees the write: unmasked bytes replace, masked bytes keep their (possibly unknown) value
  task automatic sb_write(input int b, input int ri, input int col, input int bl);
    for (int j = 0; j < bl; j++) begin
      for (int l = 0; l < LANES; l++) begin
        if (!wm_buf[j][l]) smem[skey(b, ri, col + j)][8 * l +: 8] = wd_buf[j][8 * l +: 8];
      end
      if (wm_buf[j] == 0) sdc[skey(b, ri, col + j)] = 0;
    end
  endtask

  // one data transfer on an open row of bank b (SDRAM), blocking until issued
  task automatic xfer(input bit is_wr, input int b, input int col, input bit ap, input int bl, input bit dm_on, input int bst_k);
    int e, pre_prev, eff;
    e = e_col(is_wr, b);
    at(e);
    pre_prev = b_pre_ok[b];
    eff = bl;
    if (is_wr) begin
      if (bst_k > 0) eff = 2 * bst_k;
      gen_wdata(eff, dm_on && P_KIND != 0);
      sb_write(b, b_ri[b], col, eff);
      x_wr(b, col, ap, bl, eff);    // with BST only `eff` beats of data are driven (5.6)
    end else begin
      eff = (bst_k > 0) ? 2 * bst_k : bl;
      exp_from_sb(b, b_ri[b], col, eff);
      x_rd(b, col, ap, bl, eff);
    end
    if (bst_k > 0) begin
      // BST on an even clock inside the burst (S4 / NVM) after the command
      at(ic + bst_k);
      x_bst();
      g_col_bl = eff;
      if (is_wr) begin
        g_wr_bl = eff;
        b_pre_ok[b] = mx(pre_prev, ic + cur_wl + P_TWR + 1);
      end else begin
        g_rd_bl = eff;
        b_pre_ok[b] = mx(pre_prev, ic + 1);
      end
    end
  endtask

  // ------------------------------------------------------------------ mode registers
  task automatic c_mrw(input int ma, input int op);
    quiesce();
    at(g_cmd_ok);
    x_mrw(ma, op);
  endtask

  // MRR with the value returned in the arguments (the data comes back RL + tDQSCK later)
  task automatic mrr(input int ma, output logic [7:0] v, output bit unk);
    int c0, w, e;
    quiesce();
    e = mx(g_cmd_ok, g_rd_c + g_rd_bl / 2);
    e = mx(e, g_wr_c + cur_wl + 1 + g_wr_bl / 2 + P_TWTR);
    at(e);
    c0 = phy_mrr_cnt;
    ignore_buf();
    x_mrr(ma);
    phy_rd(4, 1);
    w = 0;
    while (phy_mrr_cnt == c0 && w < 400) begin slot(); w = w + 1; end
    chk(phy_mrr_cnt != c0, $sformatf("MRR MR%0d: no data", ma));
    v = phy_mrr_val;
    unk = phy_mrr_unk;
    n_mrr_chk = n_mrr_chk + 1;
  endtask

  // MRR of a DQ calibration register (MR32 pattern A, MR40 pattern B): DQ[0], DQ[8], DQ[16], DQ[24] carry the pattern (5.12.2)
  task automatic mrr_dqcal(input int ma, input logic [3:0] pat);
    int c0, w, e;
    quiesce();
    e = mx(g_cmd_ok, g_rd_c + g_rd_bl / 2);
    at(e);
    c0 = rd_checked;
    for (int j = 0; j < 16; j++) begin exp_buf[j] = 0; msk_buf[j] = 0; end
    for (int j = 0; j < 4; j++) begin
      for (int l = 0; l < LANES; l++) begin
        exp_buf[j][8 * l] = pat[j];
        msk_buf[j][8 * l] = 1'b1;
      end
    end
    x_mrr(ma);
    phy_rd(4, 0);
    w = 0;
    while (rd_checked == c0 && w < 400) begin slot(); w = w + 1; end
    chk(rd_checked != c0, $sformatf("MRR MR%0d: no data", ma));
  endtask

  // ------------------------------------------------------------------ power-up (3.4.1) and configuration
  task automatic boot_idle_ps(input longint ps);
    idle(cdiv(ps, BOOT_PS) + 2);
  endtask

  task automatic set_clock(input int period);
    tck = period;
    ck_hi = period - period / 2;
    ck_lo = period / 2;
  endtask

  // frequency change during CKE low (5.16): power-down entry, the clock changes, power-down exit
  task automatic clock_change(input int period);
    n_cke = 0;
    slot();
    idle(3);
    set_clock(period);
    idle(8);
    n_cke = 1;
    slot();
    g_cmd_ok = mx(g_cmd_ok, cyc + P_TXP + 1);
    at(g_cmd_ok);
  endtask

  logic [7:0] rv;
  bit rx;

  task automatic power_up();
    // CKE low, the boot clock runs (tINIT1, tINIT2)
    n_cke = 0;
    idle(30);
    power_up_from_cke_low();
  endtask

  // 3.4.1 from the first CKE high on (also the re-initialization after deep power-down: CKE low, the boot clock running)
  task automatic power_up_from_cke_low();
    int polls;
    // CKE high, NOPs for tINIT3
    n_cke = 1;
    slot();
    boot_idle_ps(P_TINIT3_PS);
    // MRW Reset (MR63), tINIT4 of NOPs
    emit(e_mrw(63, 0));
    ic = cyc;
    boot_idle_ps(P_TINIT4_PS);
    // Device Auto-Initialization: poll MR0.DAI (OP0) until it is 0 (S: <= tINIT5; N: vendor specific)
    polls = 0;
    rv = 8'h01;
    while (rv[0] !== 1'b0 && polls < 4000) begin
      ignore_buf();
      begin
        int c0, w;
        c0 = phy_mrr_cnt;
        x_mrr(0);
        phy_rd(4, 1);
        w = 0;
        while (phy_mrr_cnt == c0 && w < 60) begin slot(); w = w + 1; end
        rv = phy_mrr_val;
        if (phy_mrr_unk) rv = 8'h01;
      end
      polls = polls + 1;
      idle(2);
    end
    idle(12);                // the last MRR's data and recovery come back before CKE goes low (5.14)
    chk(rv[0] === 1'b0, "DAI never completed");
    if (trace > 0) say($sformatf("DAI complete after %0d polls at %0t", polls, $time));
    // clock change to the target period (CKE low, 5.16)
    clock_change(P_TCK_PS);
    g_cmd_ok = 0;
    // ZQ initialization (S4 / NVM; S2 ignores it)
    if (P_KIND != 2) begin
      x_mrw(10, 8'hff);
      g_cmd_ok = mx(g_cmd_ok, ic + P_TZQINIT);
      at(g_cmd_ok);
    end
    // MR1 (BL, nWR), MR2 (RL / WL), MR3 (drive strength)
    cur_bl = 4;
    x_mrw(1, P_MR1_BL4); at(g_cmd_ok);
    x_mrw(2, P_MR2); at(g_cmd_ok);
    cur_rl = P_RL; cur_wl = P_WL;
    x_mrw(3, P_MR3); at(g_cmd_ok);
    next_ref = cyc + P_TREFI;
  endtask

  task automatic set_bl(input int bl);
    logic [7:0] op;
    quiesce();
    op = (bl == 4) ? P_MR1_BL4 : (bl == 8) ? P_MR1_BL8 : P_MR1_BL16;
    x_mrw(1, op);
    at(g_cmd_ok);
    cur_bl = bl;
  endtask

  // MR0 / MR8 / MR4 / MR5-7 / DQ calibration checks (5.12, 3.5)
  task automatic mr_checks();
    logic [7:0] v;
    bit u;
    mrr(0, v, u);
    chk(!u && v[1] === P_NVM, $sformatf("MR0 = %02h: DI (OP1) %b expected %b", v, v[1], P_NVM));
    chk(!u && v[0] === 1'b0, "MR0.DAI not complete");
    if (P_KIND != 2) chk(!u && v[4:3] === 2'b11, $sformatf("MR0.RZQI = %b after ZQ initialization, expected 11", v[4:3]));
    chk(!u && v[2] === P_DNV, $sformatf("MR0.DNVI = %b expected %b", v[2], P_DNV));
    mrr(8, v, u);
    chk(!u && int'(v) == P_MR8, $sformatf("MR8 = %02h expected %02h (type, density, width)", v, P_MR8));
    mrr(5, v, u); chk(!u, "MR5 unknown");
    mrr(6, v, u); chk(!u, "MR6 unknown");
    mrr(7, v, u); chk(!u, "MR7 unknown");
    mrr(4, v, u);
    chk(!u, "MR4 unknown");
    mrr_dqcal(32, 4'b0101);    // pattern A: bit time 0..3 = 1 0 1 0
    mrr_dqcal(40, 4'b1100);    // pattern B: bit time 0..3 = 0 0 1 1
    // a read of a write-only register returns valid but undefined data: DQS toggles, the burst completes
    mrr(1, v, u);
  endtask

`include "lpddr2_ctrl_sdram.svh"
`include "lpddr2_ctrl_nvm.svh"
`include "lpddr2_ctrl_neg.svh"

  // ------------------------------------------------------------------ main
  initial begin
    int v;
    string s;
    if ($value$plusargs("NEG=%d", v)) neg = v;
    if ($value$plusargs("NTXN=%d", v)) ntxn = v;
    if ($value$plusargs("TESTMASK=%h", v)) tmask = v;
    if ($value$plusargs("TRACE=%d", v)) trace = v;
    if ($value$plusargs("SEED=%d", v)) rs = rs ^ (64'(v) * 64'h2545f4914f6cdd1d);
    if ($value$plusargs("TDQSS=%d", v)) tdqss_pct = v;
    if ($value$plusargs("LPDDR2_UNINIT=%s", s)) begin
      if (s == "zero" || s == "0") uninit_word = 32'h0;
    end
    for (int i = 0; i < NB * 8 * NCOLS; i++) begin smem[i] = uninit_word; sdc[i] = 0; end
    ignore_buf();
    power_up();
    if (neg != 0) begin
      neg_mode = 1;
      run_neg(neg);
      n_neg_done = 1;
      say($sformatf("NEG=%0d scenario complete", neg));
    end else begin
      mr_checks();
      if (P_NVM) nvm_tests();
      else sdram_tests();
      idle(200);
      // every queued read must have been checked
      begin
        int w;
        w = 0;
        while (rd_pend != 0 && w < 2000) begin slot(); w = w + 1; end
        chk(rd_pend == 0, $sformatf("%0d read expectations never completed", rd_pend));
      end
    end
    done = 1;
  end
endmodule
