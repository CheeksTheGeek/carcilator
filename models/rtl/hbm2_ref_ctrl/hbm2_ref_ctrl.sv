// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// HBM2 / HBM2E reference controller for one channel (legacy mode or both pseudo channels), written from JESD235D only. It plans the whole
// run into per-cycle / per-edge arrays (row and column command words with parity, CKE, write data and WDQS edges, read expectations) and a
// UI-tick (tCK/4) engine plays the plan on the pins and checks every read against a byte-accurate scoreboard.
//
// Planning (docs/design/hbm2.md E2E-HBM2): every command is placed at the earliest cycle the controller's scoreboard allows, using the limits
// of hbm2_params.svh (C_*, the clock counts of the same Channel::cks() the checker uses), so the traffic runs EXACTLY at the limits. Programs
// are random access programs (one bank, two banks, five banks for tFAW), refresh (REF, a full REFSB set), mode register writes, power-down
// and self refresh. +NEG=<n> appends one DIRECTED program after the random traffic: from a quiet idle state a single command is issued one
// clock earlier than the limit of the rule `n` (the table is tools/hbm2/negs.tsv, derived from docs/ref/hbm2/rules.toml); the model must
// report exactly that rule. All other spacings of that program are far inside their limits.
`timescale 1ps/1ps
module hbm2_ref_ctrl #(
  parameter int NTXN = 1000,
  parameter int SEED = 1,
  parameter int NEG = 0,
  parameter int RESET_PS = 2000000,
  parameter int INIT3_PS = 2000000,
  parameter int REF_EVERY = 0,          // cycles between REF commands of a pseudo channel (0 = tREFI)
  parameter int PD_EVERY = 0,
  parameter int SR_EVERY = 0,
  parameter int MRS_EVERY = 0,
  parameter int MAXC = 200000,
  parameter int QUIET = 700
) (
  output logic ck_t, output logic ck_c, output logic cke, output logic reset_n,
  output logic [6:0] r, output logic [8:0] c, output logic rr, output logic rc,
  output logic [127:0] dq_o, output logic [15:0] byte_oe, output logic [15:0] dm_o, output logic [15:0] dbi_o,
  output logic [3:0] wdqs_t, output logic [3:0] wdqs_c,
  input logic [127:0] dq_i, input logic [15:0] dbi_i,
  output logic done,
  output int n_chk, output int n_mism, output int n_wr, output int n_rd, output int n_ref, output int n_refsb,
  output int n_pd, output int n_sr, output int n_mrs, output int n_act, output int n_conf
);
`include "hbm2_params.svh"

  localparam int UI = P_UI_PS;
  localparam int NR = 6 + P_HAS_R6;               // row bus width (parity covers it)
  localparam int NC = 8 + P_HAS_R6;
  localparam int NPC = P_PC ? 2 : 1;
  localparam int NB = P_BANKS;
  localparam int BIG = -1000000;
  localparam int BEATS = P_PC ? 4 : P_BL;
  localparam int LANES = P_PC ? 8 : 16;
  localparam int NRI = 4;                           // rows per bank in the scoreboard pool
  localparam int NCOL = 32;
  localparam int REFI = (REF_EVERY != 0) ? REF_EVERY : C_TREFI;

  // ---------------------------------------------------------------------------------------------------- PRNG
  logic [63:0] rs;
  task automatic rndi(input int m, output int x);
    logic [63:0] t;
    rs = rs ^ (rs << 13);
    rs = rs ^ (rs >> 7);
    rs = rs ^ (rs << 17);
    t = rs;
    x = int'(t[40:8] % m);
  endtask

  // ---------------------------------------------------------------------------------------------------- the plan
  logic [6:0]   row_r [0:MAXC-1];
  logic [6:0]   row_f [0:MAXC-1];
  logic [8:0]   col_r [0:MAXC-1];
  logic [8:0]   col_f [0:MAXC-1];
  logic         cke_a [0:MAXC-1];
  logic         rst_a [0:MAXC-1];
  logic         row_v [0:MAXC-1];
  logic         col_v [0:MAXC-1];
  logic [3:0]   wq_m  [0:2*MAXC-1];            // WDQS DWORDs that toggle at this edge
  logic [127:0] wd_dq [0:2*MAXC-1];
  logic [15:0]  wd_bm [0:2*MAXC-1];            // bytes driven in the window around this edge
  logic [15:0]  wd_dm [0:2*MAXC-1];
  logic [15:0]  rd_bm [0:2*MAXC-1];            // bytes to check at this edge
  logic [127:0] rd_ex [0:2*MAXC-1];
  logic [8:0]   sb [0:NPC*16*NRI*NCOL*64-1];     // {valid, byte}
  int           cc_end;                          // last planned cycle

  // scoreboard of the controller (cycle numbers)
  int bk_open [0:2*16-1];                        // open row index (ri) or -1
  int bk_act  [0:2*16-1];
  int bk_idle [0:2*16-1];
  int bk_rd   [0:2*16-1];
  int bk_wre  [0:2*16-1];
  int bk_refu [0:2*16-1];
  int pc_lastact [0:1];
  int pc_lastact_b [0:1];
  int pc_faw [0:1][0:3];
  int pc_lastcol [0:1];
  int pc_lastcol_rd [0:1];
  int pc_lastcol_b [0:1];
  int pc_lrefsb [0:1];
  int pc_lrefsb_b [0:1];
  int pc_setend [0:1];
  int pc_refu [0:1];
  int pc_lref [0:1];
  int pc_sbcnt [0:1];
  int pc_sbdone [0:1][0:15];
  int row_next, col_next;                         // first free cycle on the row / column bus (monotone)
  int gate_mod, gate_xp, gate_xs, gate_xsmrs, last_mrs;
  int last_col_any;
  int last_exit;                                  // cycle of the last power-down / self refresh exit
  int last_dep;                                   // last cycle with a command of any kind

  // ---------------------------------------------------------------------------------------------------- encoders (Tables 30, 31)
  function automatic logic parity(input logic [8:0] a, input logic [8:0] b, input int n);
    logic [8:0] m;
    m = (9'd1 << n) - 9'd1;
    return ^(a & m) ^ ^(b & m & ~9'h004);
  endfunction
  function automatic int bgof(input int b);
    return b / P_BANKS_PER_BG;
  endfunction
  function automatic logic sbg(input int a, input int b);
    return (P_BG_ON != 0) && (bgof(a) == bgof(b));
  endfunction
  function automatic int rrd(input int a, input int b);
    return sbg(a, b) ? C_tRRDL : C_tRRDS;
  endfunction
  function automatic int mx(input int a, input int b);
    return a > b ? a : b;
  endfunction
  function automatic int rowof(input int ri);
    return (ri * 1031 + 7) % P_ROWS;
  endfunction

  task automatic set_row(input int cy, input logic [6:0] rise, input logic [6:0] fall);
    if (row_v[cy]) begin n_conf = n_conf + 1; $display("HBM2 CTRL: row slot conflict at cycle %0d", cy); end
    row_v[cy] = 1;
    row_r[cy] = rise;
    row_f[cy] = (fall & ~7'h04) | (7'(parity(9'(rise), 9'(fall), NR)) << 2);
  endtask
  task automatic set_col(input int cy, input logic [8:0] rise, input logic [8:0] fall);
    if (col_v[cy]) begin n_conf = n_conf + 1; $display("HBM2 CTRL: column slot conflict at cycle %0d", cy); end
    col_v[cy] = 1;
    col_r[cy] = rise;
    col_f[cy] = (fall & ~9'h004) | (9'(parity(rise, fall, NC)) << 2);
  endtask

  // row commands: `t` is the cycle of the command (ACT: its SECOND cycle)
  task automatic put_act(input int t, input int pc, input int b, input int ri);
    logic [14:0] rw;
    logic [3:0] ba;
    logic p;
    rw = 15'(rowof(ri));
    ba = 4'(b);
    p = P_PC ? 1'(pc) : 1'b0;
    set_row(t - 1, {rw[14], ba[2], ba[1], ba[0], 1'b0, 1'b1, 1'b0}, {1'b0, ba[3], rw[13], p, 1'b0, rw[12], rw[11]});
    set_row(t, {1'b0, rw[10:5]}, {1'b0, rw[4], rw[3], rw[2], 1'b0, rw[1], rw[0]});
  endtask
  task automatic put_pre(input int t, input int pc, input int b);
    logic [3:0] ba;
    ba = 4'(b);
    set_row(t, {1'b0, ba[2], ba[1], ba[0], 1'b0, 1'b1, 1'b1}, {1'b0, ba[3], 1'b0, P_PC ? 1'(pc) : 1'b0, 1'b0, 1'b0, 1'b0});
  endtask
  task automatic put_prea(input int t, input int pc);
    set_row(t, 7'b0000011, {2'b0, 1'b1, P_PC ? 1'(pc) : 1'b0, 3'b0});
  endtask
  task automatic put_refsb(input int t, input int pc, input int b);
    logic [3:0] ba;
    ba = 4'(b);
    set_row(t, {1'b0, ba[2], ba[1], ba[0], 1'b1, 1'b0, 1'b0}, {1'b0, ba[3], 1'b0, P_PC ? 1'(pc) : 1'b0, 1'b0, 1'b0, 1'b0});
  endtask
  task automatic put_ref(input int t, input int pc);
    set_row(t, 7'b0000100, {2'b0, 1'b1, P_PC ? 1'(pc) : 1'b0, 3'b0});
  endtask
  // column commands
  function automatic logic [8:0] col_fall(input int pc, input int col);
    logic [5:0] cl;
    cl = 6'(col);
    if (P_PC) return {1'b0, 1'(pc), cl[4], cl[3], cl[2], cl[1], 1'b0, cl[0], 1'b0} ;
    return {1'b0, 1'b0, cl[5], cl[4], cl[3], cl[2], 1'b0, cl[1], cl[0]};
  endfunction
  task automatic put_col(input int t, input logic wr, input logic ap, input int pc, input int b, input int col);
    logic [3:0] ba;
    logic [8:0] rise;
    ba = 4'(b);
    rise = {1'b0, ba[3], ba[2], ba[1], ba[0], ap, wr ? 1'b0 : 1'b1, 1'b0, 1'b1};
    set_col(t, rise, col_fall(pc, col));
  endtask
  task automatic put_mrs(input int t, input int ma, input logic [7:0] op);
    logic [3:0] m;
    m = 4'(ma);
    set_col(t, {1'b0, m[3], m[2], m[1], m[0], op[7], 3'b000}, {1'b0, op[6], op[5], op[4], op[3], op[2], 1'b0, op[1], op[0]});
  endtask

  // ---------------------------------------------------------------------------------------------------- data
  function automatic int sbkey(input int pc, input int b, input int ri, input int col);
    return (((pc * 16 + b) * NRI + ri) * NCOL + col) * 64;
  endfunction
  int dbg_c = -1;
  localparam bit LEGACY4 = (P_PC == 0) && (P_BL == 4);
  // storage index of beat i: a legacy BL4 burst covers the column and its neighbour (col ^ 1), two beats each (data.rs start_burst)
  function automatic int sbidx(input int pc, input int b, input int ri, input int col, input int i, input int lane);
    if (LEGACY4 && i >= 2) return sbkey(pc, b, ri, col ^ 1) + (i - 2) * 16 + lane;
    return sbkey(pc, b, ri, col) + i * 16 + lane;
  endfunction
  // write burst at command cycle t: data beats centre at edge 2(t+WL)+i, WDQS preamble two edges earlier
  task automatic plan_wdata(input int t, input int pc, input int b, input int ri, input int col, input logic check);
    int e0, key, lane, byte_i, rv;
    logic [127:0] d;
    logic [15:0] dm, bm;
    logic [3:0] dws;
    e0 = 2 * (t + P_WL);
    key = sbkey(pc, b, ri, col);
    dws = P_PC ? (4'b0011 << (2 * pc)) : 4'b1111;
    for (int i = -2; i < BEATS; i++) wq_m[e0 + i] = wq_m[e0 + i] | dws;
    for (int i = 0; i < BEATS; i++) begin
      d = '0; dm = '0; bm = '0;
      for (lane = 0; lane < LANES; lane++) begin
        byte_i = (P_PC ? pc * 8 : 0) + lane;
        rndi(256, rv);
        d[8 * byte_i +: 8] = rv[7:0];
        bm[byte_i] = 1;
        rndi(12, rv);
        if (check && rv == 0) begin
          dm[byte_i] = 1;
        end else if (check) begin
          sb[sbidx(pc, b, ri, col, i, lane)] = {1'b1, d[8 * byte_i +: 8]};
        end
      end
      if (t == dbg_c) $display("HBM2 CTRL DBG write t=%0d pc=%0d b=%0d ri=%0d col=%0d beat %0d d=%h dm=%h", t, pc, b, ri, col, i, d, dm);
      wd_dq[e0 + i] = wd_dq[e0 + i] | d;
      wd_bm[e0 + i] = wd_bm[e0 + i] | bm;
      wd_dm[e0 + i] = wd_dm[e0 + i] | dm;
    end
  endtask
  task automatic plan_rdata(input int t, input int pc, input int b, input int ri, input int col);
    int e0, key, lane, byte_i;
    logic [127:0] d;
    logic [15:0] bm;
    e0 = 2 * (t + P_RL);
    key = sbkey(pc, b, ri, col);
    for (int i = 0; i < BEATS; i++) begin
      d = '0; bm = '0;
      for (lane = 0; lane < LANES; lane++) begin
        byte_i = (P_PC ? pc * 8 : 0) + lane;
        if (sb[sbidx(pc, b, ri, col, i, lane)][8]) begin
          d[8 * byte_i +: 8] = sb[sbidx(pc, b, ri, col, i, lane)][7:0];
          bm[byte_i] = 1;
        end
      end
      if (t == dbg_c) $display("HBM2 CTRL DBG read t=%0d pc=%0d b=%0d ri=%0d col=%0d beat %0d ex=%h bm=%h", t, pc, b, ri, col, i, d, bm);
      rd_ex[e0 + i] = rd_ex[e0 + i] | d;
      rd_bm[e0 + i] = rd_bm[e0 + i] | bm;
    end
  endtask

  // ---------------------------------------------------------------------------------------------------- earliest-cycle functions
  function automatic int e_gate(input int t);
    int x;
    x = t;
    x = mx(x, gate_mod);
    x = mx(x, gate_xp);
    x = mx(x, gate_xs);
    return x;
  endfunction
  function automatic int e_act(input int pc, input int b, input int lb);
    int t, i, k;
    i = pc * 16 + b;
    t = mx(lb, row_next + 1);
    t = mx(t, bk_idle[i]);
    t = mx(t, bk_act[i] + C_tRC);
    t = mx(t, bk_refu[i]);
    t = mx(t, pc_refu[pc]);
    if (pc_lastact[pc] > BIG / 2) t = mx(t, pc_lastact[pc] + rrd(pc_lastact_b[pc], b));
    if (pc_lrefsb[pc] > BIG / 2 && pc_lrefsb_b[pc] != b) t = mx(t, pc_lrefsb[pc] + C_tRREFD);
    t = mx(t, pc_faw[pc][0] + C_tFAW);
    return mx(t, e_gate(0) + 1);
  endfunction
  function automatic int e_pre(input int pc, input int b, input int lb);
    int t, i;
    i = pc * 16 + b;
    t = mx(lb, row_next);
    t = mx(t, bk_act[i] + C_tRAS);
    t = mx(t, bk_rd[i] + C_tRTP);
    t = mx(t, bk_wre[i] + C_tWR);
    return e_gate(t);
  endfunction
  function automatic int e_col(input int pc, input int b, input logic wr, input int lb);
    int t, i, prev;
    i = pc * 16 + b;
    t = mx(lb, col_next);
    t = mx(t, bk_act[i] + (wr ? C_tRCDWR : C_tRCDRD));
    if (pc_lastcol[pc] > BIG / 2) begin
      prev = pc_lastcol[pc];
      if (pc_lastcol_rd[pc] == (wr ? 0 : 1)) begin
        t = mx(t, prev + (sbg(pc_lastcol_b[pc], b) ? C_tCCDL : C_tCCDS));
      end else if (pc_lastcol_rd[pc] == 1) begin
        t = mx(t, prev + C_tRTW);
      end else begin
        t = mx(t, prev + P_WL + P_BL / 2 + (sbg(pc_lastcol_b[pc], b) ? C_tWTRL : C_tWTRS));
      end
    end
    return e_gate(t);
  endfunction
  function automatic int e_ref(input int pc, input int lb);
    int t;
    t = mx(lb, row_next);
    t = mx(t, pc_refu[pc]);
    for (int b = 0; b < NB; b++) begin
      t = mx(t, bk_idle[pc * 16 + b]);
      t = mx(t, bk_act[pc * 16 + b] + C_tRC);
      t = mx(t, bk_refu[pc * 16 + b]);
    end
    return e_gate(t);
  endfunction
  function automatic int e_refsb(input int pc, input int b, input int lb);
    int t, i;
    i = pc * 16 + b;
    t = mx(lb, row_next);
    t = mx(t, bk_idle[i]);
    t = mx(t, bk_act[i] + C_tRC);
    t = mx(t, bk_refu[i]);
    t = mx(t, pc_refu[pc]);
    if (pc_lastact[pc] > BIG / 2 && pc_lastact_b[pc] != b) t = mx(t, pc_lastact[pc] + rrd(pc_lastact_b[pc], b));
    if (pc_lrefsb[pc] > BIG / 2) begin
      if (pc_lrefsb_b[pc] == b || pc_setend[pc] == pc_lrefsb[pc]) t = mx(t, pc_lrefsb[pc] + C_tRFCSB);
      else t = mx(t, pc_lrefsb[pc] + C_tRREFD);
    end
    t = mx(t, pc_faw[pc][0] + C_tFAW);
    return e_gate(t);
  endfunction
  // all banks of all pseudo channels idle, data drained
  function automatic int e_quiet(input int lb);
    int t;
    t = mx(lb, mx(row_next, col_next));
    for (int p = 0; p < NPC; p++) begin
      t = mx(t, pc_refu[p]);
      for (int b = 0; b < NB; b++) begin
        t = mx(t, bk_idle[p * 16 + b]);
        t = mx(t, bk_refu[p * 16 + b]);
        t = mx(t, bk_act[p * 16 + b] + C_tRC);
      end
      if (pc_lastcol[p] > BIG / 2) t = mx(t, pc_lastcol[p] + P_RL + P_WL + P_BL + C_tWR + C_tRP + 4);
    end
    return t;
  endfunction

  // ---------------------------------------------------------------------------------------------------- scoreboard updates + planning of one command
  task automatic do_act(input int pc, input int b, input int ri, input int lb, output int t);
    int i, j;
    i = pc * 16 + b;
    t = e_act(pc, b, lb);
    put_act(t, pc, b, ri);
    bk_open[i] = ri;
    bk_act[i] = t;
    pc_lastact[pc] = t;
    pc_lastact_b[pc] = b;
    for (j = 0; j < 3; j++) pc_faw[pc][j] = pc_faw[pc][j + 1];
    pc_faw[pc][3] = t;
    row_next = t + 1;
    last_dep = mx(last_dep, t);
    n_act = n_act + 1;
  endtask
  task automatic do_pre(input int pc, input int b, input int lb, output int t);
    int i;
    i = pc * 16 + b;
    t = e_pre(pc, b, lb);
    put_pre(t, pc, b);
    bk_open[i] = -1;
    bk_idle[i] = t + C_tRP;
    bk_rd[i] = BIG;
    bk_wre[i] = BIG;
    row_next = t + 1;
    last_dep = mx(last_dep, t);
  endtask
  task automatic do_col(input int pc, input int b, input logic wr, input logic ap, input int col, input int lb, output int t);
    int i, ri, start;
    i = pc * 16 + b;
    ri = bk_open[i];
    t = e_col(pc, b, wr, lb);
    put_col(t, wr, ap, pc, b, col);
    if (wr) plan_wdata(t, pc, b, ri, col, 1); else plan_rdata(t, pc, b, ri, col);
    pc_lastcol[pc] = t;
    pc_lastcol_rd[pc] = wr ? 0 : 1;
    pc_lastcol_b[pc] = b;
    col_next = t + 1;
    last_col_any = t;
    last_dep = mx(last_dep, t);
    if (wr) begin bk_wre[i] = t + P_WL + P_BL / 2; n_wr = n_wr + 1; end
    else begin bk_rd[i] = t; n_rd = n_rd + 1; end
    if (ap) begin
      // auto precharge: the bank is idle again tRP after max(command + tRTP | write end + tWR, ACT + tRAS)
      start = wr ? (t + P_WL + P_BL / 2 + C_tWR) : (t + C_tRTP);
      start = mx(start, bk_act[i] + P_RAS);
      bk_open[i] = -1;
      bk_idle[i] = start + C_tRP + 1;
      bk_rd[i] = BIG;
      bk_wre[i] = BIG;
    end
  endtask
  task automatic do_ref(input int pc, input int lb, output int t);
    t = e_ref(pc, lb);
    put_ref(t, pc);
    pc_refu[pc] = t + C_tRFC;
    pc_lref[pc] = t;
    pc_lrefsb[pc] = BIG;
    pc_sbcnt[pc] = 0;
    for (int b = 0; b < 16; b++) pc_sbdone[pc][b] = 0;
    row_next = t + 1;
    last_dep = mx(last_dep, t);
    n_ref = n_ref + 1;
  endtask
  task automatic do_refsb(input int pc, input int b, input int lb, output int t);
    int j;
    t = e_refsb(pc, b, lb);
    put_refsb(t, pc, b);
    bk_refu[pc * 16 + b] = t + C_tRFCSB;
    pc_lrefsb[pc] = t;
    pc_lrefsb_b[pc] = b;
    for (j = 0; j < 3; j++) pc_faw[pc][j] = pc_faw[pc][j + 1];
    pc_faw[pc][3] = t;
    pc_sbdone[pc][b] = 1;
    pc_sbcnt[pc] = pc_sbcnt[pc] + 1;
    if (pc_sbcnt[pc] == NB) begin
      pc_sbcnt[pc] = 0;
      for (int k = 0; k < 16; k++) pc_sbdone[pc][k] = 0;
      pc_setend[pc] = t;
    end
    row_next = t + 1;
    last_dep = mx(last_dep, t);
    n_refsb = n_refsb + 1;
  endtask
  task automatic do_mrs(input int ma, input logic [7:0] op, input int lb, output int t);
    t = e_quiet(mx(lb, last_mrs + C_tMRD));
    t = mx(t, last_mrs + C_tMRD);
    t = mx(t, e_gate(0));
    put_mrs(t, ma, op);
    last_mrs = t;
    gate_mod = t + C_tMOD;
    col_next = t + 1;
    last_dep = mx(last_dep, t);
    n_mrs = n_mrs + 1;
  endtask

  // ---------------------------------------------------------------------------------------------------- random programs
  int last_pc, last_bank;
  task automatic pick_bank(output int pc, output int b);
    int x;
    rndi(NPC, pc);
    rndi(NB, b);
    rndi(4, x);
    // sometimes the same bank group as the previous program (tRRDL / tCCDL), sometimes a different one
    if (x == 0) begin rndi(P_BANKS_PER_BG, x); b = bgof(last_bank) * P_BANKS_PER_BG + x; end
    if (b >= NB) b = NB - 1;
    last_bank = b;
  endtask
  task automatic one_col(input int pc, input int b, input logic ap_last, input logic is_last, output int t);
    int col, w;
    logic wr;
    rndi(NCOL, col);
    rndi(2, w);
    wr = w[0];
    do_col(pc, b, wr, ap_last && is_last, col, 0, t);
  endtask
  task automatic prog_access(input int pc, input int b);
    int ri, nc, ap, t, k;
    rndi(NRI, ri);
    rndi(4, nc);
    nc = nc + 1;
    rndi(3, ap);
    do_act(pc, b, ri, 0, t);
    for (k = 0; k < nc; k++) one_col(pc, b, ap == 0, k == nc - 1, t);
    if (ap != 0) do_pre(pc, b, 0, t);
  endtask
  task automatic prog_pair(input int pc, input int b1, input int b2);
    int ri1, ri2, t, k, nc, ap;
    rndi(NRI, ri1);
    rndi(NRI, ri2);
    rndi(3, nc);
    nc = nc + 1;
    do_act(pc, b1, ri1, 0, t);
    do_act(pc, b2, ri2, 0, t);
    for (k = 0; k < nc; k++) begin
      one_col(pc, b1, 0, 0, t);
      one_col(pc, b2, 0, 0, t);
    end
    do_pre(pc, b1, 0, t);
    do_pre(pc, b2, 0, t);
  endtask
  task automatic prog_faw(input int pc);
    int t, k, ri;
        for (k = 0; k < 5; k++) begin rndi(NRI, ri); do_act(pc, ((k * 5 + 3) % NB), ri, 0, t); end
    for (k = 0; k < 5; k++) begin one_col(pc, ((k * 5 + 3) % NB), 0, 0, t); do_pre(pc, ((k * 5 + 3) % NB), 0, t); end
  endtask
  task automatic prog_refab(input int pc);
    int t;
    do_ref(pc, 0, t);
  endtask
  task automatic prog_refsb_set(input int pc);
    int t;
    for (int k = 0; k < NB; k++) do_refsb(pc, (k * 5) % NB, 0, t);
  endtask
  task automatic prog_mrs();
    int t;
    do_mrs(1, P_MR1, 0, t);
  endtask
  // power-down: CKE low from PDE for `hold` cycles, exit RNOP/CNOP; the next command waits tXP
  task automatic prog_pd();
    int t, hold, x;
    rndi(30, hold);
    hold = hold + mx(C_tCKE + 2, C_tCPDED + 2);
    t = e_quiet(row_next + 1);
    t = mx(t, last_dep + 1);
    t = mx(t, mx(gate_mod, mx(gate_xp, gate_xs)));
    t = mx(t, last_exit + C_tCKE + 2);
    set_row(t, 7'b0000111, 7'b0);
    cke_a[t] = 0;
    for (int k = 1; k < hold; k++) cke_a[t + k] = 0;
    x = t + hold;
    set_row(x, 7'b0000111, 7'b0);               // exit: RNOP with CKE HIGH
    gate_xp = x + C_tXP;
    last_exit = x;
    row_next = x + 1;
    col_next = mx(col_next, x + 1);
    last_dep = x;
    n_pd = n_pd + 1;
  endtask
  task automatic prog_sr();
    int t, hold, x, tr;
    rndi(30, hold);
    hold = hold + C_tCKESR + C_tCKSRE + 4;
    t = e_quiet(row_next + 1);
    t = mx(t, last_dep + 1);
    t = mx(t, mx(gate_mod, mx(gate_xp, gate_xs)));
    t = mx(t, last_exit + C_tCKE + 2);
    for (int p = 0; p < NPC; p++) t = mx(t, pc_lref[p] + 1);
    set_row(t, 7'b0000100, {2'b0, 1'b1, 1'b0, 3'b0});   // REF encoding with CKE LOW (the pseudo channel bit is don't care)
    cke_a[t] = 0;
    for (int k = 1; k < hold; k++) cke_a[t + k] = 0;
    x = t + hold;
    set_row(x, 7'b0000111, 7'b0);
    gate_xs = x + C_tXS;
    gate_xp = x + C_tXS;
    last_exit = x;
    row_next = x + 1;
    col_next = mx(col_next, x + 1);
    last_dep = x;
    n_sr = n_sr + 1;
    // the extra REFRESH after the exit (before the next self refresh entry)
    for (int p = 0; p < NPC; p++) begin do_ref(p, 0, tr); end
  endtask

  // ---------------------------------------------------------------------------------------------------- directed negative programs
  // Every program starts from a quiet idle state at S and issues ONE command one clock earlier than the limit of the rule under test.
  // `a` is the second cycle of an ACT.
  function automatic int negrule(input int n);
    return n;
  endfunction
  task automatic put_act_raw(input int t, input int b, input int ri);
    put_act(t, 0, b, ri);
  endtask
  task automatic neg_program(input int n);
    int S, a, t, w, p0, b1, b4;
    S = e_quiet(row_next) + QUIET;
    b1 = 1;
    b4 = P_BANKS_PER_BG;
    a = S;
    // by id of tools/hbm2/negs.tsv
    case (n)
      1: begin put_act(a, 0, 0, 0); put_col(a + C_tRCDRD - 1, 0, 0, 0, 0, 1); plan_rdata(a + C_tRCDRD - 1, 0, 0, 0, 1); put_pre(a + 200, 0, 0); end
      2: begin put_act(a, 0, 0, 0); put_col(a + C_tRCDWR - 1, 1, 0, 0, 0, 1); plan_wdata(a + C_tRCDWR - 1, 0, 0, 0, 1, 0); put_pre(a + 200, 0, 0); end
      3: begin
        p0 = a + mx(C_tRAS, C_tRC - C_tRP + 1);
        put_act(a, 0, 0, 0); put_pre(p0, 0, 0); put_act(p0 + C_tRP - 1, 0, 0, 1); put_pre(p0 + 300, 0, 0);
      end
      4: begin put_act(a, 0, 0, 0); put_pre(a + C_tRAS - 1, 0, 0); end
      5: begin put_act(a, 0, 0, 0); put_pre(a + C_tRAS, 0, 0); put_act(a + C_tRC - 1, 0, 0, 1); put_pre(a + C_tRC + 300, 0, 0); end
      6: begin put_act(a, 0, 0, 0); put_act(a + C_tRRDL - 1, 0, b1, 0); put_pre(a + 200, 0, 0); put_pre(a + 202, 0, b1); end
      7: begin put_act(a, 0, 0, 0); put_act(a + C_tRRDS - 1, 0, b4, 0); put_pre(a + 200, 0, 0); put_pre(a + 202, 0, b4); end
      8: begin
        // five ACTs to different banks of alternating groups at the minimum tRRD spacing, the fifth one clock before tFAW expires
        put_act(a, 0, 0, 0); put_act(a + C_tRRDS, 0, b4, 0); put_act(a + 2 * C_tRRDS, 0, 2 * b4, 0); put_act(a + 3 * C_tRRDS, 0, 3 * b4, 0);
        put_act(a + C_tFAW - 1, 0, 1, 0);
        for (int k = 0; k < 5; k++) put_pre(a + 300 + 2 * k, 0, (k < 4) ? k * b4 : 1);
      end
      9: begin
        put_act(a, 0, 0, 0); put_col(a + C_tRCDRD, 0, 0, 0, 0, 1); plan_rdata(a + C_tRCDRD, 0, 0, 0, 1);
        put_col(a + C_tRCDRD + C_tCCDL - 1, 0, 0, 0, 0, 2); plan_rdata(a + C_tRCDRD + C_tCCDL - 1, 0, 0, 0, 2); put_pre(a + 300, 0, 0);
      end
      10: begin
        put_act(a, 0, 0, 0); put_col(a + C_tRCDWR, 1, 0, 0, 0, 1); plan_wdata(a + C_tRCDWR, 0, 0, 0, 1, 0);
        w = a + C_tRCDWR + P_WL + P_BL / 2 + C_tWTRL - 1;
        put_col(w, 0, 0, 0, 0, 1); plan_rdata(w, 0, 0, 0, 1); put_pre(a + 300, 0, 0);
      end
      11: begin
        w = mx(a + C_tRCDWR, a + C_tRAS - (P_WL + P_BL / 2 + C_tWR - 1));
        put_act(a, 0, 0, 0); put_col(w, 1, 0, 0, 0, 1); plan_wdata(w, 0, 0, 0, 1, 0); put_pre(w + P_WL + P_BL / 2 + C_tWR - 1, 0, 0);
      end
      12, 23: begin
        w = mx(a + C_tRCDRD, a + C_tRAS - C_tRTP + 1);
        put_act(a, 0, 0, 0); put_col(w, 0, 0, 0, 0, 1); plan_rdata(w, 0, 0, 0, 1); put_pre(w + C_tRTP - 1, 0, 0);
      end
      13: begin put_ref(S, 0); put_act(S + C_tRFC - 1, 0, 0, 0); put_pre(S + C_tRFC + 300, 0, 0); end
      14: begin put_refsb(S, 0, 0); put_act(S + C_tRFCSB - 1, 0, 0, 0); put_pre(S + C_tRFCSB + 300, 0, 0); end
      15: begin put_refsb(S, 0, 0); put_refsb(S + C_tRREFD - 1, 0, 1); end
      16: begin
        set_row(S, 7'b0000111, 7'b0); for (int k = 0; k < 12; k++) cke_a[S + k] = 0;
        set_row(S + 12, 7'b0000111, 7'b0);
        put_act(S + 12 + C_tXP, 0, 0, 0); put_pre(S + 12 + C_tXP + 300, 0, 0);
      end
      17: begin
        w = C_tCKESR + C_tCKSRE + 8;
        set_row(S, 7'b0000100, {2'b0, 1'b1, 1'b0, 3'b0}); for (int k = 0; k < w; k++) cke_a[S + k] = 0;
        set_row(S + w, 7'b0000111, 7'b0);
        put_act(S + w + C_tXS, 0, 0, 0); put_pre(S + w + C_tXS + 300, 0, 0);
      end
      18: begin put_mrs(S, 1, P_MR1); put_act(S + C_tMOD, 0, 0, 0); put_pre(S + C_tMOD + 300, 0, 0); end
      19: begin
        put_act(a, 0, 0, 0); put_act(a + C_tRRDS, 0, b4, 0);
        w = a + C_tRCDRD + C_tRRDS + 4;
        put_col(w, 0, 0, 0, 0, 1); plan_rdata(w, 0, 0, 0, 1);
        put_col(w + C_tCCDS - 1, 0, 0, 0, b4, 1); plan_rdata(w + C_tCCDS - 1, 0, b4, 0, 1);
        put_pre(a + 300, 0, 0); put_pre(a + 302, 0, b4);
      end
      20: begin
        put_act(a, 0, 0, 0); put_act(a + C_tRRDS, 0, b4, 0);
        w = a + C_tRCDWR + C_tRRDS + 4;
        put_col(w, 1, 0, 0, 0, 1); plan_wdata(w, 0, 0, 0, 1, 0);
        t = w + P_WL + P_BL / 2 + C_tWTRS - 1;
        put_col(t, 0, 0, 0, b4, 1); plan_rdata(t, 0, b4, 0, 1);
        put_pre(a + 300, 0, 0); put_pre(a + 302, 0, b4);
      end
      21: begin
        put_act(a, 0, 0, 0); put_col(a + C_tRCDRD, 0, 0, 0, 0, 1); plan_rdata(a + C_tRCDRD, 0, 0, 0, 1);
        w = a + C_tRCDRD + C_tRTW - 1;
        put_col(w, 1, 0, 0, 0, 2); plan_wdata(w, 0, 0, 0, 2, 0); put_pre(a + 300, 0, 0);
      end
      22: begin
        // implicit precharge (pseudo channel mode): ACT to an open bank, then a READ one clock before tRP + tRCD
        put_act(a, 0, 0, 0);
        t = a + mx(C_tRAS, C_tRC);
        put_act(t, 0, 0, 1);
        w = t + P_IMPRE_TRP + C_tRCDRD - 1;
        put_col(w, 0, 0, 0, 0, 1); plan_rdata(w, 0, 0, 1, 1); put_pre(w + 300, 0, 0);
      end
      24: begin
        // a command inside the tCPDED window after power-down entry
        set_row(S, 7'b0000111, 7'b0); for (int k = 0; k < 14; k++) cke_a[S + k] = 0;
        put_pre(S + 1, 0, 0);
        set_row(S + 14, 7'b0000111, 7'b0);
      end
      25: begin
        set_row(S, 7'b0000111, 7'b0); for (int k = 0; k < C_tCKE - 1; k++) cke_a[S + k] = 0;
        set_row(S + C_tCKE - 1, 7'b0000111, 7'b0);
      end
      26: begin
        // pseudo channel 0 is refreshed one clock too late (9 x tREFI + 1 after its previous REFRESH); pseudo channel 1 stays on time
        t = e_ref(0, S);
        put_ref(t, 0);
        put_ref(t + 9 * C_TREFI + 1, 0);
        if (NPC == 2) begin
          put_ref(t + 2, 1);
          for (int j = 1; j <= 9; j++) put_ref(t + 2 + j * C_TREFI, 1);
        end
      end
      default: begin
        $display("HBM2 CTRL: unknown +NEG=%0d", n);
        $finish;
      end
    endcase
    cc_end = S + 1200;
    if (n == 26) cc_end = S + 9 * C_TREFI + 200;
  endtask

  // ---------------------------------------------------------------------------------------------------- engine
  logic uck = 0;
  initial forever begin uck = 1; #(UI / 2); uck = 0; #(UI - UI / 2); end

  int tk = 0;
  logic run = 0;
  int seed_neg;
  int ntxn;

  function automatic logic [127:0] decode_dbi(input logic [127:0] d, input logic [15:0] dbi);
    logic [127:0] o;
    o = d;
    for (int k = 0; k < 16; k++) if (dbi[k] === 1'b1) o[8 * k +: 8] = ~d[8 * k +: 8];
    return o;
  endfunction

  int cy, hh;
  logic [127:0] got;
  always @(posedge uck) begin
    if (run) begin
      cy = tk / 4;
      // ---- clock
      if ((tk & 3) == 0) begin ck_t = 1; ck_c = 0; end
      else if ((tk & 3) == 2) begin ck_t = 0; ck_c = 1; end
      // ---- WDQS edges (at the clock edges)
      if ((tk & 1) == 0) begin
        hh = tk / 2;
        for (int d = 0; d < 4; d++) if (wq_m[hh][d]) begin wdqs_t[d] = ((hh & 1) == 0); wdqs_c[d] = ((hh & 1) != 0); end
      end
      // ---- read data of the edge one UI ago is stable now
      if ((tk & 1) == 1) begin
        hh = (tk - 1) / 2;
        if (rd_bm[hh] != 0) begin
          got = decode_dbi(dq_i, dbi_i);
          for (int k = 0; k < 16; k++) if (rd_bm[hh][k]) begin
            n_chk = n_chk + 1;
            if (^got[8 * k +: 8] === 1'bx || got[8 * k +: 8] !== rd_ex[hh][8 * k +: 8]) begin
              n_mism = n_mism + 1;
              if (n_mism <= 8) $display("HBM2 CTRL MISMATCH edge %0d byte %0d got %h want %h", hh, k, got[8 * k +: 8], rd_ex[hh][8 * k +: 8]);
            end
          end
        end
      end
      // ---- command / address bits for the edge UI after this tick (odd ticks): rising bits of the next cycle at tick 4c+3, falling bits at 4c+1
      if ((tk & 3) == 3) begin
        r = row_r[cy + 1]; c = col_r[cy + 1]; cke = cke_a[cy + 1]; reset_n = rst_a[cy + 1];
      end else if ((tk & 3) == 1) begin
        r = row_f[cy]; c = col_f[cy];
      end
      // ---- write data centred on the next edge
      if ((tk & 1) == 1) begin
        hh = (tk + 1) / 2;
        byte_oe = wd_bm[hh];
        for (int k = 0; k < 16; k++) if (wd_bm[hh][k]) begin dq_o[8 * k +: 8] = wd_dq[hh][8 * k +: 8]; dm_o[k] = wd_dm[hh][k]; dbi_o[k] = 1'b0; end
      end
      tk = tk + 1;
      if (tk > 4 * (cc_end + 50)) run = 0;
    end
  end

  task automatic wait_run_end();
    while (run) @(negedge uck);
  endtask

  initial begin : main
    int t, x, k, pc, b, kind, nrefs, init_c, tmp;
    ck_t = 0; ck_c = 1; cke = 0; reset_n = 0; r = 7'b0000111; c = 9'b000000111; rr = 0; rc = 0;
    dq_o = '0; byte_oe = '0; dm_o = '0; dbi_o = '0; wdqs_t = '0; wdqs_c = 4'b1111;
    done = 0; n_chk = 0; n_mism = 0; n_wr = 0; n_rd = 0; n_ref = 0; n_refsb = 0; n_pd = 0; n_sr = 0; n_mrs = 0; n_act = 0; n_conf = 0;
    begin int sv; sv = SEED; if ($value$plusargs("SEED=%d", sv)) ; rs = 64'h1234_5678_9abc_def1 ^ (64'(sv) * 64'h9e37_79b9_7f4a_7c15); end
    seed_neg = NEG;
    if ($value$plusargs("NEG=%d", seed_neg)) ;
    ntxn = NTXN;
    if ($value$plusargs("NTXN=%d", ntxn)) ;
    if ($value$plusargs("DBG=%d", dbg_c)) ;
    for (int i = 0; i < MAXC; i++) begin
      row_r[i] = 7'b0000111; row_f[i] = 7'b0000100; col_r[i] = 9'b000000111; col_f[i] = 9'b000000100;
      cke_a[i] = 1; rst_a[i] = 1; row_v[i] = 0; col_v[i] = 0;
    end
    for (int i = 0; i < 2 * MAXC; i++) begin wq_m[i] = 0; wd_dq[i] = 0; wd_bm[i] = 0; wd_dm[i] = 0; rd_bm[i] = 0; rd_ex[i] = 0; end
    for (int i = 0; i < NPC * 16 * NRI * NCOL * 64; i++) sb[i] = 0;
    for (int i = 0; i < 32; i++) begin bk_open[i] = -1; bk_act[i] = BIG; bk_idle[i] = 0; bk_rd[i] = BIG; bk_wre[i] = BIG; bk_refu[i] = 0; end
    for (int p = 0; p < 2; p++) begin
      pc_lastact[p] = BIG; pc_lastact_b[p] = 0; pc_lastcol[p] = BIG; pc_lastcol_rd[p] = 0; pc_lastcol_b[p] = 0; pc_lrefsb[p] = BIG;
      pc_lrefsb_b[p] = 0; pc_setend[p] = BIG; pc_refu[p] = 0; pc_lref[p] = 0; pc_sbcnt[p] = 0;
      for (int j = 0; j < 4; j++) pc_faw[p][j] = BIG;
      for (int j = 0; j < 16; j++) pc_sbdone[p][j] = 0;
    end
    gate_mod = 0; gate_xp = 0; gate_xs = 0; gate_xsmrs = 0; last_mrs = BIG; last_col_any = BIG; last_dep = 0; last_exit = BIG;
    last_pc = 0; last_bank = 0;

    // ---------------------------------------------------------------- power-up (JESD235D 4.1): RESET_n LOW with CKE LOW and a running clock
    init_c = (RESET_PS + P_TCK_PS - 1) / P_TCK_PS + 4;
    for (int i = 0; i < init_c; i++) begin cke_a[i] = 0; rst_a[i] = 0; end
    k = init_c + (INIT3_PS + P_TCK_PS - 1) / P_TCK_PS + 2;     // RESET_n HIGH at init_c, CKE LOW for tINIT3
    for (int i = init_c; i < k; i++) cke_a[i] = 0;
    // CKE HIGH with RNOP / CNOP at cycle k; first MRS tINIT5 later
    x = k + C_tINIT5 + 4;
    row_next = k + 1; col_next = k + 1; last_dep = k;
    for (int i = 0; i < 6; i++) begin
      case (i)
        0: do_mrs(3, P_MR3, x, t);
        1: begin if (P_PC) do_mrs(6, P_MR6, x, t); else t = x - C_tMOD; end
        2: do_mrs(2, P_MR2, x, t);
        3: do_mrs(1, P_MR1, x, t);
        4: do_mrs(4, P_MR4, x, t);
        default: do_mrs(0, P_MR0, x, t);
      endcase
      x = t + C_tMOD;
    end
    n_mrs = 0;
    for (int p = 0; p < NPC; p++) begin pc_lref[p] = row_next; end
    n_mrs = 0;

    // ---------------------------------------------------------------- random traffic
    for (int i = 0; i < ntxn && row_next < MAXC - 4000 - 2 * REFI; i++) begin
      for (int p = 0; p < NPC; p++) if (row_next - pc_lref[p] >= REFI) begin
        rndi(3, kind);
        if (kind == 0) prog_refsb_set(p);
        prog_refab(p);
      end
      if (PD_EVERY != 0 && (i % PD_EVERY) == PD_EVERY - 1) prog_pd();
      else if (SR_EVERY != 0 && (i % SR_EVERY) == SR_EVERY - 1) prog_sr();
      else if (MRS_EVERY != 0 && (i % MRS_EVERY) == MRS_EVERY - 1) prog_mrs();
      else begin
        rndi(10, kind);
        pick_bank(pc, b);
        if (kind < 5) prog_access(pc, b);
        else if (kind < 8) begin
          rndi(NB, tmp);
          if (tmp == b) tmp = (b + 1) % NB;
          prog_pair(pc, b, tmp);
        end else if (kind == 8) prog_faw(pc);
        else prog_access(pc, b);
      end
    end
    cc_end = mx(row_next, col_next) + P_RL + P_WL + 40;
    if (seed_neg != 0 && seed_neg < 200) neg_program(seed_neg);     // ids from 200 on are the IEEE 1500 port negatives of the testbench driver
    if (cc_end >= MAXC - 8) begin $display("HBM2: FAIL (plan exceeds MAXC)"); done = 1; end
    // ---------------------------------------------------------------- play
    run = 1;
    wait_run_end();
    #(10 * UI);
    done = 1;
  end
endmodule
