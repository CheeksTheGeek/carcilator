// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// HBM3 reference controller for one channel (both pseudo channels), written from JESD238B.01 only. It drives CK, the row bus R[9:0], the
// column bus C[7:0], APAR/ARFU, WDQS and the write data pins, and checks every read against a scoreboard.
//
// Structure (docs/design/hbm3.md E2E-HBM3): the controller runs on a UI tick (tCK/4). A SLOT is a randomly chosen group of programs (an
// access program per pseudo channel, or a refresh / power-down / self-refresh / mode-register program for both). Each program is a list of
// row and column beats (half-cycle positions) whose spacings are EXACTLY the limits the device model enforces (HC_* of hbm3_params.svh:
// Channel::limit_hc), rounded up to the next rising edge; the plan of one program is placed in the ring buffer (command beats, WDQS grid,
// write data, read expectations) at an offset that avoids every beat and data tick already used. +NEG=<n> shortens ONE spacing of every
// program of one kind by one clock (listed in tools/hbm3/run_all.sh): the model must report exactly that rule.
`timescale 1ps/1ps
module hbm3_ref_ctrl #(
  parameter int NTXN = 2000,
  parameter int SEED = 1,
  parameter int NEG = 0,
  parameter int RESET_PS = 2000000,
  parameter int INIT3_PS = 2000000,
  parameter int REF_EVERY_PS = 3900000,
  parameter int PD_EVERY = 0,
  parameter int SR_EVERY = 0,
  parameter int MRS_EVERY = 0,
  parameter int TRACE = 0
) (
  output logic ck_t, output logic ck_c, output logic reset_n,
  output logic [9:0] r, output logic [7:0] c, output logic apar, output logic arfu,
  output logic [63:0] dq_o, output logic [1:0] dq_oe,
  output logic [7:0] dbi_o, output logic [1:0] dbi_oe,
  output logic [3:0] ecc_o, output logic [1:0] ecc_oe,
  output logic [1:0] dpar_o, output logic [1:0] dpar_oe,
  output logic [1:0] wdqs_t, output logic [1:0] wdqs_c,
  input logic [63:0] dq_i, input logic [7:0] dbi_i, input logic [3:0] ecc_i, input logic [3:0] sev_i, input logic [1:0] dpar_i,
  output logic done,
  output int n_chk, output int n_mism, output int n_wr, output int n_rd, output int n_refab, output int n_refpb,
  output int n_pd, output int n_sr, output int n_mrs, output int n_slots, output int n_conf
);
`include "hbm3_params.svh"

  // ---------------------------------------------------------------------------------------------------- constants
  localparam int UI = P_UI_PS;
  localparam int RB = 16384;               // ring buffer ticks
  localparam int SBN = 65536;
  localparam int GAP_HC = HC_tRC + HC_tWRPDE + HC_tRDSRE + HC_tRP + HC_tWRMRS + 40;

  // ---------------------------------------------------------------------------------------------------- PRNG
  logic [63:0] rs;
  function automatic logic [63:0] nxt(input logic [63:0] s);
    logic [63:0] x;
    x = s;
    x = x ^ (x << 13);
    x = x ^ (x >> 7);
    x = x ^ (x << 17);
    return x;
  endfunction
  task automatic rnd(output logic [63:0] x);
    rs = nxt(rs);
    x = rs;
  endtask
  task automatic rndi(input int m, output int x);
    logic [63:0] t;
    rnd(t);
    x = int'(t[40:8] % m);
  endtask

  // ---------------------------------------------------------------------------------------------------- command encodings (Tables 30, 31)
  function automatic int up2(input int h);
    return h + (h & 1);
  endfunction
  function automatic logic [9:0] rc_bank(input logic [2:0] op, input int pc, input int sid, input int ba);
    logic [3:0] b;
    logic [1:0] s;
    b = ba[3:0];
    s = sid[1:0];
    return {b[3], b[2], b[1], b[0], s[1], s[0], pc[0], op};
  endfunction
  function automatic logic [9:0] rc_act(input int pc, input int sid, input int ba);
    return rc_bank(3'b110, pc, sid, ba);
  endfunction
  function automatic logic [9:0] rc_pre(input int pc, input int sid, input int ba);
    return rc_bank(3'b001, pc, sid, ba);
  endfunction
  function automatic logic [9:0] rc_refpb(input int pc, input int sid, input int ba);
    return rc_bank(3'b000, pc, sid, ba);
  endfunction
  function automatic logic [9:0] rc_refab(input int pc);
    return {6'b0, pc[0], 3'b011};
  endfunction
  function automatic logic [9:0] rb2(input int row);
    logic [14:0] rw;
    rw = row[14:0];
    return {1'b0, rw[14:8], 2'b11};
  endfunction
  function automatic logic [9:0] rb3(input int row);
    logic [14:0] rw;
    rw = row[14:0];
    return {rw[7:0], 2'b11};
  endfunction
  function automatic logic [7:0] cc1(input logic wr, input logic ap, input int pc, input int sid, input int ba);
    logic [1:0] s;
    logic [3:0] b;
    s = sid[1:0];
    b = ba[3:0];
    return {b[0], s[1], s[0], pc[0], ap, ~wr, 1'b0, 1'b1};
  endfunction
  function automatic logic [7:0] cc2(input int ba, input int col);
    logic [3:0] b;
    logic [4:0] cl;
    b = ba[3:0];
    cl = col[4:0];
    return {cl, b[3:1]};
  endfunction
  function automatic logic [7:0] mrs1(input int ma, input logic [7:0] op);
    logic [4:0] m;
    m = ma[4:0];
    return {m[0], op[7], op[6], op[5], m[4], 3'b000};
  endfunction
  function automatic logic [7:0] mrs2(input int ma, input logic [7:0] op);
    logic [4:0] m;
    m = ma[4:0];
    return {op[4:0], m[3:1]};
  endfunction
  function automatic int rowof(input int ri);
    return (ri * 1031 + 7) % P_ROWS;
  endfunction
  function automatic int keyof(input int pc, input int bank, input int ri, input int col);
    return (pc << 15) | (bank << 9) | (ri << 5) | col;
  endfunction

  // ---------------------------------------------------------------------------------------------------- ring buffer (per UI tick)
  logic        row_v [0:RB-1];
  logic [9:0]  row_c [0:RB-1];
  logic        col_v [0:RB-1];
  logic [7:0]  col_c [0:RB-1];
  logic        wd_set [0:1][0:RB-1];
  logic        wd_lv  [0:1][0:RB-1];
  logic        dw_en  [0:1][0:RB-1];
  logic [31:0] dw_dq  [0:1][0:RB-1];
  logic [3:0]  dw_dbi [0:1][0:RB-1];
  logic [1:0]  dw_ecc [0:1][0:RB-1];
  logic        dp_en  [0:1][0:RB-1];
  logic        dp_bit [0:1][0:RB-1];
  logic        rd_v   [0:1][0:RB-1];
  logic [31:0] rd_dq  [0:1][0:RB-1];
  logic [1:0]  rd_ecc [0:1][0:RB-1];
  logic [2:0]  rd_k   [0:1][0:RB-1];
  logic        rd_b   [0:1][0:RB-1];
  logic        rp_v   [0:1][0:RB-1];
  logic [2:0]  rp_k   [0:1][0:RB-1];
  logic        rp_b   [0:1][0:RB-1];
  // captured read data (for the read parity check), two bursts deep
  logic [31:0] cp_dq  [0:1][0:1][0:7];
  logic [3:0]  cp_dbi [0:1][0:1][0:7];
  logic [1:0]  cp_ecc [0:1][0:1][0:7];

  // ---------------------------------------------------------------------------------------------------- scoreboard
  logic [271:0] sb [0:SBN-1];
  logic         sb_v [0:SBN-1];
  int           wk [0:1][0:4095];
  int           wk_n [0:1];

  // ---------------------------------------------------------------------------------------------------- the engine
  logic uck = 0;
  initial forever begin uck = 1; #(UI / 2); uck = 0; #(UI - UI / 2); end

  int  n = 0;
  logic run = 0;
  logic init_mode = 0;
  int  stop_tick = -1;
  logic burst_id [0:1];
  int  neg;
  int  ntxn;

  initial begin
    ck_t = 0; ck_c = 1; reset_n = 0; r = 10'b0000001010; c = 8'b00000111; apar = 0; arfu = 0;
    dbi_oe = '0; ecc_oe = '0; dpar_oe = '0; dq_oe = '0; wdqs_t = '0; wdqs_c = 2'b11;
    done = 0; n_chk = 0; n_mism = 0; n_wr = 0; n_rd = 0; n_refab = 0; n_refpb = 0; n_pd = 0; n_sr = 0; n_mrs = 0; n_slots = 0; n_conf = 0;
    for (int i = 0; i < RB; i++) begin
      row_v[i] = 0; col_v[i] = 0;
      for (int p = 0; p < 2; p++) begin
        wd_set[p][i] = 0; wd_lv[p][i] = 0; dw_en[p][i] = 0; dp_en[p][i] = 0; rd_v[p][i] = 0; rp_v[p][i] = 0;
      end
    end
    for (int i = 0; i < SBN; i++) sb_v[i] = 0;
    wk_n[0] = 0; wk_n[1] = 0;
    burst_id[0] = 0; burst_id[1] = 0;
    rs = 64'h1234_5678_9abc_def1 ^ (64'(SEED) * 64'h9e37_79b9_7f4a_7c15);
    begin : seed_arg   // +SEED=<n> replaces the SEED parameter (the default stimulus is unchanged without it)
      int v;
      if ($value$plusargs("SEED=%d", v)) rs = 64'h1234_5678_9abc_def1 ^ (64'(v) * 64'h9e37_79b9_7f4a_7c15);
    end
    neg = NEG;
    if ($value$plusargs("NEG=%d", neg)) ;
    ntxn = NTXN;
    if ($value$plusargs("NTXN=%d", ntxn)) ;
  end

  function automatic int ri_of(input int t);
    return t & (RB - 1);
  endfunction

  // the write data pins of the two pseudo channels, changed UI/2 before the sampling edge
  logic [31:0] dq_r0 = 0, dq_r1 = 0;
  logic [3:0] dbi_r0 = 0, dbi_r1 = 0;
  logic [1:0] ecc_r0 = 0, ecc_r1 = 0;
  logic dpar_r0 = 0, dpar_r1 = 0;
  assign dq_o = {dq_r1, dq_r0};
  assign dbi_o = {dbi_r1, dbi_r0};
  assign ecc_o = {ecc_r1, ecc_r0};
  assign dpar_o = {dpar_r1, dpar_r0};

  task automatic drive_pc(input int p, input int q);
    if (dw_en[p][q]) begin
      if (p == 0) begin dq_r0 <= #(UI / 2) dw_dq[0][q]; dbi_r0 <= #(UI / 2) dw_dbi[0][q]; ecc_r0 <= #(UI / 2) dw_ecc[0][q]; end
      else begin dq_r1 <= #(UI / 2) dw_dq[1][q]; dbi_r1 <= #(UI / 2) dw_dbi[1][q]; ecc_r1 <= #(UI / 2) dw_ecc[1][q]; end
      dq_oe[p] <= #(UI / 2) 1'b1;
      dbi_oe[p] <= #(UI / 2) (P_WDBI != 0);
      ecc_oe[p] <= #(UI / 2) (P_MD != 0);
    end else begin
      dq_oe[p] <= #(UI / 2) 1'b0;
      dbi_oe[p] <= #(UI / 2) 1'b0;
      ecc_oe[p] <= #(UI / 2) 1'b0;
    end
    if (dp_en[p][q]) begin
      if (p == 0) dpar_r0 <= #(UI / 2) dp_bit[0][q]; else dpar_r1 <= #(UI / 2) dp_bit[1][q];
      dpar_oe[p] <= #(UI / 2) 1'b1;
    end else begin
      dpar_oe[p] <= #(UI / 2) 1'b0;
    end
  endtask

  task automatic read_check(input int p, input int q);
    logic [31:0] bv, ex;
    logic [7:0] tx;
    logic [31:0] raw;
    logic [3:0] dbv;
    logic par;
    int k, bi;
    if (rd_v[p][q]) begin
      bv = '0;
      ex = rd_dq[p][q];
      k = int'(rd_k[p][q]);
      bi = rd_b[p][q] ? 1 : 0;
      raw = dq_i[32 * p +: 32];
      dbv = dbi_i[4 * p +: 4];
      for (int by = 0; by < 4; by++) begin
        tx = raw[8 * by +: 8];
        if (P_RDBI != 0 && dbv[by] === 1'b1) tx = ~tx;
        bv[8 * by +: 8] = tx;
      end
      cp_dq[p][bi][k] = raw;
      cp_dbi[p][bi][k] = (P_RDBI != 0) ? dbv : 4'b0;
      cp_ecc[p][bi][k] = (P_MD != 0) ? ecc_i[2 * p +: 2] : 2'b0;
      n_chk = n_chk + 1;
      if (bv !== ex || (^raw) === 1'bx || (P_RDBI != 0 && (^dbv) === 1'bx)) begin
        n_mism = n_mism + 1;
        if (n_mism <= 10) $display("HBM3 CHECK FAIL: pc%0d UI%0d t=%0t read %h expected %h", p, k, $time, bv, ex);
      end
      if (P_MD != 0 && ecc_i[2 * p +: 2] !== rd_ecc[p][q]) begin
        n_mism = n_mism + 1;
        if (n_mism <= 10) $display("HBM3 CHECK FAIL: pc%0d UI%0d t=%0t ECC pins %b expected %b", p, k, $time, ecc_i[2 * p +: 2], rd_ecc[p][q]);
      end
      if (P_SEVR != 0 && k >= 4 && sev_i[2 * p +: 2] !== 2'b00) begin
        n_mism = n_mism + 1;
        if (n_mism <= 10) $display("HBM3 CHECK FAIL: pc%0d UI%0d t=%0t SEV %b expected 00", p, k, $time, sev_i[2 * p +: 2]);
      end
    end
    if (rp_v[p][q]) begin
      k = int'(rp_k[p][q]);
      bi = rp_b[p][q] ? 1 : 0;
      par = ^cp_dq[p][bi][k];
      if (P_RDBI != 0) par = par ^ (^cp_dbi[p][bi][k]);
      if (P_MD != 0) par = par ^ (^cp_ecc[p][bi][k]);
      par = par ^ dpar_i[p];
      n_chk = n_chk + 1;
      if (par !== 1'b0) begin
        n_mism = n_mism + 1;
        if (n_mism <= 10) $display("HBM3 CHECK FAIL: pc%0d UI%0d t=%0t read DPAR parity bad", p, k, $time);
      end
    end
  endtask

  logic [9:0] cur_r;
  logic [7:0] cur_c;
  int eq, eq2;

  always @(posedge uck) begin
    if (run) begin
      // ---- clock
      if ((n & 3) == 0) begin ck_t = 1; ck_c = 0; end
      else if ((n & 3) == 2) begin ck_t = 0; ck_c = 1; end
      // ---- strobes
      for (int p = 0; p < 2; p++) begin
        if (wd_set[p][ri_of(n)]) begin wdqs_t[p] = wd_lv[p][ri_of(n)]; wdqs_c[p] = ~wd_lv[p][ri_of(n)]; end
        else begin wdqs_t[p] = 0; wdqs_c[p] = 1; end
      end
      // ---- read checks: the data of the edge one tick ago is on the bus now
      for (int p = 0; p < 2; p++) read_check(p, ri_of(n - 1));
      // ---- command / address of the NEXT edge (the next tick is an edge when this tick is odd)
      if ((n & 1) == 1) begin
        if (init_mode) begin cur_r = 10'b0000001010; cur_c = 8'b00000111; end
        else begin
          eq = ri_of(n + 1);
          cur_r = row_v[eq] ? row_c[eq] : 10'b0000001111;
          cur_c = col_v[eq] ? col_c[eq] : 8'b00000111;
        end
        r = cur_r;
        c = cur_c;
        arfu = 0;
        apar = (^cur_r) ^ (^cur_c);
      end
      // ---- write data of the NEXT tick, centred on the edge (changes UI/2 before it)
      eq2 = ri_of(n + 1);
      drive_pc(0, eq2);
      drive_pc(1, eq2);
      // ---- retire the entries of two ticks ago
      eq = ri_of(n - 2);
      row_v[eq] = 0; col_v[eq] = 0;
      for (int p = 0; p < 2; p++) begin
        wd_set[p][eq] = 0; dw_en[p][eq] = 0; dp_en[p][eq] = 0; rd_v[p][eq] = 0; rp_v[p][eq] = 0;
      end
      n = n + 1;
      if (n == stop_tick) begin run = 0; stop_tick = -1; end
    end
  end

  // ---------------------------------------------------------------------------------------------------- plan buffers
  localparam int MAXP = 512;
  int          pl_n;
  int          pl_h [0:MAXP-1];
  logic        pl_col [0:MAXP-1];
  logic [9:0]  pl_code [0:MAXP-1];
  int          pl_max;
  localparam int MAXD = 16;
  int          dq_n;
  int          dq_h [0:MAXD-1];
  logic        dq_wr [0:MAXD-1];
  int          dq_pc [0:MAXD-1];
  int          dq_key [0:MAXD-1];
  logic [271:0] dq_val [0:MAXD-1];
  int          plan_pc;

  task automatic pl_reset(input int pc);
    pl_n = 0; dq_n = 0; pl_max = 0; plan_pc = pc;
  endtask
  task automatic pl_row(input int h, input logic [9:0] code);
    pl_h[pl_n] = h; pl_col[pl_n] = 0; pl_code[pl_n] = code; pl_n = pl_n + 1;
    if (h > pl_max) pl_max = h;
  endtask
  task automatic pl_colc(input int h, input logic [7:0] code);
    pl_h[pl_n] = h; pl_col[pl_n] = 1; pl_code[pl_n] = {2'b0, code}; pl_n = pl_n + 1;
    if (h > pl_max) pl_max = h;
  endtask

  // rows of the plan
  task automatic p_act(input int h, input int pc, input int sid, input int ba, input int row);
    pl_row(h, rc_act(pc, sid, ba));
    pl_row(h + 1, rb2(row));
    pl_row(h + 2, rb3(row));
  endtask
  task automatic p_pre(input int h, input int pc, input int sid, input int ba);
    pl_row(h, rc_pre(pc, sid, ba));
  endtask
  // column access with its data event
  task automatic p_col(input int h, input logic wr, input logic ap, input int pc, input int sid, input int ba, input int col, input int key,
                       input logic [271:0] val);
    pl_colc(h, cc1(wr, ap, pc, sid, ba));
    pl_colc(h + 1, cc2(ba, col));
    dq_h[dq_n] = h; dq_wr[dq_n] = wr; dq_pc[dq_n] = pc; dq_key[dq_n] = key; dq_val[dq_n] = val; dq_n = dq_n + 1;
    if (h + 1 > pl_max) pl_max = h + 1;
  endtask
  task automatic p_mrs(input int h, input int ma, input logic [7:0] op);
    pl_colc(h, mrs1(ma, op));
    pl_colc(h + 1, mrs2(ma, op));
  endtask

  // ---------------------------------------------------------------------------------------------------- commit a plan at tick `base`
  function automatic logic data_ok(input int base, input int off);
    // every data event of the plan must find its WDQS grid / data / expectation ticks free (or, for WDQS, the same level)
    logic ok;
    ok = 1;
    for (int i = 0; i < dq_n; i++) begin
      automatic int pc = dq_pc[i];
      automatic int ct = base + (off + dq_h[i]) * 2;
      automatic int an = dq_wr[i] ? ct + (P_WL - 1) * 4 : ct + (P_RL - 2) * 4;
      automatic int ns = dq_wr[i] ? 16 : 20;
      automatic int psh = ((dq_wr[i] ? P_WPAR : P_RPAR) != 0) ? 4 * P_PL : -1;
      for (int s = 0; s < ns + (psh > 0 ? psh : 0); s++) begin
        automatic logic in_g = (s < ns) || (psh >= 0 && s >= psh && s < psh + ns);
        automatic int q = ri_of(an + s);
        if (in_g && wd_set[pc][q] && wd_lv[pc][q] != ((s & 1) == 0)) ok = 0;
      end
      if (dq_wr[i]) begin
        for (int k = 0; k < 8; k++) begin
          if (dw_en[pc][ri_of(an + 4 + k)]) ok = 0;
          if (psh >= 0 && dp_en[pc][ri_of(an + 4 + psh + k)]) ok = 0;
        end
      end else begin
        for (int k = 0; k < 8; k++) begin
          if (rd_v[pc][ri_of(an + 8 + k)]) ok = 0;
          if (psh >= 0 && rp_v[pc][ri_of(an + 8 + psh + k)]) ok = 0;
        end
      end
    end
    return ok;
  endfunction

  function automatic logic fits(input int base, input int off);
    logic ok;
    ok = 1;
    for (int i = 0; i < pl_n; i++) begin
      automatic int t = base + (off + pl_h[i]) * 2;
      if (pl_col[i]) begin if (col_v[ri_of(t)]) ok = 0; end
      else begin if (row_v[ri_of(t)]) ok = 0; end
    end
    if (ok) ok = data_ok(base, off);
    return ok;
  endfunction

  task automatic commit(input int base, input int off);
    for (int i = 0; i < pl_n; i++) begin
      automatic int t = base + (off + pl_h[i]) * 2;
      if (pl_col[i]) begin col_v[ri_of(t)] = 1; col_c[ri_of(t)] = pl_code[i][7:0]; end
      else begin row_v[ri_of(t)] = 1; row_c[ri_of(t)] = pl_code[i]; end
    end
    for (int i = 0; i < dq_n; i++) begin
      automatic int pc = dq_pc[i];
      automatic int ct = base + (off + dq_h[i]) * 2;
      automatic int an = dq_wr[i] ? ct + (P_WL - 1) * 4 : ct + (P_RL - 2) * 4;
      automatic int ns = dq_wr[i] ? 16 : 20;
      automatic int psh = ((dq_wr[i] ? P_WPAR : P_RPAR) != 0) ? 4 * P_PL : -1;
      automatic logic bid = burst_id[pc];
      for (int s = 0; s < ns + (psh > 0 ? psh : 0); s++) begin
        automatic logic in_g = (s < ns) || (psh >= 0 && s >= psh && s < psh + ns);
        if (in_g) begin wd_set[pc][ri_of(an + s)] = 1; wd_lv[pc][ri_of(an + s)] = ((s & 1) == 0); end
      end
      if (dq_wr[i]) begin
        for (int k = 0; k < 8; k++) begin
          automatic logic [31:0] dqv = dq_val[i][32 * k +: 32];
          automatic logic [1:0] ev = dq_val[i][256 + 2 * k +: 2];
          automatic logic [3:0] dbi = '0;
          automatic logic [31:0] tx = dqv;
          automatic logic [63:0] rr;
          if (P_WDBI != 0) begin
            rnd(rr);
            dbi = rr[3:0];
            for (int by = 0; by < 4; by++) if (dbi[by]) tx[8 * by +: 8] = ~dqv[8 * by +: 8];
          end
          dw_en[pc][ri_of(an + 4 + k)] = 1;
          dw_dq[pc][ri_of(an + 4 + k)] = tx;
          dw_dbi[pc][ri_of(an + 4 + k)] = dbi;
          dw_ecc[pc][ri_of(an + 4 + k)] = ev;
          if (psh >= 0) begin
            automatic logic pb = ^tx;
            if (P_WDBI != 0) pb = pb ^ (^dbi);
            if (P_MD != 0) pb = pb ^ (^ev);
            dp_en[pc][ri_of(an + 4 + psh + k)] = 1;
            dp_bit[pc][ri_of(an + 4 + psh + k)] = pb;
          end
        end
        sb[dq_key[i]] = dq_val[i];
        if (!sb_v[dq_key[i]] && wk_n[pc] < 4096) begin wk[pc][wk_n[pc]] = dq_key[i]; wk_n[pc] = wk_n[pc] + 1; end
        sb_v[dq_key[i]] = 1;
        n_wr = n_wr + 1;
      end else begin
        for (int k = 0; k < 8; k++) begin
          automatic int q = ri_of(an + 8 + k);
          rd_v[pc][q] = 1;
          rd_dq[pc][q] = sb[dq_key[i]][32 * k +: 32];
          rd_ecc[pc][q] = sb[dq_key[i]][256 + 2 * k +: 2];
          rd_k[pc][q] = k[2:0];
          rd_b[pc][q] = bid;
          if (psh >= 0) begin
            rp_v[pc][ri_of(an + 8 + psh + k)] = 1;
            rp_k[pc][ri_of(an + 8 + psh + k)] = k[2:0];
            rp_b[pc][ri_of(an + 8 + psh + k)] = bid;
          end
        end
        n_rd = n_rd + 1;
      end
      burst_id[pc] = ~burst_id[pc];
    end
  endtask

  // ---------------------------------------------------------------------------------------------------- programs
  logic [271:0] wdat;
  task automatic new_wdata();
    logic [63:0] x;
    for (int i = 0; i < 5; i++) begin
      rnd(x);
      wdat[64 * i +: 64] = x;
    end
  endtask

  // one address: random bank, row index, column; `rd` picks a written one
  int a_sid, a_ba, a_ri, a_col, a_key;
  task automatic pick_addr(input int pc);
    int b, g;
    rndi(P_NSID * 16, b);
    a_sid = b / 16; a_ba = b % 16;
    rndi(16, a_ri);
    rndi(32, a_col);
    a_key = keyof(pc, b, a_ri, a_col);
  endtask
  // pick a written key of the pseudo channel (and decode it); returns 0 when none
  logic have_k;
  int k_bank;
  task automatic pick_written(input int pc);
    int i;
    if (wk_n[pc] == 0) have_k = 0;
    else begin
      rndi(wk_n[pc], i);
      a_key = wk[pc][i];
      k_bank = (a_key >> 9) & 63; a_ri = (a_key >> 5) & 15; a_col = a_key & 31;
      a_sid = k_bank / 16; a_ba = k_bank % 16;
      have_k = 1;
    end
  endtask

  // The exact spacings (half cycles) of one access: ACT at 0, reference (third beat) at 2.
  function automatic int g_rcd(input logic wr);
    return up2(wr ? HC_tRCDWR : HC_tRCDRD);
  endfunction

  // Simple access, optionally twice on the same bank (bank reuse: tRP, tRC / tDAL).
  // `nk` = the NEG kind that applies to this access (1 tRCDRD, 2 tRCDWR, 3 tRAS, 4 tRTP, 5 tWR, 6 tRP, 7 tRC, 8 tDAL).
  task automatic prog_simple(input int pc, input int sid, input int ba, input int ri, input int col, input logic wr, input logic ap,
                             input logic reuse, input int nk);
    int a, ref_, cmd, p, ref2, ras_end, apc, dal, row, it, nit, key;
    logic [271:0] v;
    pl_reset(pc);
    a = 0;
    nit = reuse ? 2 : 1;
    key = keyof(pc, sid * 16 + ba, ri, col);
    for (it = 0; it < nit; it++) begin
      row = rowof(ri) ^ (it == 1 ? 0 : 0);
      ref_ = a + 2;
      p_act(a, pc, sid, ba, row);
      cmd = ref_ + g_rcd(wr);
      if (!wr && nk == 1) cmd = cmd - 2;
      if (wr && nk == 2) cmd = cmd - 2;
      if (!wr && nk == 4) cmd = ref_ + up2(HC_tRAS) - 2;      // a late READ so that tRTP binds
      if (wr && nk == 5) cmd = ref_ + up2(HC_tRAS) - 2;       // a late WRITE so that tWR binds
      if (nk == 8) cmd = ref_ + up2(HC_tRAS);                 // a late auto-precharge access so that tDAL binds over tRC
      if (wr) new_wdata();
      v = wdat;
      if (!wr) v = '0;
      p_col(cmd, wr, ap, pc, sid, ba, col, key, v);
      if (!ap) begin
        p = ref_ + up2(HC_tRAS);
        if (!wr && cmd + up2(HC_tRTP) > p) p = cmd + up2(HC_tRTP);
        if (wr && cmd + up2(HC_tWR) > p) p = cmd + up2(HC_tWR);
        if (nk == 3) p = ref_ + up2(HC_tRAS) - 2;
        if (nk == 4 && !wr) p = cmd + up2(HC_tRTP) - 2;
        if (nk == 5 && wr) p = cmd + up2(HC_tWR) - 2;
        if (nk == 6 && it == 0 && nit == 2) p = ref_ + up2(HC_tRC) - up2(HC_tRP) + 2;   // tRC already met: only tRP is short
        p_pre(p, pc, sid, ba);
        ref2 = p + up2(HC_tRP);
        if (ref2 < ref_ + up2(HC_tRC)) ref2 = ref_ + up2(HC_tRC);
        if (nk == 6 && it == 0 && nit == 2) ref2 = p + up2(HC_tRP) - 2;
        if (nk == 7 && it == 0 && nit == 2) ref2 = ref_ + up2(HC_tRC) - 2;
      end else begin
        ras_end = ref_ + 2 * P_RAS;
        if (wr) begin
          apc = cmd + 2 * (P_WL + 2 + P_WR);
          if (apc < ras_end) apc = ras_end;
          dal = apc + HC_tRP;
          if (dal < cmd + HC_tDAL) dal = cmd + HC_tDAL;
        end else begin
          apc = cmd + 2 * P_RTP;
          if (apc < ras_end) apc = ras_end;
          dal = apc + HC_tRP;
        end
        p = apc;
        ref2 = up2(dal);
        if (ref2 < ref_ + up2(HC_tRC)) ref2 = ref_ + up2(HC_tRC);
        if (nk == 8 && it == 0 && nit == 2) begin
          ref2 = up2(dal) - 2;
          if (ref2 < ref_ + up2(HC_tRC)) ref2 = ref_ + up2(HC_tRC);   // tRC binds first: the run isolates only if tDAL is larger
        end
      end
      if (it == 0 && nit == 2) a = ref2 - 2;
      else a = p + 2;
    end
  endtask

  // Two banks on one pseudo channel; kinds: t1/t2 = write flags of the two column commands, rel 0 same group, 1 different group, 2 different SID.
  // nk: 9 tRRDL, 10 tRRDS, 12 tCCDL, 13 tCCDS, 14 tCCDR, 15 tWTRL, 16 tWTRS, 17 tRTW, 18 tPPD.
  task automatic prog_pair(input int pc, input int ri1, input int ri2, input int col1, input int col2, input logic w1, input logic w2,
                           input int rel, input int nk);
    int sid1, ba1, sid2, ba2, ref1, ref2, a2, rrd, c1, c2, gapc, p1, p2, key1, key2, k;
    logic [271:0] v1, v2;
    pl_reset(pc);
    sid1 = 0; ba1 = 0;
    case (rel)
      0: begin sid2 = 0; ba2 = 1; end
      1: begin sid2 = 0; ba2 = 4; end
      default: begin sid2 = 1; ba2 = 0; end
    endcase
    key1 = keyof(pc, sid1 * 16 + ba1, ri1, col1);
    key2 = keyof(pc, sid2 * 16 + ba2, ri2, col2);
    ref1 = 2;
    rrd = (rel == 0) ? HC_tRRDL : HC_tRRDS;
    ref2 = ref1 + up2(rrd);
    a2 = ref2 - 2;
    if (nk == 9 && rel == 0) a2 = a2 - 2;
    if (nk == 10 && rel != 0) a2 = a2 - 2;
    // column gap of the pair
    if (!w1 && !w2) gapc = (rel == 0) ? HC_tCCDL : (rel == 2 ? HC_tCCDR : HC_tCCDS);
    else if (w1 && w2) gapc = (rel == 0) ? HC_tCCDL : HC_tCCDS;
    else if (w1 && !w2) gapc = (rel == 0) ? HC_tWTRL : HC_tWTRS;
    else gapc = HC_tRTW;
    gapc = up2(gapc);
    c1 = ref1 + g_rcd(w1);
    k = ref2 + g_rcd(w2) - gapc;
    if (k > c1) c1 = k;
    c1 = c1 + 2;                   // a clock of slack on the second bank's tRCD: a short column gap then violates only the column rule
    c2 = c1 + gapc;
    if (nk == 12 && !w1 && !w2 && rel == 0) c2 = c2 - 2;
    if (nk == 13 && w1 == w2 && rel == 1 && !(!w1 && rel == 2)) c2 = c2 - 2;
    if (nk == 14 && !w1 && !w2 && rel == 2) c2 = c2 - 2;
    if (nk == 15 && w1 && !w2 && rel == 0) c2 = c2 - 2;
    if (nk == 16 && w1 && !w2 && rel != 0) c2 = c2 - 2;
    if (nk == 17 && !w1 && w2) c2 = c2 - 2;
    p_act(0, pc, sid1, ba1, rowof(ri1));
    p_act(a2, pc, sid2, ba2, rowof(ri2));
    new_wdata(); v1 = w1 ? wdat : '0;
    new_wdata(); v2 = w2 ? wdat : '0;
    p_col(c1, w1, 0, pc, sid1, ba1, col1, key1, v1);
    p_col(c2, w2, 0, pc, sid2, ba2, col2, key2, v2);
    p1 = ref1 + up2(HC_tRAS);
    if (!w1 && c1 + up2(HC_tRTP) > p1) p1 = c1 + up2(HC_tRTP);
    if (w1 && c1 + up2(HC_tWR) > p1) p1 = c1 + up2(HC_tWR);
    p2 = ref2 + up2(HC_tRAS);
    if (!w2 && c2 + up2(HC_tRTP) > p2) p2 = c2 + up2(HC_tRTP);
    if (w2 && c2 + up2(HC_tWR) > p2) p2 = c2 + up2(HC_tWR);
    if (nk == 18) begin
      // tPPD: the first PRECHARGE as late as possible so that the second follows one clock too soon
      if (p2 - up2(HC_tPPD) + 2 > p1) p1 = p2 - up2(HC_tPPD) + 2;
    end else if (p2 < p1 + up2(HC_tPPD)) p2 = p1 + up2(HC_tPPD);
    p_pre(p1, pc, sid1, ba1);
    p_pre(p2, pc, sid2, ba2);
  endtask

  // Five ACTs: the fifth exactly tFAW after the first (NEG 11: one clock early); then the PRECHARGEs.
  task automatic prog_faw(input int pc, input int nk);
    int refs [0:4];
    int i, p, last, sid, ba;
    pl_reset(pc);
    for (i = 0; i < 4; i++) begin
      refs[i] = 2 + i * up2(HC_tRRDS);
      p_act(refs[i] - 2, pc, 0, 4 * i, rowof(i));
    end
    refs[4] = 2 + up2(HC_tFAW);
    if (nk == 11) refs[4] = refs[4] - 2;
    sid = (P_NSID > 1) ? 1 : 0;
    ba = (P_NSID > 1) ? 0 : 1;
    p_act(refs[4] - 2, pc, sid, ba, rowof(5));
    last = 0;
    for (i = 0; i < 5; i++) begin
      p = refs[i] + up2(HC_tRAS);
      if (i == 4 && p < refs[4] + up2(HC_tRAS)) p = refs[4] + up2(HC_tRAS);
      if (p < last + up2(HC_tPPD)) p = last + up2(HC_tPPD);
      if (i < 4) p_pre(p, pc, 0, 4 * i); else p_pre(p, pc, sid, ba);
      last = p;
    end
  endtask

  // Refresh slot: REFab on both pseudo channels (the second 4 half cycles later) followed by an access exactly tRFCab later,
  // or a REFpb set of every bank of every SID (+ an access to the last bank exactly tRFCpb later).
  task automatic prog_refab(input int pc, input int nk);
    int a;
    pl_reset(pc);
    pl_row(0, rc_refab(pc));
    a = up2(HC_tRFCab) - 2;
    if (nk == 19) a = a - 2;
    p_act(a, pc, 0, 0, rowof(3));
    p_pre(a + 2 + up2(HC_tRAS), pc, 0, 0);
  endtask

  task automatic prog_refpb(input int pc, input int nk);
    int i, step, t, nb, sid, ba;
    pl_reset(pc);
    step = up2(HC_tRREFD);
    if (up2(HC_tRRDL) > step) step = up2(HC_tRRDL);
    if ((up2(HC_tFAW) + 3) / 4 > step) step = up2((up2(HC_tFAW) + 3) / 4);
    nb = P_NSID * 16;
    t = 0;
    for (i = 0; i < nb; i++) begin
      sid = i / 16; ba = i % 16;
      pl_row(t, rc_refpb(pc, sid, ba));
      if (nk == 21 && i == 5) begin end
      t = t + step;
      if (nk == 21 && i == 4) t = t - 2;
    end
    t = t - step;
    // an access to the last refreshed bank, exactly tRFCpb after its REFpb
    sid = (nb - 1) / 16; ba = (nb - 1) % 16;
    i = t + up2(HC_tRFCpb) - 2;
    if (nk == 20) i = i - 2;
    p_act(i, pc, sid, ba, rowof(2));
    p_pre(i + 2 + up2(HC_tRAS), pc, sid, ba);
  endtask

  // Mode register program: two MRS tMRD apart (rewrites of MR3 and MR4 with their present values), an access tMOD after the second.
  task automatic prog_mrs(input int nk);
    int h2, a;
    pl_reset(0);
    pl_row(0, 10'b0000001111);
    p_mrs(0, 3, P_MR3);
    h2 = up2(HC_tMRD);
    if (nk == 22) h2 = h2 - 2;
    p_mrs(h2, 4, P_MR4);
    a = h2 + up2(HC_tMOD);
    if (nk == 23) a = a - 2;
    p_act(a, 0, 0, 2, rowof(1));
    p_pre(a + 2 + up2(HC_tRAS), 0, 0, 2);
  endtask

  // Power-down (sr = 0) / self refresh (sr = 1): entry, hold, optional clock stop, exit, an access after tXP / tXS.
  // Returns through pd_stop_hc / pd_stop_ticks the clock stop (after plan half cycle pd_stop_hc the clock is held low for pd_stop_ticks ticks).
  int pd_stop_hc;
  int pd_stop_ticks;
  task automatic prog_pd(input logic sr, input logic stop, input int nk);
    int e, a, h, s0, rs0;
    pl_reset(0);
    pl_row(0, sr ? 10'b0000000010 : 10'b0000001010);
    pl_row(1, sr ? 10'b0000000010 : 10'b0000001010);
    e = up2(sr ? HC_tCKSR : HC_tPD);
    pd_stop_hc = -1;
    pd_stop_ticks = 0;
    if (stop) begin
      s0 = (sr ? HC_tCKSRE : HC_tCKPDE) + 1;       // the last clock edge before the stop: an odd half cycle >= the limit
      if ((s0 & 1) == 0) s0 = s0 + 1;
      rs0 = s0 + 1;                                  // the clock restarts at the next rising edge
      pd_stop_hc = s0;
      pd_stop_ticks = 40 * 4;
      e = rs0 + up2(sr ? HC_tCKSRX : HC_tCKPDX);
      if (e < up2(sr ? HC_tCKSR : HC_tPD)) e = up2(sr ? HC_tCKSR : HC_tPD);
      if (nk == 28 && !sr) begin s0 = HC_tCKPDE - 1; if ((s0 & 1) == 0) s0 = s0 + 1; pd_stop_hc = s0; rs0 = s0 + 1; e = rs0 + up2(HC_tCKPDX); end
      if (nk == 29 && !sr) e = e - 2;
    end
    if (nk == 24 && !sr && !stop) e = e - 2;
    if (nk == 26 && sr && !stop) e = e - 2;
    // hold pattern R[3:0] for tCPDED, then R0 low
    for (h = 2; h < e; h++) pl_row(h, (h < up2(HC_tCPDED)) ? (sr ? 10'b0000000010 : 10'b0000001010) : 10'b0000001110);
    pl_row(e, 10'b0000001111);
    a = e + (sr ? up2(HC_tXS) : up2(HC_tXP));
    if (nk == 25 && !sr) a = a - 2;
    if (nk == 27 && sr) a = a - 2;
    p_act(a, 0, 0, 3, rowof(4));
    p_pre(a + 2 + up2(HC_tRAS), 0, 0, 3);
  endtask

  // ---------------------------------------------------------------------------------------------------- the slot loop
  task automatic wait_n(input int tgt);
    while (n < tgt) @(negedge uck);
  endtask

  // Place the plan of pseudo channel `pc` in the ring at the earliest offset >= 0 that fits; returns the last half cycle used.
  int last_hc;
  task automatic place(input int base, input int minoff);
    int off;
    off = minoff;
    while (!fits(base, off)) begin
      off = off + 2;
      if (off > 1200) begin
        $display("HBM3 CONTROLLER: cannot place a plan");
        n_conf = n_conf + 1;
        break;
      end
    end
    commit(base, off);
    last_hc = off + pl_max;
  endtask

  int base, slot_hc, kind, trf, ntx, q1, q2, rel, a1, a2;
  logic w1, w2, ap, reuse;
  longint next_ref_ps;
  int next_pd, next_sr, next_mrs, slot_n;
  logic [63:0] rr;

  // pick and place one access program on pseudo channel pc
  task automatic access_slot(input int pc, input int minoff);
    int k, nk, sid, ba, ri, col, i1, i2;
    logic wr, apv, ru;
    logic [63:0] rnum;
    rnd(rnum);
    k = int'(rnum[12:8] % 16);
    nk = neg;
    // bias the program kind towards the one the negative run needs
    if (nk >= 1 && nk <= 8) k = int'(rnum[12:8] % 5);
    else if (nk >= 9 && nk <= 18 && nk != 11) k = 5 + int'(rnum[12:8] % 8);
    else if (nk == 11) k = 14;
    if (k < 5) begin
      // simple access (reuse on k < 2)
      rndi(P_NSID * 16, i1);
      sid = i1 / 16; ba = i1 % 16;
      rndi(16, ri); rndi(32, col);
      wr = rnum[20]; apv = rnum[21] && (nk != 3 && nk != 4 && nk != 5 && nk != 6 && nk != 7);
      ru = (k < 2) || (nk >= 6 && nk <= 8);
      if (nk == 1) wr = 0;
      if (nk == 2) wr = 1;
      if (nk == 4) wr = 0;
      if (nk == 5) wr = 1;
      if (nk == 8) apv = 1;
      if (nk >= 1 && nk <= 8 && nk != 8 && nk != 6 && nk != 7) apv = 0;
      if (!wr) begin
        pick_written(pc);
        if (have_k) begin sid = a_sid; ba = a_ba; ri = a_ri; col = a_col; end
        else wr = 1;
      end
      prog_simple(pc, sid, ba, ri, col, wr, apv, ru, nk);
    end else if (k < 13) begin
      // pair: reads are of written keys; the others write
      rel = int'(rnum[24:22] % 3);
      if (rel == 2 && P_NSID < 2) rel = 1;
      w1 = rnum[26]; w2 = rnum[27];
      if (nk == 12 || nk == 14) begin w1 = 0; w2 = 0; end
      if (nk == 13) begin w1 = rnum[26]; w2 = w1; rel = 1; end
      if (nk == 12) rel = 0;
      if (nk == 14) rel = (P_NSID < 2) ? 1 : 2;
      if (nk == 15) begin w1 = 1; w2 = 0; rel = 0; end
      if (nk == 16) begin w1 = 1; w2 = 0; rel = 1; end
      if (nk == 17) begin w1 = 0; w2 = 1; end
      if (nk == 9) rel = 0;
      if (nk == 10) rel = 1;
      rndi(16, ri); rndi(16, i2); rndi(32, col); rndi(32, a2);
      // reads need written keys at the two banks: write them first through the scoreboard by a simple access when missing
      begin
        automatic int sid1 = 0, ba1 = 0, sid2, ba2;
        automatic int cl1 = col, cl2 = a2, r1 = ri, r2 = i2;
        automatic logic ok = 1;
        case (rel) 0: begin sid2 = 0; ba2 = 1; end 1: begin sid2 = 0; ba2 = 4; end default: begin sid2 = 1; ba2 = 0; end endcase
        if (!w1) begin
          if (sb_v[keyof(pc, sid1 * 16 + ba1, r1, cl1)]) ok = ok; else begin
            // find a written key of that bank
            ok = 0;
            for (int j = 0; j < wk_n[pc] && !ok; j++)
              if (((wk[pc][j] >> 9) & 63) == sid1 * 16 + ba1) begin r1 = (wk[pc][j] >> 5) & 15; cl1 = wk[pc][j] & 31; ok = 1; end
          end
        end
        if (ok && !w2) begin
          if (sb_v[keyof(pc, sid2 * 16 + ba2, r2, cl2)]) ok = ok; else begin
            ok = 0;
            for (int j = 0; j < wk_n[pc] && !ok; j++)
              if (((wk[pc][j] >> 9) & 63) == sid2 * 16 + ba2) begin r2 = (wk[pc][j] >> 5) & 15; cl2 = wk[pc][j] & 31; ok = 1; end
          end
        end
        if (!ok) begin w1 = 1; w2 = 1; end
        if (nk >= 12 && nk <= 17 && !ok) begin end
        prog_pair(pc, r1, r2, cl1, cl2, w1, w2, rel, nk);
      end
    end else begin
      prog_faw(pc, nk);
    end
    place(base, minoff);
  endtask

  initial begin : main
    // ------------------------------------------------------------ power-up and initialization (JESD238B.01 4.1)
    #(RESET_PS);
    reset_n = 1;
    #(2 * P_TCK_PS);                    // tINIT7: R[3:0] = PDE and C[2:0] = CNOP held before CK toggles
    init_mode = 1;
    stop_tick = 4 * 6;                  // six clocks, then the clock stops until tINIT3 has elapsed
    run = 1;
    while (run) @(negedge uck);
    #(INIT3_PS);
    stop_tick = -1;
    run = 1;
    wait_n(n + 4 * 12);                 // twelve stable clocks (tINIT4)
    wait_n(((n + 3) / 4) * 4 + 1);      // R[3:0] HIGH from the next rising edge
    init_mode = 0;
    wait_n(n + 4 * ((200000 + P_TCK_PS - 1) / P_TCK_PS + 8));   // 200 ns before the first MRS (tINIT5)
    // mode registers
    begin
      automatic int mr_list [0:7] = '{1, 2, 3, 4, 5, 0, 8, 9};
      automatic logic [7:0] mr_val [0:7] = '{P_MR1, P_MR2, P_MR3, P_MR4, P_MR5, P_MR0, P_MR8, P_MR9};
      base = ((n + 8 + 3) / 4) * 4;
      pl_reset(0);
      for (int i = 0; i < 8; i++) p_mrs(2 * i * up2(HC_tMRD) + 2 * (i / 2) * 0, mr_list[i], mr_val[i]);
      commit(base, 0);
      n_mrs = n_mrs + 8;
      wait_n(base + 2 * (7 * up2(HC_tMRD) * 2 + up2(HC_tMOD) + 40));
    end
    next_ref_ps = REF_EVERY_PS;
    next_pd = PD_EVERY;
    next_sr = SR_EVERY;
    next_mrs = MRS_EVERY;
    slot_n = 0;
    // ------------------------------------------------------------ random traffic with refresh, power-down, self refresh, MRS
    while ((n_wr + n_rd < ntxn && slot_n < ((neg == 26 || neg == 27) ? 25 : (neg >= 19) ? 150 : ntxn)) || slot_n < 3) begin
      @(negedge uck);
      base = ((n + 8 + 3) / 4) * 4;
      slot_hc = 0;
      kind = 0;
      if (neg >= 19 && neg <= 21 && slot_n % 2 == 0) kind = (neg == 19) ? 1 : 2;
      else if (neg == 22 || neg == 23) kind = 3;
      else if (neg == 24 || neg == 25 || neg == 28 || neg == 29) kind = 4;
      else if (neg == 26 || neg == 27) kind = 5;
      else if (longint'($time) >= next_ref_ps) kind = (slot_n % 3 == 0 && REFPB_ON != 0) ? 2 : 1;
      else if (PD_EVERY != 0 && slot_n >= next_pd) kind = 4;
      else if (SR_EVERY != 0 && slot_n >= next_sr) kind = 5;
      else if (MRS_EVERY != 0 && slot_n >= next_mrs) kind = 3;
      slot_n = slot_n + 1;
      n_slots = slot_n;
      case (kind)
        0: begin
          access_slot(0, 0);
          slot_hc = last_hc;
          access_slot(1, 2);
          if (last_hc > slot_hc) slot_hc = last_hc;
        end
        1: begin
          prog_refab(0, neg); place(base, 0); slot_hc = last_hc;
          prog_refab(1, neg); place(base, 2); if (last_hc > slot_hc) slot_hc = last_hc;
          n_refab = n_refab + 2;
          next_ref_ps = longint'($time) + REF_EVERY_PS;
        end
        2: begin
          prog_refpb(0, neg); place(base, 0); slot_hc = last_hc;
          prog_refpb(1, neg); place(base, 2); if (last_hc > slot_hc) slot_hc = last_hc;
          n_refpb = n_refpb + 2 * P_NSID * 16;
          next_ref_ps = longint'($time) + REF_EVERY_PS;
        end
        3: begin
          prog_mrs(neg); place(base, 0); slot_hc = last_hc;
          n_mrs = n_mrs + 2;
          next_mrs = slot_n + MRS_EVERY;
        end
        4, 5: begin
          rndi(2, a1);
          prog_pd(kind == 5, (neg == 28 || neg == 29) ? 1 : (neg == 24 || neg == 25 || neg == 26 || neg == 27) ? 0 : (a1 == 1) ? 1'b1 : 1'b0, neg);
          place(base, 0); slot_hc = last_hc;
          if (kind == 4) begin n_pd = n_pd + 1; next_pd = slot_n + PD_EVERY; end
          else begin n_sr = n_sr + 1; next_sr = slot_n + SR_EVERY; end
          if (pd_stop_hc >= 0) begin
            // the clock stops after plan half cycle pd_stop_hc (a falling edge): wait for it and hold the clock
            stop_tick = base + 2 * pd_stop_hc + 2;
            while (run) @(negedge uck);
            #(pd_stop_ticks * UI);
            run = 1;
          end
        end
      endcase
      wait_n(base + 2 * (slot_hc + GAP_HC));
    end
    wait_n(n + 4 * 200);
    done = 1;
  end

  localparam int REFPB_ON = 1;
endmodule
