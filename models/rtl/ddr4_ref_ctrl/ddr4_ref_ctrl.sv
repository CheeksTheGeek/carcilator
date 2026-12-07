// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Reference DDR4 controller for the E2E-DDR4 gate (docs/design/ddr4.md), written from JESD79-4C: one rank, a 64-bit channel
// (x8: 8 components, x16: 4), 1N command timing, AL = 0, no CRC/parity/DM/DBI/ODT. The timing numbers and mode-register
// opcodes come from the generated include ddr4_params.svh (crates/ddr4-carc/src/bin/ddr4_params.rs).
//
//  * Power-up (section 3.3.1): RESET_n low and CKE low for the reset wait, RESET_n high, the CKE wait, CKE high, tXPR,
//    MRS in the order MR3, MR6, MR5, MR4, MR2, MR1, MR0 (tMRD apart, MR0 with DLL reset), tMOD, ZQCL, tZQinit/tDLLK.
//  * Traffic: a small command queue (4 entries) in order; CAS commands issue in program order, ACT/PRE for younger entries
//    are prepared ahead (open-page). Every timing rule is a per-bank, per-bank-group or global ready time (tRCD, tRP,
//    tRAS, tRC, tRRD_S/L, tFAW, tCCD_S/L, tWTR_S/L, tRTW, tRTP, tWR, auto precharge). Transactions: BL8 / BC4 / OTF bursts to
//    every bank group and bank, page hits and misses, bank group interleaving, auto precharge, random read start columns.
//  * Refresh: REF every tREFI (precharge all first), power-down and self-refresh excursions every PD_EVERY / SR_EVERY
//    transactions (when the controller is idle).
//  * Scoreboard: every read burst is compared beat by beat (`!==`, so an X from the device fails) with the data written.
//
// Ranks (P_RANKS = 1, 2 or 4, from the params include): every rank is a full set of the same components with its own CS_n[r] and ODT[r]
// (CKE, RESET_n, CK, command/address and the data pins are shared). Each rank is initialised separately (its own MR1/MR2/MR5 with RTT_NOM,
// RTT_WR and a different RTT_PARK per rank), ZQCL goes to all ranks at once, REF goes to one rank at a time (the ranks are staggered by
// tREFI / ranks; the other ranks keep running during tRFC), the banks / tRRD / tFAW / tCCD / tWTR / tRFC state is per rank, and between
// ranks only the DQ / DQS drive windows matter (JESD79-4C has no rank-to-rank command spacing: the spacing follows from tRPRE = 1 tCK,
// tRPST = 0.5 tCK, tWPRE = 1 tCK, tWPST = 0.5 tCK: a rank may not start driving DQS while another still drives it, a write
// burst to another rank needs its own preamble): RD->RD 6, WR->WR 5, WR->RD max(1, WL - RL + 6) clocks (vacuous when CL - CWL >= 5; the SV PHY has no per-lane write delay); RD->WR is the
// same-rank rule plus one clock (the ODT pulse the read gave the written rank must have ended). While a
// command to rank t is in flight the other ranks get ODT: for a WRITE at the command's clock (DODTLon = WL - 2 brings RTT_NOM up with
// the data), for a READ RL - WL clocks later, ODTH8 = 6 clocks each.
//
// NEG (parameter, or +NEG=<n> at run time) selects a deliberate timing violation of exactly one rule by one clock (negative E2E):
// 1 tRCD, 2 tRP, 3 tRAS, 4 tRRD_L, 5 tCCD_L, 6 tWTR_L, 7 tRFC, 8 tFAW, 9 tWR, 10 tRTP (11..17 are the feature rules of ddr4_bfm.sv),
// 18 rank RD->RD, 19 rank WR->RD (a grade with CL - CWL < 4: DDR4-1600), 21 no ODT on the other ranks (ranks > 1 only).
`timescale 1ps/1ps
module ddr4_ref_ctrl #(
  parameter int NTXN = 2000,
  parameter int SEED = 1,
  parameter int PD_EVERY = 0,
  parameter int SR_EVERY = 0,
  parameter int NEG = 0,
  parameter int RESET_PS = 20000000,   // RESET_n low time (the devices' FAST_RESET_PS, or 200 us)
  parameter int CKE_PS = 20000000,     // RESET_n high to CKE high (the devices' FAST_CKE_PS, or 500 us)
  parameter int TRACE = 0,
  parameter int MAXCYC = 60000000,
  parameter int NRANK = 1              // ranks (1, 2, 4): the params include's P_RANKS
) (
  input  logic        ck,
  output logic        reset_n,
  output logic        cke,
  output logic [NRANK-1:0] cs_n,
  output logic        act_n,
  output logic [17:0] a,
  output logic [1:0]  bg,
  output logic [1:0]  ba,
  output logic        wr,
  output logic        wr_n4,
  output logic [511:0] wr_data,
  output logic        rd,
  output logic        rd_n4,
  output logic [NRANK-1:0] odt,
  input  logic        rd_valid,
  input  logic        rd_n4_i,
  input  logic [511:0] rd_data,
  output logic        done,
  output int          n_reads,     // read bursts checked
  output int          n_beats,     // read beats checked
  output int          n_writes,    // write bursts
  output int          n_refs,
  output int          n_pd,
  output int          n_sr,
  output int          n_mism,      // read bursts that did not match
  output int          n_ap,
  output int          n_hit,
  output int          n_miss,
  output int          n_bc4,
  output int          n_rank_sw    // CAS commands that went to another rank than the previous one
);
`include "ddr4_params.svh"
  localparam int RL = P_CL + P_AL;
  localparam int WL = P_CWL + P_AL;
  localparam int NB = 16;
  localparam int NK = NB * NRANK;      // banks of all ranks: index rank * NB + bank
  localparam int NBG = P_BANK_GROUPS;
  localparam int QD = 4;
  localparam int POOL = 64;
  localparam int NEVER = -100000;

  // timing in effect (negative test: one rule one clock short); NEG is the parameter or the run-time plusarg +NEG=<n> (1..10)
  int neg = NEG;
  int ntxn = NTXN;                      // +NTXN=<n> overrides the parameter at run time
  int T_RCD, T_RP, T_RAS, T_RRDL, T_CCDL, T_WTRL, T_RFC, T_FAW, T_WR, T_RTP;
  int T_RK_RR, T_RK_WR, T_RK_WW;        // rank turnaround: RD->RD, WR->RD (+ WL - RL), WR->WR
  int odt_on;                           // 0: no ODT on the other ranks (NEG 21)
  localparam int ODTH = 6;              // ODTH8
  initial begin
    int v;
    if ($value$plusargs("NEG=%d", v)) neg = v;
    if ($value$plusargs("NTXN=%d", v)) ntxn = v;
    T_RCD  = P_TRCD  - (neg == 1 ? 1 : 0);
    T_RP   = P_TRP   - (neg == 2 ? 1 : 0);
    T_RAS  = P_TRAS  - (neg == 3 ? 1 : 0);
    T_RRDL = P_TRRD_L - (neg == 4 ? 1 : 0);
    T_CCDL = P_TCCD_L - (neg == 5 ? 1 : 0);
    T_WTRL = P_TWTR_L - (neg == 6 ? 1 : 0);
    T_RFC  = P_TRFC  - (neg == 7 ? 1 : 0);
    T_FAW  = P_TFAW  - (neg == 8 ? 1 : 0);
    T_WR   = P_TWR   - (neg == 9 ? 1 : 0);
    T_RTP  = P_TRTP  - (neg == 10 ? 1 : 0);
    T_RK_RR = 6 - (neg == 18 ? 1 : 0);
    T_RK_WR = (((P_CWL + P_AL) - (P_CL + P_AL) + 6) > 1 ? ((P_CWL + P_AL) - (P_CL + P_AL) + 6) : 1) - (neg == 19 ? 1 : 0);
    T_RK_WW = 5;
    odt_on = (neg == 21) ? 0 : 1;
  end

  localparam int RST_CYC = (RESET_PS + P_TCK_PS - 1) / P_TCK_PS + 8;
  localparam int CKE_CYC = (CKE_PS + P_TCK_PS - 1) / P_TCK_PS + 8;
  localparam int ROWMAX = (1 << P_ROW_BITS) - 1;

  // ---------------------------------------------------------------- state
  typedef enum int {S_RST, S_CKEW, S_XPR, S_MRS, S_MRSGAP, S_MOD, S_ZQ, S_ZQW, S_RUN, S_END} phase_t;
  int mrs_rk = 0;                       // rank being initialised
  phase_t ph = S_RST;
  typedef enum int {E_NONE, E_DRAIN, E_PREA, E_QUIET, E_PD, E_PDHOLD, E_PDX, E_SRE, E_SRHOLD, E_SRX, E_REFPRE, E_REFW} ev_t;
  ev_t ev = E_NONE;

  int cyc = 0;
  int wcnt = 0;
  int mrs_i = 0;
  logic [2:0] mrs_order [0:6];
  initial begin
    mrs_order[0] = 3; mrs_order[1] = 6; mrs_order[2] = 5; mrs_order[3] = 4; mrs_order[4] = 2; mrs_order[5] = 1; mrs_order[6] = 0;
    reset_n = 0; cke = 0; cs_n = '1; odt = '0; act_n = 1; a = 18'h1c000; bg = 0; ba = 0; wr = 0; wr_n4 = 0; wr_data = 0; rd = 0; rd_n4 = 0;
    done = 0; n_reads = 0; n_beats = 0; n_writes = 0; n_refs = 0; n_pd = 0; n_sr = 0; n_mism = 0; n_ap = 0; n_hit = 0; n_miss = 0;
    n_bc4 = 0; n_rank_sw = 0;
  end

  // bank state
  logic bk_open [0:NK-1];
  int   bk_ri   [0:NK-1];
  int   bk_cas_ok [0:NK-1];
  int   bk_pre_ok [0:NK-1];
  int   bk_act_ok [0:NK-1];
  int   last_act_bg [0:4*NRANK-1];        // [rank * 4 + bank group]
  int   last_cas_bg [0:4*NRANK-1];
  int   last_wr_bg  [0:4*NRANK-1];
  int   last_rd_rk  [0:NRANK-1];          // last READ / WRITE CAS of each rank
  int   last_wr_rk  [0:NRANK-1];
  int   last_rd_any = NEVER;
  int   faw [0:4*NRANK-1];
  int   faw_i [0:NRANK-1];
  int   ref_end [0:NRANK-1];
  int   last_wr_any = NEVER, last_prea = NEVER;
  int   ref_cnt [0:NRANK-1];
  logic ref_due [0:NRANK-1];
  logic ref_due_any = 0;
  int   srx_cyc = 0;                    // cycle of the self refresh exit
  int   ref_cnt_sre [0:NRANK-1];       // refresh debt (cycles) of each rank at the self refresh entry
  // JESD79-4C 4.27: one extra REF after SRX before the next SRE, per rank (the staggered post-SRX refresh can leave a rank without one)
  logic ref_since_srx [0:NRANK-1];
  int   ev_rk = 0;                      // rank of the refresh / precharge-all in progress
  logic [63:0] odt_at [0:NRANK-1];        // ODT pin level wanted at controller cycle (index mod 64)
  logic [NRANK-1:0] odt_prev = '0;        // ODT pins of the previous cycle
  initial begin
    for (int i = 0; i < NK; i++) begin bk_open[i] = 0; bk_ri[i] = 0; bk_cas_ok[i] = 0; bk_pre_ok[i] = 0; bk_act_ok[i] = 0; end
    for (int i = 0; i < 4 * NRANK; i++) begin last_act_bg[i] = NEVER; last_cas_bg[i] = NEVER; last_wr_bg[i] = NEVER; faw[i] = NEVER; end
    for (int i = 0; i < NRANK; i++) begin
      last_rd_rk[i] = NEVER; last_wr_rk[i] = NEVER; faw_i[i] = 0; ref_end[i] = 0; ref_cnt[i] = 0; ref_due[i] = 0; odt_at[i] = 0;
      ref_since_srx[i] = 1;
    end
  end

  function automatic logic [17:0] row_of(input int ri);
    case (ri)
      0: return 18'd0;
      1: return 18'd1;
      2: return 18'(ROWMAX);
      default: return 18'(1 << (P_ROW_BITS - 1)) | 18'h155;
    endcase
  endfunction

  // ---------------------------------------------------------------- transaction queue
  logic        q_wr [0:QD-1];
  int          q_rk [0:QD-1];
  int          q_b  [0:QD-1];
  int          q_ri [0:QD-1];
  int          q_col[0:QD-1];
  logic        q_bc4[0:QD-1];
  logic        q_ap [0:QD-1];
  int          q_h = 0, q_n = 0;
  logic [63:0] q_dat [0:QD-1][0:7];

  // shadow memory: key = {bank(4), row index(2), col(10)}
  logic [63:0] smem [0:262143];
  logic        wrt  [0:262143];
  initial for (int i = 0; i < 262144; i++) begin wrt[i] = 0; smem[i] = 0; end
  // recently written burst groups (reads pick from here)
  int pool_rk[0:POOL-1];
  int pool_b [0:POOL-1];
  int pool_ri[0:POOL-1];
  int pool_g [0:POOL-1];
  int pool_n = 0, pool_w = 0;

  // expected read bursts
  logic [511:0] ex_data [0:63];
  logic         ex_n4   [0:63];
  int           ex_rk [0:63], ex_b [0:63], ex_ri [0:63], ex_col [0:63];
  int           ex_push = 0, ex_pop = 0;
  int           rd_out = 0;

  logic [63:0] rng;
  initial begin
    int v, sd;
    sd = SEED;
    if ($value$plusargs("SEED=%d", v)) sd = v;      // +SEED=<n> replaces the SEED parameter (the default stimulus is unchanged without it)
    rng = 64'h9e3779b97f4a7c15 ^ (64'(sd) * 64'hd1342543de82ef95);
  end
  function automatic logic [63:0] nxt(input logic [63:0] s);
    logic [63:0] x;
    x = s;
    x = x ^ (x << 13);
    x = x ^ (x >> 7);
    x = x ^ (x << 17);
    return x;
  endfunction

  int gen_n = 0;           // transactions generated
  int last_b = 0, last_ri = 0, last_rk = 0, last_cas_rk = 0;
  int ev_pd_at, ev_sr_at;
  int quiet_until = 0;
  int hold_until = 0;
  initial begin ev_pd_at = PD_EVERY; ev_sr_at = SR_EVERY; end
  logic ev_next_sr = 0;
  int mism_printed = 0;

  function automatic int key_of(input int rk, input int b, input int ri, input int col);
    return (rk << 16) | (b << 12) | (ri << 10) | col;
  endfunction

  // order of the columns of a burst starting at `c` (sequential, MR0 A3 = 0), beat i
  function automatic int col_at(input int c, input int i);
    int r;
    r = ((c & 4) ^ (i & 4)) | ((c + i) & 3);
    return (c & ~7) | r;
  endfunction

  // ---------------------------------------------------------------- timing predicates
  // the rank's own tRRD / tFAW / tRFC state (tRRD and tFAW are per device)
  function automatic logic act_ok(input int rk, input int b);
    logic ok;
    int g;
    g = b >> 2;
    ok = (cyc >= bk_act_ok[rk * NB + b]) && (cyc >= faw[rk * 4 + faw_i[rk]] + T_FAW) && (cyc >= ref_end[rk]);
    for (int k = 0; k < NBG; k++)
      ok = ok && (cyc >= last_act_bg[rk * 4 + k] + ((k == g) ? T_RRDL : P_TRRD_S));
    return ok;
  endfunction

  function automatic logic cas_ok(input logic is_wr, input int rk, input int b);
    logic ok;
    int g;
    g = b >> 2;
    ok = (cyc >= bk_cas_ok[rk * NB + b]);
    for (int k = 0; k < NBG; k++)
      ok = ok && (cyc >= last_cas_bg[rk * 4 + k] + ((k == g) ? T_CCDL : P_TCCD_S));
    if (is_wr) begin
      ok = ok && (cyc >= last_rd_any + RL + 4 - WL + 2);       // any rank: the DQS / DQ drive windows
      for (int r2 = 0; r2 < NRANK; r2++) if (r2 != rk) ok = ok && (cyc >= last_rd_rk[r2] + RL + 4 - WL + 3);   // + 1: that rank's ODT pulse (ODTH8) of a read burst ends
      for (int r2 = 0; r2 < NRANK; r2++) if (r2 != rk) ok = ok && (cyc >= last_wr_rk[r2] + T_RK_WW);
    end else begin
      for (int k = 0; k < NBG; k++)
        ok = ok && (cyc >= last_wr_bg[rk * 4 + k] + P_CWL + 4 + ((k == g) ? T_WTRL : P_TWTR_S));
      for (int r2 = 0; r2 < NRANK; r2++) if (r2 != rk) begin
        ok = ok && (cyc >= last_rd_rk[r2] + T_RK_RR);
        ok = ok && (cyc >= last_wr_rk[r2] + T_RK_WR);
      end
    end
    return ok;
  endfunction

  function automatic int max_pre_ok_open(input int rk);
    int m;
    m = 0;
    for (int b = 0; b < NB; b++) if (bk_open[rk * NB + b] && bk_pre_ok[rk * NB + b] > m) m = bk_pre_ok[rk * NB + b];
    return m;
  endfunction

  // PREA also covers banks closed by auto precharge: issue it only once every internal precharge has begun
  // (JESD79-4C 4.23: a PRECHARGE is allowed to a bank already in the process of precharging)
  function automatic int max_pre_ok_all(input int rk);
    int m;
    m = 0;
    for (int b = 0; b < NB; b++) if (bk_pre_ok[rk * NB + b] > m) m = bk_pre_ok[rk * NB + b];
    return m;
  endfunction

  function automatic logic any_open(input int rk);
    logic o;
    o = 0;
    for (int b = 0; b < NB; b++) o = o || bk_open[rk * NB + b];
    return o;
  endfunction

  function automatic int max_act_ok(input int rk);
    int m;
    m = 0;
    for (int b = 0; b < NB; b++) if (bk_act_ok[rk * NB + b] > m) m = bk_act_ok[rk * NB + b];
    return m;
  endfunction

  function automatic int ref_end_max();
    int m;
    m = 0;
    for (int r = 0; r < NRANK; r++) if (ref_end[r] > m) m = ref_end[r];
    return m;
  endfunction

  // ODT pin: rank `r` high for ODTH clocks from controller cycle `at`
  task automatic odt_pulse(input int r, input int at);
    for (int i = 0; i < ODTH; i++) odt_at[r][(at + i) % 64] = 1'b1;
  endtask

  // RTT_NOM / RTT_WR / RTT_PARK codes (MR1 A10:A8, MR2 A11:A9, MR5 A8:A6), only with more than one rank
  function automatic logic [17:0] mr_of(input int k, input int rk);
    logic [17:0] v;
    case (k)
      0: v = P_MR0;
      1: v = P_MR1;
      2: v = P_MR2;
      3: v = P_MR3;
      4: v = P_MR4;
      5: v = P_MR5;
      default: v = P_MR6;
    endcase
    if (NRANK > 1) begin
      if (k == 1) v[10:8] = 3'b001;                        // RTT_NOM RZQ/4 = 60 ohm
      if (k == 2) v[11:9] = 3'b001;                        // RTT_WR RZQ/2 = 120 ohm
      if (k == 5) case (rk)                                // RTT_PARK: a different value per rank
        0: v[8:6] = 3'b001;                                // RZQ/4 = 60
        1: v[8:6] = 3'b010;                                // RZQ/2 = 120
        2: v[8:6] = 3'b011;                                // RZQ/6 = 40
        default: v[8:6] = 3'b110;                          // RZQ/3 = 80
      endcase
    end
    return v;
  endfunction

  // ---------------------------------------------------------------- scoreboard
  always @(posedge ck) begin : scoreboard
    logic [511:0] e;
    int nb;
    logic bad;
    if (rd_valid) begin
      if (ex_pop == ex_push) begin
        $display("DDR4: FAIL read data returned without an outstanding read (cycle %0d)", cyc);
        n_mism = n_mism + 1;
      end else begin
        e = ex_data[ex_pop % 64];
        nb = ex_n4[ex_pop % 64] ? 4 : 8;
        bad = 0;
        for (int i = 0; i < nb; i++) if (rd_data[64*i +: 64] !== e[64*i +: 64]) bad = 1;
        if (rd_n4_i !== ex_n4[ex_pop % 64]) bad = 1;
        n_reads = n_reads + 1;
        n_beats = n_beats + nb;
        if (bad) begin
          n_mism = n_mism + 1;
          if (mism_printed < 6) begin
            mism_printed = mism_printed + 1;
            $display("DDR4: MISMATCH read rank %0d bank %0d row %0d col %0d at cycle %0d", ex_rk[ex_pop % 64], ex_b[ex_pop % 64], ex_ri[ex_pop % 64], ex_col[ex_pop % 64], cyc);
            for (int i = 0; i < nb; i++)
              if (rd_data[64*i +: 64] !== e[64*i +: 64])
                $display("       beat %0d: got %h expected %h", i, rd_data[64*i +: 64], e[64*i +: 64]);
          end
        end
        ex_pop = ex_pop + 1;
        rd_out = rd_out - 1;
      end
    end
  end

  // ---------------------------------------------------------------- the controller
  always @(posedge ck) begin : ctl
    logic [17:0] n_a;
    logic        n_act, n_cke, n_wr, n_wr4, n_rd, n_rd4, n_rst;
    logic [NRANK-1:0] n_cs, n_odt;
    logic [1:0]  n_bg, n_ba;
    logic [511:0] n_wd;
    logic        issued;
    int          b, g, k, kk, ri, rk;
    logic [63:0] r;
    logic        want_pre_done;

    cyc = cyc + 1;
    n_cs = '1; n_act = 1; n_a = 18'h1c000; n_bg = 0; n_ba = 0; n_wr = 0; n_wr4 = 0; n_rd = 0; n_rd4 = 0; n_wd = wr_data;
    n_cke = cke; n_rst = reset_n;
    issued = 0;

    if (cyc > MAXCYC && !done) begin
      $display("DDR4: FAIL timeout after %0d cycles", cyc);
      n_mism = n_mism + 1;
      done = 1;
    end

    // refresh timers (one per rank)
    for (int i = 0; i < NRANK; i++) begin
      ref_cnt[i] = ref_cnt[i] + 1;
      if (ph == S_RUN && ref_cnt[i] >= P_TREFI - 100) ref_due[i] = 1;
    end
    ref_due_any = 0;
    for (int i = 0; i < NRANK; i++) ref_due_any = ref_due_any || ref_due[i];

    case (ph)
      // ---------------- power-up and initialization (3.3.1)
      S_RST: begin
        n_rst = 0; n_cke = 0;
        wcnt = wcnt + 1;
        if (wcnt >= RST_CYC) begin n_rst = 1; wcnt = 0; ph = S_CKEW; end
      end
      S_CKEW: begin
        wcnt = wcnt + 1;
        if (wcnt >= CKE_CYC) begin n_cke = 1; wcnt = 0; ph = S_XPR; end
      end
      S_XPR: begin
        wcnt = wcnt + 1;
        if (wcnt >= P_TXPR + 2) begin wcnt = 0; ph = S_MRS; mrs_i = 0; mrs_rk = 0; end
      end
      S_MRS: begin
        k = mrs_order[mrs_i];
        n_cs = '1; n_cs[mrs_rk] = 1'b0;
        // MRS = RAS_n, CAS_n and WE_n low (A16..A14 are the command pins); the opcode is A13..A0
        n_a = {4'b0, mr_of(k, mrs_rk) & 18'h3fff};
        n_bg = {1'b0, k[2]}; n_ba = k[1:0];
        wcnt = 0; mrs_i = mrs_i + 1;
        if (mrs_i < 7) ph = S_MRSGAP;
        else if (mrs_rk + 1 < NRANK) begin mrs_rk = mrs_rk + 1; mrs_i = 0; ph = S_MRSGAP; end   // the next rank's MRS sequence
        else ph = S_MOD;
      end
      S_MRSGAP: begin
        wcnt = wcnt + 1;
        if (wcnt >= P_TMRD - 1) begin wcnt = 0; ph = S_MRS; end
      end
      S_MOD: begin
        wcnt = wcnt + 1;
        if (wcnt >= P_TMOD) begin wcnt = 0; ph = S_ZQ; end
      end
      S_ZQ: begin
        n_cs = '0; n_a = 18'h1c000; n_a[16:14] = 3'b110; n_a[10] = 1;      // ZQCL to every rank at once
        wcnt = 0; ph = S_ZQW;
      end
      S_ZQW: begin
        wcnt = wcnt + 1;
        if (wcnt >= ((P_TZQINIT > P_TDLLK) ? P_TZQINIT : P_TDLLK) + 2) begin
          wcnt = 0; ph = S_RUN;
          for (int i = 0; i < NRANK; i++) ref_cnt[i] = -(i * P_TREFI / NRANK);   // the ranks refresh staggered
        end
      end

      // ---------------- run
      S_RUN: begin
        // ---- generate a transaction when there is room
        if (ev == E_NONE && gen_n < ntxn && q_n < QD && !ref_due_any && !(PD_EVERY != 0 && gen_n == ev_pd_at) &&
            !(SR_EVERY != 0 && gen_n == ev_sr_at)) begin : gen
          int sel, wr_i, rb, rri, rc, gi, ok, ncol, bk_pick, rrk;
          logic is_wr, is_bc4, is_ap;
          int slot;
          rng = nxt(rng); r = rng;
          slot = (q_h + q_n) % QD;
          sel = r[2:0];
          rrk = (NRANK == 1) ? 0 : int'(r[33:32]) % NRANK;
          // bank / row
          case (sel)
            0, 1: begin rb = (((last_b >> 2) + 1) % NBG) * 4 + int'(r[10:9]); rri = int'(r[12:11]); end   // next bank group
            2, 3: begin rb = last_b; rri = last_ri; rrk = last_rk; end                                       // page hit
            4:    begin rb = last_b; rri = (last_ri + 1 + int'(r[12:11])) & 3; rrk = last_rk; end              // page miss
            default: begin rb = ((int'(r[16:13]) & (NBG*4-1))); rri = int'(r[12:11]); end
          endcase
          rb = rb % (NBG * 4);
          // direction and burst
          is_wr = r[20] | (pool_n == 0);
          is_bc4 = (P_BL_MODE == 2) ? 1'b1 : (P_BL_MODE == 1) ? r[21] : 1'b0;
          is_ap = (r[27:25] == 3'd0);
          ncol = 0;
          if (!is_wr) begin
            // read something written recently: pick a pool entry whose burst is fully (or half) written
            gi = int'(r[40:34]) % ((pool_n < POOL) ? pool_n : POOL);
            rrk = pool_rk[gi]; rb = pool_b[gi]; rri = pool_ri[gi]; rc = pool_g[gi] * 8;
            ok = 1;
            if (!is_bc4) begin
              for (int i = 0; i < 8; i++) ok = ok && wrt[key_of(rrk, rb, rri, rc + i)];
              if (!ok) begin   // fall back to a half burst when OTF allows it, else a write
                ok = 1;
                if (P_BL_MODE == 1) begin
                  is_bc4 = 1;
                end
              end
            end
            if (is_bc4) begin
              ok = 1;
              rc = rc + (r[41] ? 4 : 0);
              for (int i = 0; i < 4; i++) ok = ok && wrt[key_of(rrk, rb, rri, rc + i)];
              rc = rc + int'(r[43:42]);
            end else begin
              ok = 1;
              for (int i = 0; i < 8; i++) ok = ok && wrt[key_of(rrk, rb, rri, rc + i)];
              rc = rc + int'(r[45:43]);
            end
            if (!ok) is_wr = 1;
          end
          if (is_wr) begin
            rc = int'(r[63:54]) & 10'h3f8;
            if (is_bc4) rc = rc | (int'(r[53]) ? 4 : 0);
          end
          q_wr[slot] = is_wr; q_rk[slot] = rrk; q_b[slot] = rb; q_ri[slot] = rri; q_col[slot] = rc; q_bc4[slot] = is_bc4; q_ap[slot] = is_ap;
          if (is_wr) begin
            for (int i = 0; i < 8; i++) begin rng = nxt(rng); q_dat[slot][i] = rng; end
          end
          last_b = rb; last_ri = rri; last_rk = rrk;
          q_n = q_n + 1;
          gen_n = gen_n + 1;
        end

        // ---- events (power-down, self-refresh) and refresh
        // a self-refresh entry is due: first give every rank that has had no REF since the last SRX its extra REF (4.27)
        if (ev == E_NONE && q_n == 0 && SR_EVERY != 0 && gen_n == ev_sr_at && gen_n < ntxn + 1)
          for (int i = 0; i < NRANK; i++) if (!ref_since_srx[i]) begin ref_due[i] = 1; ref_due_any = 1; end
        if (ev == E_NONE && !ref_due_any && q_n == 0 && ((PD_EVERY != 0 && gen_n == ev_pd_at && gen_n < ntxn + 1) ||
                                                        (SR_EVERY != 0 && gen_n == ev_sr_at && gen_n < ntxn + 1))) begin
          ev = E_DRAIN;
          ev_next_sr = (SR_EVERY != 0 && gen_n == ev_sr_at);
        end
        if (ev == E_NONE && ref_due_any && q_n == 0 && ev != E_REFPRE) begin
          ev = E_REFPRE;
          ev_rk = 0;
          for (int i = NRANK - 1; i >= 0; i--) if (ref_due[i]) ev_rk = i;
        end

        case (ev)
          E_DRAIN: begin
            if (rd_out == 0 && q_n == 0) begin ev = E_PREA; ev_rk = 0; end
          end
          E_REFPRE, E_PREA: begin
            if (any_open(ev_rk)) begin
              if (cyc > max_pre_ok_all(ev_rk)) begin
                n_cs = '1; n_cs[ev_rk] = 1'b0; n_a[16:14] = 3'b010; n_a[10] = 1;
                for (int i = 0; i < NB; i++) begin
                  if (bk_open[ev_rk * NB + i]) begin bk_open[ev_rk * NB + i] = 0; end
                  if (cyc + T_RP > bk_act_ok[ev_rk * NB + i]) bk_act_ok[ev_rk * NB + i] = cyc + T_RP;
                end
                last_prea = cyc;
                issued = 1;
                if (TRACE) $display("%0d PREA rank %0d", cyc, ev_rk);
              end
            end else if (cyc >= max_act_ok(ev_rk)) begin
              if (ev == E_REFPRE) begin
                n_cs = '1; n_cs[ev_rk] = 1'b0; n_a[16:14] = 3'b001;   // REF: RAS_n low, CAS_n low, WE_n high
                ref_end[ev_rk] = cyc + T_RFC;
                for (int i = 0; i < NB; i++) if (bk_act_ok[ev_rk * NB + i] < ref_end[ev_rk]) bk_act_ok[ev_rk * NB + i] = ref_end[ev_rk];
                ref_cnt[ev_rk] = ref_cnt[ev_rk] - P_TREFI;
                ref_due[ev_rk] = 0;
                ref_since_srx[ev_rk] = 1;
                n_refs = n_refs + 1;
                ev = E_NONE;
                issued = 1;
                if (TRACE) $display("%0d REF rank %0d", cyc, ev_rk);
              end else if (ev_rk + 1 < NRANK) begin
                ev_rk = ev_rk + 1;                                    // the next rank's precharge-all
              end else begin
                quiet_until = cyc;
                if (last_wr_any + WL + 4 + P_TWR + 16 > quiet_until) quiet_until = last_wr_any + WL + 4 + P_TWR + 16;
                if (last_rd_any + RL + 16 > quiet_until) quiet_until = last_rd_any + RL + 16;
                if (last_prea + P_TRP + 16 > quiet_until) quiet_until = last_prea + P_TRP + 16;
                if (ref_end_max() + 16 > quiet_until) quiet_until = ref_end_max() + 16;
                ev = E_QUIET;
              end
            end
          end
          E_QUIET: begin
            if (cyc >= quiet_until) begin
              if (ev_next_sr) ev = E_SRE; else ev = E_PD;
            end
          end
          E_PD: begin    // precharge power-down: CKE low with DES
            n_cke = 0; hold_until = cyc + 48; ev = E_PDHOLD; n_pd = n_pd + 1;
            if (TRACE) $display("%0d PDE", cyc);
          end
          E_PDHOLD: begin
            n_cke = 0;
            if (cyc >= hold_until) begin n_cke = 1; hold_until = cyc + P_TXP + 4; ev = E_PDX; if (TRACE) $display("%0d PDX", cyc); end
          end
          E_PDX: begin
            if (cyc >= hold_until) begin
              ev = E_NONE; ev_pd_at = ev_pd_at + PD_EVERY;
              if (ev_pd_at == ev_sr_at) ev_pd_at = ev_pd_at + 1;
            end
          end
          E_SRE: begin   // self-refresh entry: REF command with CKE low (every rank at once)
            n_cke = 0; n_cs = '0; n_a[16:14] = 3'b001;
            for (int i = 0; i < NRANK; i++) ref_cnt_sre[i] = ref_cnt[i];   // the die's refresh debt stands still in self refresh and the SRE does not credit a REF
            hold_until = cyc + 3 * P_TREFI / 2; ev = E_SRHOLD; n_sr = n_sr + 1;
            if (TRACE) $display("%0d SRE", cyc);
          end
          E_SRHOLD: begin
            n_cke = 0;
            if (cyc >= hold_until) begin
              n_cke = 1;
              srx_cyc = cyc;
              hold_until = cyc + ((P_TXSDLL > P_TXS) ? P_TXSDLL : P_TXS) + 4; ev = E_SRX;
              if (TRACE) $display("%0d SRX", cyc);
            end
          end
          E_SRX: begin
            if (cyc >= hold_until) begin
              ev = E_NONE;
              // the die's refresh debt (JESD79-4C 4.26) is not cleared by self refresh (it stands still during it, and the SRE is no REF): this controller's debt
              // carries on from the SRE. Restarting it at 0 here made the die's debt ratchet up by ~0.85 x tREFI per self refresh round (9 x tREFI after 10 rounds)
              for (int i = 0; i < NRANK; i++) begin
                ref_cnt[i] = ref_cnt_sre[i] + (cyc - srx_cyc);   // the die accrues again from the SRX, i.e. through the exit hold
                ref_due[i] = 0; ref_since_srx[i] = 0;
              end
              for (int i = 0; i < NK; i++) if (bk_act_ok[i] < cyc) bk_act_ok[i] = cyc;
              ev_sr_at = ev_sr_at + SR_EVERY;
              if (ev_pd_at == ev_sr_at) ev_sr_at = ev_sr_at + 1;
            end
          end
          default: ;
        endcase

        // ---- command scheduling (normal operation only)
        if (ev == E_NONE && !issued && q_n > 0) begin : sched
          // 1) the CAS of the oldest entry
          int s0;
          s0 = q_h;
          rk = q_rk[s0];
          b = q_b[s0];
          g = b >> 2;
          if (bk_open[rk * NB + b] && bk_ri[rk * NB + b] == q_ri[s0] && cas_ok(q_wr[s0], rk, b) && cyc >= ref_end[rk]) begin
            n_cs = '1; n_cs[rk] = 1'b0; n_bg = {NBG == 2 ? 1'b0 : g[1], g[0]}; n_ba = b[1:0];
            n_a[16:14] = q_wr[s0] ? 3'b100 : 3'b101;
            n_a[9:0] = q_col[s0][9:0]; n_a[10] = q_ap[s0]; n_a[12] = q_bc4[s0] && (P_BL_MODE == 1) ? 1'b0 : 1'b1;
            if (P_BL_MODE == 2) n_a[12] = 1'b1;
            last_cas_bg[rk * 4 + g] = cyc;
            if (NRANK > 1 && odt_on != 0) begin
              // the other ranks terminate: for a write the ODT sample edge is the command's, for a read RL - WL clocks later
              // (DODTLon = DODTLoff = WL - 2, so RTT_NOM spans the burst's DQS preamble to postamble)
              for (int r2 = 0; r2 < NRANK; r2++) if (r2 != rk) odt_pulse(r2, q_wr[s0] ? cyc : cyc + RL - WL);
            end
            // a WRITE to a rank whose ODT pin is high (or just fell) needs that pin high ODTH8 from the command (JESD79-4C 5.2.2 Table 109):
            // extend the pulse that the other rank's burst asked for
            if (q_wr[s0] && NRANK > 1 && (odt_at[rk][cyc % 64] || odt_prev[rk])) odt_pulse(rk, cyc);
            if (q_wr[s0]) begin
              last_wr_bg[rk * 4 + g] = cyc; last_wr_any = cyc; last_wr_rk[rk] = cyc;
              n_wr = 1; n_wr4 = q_bc4[s0];
              for (int i = 0; i < 8; i++) n_wd[64*i +: 64] = q_dat[s0][i];
              for (int i = 0; i < (q_bc4[s0] ? 4 : 8); i++) begin
                int cc;
                cc = (q_col[s0] & ~(q_bc4[s0] ? 3 : 7)) + i;
                smem[key_of(rk, b, q_ri[s0], cc)] = q_dat[s0][i];
                wrt[key_of(rk, b, q_ri[s0], cc)] = 1;
              end
              if (cyc + WL + 4 + T_WR > bk_pre_ok[rk * NB + b]) bk_pre_ok[rk * NB + b] = cyc + WL + 4 + T_WR;
              // remember the burst group for reads
              pool_rk[pool_w] = rk; pool_b[pool_w] = b; pool_ri[pool_w] = q_ri[s0]; pool_g[pool_w] = q_col[s0] >> 3;
              pool_w = (pool_w + 1) % POOL; if (pool_n < POOL) pool_n = pool_n + 1;
              n_writes = n_writes + 1;
            end else begin
              last_rd_any = cyc; last_rd_rk[rk] = cyc;
              n_rd = 1; n_rd4 = q_bc4[s0];
              if (cyc + T_RTP > bk_pre_ok[rk * NB + b]) bk_pre_ok[rk * NB + b] = cyc + T_RTP;
              // expected data in burst order
              for (int i = 0; i < (q_bc4[s0] ? 4 : 8); i++) begin
                int cc;
                cc = q_bc4[s0] ? ((q_col[s0] & ~3) | ((q_col[s0] + i) & 3)) : col_at(q_col[s0], i);
                ex_data[ex_push % 64][64*i +: 64] = smem[key_of(rk, b, q_ri[s0], cc)];
              end
              ex_n4[ex_push % 64] = q_bc4[s0]; ex_rk[ex_push % 64] = rk; ex_b[ex_push % 64] = b; ex_ri[ex_push % 64] = q_ri[s0]; ex_col[ex_push % 64] = q_col[s0];
              ex_push = ex_push + 1; rd_out = rd_out + 1;
            end
            if (rk != last_cas_rk) n_rank_sw = n_rank_sw + 1;
            last_cas_rk = rk;
            if (q_bc4[s0]) n_bc4 = n_bc4 + 1;
            if (q_ap[s0]) begin
              bk_open[rk * NB + b] = 0; n_ap = n_ap + 1;
              // the next ACT is tRP (tDAL after a write) after the internal precharge; the one-clock-short rule of a negative run (NEG 2, 9,
              // 10) applies to the explicit PRE / PREA only, so that every NEG id breaks exactly one rule
              begin : ap_act
                int pre_full;
                pre_full = q_wr[s0] ? cyc + WL + 4 + P_TWR : cyc + P_TRTP;
                if (bk_pre_ok[rk * NB + b] > pre_full) pre_full = bk_pre_ok[rk * NB + b];
                if (pre_full + P_TRP > bk_act_ok[rk * NB + b]) bk_act_ok[rk * NB + b] = pre_full + P_TRP;
              end
            end
            if (TRACE) $display("%0d %s r%0d b%0d row%0d col%0d%s%s", cyc, q_wr[s0] ? "WR" : "RD", rk, b, q_ri[s0], q_col[s0], q_bc4[s0] ? " BC4" : "", q_ap[s0] ? " AP" : "");
            q_h = (q_h + 1) % QD; q_n = q_n - 1;
            issued = 1;
          end
          // 2) prepare banks for the entries (oldest first): PRE for a wrong open row, ACT for a closed bank
          if (!issued) begin
            for (k = 0; k < q_n; k++) begin
              kk = (q_h + k) % QD;
              rk = q_rk[kk]; b = q_b[kk]; g = b >> 2;
              // only the oldest entry for this bank prepares it
              begin : older
                logic first;
                int bx;
                bx = rk * NB + b;
                first = 1;
                for (int j = 0; j < k; j++) if (q_b[(q_h + j) % QD] == b && q_rk[(q_h + j) % QD] == rk) first = 0;
                if (first && !issued) begin
                  if (bk_open[bx] && bk_ri[bx] != q_ri[kk]) begin
                    if (cyc >= bk_pre_ok[bx]) begin
                      n_cs = '1; n_cs[rk] = 1'b0; n_bg = {NBG == 2 ? 1'b0 : g[1], g[0]}; n_ba = b[1:0]; n_a[16:14] = 3'b010; n_a[10] = 0;
                      bk_open[bx] = 0;
                      if (cyc + T_RP > bk_act_ok[bx]) bk_act_ok[bx] = cyc + T_RP;
                      n_miss = n_miss + 1;
                      issued = 1;
                      if (TRACE) $display("%0d PRE r%0d b%0d", cyc, rk, b);
                    end
                  end else if (!bk_open[bx]) begin
                    if (act_ok(rk, b)) begin
                      n_cs = '1; n_cs[rk] = 1'b0; n_act = 0; n_bg = {NBG == 2 ? 1'b0 : g[1], g[0]}; n_ba = b[1:0];
                      n_a = row_of(q_ri[kk]);
                      bk_open[bx] = 1; bk_ri[bx] = q_ri[kk];
                      bk_cas_ok[bx] = cyc + T_RCD;
                      bk_pre_ok[bx] = cyc + T_RAS;
                      bk_act_ok[bx] = cyc + P_TRC;
                      last_act_bg[rk * 4 + g] = cyc;
                      faw[rk * 4 + faw_i[rk]] = cyc; faw_i[rk] = (faw_i[rk] + 1) % 4;
                      issued = 1;
                      if (TRACE) $display("%0d ACT r%0d b%0d row%0d", cyc, rk, b, q_ri[kk]);
                    end
                  end else if (k == 0) begin
                    // open to the right row: a page hit for the head entry
                  end
                end
              end
            end
          end
        end

        // ---- done
        if (gen_n >= ntxn && q_n == 0 && rd_out == 0 && ev == E_NONE && !done && ex_pop == ex_push) begin
          wcnt = wcnt + 1;
          if (wcnt > 200) begin done = 1; ph = S_END; end
        end
      end
      default: ;
    endcase

    // ODT pins: the levels scheduled for this cycle (consumed here)
    for (int i = 0; i < NRANK; i++) begin
      n_odt[i] = odt_at[i][cyc % 64];
      odt_at[i][cyc % 64] = 1'b0;
    end

    odt_prev = n_odt;
    // outputs (registered; the PHY launches the pins on the falling edge)
    reset_n <= n_rst;
    cke <= n_cke;
    cs_n <= n_cs;
    odt <= n_odt;
    act_n <= n_act;
    a <= n_a;
    bg <= n_bg;
    ba <= n_ba;
    wr <= n_wr;
    wr_n4 <= n_wr4;
    wr_data <= n_wd;
    rd <= n_rd;
    rd_n4 <= n_rd4;
  end
endmodule
