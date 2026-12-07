// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Reference HBM4 controller + PHY for the E2E-HBM4 gate (docs/design/hbm4.md), written from JESD270-4A: one channel (two pseudo channels,
// 64 DQ), the timing numbers and register opcodes come from the generated include hbm4_params.svh (crates/hbm4-carc/src/bin/hbm4_params.rs).
//
//  * Time is kept in half clocks (hc): rising CK edges are even hc, one UI = a quarter clock = 2 ticks of `ui`. Commands are SCHEDULED: every
//    command task computes the earliest legal half clock from per-bank / per-pseudo-channel ready times (the same rules the device checks,
//    written here independently), reserves its row / column bus slots in a ring and returns; a staging process puts the slots on R / C one UI
//    after the previous CK edge (so tIS = tIH = 1 UI). Data is driven / captured per UI by the data engine from the burst queues.
//  * Power-up (section 4.1): RESET_n low, R / C at PDE / CNOP, CK starts, PDE held for tINIT3, PDX, tINIT5, mode registers, tMOD.
//  * Traffic: random reads and writes (BL8) to both pseudo channels, all banks, open page, auto precharge; refresh by REFab and by REFpb sets,
//    RFMpb when a bank's RAA count reaches RAAIMT, a hammer phase, power-down and self-refresh excursions.
//  * Scoreboard: every read beat is compared with the data written (`!==`: an X fails); metadata, DBIac, parity, SEV / AERR / DERR are checked.
//
// NEG (parameter, or +NEG=<n> at run time) selects a deliberate violation of exactly one rule by one clock (negative E2E; the shift is applied
// only where that rule's term is the binding one so that no other rule is touched):
//  1 tRCDRD  2 tRP  3 tRAS  4 tRRDL  5 tCCDL  6 tWTRL  7 tRFCab  8 tFAW  9 tWR  10 tRTP  11 tRFCpb  12 tRREFD  13 tXP  14 tRTW  15 RAAMMT
//  16 tPD  17 tXS  18 tMOD  19 tCCDS  20 tRCDWR  21 tCCDR  22 tRRDS  23 tMRD  24 tWTRS
`timescale 1fs/1fs
module hbm4_ref_ctrl #(
  parameter int NTXN = 2000,
  parameter int SEED = 1,
  parameter int NEG = 0,
  parameter int RESET_FS = 210000000,
  parameter longint INIT3_FS = 2000000,
  parameter int REF_MODE = 2,          // 0 REFab, 1 REFpb sets, 2 alternate
  parameter int PD_EVERY = 0,          // a power-down excursion every n refresh rounds (0 = none)
  parameter int SR_EVERY = 0,
  parameter int CAPAR = 1,
  parameter int WDBI = 0,
  parameter int RDBI = 0,
  parameter int WPAR = 0,
  parameter int RPAR = 0,
  parameter int MD = 0,
  parameter int HAMMER = 1,
  parameter int QDLY_FS = 0,
  parameter int MAXHC = 400000000
) (
  output logic        ck,
  output logic        reset_n,
  output logic [9:0]  r,
  output logic [7:0]  c,
  output logic        apar,
  output logic        arfu,
  output logic [63:0] dq_o,
  output logic [63:0] dq_oe,
  output logic [7:0]  dbi_o,
  output logic [7:0]  dbi_oe,
  output logic [3:0]  ecc_o,
  output logic [3:0]  ecc_oe,
  output logic [1:0]  dpar_o,
  output logic [1:0]  dpar_oe,
  output logic [1:0]  wdqs,
  input  wire  [63:0] dq_i,
  input  wire  [7:0]  dbi_i,
  input  wire  [3:0]  ecc_i,
  input  wire  [1:0]  dpar_i,
  input  wire  [3:0]  sev_i,
  input  wire         aerr_i,
  input  wire  [1:0]  derr_i,
  output logic        done,
  output int          n_reads,
  output int          n_writes,
  output int          n_refs,
  output int          n_rfm,
  output int          n_pd,
  output int          n_sr,
  output int          n_mism,
  output int          n_checks,
  output int          n_neg
);
`include "hbm4_params.svh"
  localparam int N = 8192;
  localparam int NB = 128;                   // bank state entries: pc * 64 + bank
  localparam int NROWS = 16;
  localparam longint DQD = P_WDQS2DQ_I_FS - P_UI_FS / 2;   // DQ trails WDQS by the receiver's internal delay (centre of the eye)
  localparam int T5 = (200000000 * 2 + P_TCK_FS - 1) / P_TCK_FS + 4;   // tINIT5 in hc
  localparam int RAAIMT = T_RAAIMT;

  // ------------------------------------------------------------------ clock and slot staging
  int ui;
  logic clk_en;
  int hc_now;
  logic [9:0] rq [0:N-1];
  logic [7:0] cq [0:N-1];
  logic       rqs [0:N-1];
  logic       cqs [0:N-1];
  logic       rocc [0:N-1];
  logic       cocc [0:N-1];
  int         pd_lo, pd_hi;                   // R holds PDE for hc in [pd_lo, pd_hi)
  logic       init_phase;

  initial begin
    ui = -1; clk_en = 0; ck = 0; hc_now = 0; pd_lo = 0; pd_hi = 0; init_phase = 1;
    for (int i = 0; i < N; i++) begin rqs[i] = 0; cqs[i] = 0; rocc[i] = 0; cocc[i] = 0; rq[i] = 10'h00f; cq[i] = 8'h07; end
  end

  always begin
    #(P_UI_FS);
    if (clk_en) begin
      ui = ui + 1;
      ck = ((ui % 4) < 2);
      hc_now = ui / 2;
    end
  end

  // the pins for the edge at tick ui + 1 are set at odd ticks (1 UI after the previous edge)
  always @(ui) begin : stage
    int hc, idx;
    logic [9:0] rv;
    logic [7:0] cv;
    if (ui >= 0 && (ui % 2) == 1) begin
      hc = (ui + 1) / 2;
      idx = hc % N;
      if (rqs[idx]) rv = rq[idx];
      else if (init_phase || (hc >= pd_lo && hc < pd_hi)) rv = 10'h00a;
      else rv = 10'h00f;
      cv = cqs[idx] ? cq[idx] : 8'h07;
      rqs[idx] = 0; cqs[idx] = 0; rocc[idx] = 0; cocc[idx] = 0;
      r <= rv;
      c <= cv;
      apar <= ^{rv, cv, 1'b0};
      arfu <= 1'b0;
    end
  end

  // ------------------------------------------------------------------ scheduler state (half clocks)
  longint rs;                                 // random state
  int floor_hc;                               // no command before this
  int last_col;                               // hc of the latest column command
  int b_act [0:NB-1];
  int b_idle [0:NB-1];
  logic b_wra [0:NB-1];   // the bank was closed by a WRITE with auto precharge (its ACT limit is tDAL, not tRP)
  int b_lastrd [0:NB-1];
  int b_wrend [0:NB-1];
  int b_refend [0:NB-1];
  logic b_open [0:NB-1];
  int b_row [0:NB-1];
  int raa [0:NB-1];
  int p_last_bg [0:1][0:15];
  int p_last_any [0:1];
  int p_hist [0:1][0:3];
  int p_last_rd [0:1];
  int p_last_rd_b [0:1];
  int p_last_wr [0:1];
  int p_last_wr_b [0:1];
  int p_last_pre [0:1];
  int p_refab_end [0:1];
  int p_last_refpb [0:1];
  int p_last_refpb_b [0:1];
  int p_set_end [0:1];
  int p_set_cnt [0:1][0:3];
  int p_last_cmd [0:1];
  int p_barrier [0:1];
  int last_mrs;
  int tm [0:15];
  int ntm;
  int ref_due;
  int ref_round;
  int neg;
  int ntxn;
  int trace;
  int floor_mrs;

  function automatic int mx(input int a, input int b); return a > b ? a : b; endfunction
  function automatic int even(input int x); return (x + 1) & ~1; endfunction
  function automatic int rnd(input int n);
    rs = rs * 6364136223846793005 + 1442695040888963407;
    return int'((rs >>> 33) & 64'h7fffffff) % n;
  endfunction

  // t = max of the terms tm[0..ntm-1]; with NEG == id the term `k` is one clock short when it alone binds
  function automatic int tmax();
    int t;
    t = 0;
    for (int i = 0; i < ntm; i++) if (tm[i] > t) t = tm[i];
    return t;
  endfunction
  function automatic int tmax_excl(input int k);
    int t;
    t = 0;
    for (int i = 0; i < ntm; i++) if (i != k && tm[i] > t) t = tm[i];
    return t;
  endfunction
  task automatic neg_apply(input int id, input int k, inout int t);
    int tn;
    if (neg == id) begin
      tn = mx(tmax_excl(k), tm[k] - 2);
      if (even(tn) < even(t)) begin t = tn; n_neg = n_neg + 1; end
    end
  endtask

  function automatic int bi(input int pc, input int b); return pc * 64 + b; endfunction
  function automatic int bgof(input int b); return b / 8; endfunction

  task automatic await_slot(input int t);
    while (hc_now < t - 2000) @(ui);
  endtask

  task automatic row_alloc(inout int t, input int span);   // span 1: slot t; 3: slots t-2 .. t (ACT); 2: t, t+1 (PDE/SRE)
    int ok;
    t = even(mx(t, hc_now + 8));
    ok = 0;
    while (!ok) begin
      ok = 1;
      if (span == 1 && rocc[t % N]) ok = 0;
      if (span == 3 && (rocc[(t - 2) % N] || rocc[(t - 1) % N] || rocc[t % N])) ok = 0;
      if (span == 2 && (rocc[t % N] || rocc[(t + 1) % N])) ok = 0;
      if (!ok) t = t + 2;
    end
    await_slot(t);
  endtask
  task automatic col_alloc(inout int t);
    t = even(mx(t, hc_now + 8));
    while (cocc[t % N] || cocc[(t + 1) % N]) t = t + 2;
    await_slot(t);
  endtask
  task automatic put_row(input int t, input logic [9:0] v);
    rq[t % N] = v; rqs[t % N] = 1; rocc[t % N] = 1;
  endtask
  task automatic put_col(input int t, input logic [7:0] a, input logic [7:0] b);
    cq[t % N] = a; cq[(t + 1) % N] = b; cqs[t % N] = 1; cqs[(t + 1) % N] = 1; cocc[t % N] = 1; cocc[(t + 1) % N] = 1;
  endtask
  // ------------------------------------------------------------------ data queues
  localparam int NQ = 256;
  int  wq_n0 [0:NQ-1];
  int  wq_pc [0:NQ-1];
  logic [271:0] wq_d [0:NQ-1];
  logic wq_v [0:NQ-1];
  int  rq_t0 [0:NQ-1];
  int  rq_pc [0:NQ-1];
  logic [271:0] rq_d [0:NQ-1];
  logic rq_v [0:NQ-1];
  int  wq_i, rq_i;
  logic [31:0] prev_dq [0:1];
  logic [3:0]  prev_dbi [0:1];

  // ------------------------------------------------------------------ scoreboard
  logic [271:0] sb [0:2 * 64 * NROWS * 32 - 1];
  logic         sbv [0:2 * 64 * NROWS * 32 - 1];
  function automatic int sbi(input int pc, input int b, input int rowi, input int col);
    return ((pc * 64 + b) * NROWS + rowi) * 32 + col;
  endfunction
  function automatic int row_of(input int rowi); return 3 + 701 * rowi; endfunction

  // ------------------------------------------------------------------ commands
  task automatic do_act(input int pc, input int b, input int rowi);
    int t, k, row;
    row = row_of(rowi);
    ntm = 0;
    tm[0] = mx(floor_hc, p_barrier[pc] + 2);
    tm[1] = b_idle[bi(pc, b)];
    tm[2] = b_act[bi(pc, b)] + T_TRC;
    tm[3] = p_last_bg[pc][bgof(b)] + T_TRRDL;
    tm[4] = p_last_any[pc] + T_TRRDS;
    tm[5] = p_hist[pc][0] + T_TFAW;
    tm[6] = p_refab_end[pc];
    tm[7] = b_refend[bi(pc, b)];
    tm[8] = (p_last_refpb_b[pc] != b) ? p_last_refpb[pc] + T_TRREFD : 0;
    ntm = 9;
    t = tmax();
    if (b_wra[bi(pc, b)]) neg_apply(25, 1, t); else neg_apply(2, 1, t);
    neg_apply(4, 3, t); neg_apply(22, 4, t); neg_apply(8, 5, t); neg_apply(7, 6, t); neg_apply(11, 7, t); neg_apply(12, 8, t);
    t = even(t);
    row_alloc(t, 3);
    // R1 = [L,H,H,PC,SID0,SID1,BA0..BA3]: bit0 = L, bit1 = H, bit2 = H, bit3 = PC, bit4 = SID0, bit5 = SID1, bits 9:6 = BA
    put_row(t - 2, {b[3:0], b[5], b[4], pc[0] ? 1'b1 : 1'b0, 3'b110});
    put_row(t - 1, {1'b0, 1'b0, row[13:8], 2'b11});
    put_row(t, {row[7:0], 2'b11});
    if (trace) $display("C ACT  hc=%0d pc%0d b%0d row%0d", t, pc, b, row);
    b_act[bi(pc, b)] = t; b_open[bi(pc, b)] = 1; b_row[bi(pc, b)] = rowi; raa[bi(pc, b)] = raa[bi(pc, b)] + 1;
    p_last_bg[pc][bgof(b)] = t; p_last_any[pc] = t; p_last_cmd[pc] = mx(p_last_cmd[pc], t);
    p_hist[pc][0] = p_hist[pc][1]; p_hist[pc][1] = p_hist[pc][2]; p_hist[pc][2] = p_hist[pc][3]; p_hist[pc][3] = t;
  endtask

  // PRE of one bank (explicit)
  task automatic do_pre(input int pc, input int b);
    int t;
    ntm = 0;
    tm[0] = mx(floor_hc, p_barrier[pc] + 2);
    tm[1] = b_act[bi(pc, b)] + T_TRAS;
    tm[2] = b_lastrd[bi(pc, b)] + T_TRTP;
    tm[3] = b_wrend[bi(pc, b)] + T_TWR;
    tm[4] = p_last_pre[pc] + T_TPPD;
    ntm = 5;
    t = tmax();
    neg_apply(3, 1, t); neg_apply(10, 2, t); neg_apply(9, 3, t);
    t = even(t);
    row_alloc(t, 1);
    if (trace) $display("C PRE  hc=%0d pc%0d b%0d", t, pc, b);
    put_row(t, {b[3:0], b[5], b[4], pc[0] ? 1'b1 : 1'b0, 3'b001});
    b_open[bi(pc, b)] = 0;
    b_idle[bi(pc, b)] = even(t + T_TRP); b_wra[bi(pc, b)] = 0;
    p_last_pre[pc] = t; p_last_cmd[pc] = mx(p_last_cmd[pc], t);
  endtask

  task automatic do_preab(input int pc);
    int t, any;
    ntm = 0;
    tm[0] = mx(floor_hc, p_last_cmd[pc] + 2);
    tm[1] = p_last_pre[pc] + T_TPPD;
    ntm = 2;
    for (int b = 0; b < P_BANKS; b++) if (b_open[bi(pc, b)]) begin
      tm[ntm] = b_act[bi(pc, b)] + T_TRAS; ntm = ntm + 1;
      tm[ntm] = b_lastrd[bi(pc, b)] + T_TRTP; ntm = ntm + 1;
      tm[ntm] = b_wrend[bi(pc, b)] + T_TWR; ntm = ntm + 1;
      if (ntm > 12) begin t = tmax(); ntm = 1; tm[0] = t; end
    end
    t = even(tmax());
    row_alloc(t, 1);
    // PREab: R = [H,L,H,PC,...]
    put_row(t, {6'd0, pc[0] ? 1'b1 : 1'b0, 3'b101});
    any = 0;
    for (int b = 0; b < P_BANKS; b++) if (b_open[bi(pc, b)]) begin
      b_open[bi(pc, b)] = 0; b_idle[bi(pc, b)] = even(t + T_TRP); b_wra[bi(pc, b)] = 0;
    end
    p_last_pre[pc] = t; p_barrier[pc] = t; p_last_cmd[pc] = mx(p_last_cmd[pc], t);
  endtask

  task automatic close_bank_ap(input int pc, input int b, input int t, input logic is_wr);
    int pre;
    pre = is_wr ? t + 2 * (P_WL + 2 + MR3) : t + 2 * MR5;
    pre = even(mx(pre, b_act[bi(pc, b)] + 2 * MR4));
    b_open[bi(pc, b)] = 0;
    b_idle[bi(pc, b)] = even(pre + T_TRP); b_wra[bi(pc, b)] = is_wr;
  endtask

  // one column command; returns t
  task automatic do_col(input int pc, input int b, input int rowi, input int col, input logic is_wr, input logic ap, input logic [271:0] data);
    int t, bg, sid;
    bg = bgof(b); sid = b / 16;
    ntm = 0;
    tm[0] = mx(floor_hc, p_barrier[pc] + 2);
    tm[1] = b_act[bi(pc, b)] + (is_wr ? T_TRCDWR : T_TRCDRD);
    tm[2] = last_col + 2;
    if (!is_wr) begin
      // RD after RD
      if (p_last_rd[pc] > 0) tm[3] = p_last_rd[pc] + ((bgof(p_last_rd_b[pc]) == bg) ? T_TCCDL : ((p_last_rd_b[pc] / 16 != sid) ? T_TCCDR : T_TCCDS)); else tm[3] = 0;
      // RD after WR: WL + 2 + tWTR
      if (p_last_wr[pc] > 0) tm[4] = p_last_wr[pc] + 2 * (P_WL + 2) + ((bgof(p_last_wr_b[pc]) == bg) ? T_TWTRL : T_TWTRS); else tm[4] = 0;
      tm[5] = 0;
    end else begin
      if (p_last_wr[pc] > 0) tm[3] = p_last_wr[pc] + ((bgof(p_last_wr_b[pc]) == bg) ? T_TCCDL : T_TCCDS); else tm[3] = 0;
      if (p_last_rd[pc] > 0) tm[4] = p_last_rd[pc] + T_TRTW; else tm[4] = 0;
      tm[5] = 0;
    end
    ntm = 6;
    t = tmax();
    if (!is_wr) neg_apply(1, 1, t); else neg_apply(20, 1, t);
    if (!is_wr) begin
      if (p_last_rd[pc] > 0) begin
        if (bgof(p_last_rd_b[pc]) == bg) neg_apply(5, 3, t);
        else if (p_last_rd_b[pc] / 16 != sid) neg_apply(21, 3, t);
        else neg_apply(19, 3, t);
      end
      if (p_last_wr[pc] > 0) begin
        if (bgof(p_last_wr_b[pc]) == bg) neg_apply(6, 4, t); else neg_apply(24, 4, t);
      end
    end else begin
      if (p_last_wr[pc] > 0 && bgof(p_last_wr_b[pc]) == bg) neg_apply(5, 3, t);
      if (p_last_rd[pc] > 0) neg_apply(14, 4, t);
    end
    t = even(t);
    col_alloc(t);
    // C: [H,L,H/L,AP,PC,SID0,SID1,BA0] / [BA1,BA2,BA3,CA0..CA4]
    put_col(t, {b[0], b[5], b[4], pc[0] ? 1'b1 : 1'b0, ap, is_wr ? 1'b0 : 1'b1, 1'b0, 1'b1}, {col[4:0], b[3:1]});
    last_col = t; p_last_cmd[pc] = mx(p_last_cmd[pc], t + 2);
    if (trace) $display("C %s hc=%0d pc%0d b%0d col%0d ap%0d", is_wr ? "WR " : "RD ", t, pc, b, col, ap);
    if (is_wr) begin
      p_last_wr[pc] = t; p_last_wr_b[pc] = b; b_wrend[bi(pc, b)] = t + 2 * (P_WL + 2);
      wq_n0[wq_i % NQ] = 2 * t + 4 * P_WL; wq_pc[wq_i % NQ] = pc; wq_d[wq_i % NQ] = data; wq_v[wq_i % NQ] = 1; wq_i = wq_i + 1;
      n_writes = n_writes + 1;
    end else begin
      p_last_rd[pc] = t; p_last_rd_b[pc] = b; b_lastrd[bi(pc, b)] = t;
      rq_t0[rq_i % NQ] = 2 * t + 4 * P_RL; rq_pc[rq_i % NQ] = pc; rq_d[rq_i % NQ] = data; rq_v[rq_i % NQ] = 1; rq_i = rq_i + 1;
      n_reads = n_reads + 1;
    end
    if (ap) close_bank_ap(pc, b, t, is_wr);
  endtask

  task automatic do_refab(input int pc);
    int t;
    ntm = 0;
    tm[0] = mx(floor_hc, p_last_cmd[pc] + 2); tm[1] = p_refab_end[pc]; tm[2] = p_last_refpb[pc] + T_TRFCPB; ntm = 3;
    for (int b = 0; b < P_BANKS; b++) begin
      tm[ntm] = b_idle[bi(pc, b)]; ntm = ntm + 1;
      tm[ntm] = b_act[bi(pc, b)] + T_TRC; ntm = ntm + 1;
      tm[ntm] = b_refend[bi(pc, b)]; ntm = ntm + 1;
      if (ntm > 12) begin
        t = tmax(); ntm = 0; tm[0] = t; ntm = 1;
      end
    end
    t = even(tmax());
    row_alloc(t, 1);
    put_row(t, {6'd0, pc[0] ? 1'b1 : 1'b0, 3'b011} | 10'h010);
    p_refab_end[pc] = t + T_TRFCAB; p_barrier[pc] = t; p_last_cmd[pc] = mx(p_last_cmd[pc], t);
    p_last_refpb[pc] = -1000000; p_last_refpb_b[pc] = 99;
    for (int b = 0; b < P_BANKS; b++) raa[bi(pc, b)] = (raa[bi(pc, b)] > RAAIMT) ? raa[bi(pc, b)] - RAAIMT : 0;
    for (int s = 0; s < 4; s++) p_set_cnt[pc][s] = 0;
    p_set_end[pc] = -1000000;
    n_refs = n_refs + 1;
  endtask

  task automatic do_refpb(input int pc, input int b, input logic rfm);
    int t;
    ntm = 0;
    tm[0] = mx(floor_hc, p_barrier[pc] + 2);
    tm[1] = b_idle[bi(pc, b)];
    tm[2] = b_act[bi(pc, b)] + T_TRC;
    tm[3] = p_refab_end[pc];
    tm[4] = b_refend[bi(pc, b)];
    tm[5] = p_last_bg[pc][bgof(b)] + T_TRRDL;
    tm[6] = p_last_any[pc] + T_TRRDS;
    tm[7] = p_hist[pc][0] + T_TFAW;
    tm[8] = (p_last_refpb_b[pc] != b) ? p_last_refpb[pc] + T_TRREFD : 0;
    tm[9] = p_set_end[pc] + T_TRFCPB;
    ntm = 10;
    t = tmax();
    neg_apply(12, 8, t);
    t = even(t);
    row_alloc(t, 1);
    put_row(t, {b[3:0], b[5], b[4], pc[0] ? 1'b1 : 1'b0, rfm ? 3'b100 : 3'b000});
    b_refend[bi(pc, b)] = t + T_TRFCPB;
    p_last_bg[pc][bgof(b)] = t; p_last_any[pc] = t;
    p_hist[pc][0] = p_hist[pc][1]; p_hist[pc][1] = p_hist[pc][2]; p_hist[pc][2] = p_hist[pc][3]; p_hist[pc][3] = t;
    p_last_refpb[pc] = t; p_last_refpb_b[pc] = b; p_last_cmd[pc] = mx(p_last_cmd[pc], t);
    if (rfm) begin
      raa[bi(pc, b)] = (raa[bi(pc, b)] > RAAIMT) ? raa[bi(pc, b)] - RAAIMT : 0;
      p_set_end[pc] = -1000000;
      n_rfm = n_rfm + 1;
    end else begin
      p_set_cnt[pc][b / 16] = p_set_cnt[pc][b / 16] + 1;
      p_set_end[pc] = (p_set_cnt[pc][b / 16] == 16) ? t : -1000000;
      if (p_set_cnt[pc][b / 16] == 16) p_set_cnt[pc][b / 16] = 0;
      raa[bi(pc, b)] = (raa[bi(pc, b)] > RAAIMT) ? raa[bi(pc, b)] - RAAIMT : 0;
      n_refs = n_refs + 1;
    end
  endtask

  task automatic do_mrs(input int ma, input int op);
    int t;
    ntm = 0;
    tm[0] = mx(mx(floor_hc, p_last_cmd[0] + 2), p_last_cmd[1] + 2); tm[1] = 0; ntm = 2;   // tMRD is applied below, apart from the folded terms
    // NEG 23: only tMRD separates two MRS (tMOD binds the other commands), so the previous MRS's tMOD floor is not part of this one
    if (neg == 23 && floor_hc == floor_mrs) tm[0] = mx(p_last_cmd[0] + 2, p_last_cmd[1] + 2);
    for (int pc = 0; pc < 2; pc++) begin
      tm[ntm] = p_refab_end[pc]; ntm = ntm + 1;
      tm[ntm] = p_last_rd[pc] + T_RDLAT; ntm = ntm + 1;
      tm[ntm] = p_last_wr[pc] + 2 * (P_WL + 2) + T_TWR + T_TRP + 2; ntm = ntm + 1;
    end
    for (int b = 0; b < 128; b++) begin
      tm[ntm] = b_idle[b]; ntm = ntm + 1;
      tm[ntm] = b_refend[b]; ntm = ntm + 1;
      if (ntm > 12) begin t = tmax(); ntm = 1; tm[0] = t; end
    end
    t = tmax();
    begin   // MRS to MRS: tMRD; NEG 23 makes it one clock short when it alone binds
      int t_mrd, tn;
      t_mrd = last_mrs + T_TMRD;
      tn = mx(t, t_mrd - 2);
      t = mx(t, t_mrd);
      if (neg == 23 && even(tn) < even(t)) begin t = tn; n_neg = n_neg + 1; end
    end
    t = even(t);
    col_alloc(t);
    // C: [L,L,L,MA4,OP5,OP6,OP7,MA0] / [MA1,MA2,MA3,OP0..OP4]
    put_col(t, {ma[0], op[7], op[6], op[5], ma[4], 3'b000}, {op[4:0], ma[3:1]});
    if (trace) $display("C MRS  hc=%0d ma%0d op%0d", t, ma, op);
    last_mrs = t; last_col = t;
    for (int pc = 0; pc < 2; pc++) begin p_barrier[pc] = t; p_last_cmd[pc] = mx(p_last_cmd[pc], t); end
    floor_hc = mx(floor_hc, t + T_TMOD + ((neg == 18) ? -2 : 2));
    floor_mrs = floor_hc;
    if (neg == 18) n_neg = n_neg + 1;
  endtask

  // ------------------------------------------------------------------ data engine
  logic [63:0] dq_nxt;
  logic [7:0]  dbi_nxt;
  logic [3:0]  ecc_nxt;
  logic [1:0]  dpar_nxt;
  logic        drv_nxt;
  logic [1:0]  act_nxt;
  int          cap_beat [0:NQ-1];
  logic        cap_pend;

  function automatic int pop8(input logic [7:0] v); int n; n = 0; for (int i = 0; i < 8; i++) if (v[i]) n = n + 1; return n; endfunction
  function automatic logic [31:0] byte_inv(input logic [31:0] d, input logic [3:0] inv);
    logic [31:0] o;
    for (int j = 0; j < 4; j++) o[8 * j +: 8] = inv[j] ? ~d[8 * j +: 8] : d[8 * j +: 8];
    return o;
  endfunction

  always @(ui) begin : data_engine
    int u, k, pc;
    logic [31:0] beat, enc;
    logic [3:0] dbi_b;
    logic [1:0] eb;
    logic any_drv [0:1];
    if (ui >= 0) begin
      u = ui;
      act_nxt = 2'b00;
      for (int i = 0; i < NQ; i++) begin
        if (wq_v[i]) begin
          if (u >= wq_n0[i] - 8 && u < wq_n0[i] + 12) act_nxt[wq_pc[i]] = 1'b1;
          if (u >= wq_n0[i] + 12) wq_v[i] = 0;
        end
        if (rq_v[i]) begin
          if (u >= rq_t0[i] - 32 && u < rq_t0[i] + 16) act_nxt[rq_pc[i]] = 1'b1;
          if (u >= rq_t0[i] + 16) rq_v[i] = 0;
        end
      end
      wdqs <= {act_nxt[1] && ((u % 2) == 0), act_nxt[0] && ((u % 2) == 0)};
      if (trace > 1 && u >= 2140 && u < 2180) $display("U %0d act%b wdqs %b t=%0t", u, act_nxt, {act_nxt[1] && ((u % 2) == 0), act_nxt[0] && ((u % 2) == 0)}, $time);
      // write data: drive beat k of the burst whose window is open, delayed to the centre of the receiver's eye
      any_drv[0] = 0; any_drv[1] = 0;
      for (int i = 0; i < NQ; i++) if (wq_v[i] && u >= wq_n0[i] && u < wq_n0[i] + 8) begin
        pc = wq_pc[i]; k = u - wq_n0[i];
        beat = wq_d[i][32 * k +: 32];
        eb = wq_d[i][256 + 2 * k +: 2];
        dbi_b = 4'b0000;
        if (WDBI != 0) begin
          for (int j = 0; j < 4; j++) begin
            int tg;
            tg = (^{1'b0}) + pop8(beat[8 * j +: 8] ^ prev_dq[pc][8 * j +: 8]);
            if (tg > 4 || (tg == 4 && prev_dbi[pc][j])) dbi_b[j] = 1'b1;
          end
        end
        enc = byte_inv(beat, dbi_b);
        prev_dq[pc] = enc; prev_dbi[pc] = dbi_b;
        dq_o[32 * pc +: 32] <= #(DQD) enc;
        dq_oe[32 * pc +: 32] <= #(DQD) 32'hffffffff;
        any_drv[pc] = 1;
        if (WDBI != 0) begin dbi_o[4 * pc +: 4] <= #(DQD) dbi_b; dbi_oe[4 * pc +: 4] <= #(DQD) 4'hf; end
        if (MD != 0) begin ecc_o[2 * pc +: 2] <= #(DQD) eb; ecc_oe[2 * pc +: 2] <= #(DQD) 2'b11; end
        if (WPAR != 0) begin
          dpar_o[pc] <= #(DQD) ^{enc, (WDBI != 0) ? dbi_b : 4'b0, (MD != 0) ? eb : 2'b0};
          dpar_oe[pc] <= #(DQD) 1'b1;
        end
      end
      for (int p = 0; p < 2; p++) if (!any_drv[p]) begin
        dq_oe[32 * p +: 32] <= #(DQD) 32'h0;
        dbi_oe[4 * p +: 4] <= #(DQD) 4'h0;
        ecc_oe[2 * p +: 2] <= #(DQD) 2'b00;
        dpar_oe[p] <= #(DQD) 1'b0;
      end
    end
  end

  // read data: sample beat k half a UI after the device's output changes
  always @(ui) begin : read_sampler
    int u2;
    if (ui >= 0) begin
      u2 = ui;
      #(P_UI_FS / 2);
      for (int i = 0; i < NQ; i++) if (rq_v[i] && u2 >= rq_t0[i] && u2 < rq_t0[i] + 8) check_beat(rq_pc[i], u2 - rq_t0[i], rq_d[i]);
    end
  end

  task automatic check_beat(input int pc, input int k, input logic [271:0] ex);
    logic [31:0] got, want;
    logic [3:0] db;
    logic [1:0] eg;
    got = dq_i[32 * pc +: 32];
    db = dbi_i[4 * pc +: 4];
    if (RDBI != 0) got = byte_inv(got, db);
    want = ex[32 * k +: 32];
    n_checks = n_checks + 1;
    if (got !== want) begin
      n_mism = n_mism + 1;
      if (n_mism < 10) $display("HBM4 MISMATCH pc%0d beat %0d: got %h want %h (t=%0t) ctlOE=%h ctlO=%h ui=%0d", pc, k, got, want, $time, dq_oe[32 * pc +: 32], dq_o[32 * pc +: 32], ui);
    end
    if (MD != 0) begin
      eg = ecc_i[2 * pc +: 2];
      if (eg !== ex[256 + 2 * k +: 2]) begin
        n_mism = n_mism + 1;
        if (n_mism < 10) $display("HBM4 METADATA MISMATCH pc%0d beat %0d: got %b want %b", pc, k, eg, ex[256 + 2 * k +: 2]);
      end
    end
    if (RPAR != 0) begin
      if (dpar_i[pc] !== ^{dq_i[32 * pc +: 32], (RDBI != 0) ? db : 4'b0, (MD != 0) ? ecc_i[2 * pc +: 2] : 2'b0}) begin
        n_mism = n_mism + 1;
        if (n_mism < 10) $display("HBM4 READ PARITY MISMATCH pc%0d beat %0d", pc, k);
      end
    end
    if (aerr_i === 1'b1 || derr_i !== 2'b00) begin
      n_mism = n_mism + 1;
      if (n_mism < 10) $display("HBM4 unexpected AERR/DERR aerr=%b derr=%b", aerr_i, derr_i);
    end
  endtask

  // ------------------------------------------------------------------ traffic
  function automatic logic [271:0] mkdata(input int salt);
    logic [271:0] d;
    longint x;
    x = salt * 64'h9e3779b97f4a7c15 + 1;
    for (int i = 0; i < 9; i++) begin
      x = x * 6364136223846793005 + 1442695040888963407;
      d[32 * i +: 32] = x[63:32];
    end
    if (MD == 0) d[271:256] = 16'h0;
    return d;
  endfunction

  int salt_ctr;
  localparam int NW = 4096;
  int wl_pc [0:NW-1];
  int wl_b [0:NW-1];
  int wl_row [0:NW-1];
  int wl_col [0:NW-1];
  int wl_n;
  task automatic access(input int pc, input int b, input int rowi, input int col, input logic is_wr, input logic ap);
    logic [271:0] d;
    int i;
    i = bi(pc, b);
    if (b_open[i] && b_row[i] != rowi) do_pre(pc, b);
    if (!b_open[i]) begin
      if (raa[i] >= RAAIMT && neg != 15) begin
        do_refpb(pc, b, 1'b1);
        n_rfm = n_rfm;
      end else if (raa[i] >= RAAIMT) n_neg = n_neg + 1;   // NEG 15: the RFM is withheld, the next ACT exceeds RAAMMT
      do_act(pc, b, rowi);
    end
    if (is_wr) begin
      salt_ctr = salt_ctr + 1;
      d = mkdata(salt_ctr);
      wl_pc[wl_n % NW] = pc; wl_b[wl_n % NW] = b; wl_row[wl_n % NW] = rowi; wl_col[wl_n % NW] = col; wl_n = wl_n + 1;
      sb[sbi(pc, b, rowi, col)] = d;
      sbv[sbi(pc, b, rowi, col)] = 1;
      do_col(pc, b, rowi, col, 1'b1, ap, d);
    end else begin
      d = sb[sbi(pc, b, rowi, col)];
      do_col(pc, b, rowi, col, 1'b0, ap, d);
    end
  endtask

  task automatic close_all();
    for (int pc = 0; pc < 2; pc++) begin
      logic any;
      any = 0;
      for (int b = 0; b < P_BANKS; b++) if (b_open[bi(pc, b)]) any = 1;
      if (any) do_preab(pc);
    end
  endtask

  task automatic quiesce_floor(input int extra);
    int t;
    t = floor_hc;
    for (int i = 0; i < NB; i++) begin t = mx(t, b_idle[i]); t = mx(t, b_refend[i]); end
    for (int pc = 0; pc < 2; pc++) begin
      t = mx(t, p_refab_end[pc]);
      t = mx(t, p_last_any[pc] + 4);
      t = mx(t, p_last_cmd[pc] + 4);
      t = mx(t, p_last_pre[pc] + 4);
      t = mx(t, last_col + 4);
      t = mx(t, p_last_rd[pc] + T_RDLAT);
      t = mx(t, p_last_wr[pc] + 2 * (P_WL + 3) + T_TWR + T_TRP);
    end
    floor_hc = even(t + extra);
  endtask

  task automatic refresh_round();
    close_all();
    if (REF_MODE == 0 || (REF_MODE == 2 && (ref_round % 2) == 0)) begin
      do_refab(0); do_refab(1);
    end else begin
      for (int pc = 0; pc < 2; pc++)
        for (int s = 0; s < P_SIDS; s++)
          for (int k = 0; k < 16; k++) do_refpb(pc, 16 * s + k, 1'b0);
    end
    ref_round = ref_round + 1;
    ref_due = last_col + T_TREFI;
  endtask

  task automatic power_down(input logic sr);
    int p, x, t;
    quiesce_floor(4);
    t = floor_hc;
    // power-down entry also waits for the last ACT / PRE / REF slots
    p = even(t + 4);
    row_alloc(p, 2);
    put_row(p, sr ? 10'h012 : 10'h00a);
    put_row(p + 1, sr ? 10'h012 : 10'h00a);
    // hold PDE (R0 LOW) until the exit slot: PDX / SRX is the default RNOP (R0 HIGH) slot at x
    x = even(p + (sr ? T_TCKSR : T_TPD) + 2 + 2 * rnd(8));
    if (neg == 16 && !sr) begin x = even(p + T_TPD); n_neg = n_neg + 1; end
    if (neg == 26 && sr) begin x = even(p + T_TCKSR); n_neg = n_neg + 1; end
    pd_lo = p + 2; pd_hi = x;
    floor_hc = x + (sr ? T_TXS : T_TXP) + 2;
    if (neg == 13 && !sr) begin floor_hc = x + T_TXP - 2; n_neg = n_neg + 1; end
    if (neg == 17 && sr) begin floor_hc = x + T_TXS - 2; n_neg = n_neg + 1; end
    // all later commands are scheduled after the exit: wait for it to be on the wire
    await_slot(x + 64);
    if (sr) n_sr = n_sr + 1; else n_pd = n_pd + 1;
  endtask

  // ------------------------------------------------------------------ main
  int txn, pc_, b_, rowi_, col_, mrs_op0;
  initial begin
    neg = NEG; ntxn = NTXN;
    if ($value$plusargs("NEG=%d", neg)) begin end
    if (neg >= 200) neg = 0;                // ids from 200 on are the IEEE 1500 port negatives of the testbench driver
    if (neg < 0 || neg > 26) begin
      $display("HBM4: FAIL (unknown NEG id %0d: the controller defines negative runs 1..26)", neg);
      $finish;
    end
    if ($value$plusargs("NTXN=%d", ntxn)) begin end
    trace = $test$plusargs("HBM4_TRACE") ? 1 : 0;
    if ($test$plusargs("HBM4_TRACE2")) trace = 2;
    begin int sv; sv = SEED; if ($value$plusargs("SEED=%d", sv)) ; rs = sv * 12345 + 1; end
    n_reads = 0; n_writes = 0; n_refs = 0; n_rfm = 0; n_pd = 0; n_sr = 0; n_mism = 0; n_checks = 0; n_neg = 0; done = 0;
    wq_i = 0; rq_i = 0; salt_ctr = 0; wl_n = 0; ref_round = 0; last_mrs = -1000000; last_col = 0; floor_hc = 0; floor_mrs = -1;
    for (int i = 0; i < NQ; i++) begin wq_v[i] = 0; rq_v[i] = 0; end
    for (int i = 0; i < 2 * 64 * NROWS * 32; i++) sbv[i] = 0;
    for (int i = 0; i < NB; i++) begin b_act[i] = -1000000; b_idle[i] = 0; b_wra[i] = 0; b_lastrd[i] = -1000000; b_wrend[i] = -1000000; b_refend[i] = 0; b_open[i] = 0; b_row[i] = 0; raa[i] = 0; end
    for (int p = 0; p < 2; p++) begin
      for (int g = 0; g < 16; g++) p_last_bg[p][g] = -1000000;
      for (int g = 0; g < 4; g++) begin p_hist[p][g] = -1000000; p_set_cnt[p][g] = 0; end
      p_last_any[p] = -1000000; p_last_rd[p] = 0; p_last_rd_b[p] = 0; p_last_wr[p] = 0; p_last_wr_b[p] = 0; p_last_pre[p] = -1000000;
      p_refab_end[p] = 0; p_last_cmd[p] = 0; p_barrier[p] = 0; p_last_refpb[p] = -1000000; p_last_refpb_b[p] = 99; p_set_end[p] = -1000000;
    end
    prev_dq[0] = 0; prev_dq[1] = 0; prev_dbi[0] = 0; prev_dbi[1] = 0;
    dq_o = 0; dq_oe = 0; dbi_o = 0; dbi_oe = 0; ecc_o = 0; ecc_oe = 0; dpar_o = 0; dpar_oe = 0; wdqs = 0;
    reset_n = 0; r = 10'h00a; c = 8'h07; apar = 1; arfu = 0;
    // power-up (section 4.1)
    #(RESET_FS);
    reset_n = 1;
    #(1000000);
    pd_lo = 0; pd_hi = even((INIT3_FS + 2000000) / (P_TCK_FS / 2) + 24);
    init_phase = 0;
    clk_en = 1;
    // PDE held until tINIT3 after RESET_n HIGH, then PDX at a rising edge
    begin
      int pdx;
      pdx = even((INIT3_FS + 2000000) / (P_TCK_FS / 2) + 24);
      floor_hc = pdx + 2 * 12;
      // PDX is the default RNOP slot value from `pdx` on
      while (hc_now < pdx + 2) @(ui);
      floor_hc = pdx + T5;
    end
    // mode registers: MR1 (WL), MR2 (RL), MR3 (WR), MR4 (RAS), MR5 (RTP), MR9 (MD / SEVR), MR0 (flags)
    do_mrs(1, MR1);
    do_mrs(2, MR2);
    do_mrs(3, MR3);
    do_mrs(4, MR4);
    do_mrs(5, MR5);
    do_mrs(9, (MD != 0 ? 8'h01 : 8'h00) | ((MD != 0 || RPAR != 0) ? 8'h02 : 8'h00));
    mrs_op0 = (CAPAR != 0 ? 8'h40 : 0) | (WPAR != 0 ? 8'h20 : 0) | (RPAR != 0 ? 8'h10 : 0) | (WDBI != 0 ? 8'h02 : 0) | (RDBI != 0 ? 8'h01 : 0) | 8'h04;
    do_mrs(0, mrs_op0);
    ref_due = last_col + T_TREFI;
    // hammer: one bank activated repeatedly (RAA count), RFMpb at RAAIMT
    if (HAMMER != 0) begin
      for (int i = 0; i < ((neg == 15) ? 200 : 70); i++) begin
        access(0, 5, i % 2, 0, 1'b1, 1'b0);
        if (i % 16 == 15) begin do_pre(0, 5); end
      end
      close_all();
    end
    for (txn = 0; txn < ntxn; txn++) begin
      pc_ = rnd(2);
      b_ = rnd(P_BANKS);
      if (rnd(4) != 0 && b_open[bi(pc_, b_)]) rowi_ = b_row[bi(pc_, b_)]; else rowi_ = rnd(NROWS);
      col_ = rnd(32);
      if (rnd(2) == 0 && wl_n > 0) begin
        // read back a random earlier write
        int wi;
        wi = rnd(wl_n < NW ? wl_n : NW);
        access(wl_pc[wi], wl_b[wi], wl_row[wi], wl_col[wi], 1'b0, rnd(8) == 0);
      end else access(pc_, b_, rowi_, col_, 1'b1, rnd(8) == 0);
      if (last_col > ref_due || hc_now > ref_due) begin
        refresh_round();
        if (PD_EVERY != 0 && (ref_round % PD_EVERY) == 0) power_down(1'b0);
        if (SR_EVERY != 0 && (ref_round % SR_EVERY) == 0) power_down(1'b1);
      end
    end
    // final: close, refresh, drain
    close_all();
    refresh_round();
    quiesce_floor(200);
    while (hc_now < floor_hc + 400) @(ui);
    done = 1;
  end

  // watchdog
  always @(ui) if (ui / 2 > MAXHC) begin $display("HBM4: FAIL (watchdog)"); $finish; end
endmodule
