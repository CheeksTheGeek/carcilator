// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// DDR5 reference controller / pin-level BFM for the E2E-DDR5 gate (docs/design/ddr5.md): one rank, one component, 1N command timing after
// initialization (2N until MPC "set 1N"). Phases:
//   1. power-up (RESET_n, CS_n low, tINIT waits shortened by the shell's INIT_DIV), DLL reset, ZQ calibration, MR0/MR6/MR13/MR2, 1N;
//   2. random traffic: groups of 1..6 transactions (ACTs of the group are issued back to back, then the column commands), page hits
//      and misses, reads checked against a scoreboard, REFab (or FGR REFab / REFsb) every tREFI, power-down and self refresh every
//      PD_EVERY / SR_EVERY transactions;
//   3. directed tests (+TESTMASK): write leveling, CA training, CS training, read training pattern, read preamble training, write CRC
//      with injected errors, DM, BC8, BL32 (x4), manual ZQ, termination state (0x4000, non-target part with +DDR5_NT_ODT), refresh
//      management (0x800), manual ECS with injected errors (0x1000, +ECS_ERRS=n with +DDR5_ECC_FLIP=0:1:0:n), hard / soft PPR (0x2000),
//      maximum power saving mode (0x400).
// All timings come from ddr5_params.svh (the device model's resolved nCK values). +NEG=<n> issues exactly one command one clock early
// where rule <n> is the binding limit (tools/ddr5/run_all.sh has the id -> rule table).
`timescale 1ps/1ps
module ddr5_ctrl #(
  parameter int NTXN = 2000,
  parameter int SEED = 1,
  parameter int PD_EVERY = 0,
  parameter int SR_EVERY = 0,
  parameter int NEG = 0,
  parameter int FGR = 0,
  parameter int TESTMASK = 32'hffff,
  parameter int MAXCYC = 40000000,
  parameter int MODSYNC = 0,    // 1: module testbench (rtl/ddr5mod_ref/tb_rdimm.sv): no power-up of its own, two synchronisation points
  parameter int SEED_ADD = 0    // added to the seed (also to +SEED=<n>) so that two controllers of one testbench differ
) (
  input  logic ck,
  output logic reset_n,
  output logic cs_n,
  output logic [13:0] ca,
  output logic [15:0] dq_o,
  output logic dq_oe,
  output logic dqs_o,
  output logic dqs_oe,
  output logic [15:0] dm_o,
  output logic dm_oe,
  input  logic [15:0] dq_i,
  input  logic dqs_i,
  input  logic [5:0] odt_i,
  output logic done,
  output int n_reads, n_writes, n_refs, n_tests, n_checks, n_fail, n_det_exp, n_pd, n_sr,
  output int sync_req,   // MODSYNC: 1 = ready for the DRAM initialization (RCD programmed, DRAM out of reset), 2 = initialization done, before traffic
  input  int sync_go     // MODSYNC: the module testbench has done what the request needs (>= the request number)
);
`include "ddr5_params.svh"
  localparam int TCK = P_TCK_PS;
  localparam int UI = P_TCK_PS / 2;
  localparam int NB = P_BGS * P_BPG;
  localparam int NINF = -1000000;
  localparam int NBLK = 64;
  localparam int NROW = 4;
  localparam int MEMN = NB * NROW * NBLK;

  // ---------------------------------------------------------------- state
  int cyc = 0;
  longint edge_t = 0;
  longint tcmd = 0;
  int ccmd = 0;
  logic [13:0] last_f = 14'h0;
  bit m2n = 1;
  bit cs_single = 0;
  int neg = 0;
  int fgr = FGR, testmask = TESTMASK, pd_every = PD_EVERY, sr_every = SR_EVERY;
  bit neg_fired = 0;
  longint rng;
  int ntxn;

  initial begin
    int v;
    neg = NEG; ntxn = NTXN;
    if ($value$plusargs("NEG=%d", v)) neg = v;
    if ($value$plusargs("NTXN=%d", v)) ntxn = v;
    if ($value$plusargs("FGR=%d", v)) fgr = v;
    if ($value$plusargs("TESTMASK=%h", v)) testmask = v;
    if ($value$plusargs("PD_EVERY=%d", v)) pd_every = v;
    if ($value$plusargs("SR_EVERY=%d", v)) sr_every = v;
  end

  function automatic int rnd(input int n);
    rng = rng ^ (rng << 13); rng = rng ^ (rng >> 7); rng = rng ^ (rng << 17);
    return int'((rng >> 8) & 64'h7fffffff) % n;
  endfunction

  // ---------------------------------------------------------------- command encoders (docs/ref/ddr5/commands.toml, Table 241)
  function automatic logic [13:0] one(input int code);
    logic [13:0] r;
    r = 14'h3 | (14'((code >> 2) & 1) << 2) | (14'((code >> 1) & 1) << 3) | (14'(code & 1) << 4);
    return r;
  endfunction
  function automatic logic [13:0] pre2(input int code);
    logic [13:0] r;
    r = 14'h1 | (14'((code >> 2) & 1) << 2) | (14'((code >> 1) & 1) << 3) | (14'(code & 1) << 4);
    return r;
  endfunction
  function automatic logic [13:0] f_act1(input int bg, input int ba, input int row);
    return (14'(row & 15) << 2) | (14'(ba) << 6) | (14'(bg) << 8);
  endfunction
  function automatic logic [13:0] f_act2(input int row);
    return 14'((row >> 4) & 14'h3fff);
  endfunction
  function automatic logic [13:0] f_col1(input bit rd, input int bg, input int ba, input bit alt);
    return pre2(rd ? 7 : 6) | (14'(!alt) << 5) | (14'(ba) << 6) | (14'(bg) << 8);
  endfunction
  function automatic logic [13:0] f_wr2(input int col, input bit ap, input bit partial);
    return (14'((col >> 3) & 255) << 1) | (14'(!ap) << 10) | (14'(!partial) << 11);
  endfunction
  function automatic logic [13:0] f_rd2(input int col, input bit ap);
    return 14'((col >> 2) & 511) | (14'(!ap) << 10);
  endfunction
  function automatic logic [13:0] f_mpc(input int op);
    return one(6) | (14'(op) << 5);
  endfunction
  function automatic logic [13:0] f_pre(input int bg, input int ba);
    return one(3) | (14'(ba) << 6) | (14'(bg) << 8);
  endfunction
  localparam logic [13:0] F_NOP = 14'h1f;   // one(7)
  localparam int MPC_DLL_RESET = 'h02, MPC_ENTER_CATM = 'h03, MPC_ZQ_LATCH = 'h04, MPC_ZQ_START = 'h05, MPC_SET_1N = 'h09,
                 MPC_ENTER_CSTM = 'h01, MPC_EXIT_CSTM = 'h00;

  // ---------------------------------------------------------------- clock-synchronous pin driving
  // Invariant: the task returns tCK/4 before the next rising edge of ck, so every pin changes a quarter clock ahead of the edge that samples it.
  task automatic cycle(input bit cs, input logic [13:0] f);
    cs_n = !cs; ca = f; last_f = f;
    @(posedge ck);
    cyc++; edge_t = $time;
    #(TCK * 3 / 4);
  endtask
  task automatic idle(input int n); repeat (n) cycle(0, last_f); endtask
  // MODSYNC: ask the module testbench for something (RCD programming, mode switch) and idle until it is done
  task automatic sync(input int n);
    sync_req = n;
    while (sync_go < n) cycle(0, last_f);
  endtask
  // idle until the next command would sample at cycle index `c` (1N: command index = cyc + 1)
  task automatic go(input int c); while (cyc + 1 < c) cycle(0, last_f); endtask
  task automatic wait_until(input longint t); if (t > $time) #(t - $time); endtask

  task automatic cmd1(input logic [13:0] f);
    if (m2n) begin cycle(0, f); cycle(1, f); end else cycle(1, f);
    tcmd = edge_t; ccmd = cyc;
  endtask
  task automatic cmd2(input logic [13:0] f0, input logic [13:0] f1);
    if (m2n) begin
      cycle(0, f0); cycle(1, f0); tcmd = edge_t; ccmd = cyc; cycle(0, f1); cycle(0, f1);
    end else begin
      cycle(1, f0); tcmd = edge_t; ccmd = cyc; cycle(0, f1);
    end
  endtask
  task automatic multi(input logic [13:0] f, input int len);
    repeat (3) cycle(0, f);
    for (int i = 0; i < len; i++) begin cycle(1, f); if (i == 0) begin tcmd = edge_t; ccmd = cyc; end end
    repeat (3) cycle(0, f);
  endtask
  task automatic mpc(input int op);
    if (cs_single) cmd1(f_mpc(op)); else multi(f_mpc(op), 4);
  endtask
  task automatic mrw(input int ma, input int op);
    cmd2(pre2(4) | (14'(ma) << 5), 14'(op));
  endtask
  task automatic mrr(input int ma);
    cmd2(pre2(5) | (14'(ma) << 5), 14'h0);
  endtask

  // ---------------------------------------------------------------- data path
  logic [15:0] wbuf [0:8 * 36 - 1];
  logic [15:0] ebuf [0:8 * 36 - 1];
  logic [15:0] ebx  [0:8 * 36 - 1];
  logic [15:0] rbuf [0:8 * 36 - 1];
  int wslot = 0, rslot = 0;
  localparam logic [15:0] DMASK = (P_DQ_BITS == 16) ? 16'hffff : (P_DQ_BITS == 8) ? 16'h00ff : 16'h000f;
  int pend_rd = 0;

  // write data for a write whose command edge was `t0`: preamble, DQ centred on the strobe, postamble (4.4, 4.21)
  task automatic drive_write(input longint t0, input int nui, input int slot, input int dmlow);
    fork
      automatic longint fs = t0 + P_WL * TCK;
      automatic int fn = nui, fb = slot * 36, fdm = dmlow;
      begin
        wait_until(fs - 5 * UI); dqs_o = 0; dqs_oe = 1;
        wait_until(fs - 2 * UI); dqs_o = 1;
        wait_until(fs - UI); dqs_o = 0;
        for (int k = 0; k < fn; k++) begin
          wait_until(fs + k * UI - UI / 2);
          dq_o = wbuf[fb + k]; dq_oe = 1;
          dm_o = (k == fdm) ? 16'h0 : 16'hffff; dm_oe = 1;
          wait_until(fs + k * UI); dqs_o = (k % 2 == 0);
        end
        wait_until(fs + fn * UI); dqs_o = 0; dq_oe = 0; dm_oe = 0;
        wait_until(fs + (fn + 2) * UI); dqs_oe = 0;
      end
    join_none
  endtask

  // read capture: RL after the command edge, one sample per UI; compares with the expected words of `slot` (skips unknown ones)
  task automatic cap_read(input longint t0, input int nui, input int slot, input int cl_ck);
    pend_rd++;
    fork
      automatic longint fs = t0 + cl_ck * TCK;
      automatic int fn = nui, fb = slot * 36;
      begin
        int bad;
        bad = 0;
        for (int k = 0; k < fn; k++) begin
          wait_until(fs + k * UI + 30);
          rbuf[fb + k] = dq_i;
        end
        for (int k = 0; k < fn; k++)
          if (((rbuf[fb + k] ^ ebuf[fb + k]) & DMASK & ~ebx[fb + k]) !== 16'h0 || (0)) bad++;
        n_reads++;
        if (bad != 0) begin
          n_fail++;
          if (n_fail <= 8) $display("DDR5: MISMATCH read at %0t: %0d of %0d beats differ (first got %h expected %h)", $time, bad, fn, rbuf[fb], ebuf[fb]);
        end
        pend_rd--;
      end
    join_none
  endtask

  // ---------------------------------------------------------------- memory scoreboard
  logic [15:0] mem [0:MEMN * 16 - 1];
  bit mv [0:MEMN - 1];
  int wlist [0:255];
  int nwl = 0;
  function automatic int midx(input int nb, input int rs, input int blk); return (nb * NROW + rs) * NBLK + blk; endfunction
  function automatic int row_of(input int rs);
    int r;
    case (rs) 0: r = 'h0123; 1: r = 'h1abc; 2: r = 'h0055; default: r = 'h2f0f; endcase
    return r & ((1 << P_ROW_BITS) - 1);
  endfunction

  // ---------------------------------------------------------------- per-bank / global timing state (cycle indices of command edges)
  int b_open [0:NB-1];     // row + 1, 0 = closed
  int b_rs [0:NB-1];
  int b_act [0:NB-1];
  int b_pre [0:NB-1];
  int b_rd [0:NB-1];
  int b_wend [0:NB-1];     // end of the last write data (cycle index)
  int last_act_bg [0:P_BGS-1];
  int faw [0:3];
  int faw_n = 0;
  int last_pre = NINF, last_act = NINF;
  int last_rd = NINF, last_rd_bg = 0, last_wr = NINF, last_wr_bg = 0, last_wr_end = NINF;
  int ref_cyc = NINF, ref_busy = 0, last_data_end = 0;
  int next_ref = 0;
  int xp_until = NINF, xs_until = NINF, dll_until = NINF, zq_until = NINF, last_refsb_ba = 0;
  int refs_sb = 0;
  bit ref_is_rfm = 0;       // the last refresh command was an RFM (its busy time is tRFM, rule id 32)
  bit odt_en = 0;           // sample the termination outputs after every command of blk_write / blk_read (t_odt)
  int odt_on_wr = -1, odt_off_wr = 0;   // MR37 offsets in force
  localparam int T_RRD_S = (P_PAGE_KB == 1) ? T_tRRD_S_1K_ : T_tRRD_S_2K_;
  localparam int T_RRD_L = (P_PAGE_KB == 1) ? T_tRRD_L_1K_ : T_tRRD_L_2K_;
  localparam int T_FAW = (P_PAGE_KB == 1) ? T_tFAW_1K : T_tFAW_2K;
  localparam int T_CCD_LW = (P_DQ_BITS == 4) ? T_tCCD_L_WR : T_tCCD_L_WR2;
  localparam int T_RTW = (P_RL - P_WL) + 8 + 2 + 0 + 2;   // Table 252 with the default 0.5 tCK postamble and 2 tCK preamble
  localparam int T_WRSP = 12;                              // controller choice: write to write at least 12 clocks (burst + preamble + postamble)

  int best, neg_v;
  task automatic ec_begin(); best = cyc + 1; neg_v = NINF; endtask
  task automatic ec(input int id, input int v);
    if (v > best) best = v;
    if (id == neg && v > neg_v) neg_v = v;
  endtask
  // issue point: `best`, or one clock earlier when the negative run's rule is the binding limit (once per run)
  function automatic int ec_tgt();
    int t;
    t = best;
    if (neg != 0 && !neg_fired && neg_v == best && best > cyc + 1) begin
      t = best - 1; neg_fired = 1;
      $display("DDR5 NEG-FIRED: rule id %0d at cycle %0d", neg, t);
    end
    return t;
  endfunction

  task automatic do_pre(input int nb);
    int bg, ba;
    bg = nb / P_BPG; ba = nb % P_BPG;
    ec_begin();
    ec(3, b_act[nb] + T_tRAS);
    ec(12, b_rd[nb] + P_RTP_NCK);
    ec(11, b_wend[nb] + P_WR_NCK);
    ec(0, last_pre + T_tPPD);
    go(ec_tgt());
    cmd1(f_pre(bg, ba));
    b_open[nb] = 0; b_pre[nb] = ccmd; last_pre = ccmd;
  endtask

  task automatic do_act(input int nb, input int rs);
    int bg, ba, row;
    bg = nb / P_BPG; ba = nb % P_BPG; row = row_of(rs);
    ec_begin();
    ec(0, b_act[nb] + T_tRC);
    ec(2, b_pre[nb] + T_tRP);
    for (int g = 0; g < P_BGS; g++) ec(g == bg ? 4 : 5, last_act_bg[g] + (g == bg ? T_RRD_L : T_RRD_S));
    if (faw_n >= 4) ec(10, faw[faw_n % 4] + T_FAW);
    if (fgr == 2) begin
      ec(24, ref_cyc + T_tREFSBRD);
      if (ba == last_refsb_ba) ec(13, ref_cyc + T_tRFCsb);
    end else ec(ref_is_rfm ? 32 : 13, ref_cyc + (fgr == 0 ? T_tRFC1 : T_tRFC2));
    ec(18, xp_until); ec(16, xs_until); ec(21, zq_until);
    ec(0, ref_busy);
    go(ec_tgt());
    cmd2(f_act1(bg, ba, row), f_act2(row));
    b_open[nb] = row + 1; b_rs[nb] = rs; b_act[nb] = ccmd; last_act_bg[bg] = ccmd; last_act = ccmd;
    faw[faw_n % 4] = ccmd; faw_n++;
  endtask

  task automatic do_col(input bit rd, input int nb, input int blk);
    int bg, ba, rs, col, mi, ci, wc, nui;
    bg = nb / P_BPG; ba = nb % P_BPG; rs = b_rs[nb]; col = blk * 16; mi = midx(nb, rs, blk);
    ec_begin();
    ec(1, b_act[nb] + T_tRCD);
    if (rd) begin
      if (last_rd != NINF) ec(last_rd_bg == bg ? 6 : 7, last_rd + (last_rd_bg == bg ? T_tCCD_L : T_tCCD_S));
      if (last_wr != NINF) ec(last_wr_bg == bg ? 8 : 9, last_wr_end + (last_wr_bg == bg ? T_tWTR_L : T_tWTR_S));
      ec(17, dll_until);
    end else begin
      if (last_wr != NINF) begin
        ec(last_wr_bg == bg ? 15 : 7, last_wr + (last_wr_bg == bg ? T_CCD_LW : T_tCCD_S));
        ec(0, last_wr + T_WRSP);
      end
      if (last_rd != NINF) ec(14, last_rd + T_RTW);
    end
    ec(0, ref_busy);
    go(ec_tgt());
    if (rd) begin
      cmd2(f_col1(1, bg, ba, 0), f_rd2(col, 0));
      for (int k = 0; k < 16; k++) begin
        ebuf[rslot * 36 + k] = mem[mi * 16 + k];
        ebx[rslot * 36 + k] = mv[mi] ? 16'h0 : 16'hffff;
      end
      cap_read(tcmd, 16, rslot, P_RL);
      rslot = (rslot + 1) % 8;
      last_rd = ccmd; last_rd_bg = bg; b_rd[nb] = ccmd;
      last_data_end = ccmd + P_RL + 8;
    end else begin
      cmd2(f_col1(0, bg, ba, 0), f_wr2(col, 0, 0));
      for (int k = 0; k < 16; k++) begin
        wc = rnd(65536);
        wbuf[wslot * 36 + k] = 16'(wc) & DMASK;
        mem[mi * 16 + k] = 16'(wc) & DMASK;
      end
      if (!mv[mi]) begin mv[mi] = 1; wlist[nwl % 256] = mi; nwl++; end
      drive_write(tcmd, 16, wslot, -1);
      wslot = (wslot + 1) % 8;
      last_wr = ccmd; last_wr_bg = bg; last_wr_end = ccmd + P_WL + 8; b_wend[nb] = ccmd + P_WL + 8;
      last_data_end = ccmd + P_WL + 8;
      n_writes++;
    end
  endtask

  // all banks closed: PREab after every bank's limits
  task automatic close_all();
    bit any;
    any = 0;
    for (int b = 0; b < NB; b++) if (b_open[b] != 0) any = 1;
    if (!any) return;
    ec_begin();
    for (int b = 0; b < NB; b++) if (b_open[b] != 0) begin
      ec(3, b_act[b] + T_tRAS); ec(12, b_rd[b] + P_RTP_NCK); ec(11, b_wend[b] + P_WR_NCK);
    end
    ec(0, last_pre + T_tPPD);
    go(ec_tgt());
    cmd1(one(2));
    for (int b = 0; b < NB; b++) begin b_open[b] = 0; b_pre[b] = ccmd; end
    last_pre = ccmd;
  endtask

  task automatic quiesce();   // all data finished
    go(last_data_end + 2);
    while (pend_rd != 0) cycle(0, last_f);
  endtask

  task automatic do_refresh();
    close_all();
    ec_begin();
    ec(2, last_pre + T_tRP);
    ec(0, ref_busy); ec(0, xp_until); ec(0, xs_until);
    go(ec_tgt());
    if (fgr == 2) begin
      // REFsb of bank address refs_sb (all bank groups): PREsb semantics are covered by PREab above
      cmd1(one(1) | (14'(refs_sb % P_BPG) << 6) | (14'h1 << 9) | (14'h1 << 10));
      ref_cyc = ccmd; ref_busy = ccmd + T_tREFSBRD;
      last_refsb_ba = refs_sb % P_BPG;
      refs_sb++;
    end else begin
      cmd1(one(1) | (14'h1 << 9));
      ref_cyc = ccmd; ref_busy = ccmd + (fgr == 0 ? T_tRFC1 : T_tRFC2);
    end
    ref_is_rfm = 0;
    n_refs++;
    next_ref = ref_cyc + ((fgr == 0 ? P_TREFI1_PS : P_TREFI2_PS) / TCK) / ((fgr == 2) ? P_BPG : 1);
  endtask

  task automatic do_pd();
    int pde_c, tgt, extra;
    close_all();
    ec_begin();
    ec(0, last_pre + T_tPRPDEN); ec(0, ref_cyc + T_tREFPDEN); ec(0, last_data_end + 2);
    ec(0, last_wr + P_WL + 8 + T_tWR + 1); ec(0, last_rd + P_RL + 8 + 1); ec(0, xp_until); ec(0, xs_until);
    go(ec_tgt());
    cmd1(one(5) | (14'h1 << 10) | (14'h1 << 11));
    pde_c = ccmd;
    n_pd++;
    extra = (neg == 19) ? 0 : rnd(30);
    ec_begin(); ec(19, pde_c + T_tPD); ec(0, pde_c + T_tPD + extra);
    go(ec_tgt());
    cycle(1, F_NOP);
    xp_until = cyc + T_tXP;
    idle(T_tXP + 2 - (neg == 18 ? T_tXP : 0));
  endtask

  task automatic do_sr();
    int len, sr_c0;
    close_all();
    ec_begin();
    ec(2, last_pre + T_tRP); ec(0, ref_busy); ec(0, last_data_end + 2);
    ec(0, last_wr + P_WL + 8 + T_tWR + 1); ec(0, last_rd + P_RL + 8 + 1); ec(0, xp_until); ec(0, xs_until);
    go(ec_tgt());
    len = T_tCSL + 1;
    if (neg == 23 && !neg_fired) begin len = T_tCSL - 1; neg_fired = 1; $display("DDR5 NEG-FIRED: rule id 23 at cycle %0d", cyc); end
    sr_c0 = cyc;
    multi(one(5) | (14'h1 << 9), len);
    n_sr++;
    idle(60 + rnd(50));
    repeat (3) cycle(1, F_NOP);
    xs_until = cyc + T_tXS;
    dll_until = cyc + (T_tXS_DLL > P_TDLLK ? T_tXS_DLL : P_TDLLK);
    if (neg != 16 && neg != 17) begin go(dll_until + 1); end
    ref_cyc = NINF; ref_busy = 0;
    next_ref += cyc - sr_c0;   // 4.13.6: the time in self refresh does not age the refresh interval
  endtask

  // ---------------------------------------------------------------- directed tests
  task automatic chk(input bit ok, input string what);
    n_checks++;
    if (!ok) begin n_fail++; $display("DDR5: CHECK FAILED %s at %0t", what, $time); end
  endtask

  task automatic t_wl();
    int ones, first1;
    ones = 0;
    mrw(2, 8'h16); idle(T_tMRD + 4);
    for (int i = 0; i < 16; i++) begin
      longint t_next;
      t_next = edge_t + TCK;
      dqs_o = 0; dqs_oe = 1;
      wait_until(t_next + i * TCK / 16 + TCK / 32);
      dqs_o = 1;
      #(20);
      if (dq_i[0] === 1'b1) ones++;
      dqs_o = 0;
      cycle(0, last_f); cycle(0, last_f);
    end
    dqs_oe = 0;
    // DQS rising while CK is high (the first half of the clock) returns 1: 8 of the 16 steps, the transition at tCK/2
    chk(ones == 8, "write leveling feedback transition at tCK/2");
    mrw(2, 8'h14); idle(T_tMRD + 4);
  endtask

  task automatic t_catm();
    int par;
    mpc(MPC_ENTER_CATM);
    idle((20000 / TCK) + T_tCATM_Entry + 4);
    for (int i = 0; i < 12; i++) begin
      logic [13:0] f;
      f = 14'(rnd(16384));
      cycle(1, f);
      chk(dq_i[0] === (^(f & 14'h1fff)), "CA training parity");
      cycle(0, F_NOP);
    end
    cycle(1, F_NOP); cycle(1, F_NOP); cycle(0, F_NOP);
    idle(T_tCATM_Exit_Delay + 4);
  endtask

  task automatic t_cstm();
    mpc(MPC_ENTER_CSTM);
    idle(T_tCSTM_Entry + 4);
    for (int i = 0; i < 6; i++) begin
      cycle(1, f_mpc(32 + i));
      chk(dq_i[0] === 1'b0, "CS training: sampled CS_n low");
      cycle(0, F_NOP);
      chk(dq_i[0] === 1'b1, "CS training: CS_n high");
    end
    cycle(1, f_mpc(MPC_EXIT_CSTM)); cycle(0, F_NOP);
    idle(T_tCSTM_Exit_Delay + 4);
  endtask

  task automatic t_rdpat();
    longint t0;
    mrw(26, 8'ha5); idle(T_tMRD + 2);
    mrw(27, 8'h0f); idle(T_tMRD + 2);
    mrw(28, 8'h02); idle(T_tMRD + 2);
    mrr(31); t0 = tcmd;
    for (int k = 0; k < 16; k++) begin
      logic bit_e;
      wait_until(t0 + P_RL * TCK + k * UI + 30);
      bit_e = (16'h0fa5 >> k) & 1;
      chk(dq_i[0] === bit_e && (P_DQ_BITS < 2 || dq_i[1] === !bit_e), "read training pattern with MR28 inversion");
    end
    idle(P_RL + 20 + T_tMRR);
    mrw(28, 8'h00); idle(T_tMRD + 2);
  endtask

  int dqs_edges = 0;
  always @(dqs_i) dqs_edges++;
  task automatic t_rdpre();
    int e0;
    mrw(2, 8'h15); idle(T_tMRD + 4);
    e0 = dqs_edges;
    mrr(8);
    idle(P_RL + 20 + T_tMRR);
    chk(dqs_edges - e0 >= 8, "read preamble training: DQS toggles for the burst");
    mrw(2, 8'h14); idle(T_tMRD + 4);
  endtask

  function automatic logic [63:0] crcm(input int i);
    case (i)
      0: return 64'h9177298cd0ad51c1;
      1: return 64'hb3997a9571f7f243;
      2: return 64'hf645dca63342b547;
      3: return 64'hec8bb94c66856a8e;
      4: return 64'hd9177298cd0ad51c;
      5: return 64'hb22ee5319a15aa38;
      6: return 64'h645dca63342b5470;
      default: return 64'hc8bb94c66856a8e0;
    endcase
  endfunction
  function automatic logic [7:0] crc8(input logic [63:0] d);
    logic [7:0] c;
    for (int i = 0; i < 8; i++) c[i] = ^(d & crcm(i));
    return c;
  endfunction

  // one directed write + read-back of a block at (bank 1, row set 0); `nui` 16 (+2 CRC UIs when crc), 8 (BC8) or 32 (BL32)
  task automatic blk_write(input int nb, input int nui, input bit crc, input bit corrupt, input bit alt, input int dmlow);
    int bg, ba, mi, nd;
    bg = nb / P_BPG; ba = nb % P_BPG; mi = midx(nb, 0, (nui == 32) ? 2 : 1); nd = nui;
    for (int k = 0; k < nui; k++) begin
      int w;
      w = rnd(65536);
      wbuf[wslot * 36 + k] = 16'(w) & DMASK;
      if (!(k == dmlow)) mem[mi * 16 + k] = 16'(w) & DMASK;
    end
    if (crc) begin
      logic [15:0] c0, c1;
      c0 = 0; c1 = 0;
      for (int n = 0; n < P_DQ_BITS / 4; n++) begin
        logic [63:0] d;
        logic [7:0] c;
        for (int k = 0; k < 16; k++) d[4 * k +: 4] = wbuf[wslot * 36 + k] >> (4 * n);
        c = crc8(d);
        c0 |= 16'(c[3:0]) << (4 * n); c1 |= 16'(c[7:4]) << (4 * n);
      end
      if (corrupt) c0 ^= 16'h1;
      wbuf[wslot * 36 + 16] = c0; wbuf[wslot * 36 + 17] = c1;
      nd = 18;
    end
    quiesce();
    cmd2(f_col1(0, bg, ba, alt), f_wr2((nui == 32) ? 32 : 16, 0, 0));   // block 1 (BL32: block 2)
    if (odt_en) odt_sched_write(tcmd);
    mv[mi] = !corrupt;
    if (nui == 32) mv[mi + 1] = 1;
    drive_write(tcmd, nd, wslot, dmlow);
    wslot = (wslot + 1) % 8;
    n_writes++;
    last_wr = ccmd; last_wr_bg = bg; last_wr_end = ccmd + P_WL + ((nd == 8) ? 8 : (nd + 1) / 2); b_wend[nb] = ccmd + P_WL + ((nd == 8) ? 8 : (nd + 1) / 2); last_data_end = ccmd + P_WL + ((nd == 8) ? 8 : (nd + 1) / 2);
    idle(P_WL + 24);
  endtask
  task automatic blk_read(input int nb, input int nui, input bit alt);
    int mi;
    mi = midx(nb, 0, (nui == 32) ? 2 : 1);
    quiesce();
    ec_begin(); ec(0, last_wr_end + T_tWTR_L); ec(0, last_rd + T_tCCD_L);
    go(ec_tgt());
    cmd2(f_col1(1, nb / P_BPG, nb % P_BPG, alt), f_rd2((nui == 32) ? 32 : 16, 0));
    if (odt_en) odt_sched_read(tcmd);
    for (int k = 0; k < nui; k++) begin
      ebuf[rslot * 36 + k] = mem[mi * 16 + k]; ebx[rslot * 36 + k] = mv[mi] ? 16'h0 : 16'hffff;
    end
    cap_read(tcmd, nui, rslot, P_RL);
    rslot = (rslot + 1) % 8;
    last_rd = ccmd; last_rd_bg = nb / P_BPG; last_data_end = ccmd + P_RL + 10;
    idle(P_RL + 24);
  endtask
  task automatic open_blk(input int nb);
    close_all();
    do_act(nb, 0);
    idle(T_tRCD + 2);
  endtask
  task automatic close_blk(input int nb);
    quiesce(); close_all(); idle(T_tRP + 2);
  endtask

  task automatic t_crc();
    int nb;
    nb = 5 % NB;
    mrw(50, 8'h06); idle(T_tMRD + 4);
    open_blk(nb);
    blk_write(nb, 16, 1, 0, 0, -1); blk_read(nb, 16, 0);
    blk_write(nb, 16, 1, 1, 0, -1); n_det_exp++;
    blk_write(nb, 16, 1, 0, 0, -1); blk_read(nb, 16, 0);
    blk_write(nb, 16, 1, 1, 0, -1); n_det_exp++;
    blk_write(nb, 16, 1, 0, 0, -1); blk_read(nb, 16, 0);
    idle(60);
    close_blk(nb);
    mrw(50, 8'h00); idle(T_tMRD + 4);
  endtask

  task automatic t_dm();
    int nb;
    nb = 6 % NB;
    mrw(5, 8'h20); idle(T_tMRD + 4);
    open_blk(nb);
    blk_write(nb, 16, 0, 0, 0, -1);
    blk_write(nb, 16, 0, 0, 0, 3);
    blk_read(nb, 16, 0);
    idle(40);
    close_blk(nb);
    mrw(5, 8'h00); idle(T_tMRD + 4);
  endtask

  task automatic t_bc8();
    int nb;
    nb = 7 % NB;
    mrw(0, P_MR0 | 1); idle(T_tMRD + 4);
    open_blk(nb);
    blk_write(nb, 8, 0, 0, 1, -1);
    blk_read(nb, 8, 1);
    close_blk(nb);
    mrw(0, P_MR0); idle(T_tMRD + 4);
  endtask

  task automatic t_bl32();
    int nb;
    nb = 9 % NB;
    mrw(0, P_MR0 | 2); idle(T_tMRD + 4);
    open_blk(nb);
    blk_write(nb, 32, 0, 0, 0, -1);
    blk_read(nb, 32, 0);
    close_blk(nb);
    mrw(0, P_MR0); idle(T_tMRD + 4);
  endtask

  task automatic t_zq();
    int zs;
    quiesce(); close_all(); idle(T_tRP + 2);
    mpc(MPC_ZQ_START); zs = ccmd;
    ec_begin(); ec(20, zs + T_tZQCAL);
    go(ec_tgt());
    mpc(MPC_ZQ_LATCH);
    zq_until = ccmd + T_tZQLAT;
    do_act(0, 0);
    idle(T_tRCD + 2);
    close_all();
    idle(T_tRP + 2);
  endtask

  // ================================================================ refresh management, MPSM, ECS, PPR, ODT (docs/design/ddr5.md D5-6..D5-9)
  localparam int MR2_N = 8'h14;          // MR2 after the initialization: single-cycle CS_n (OP[4]) and 1N (OP[2])
  localparam int MPC_MANUAL_ECS = 'h0c;
  int ecs_errs = 0;                      // +ECS_ERRS=<n>: code words of row 1 / bank 0 the carc model was told to corrupt (+DDR5_ECC_FLIP=0:1:0:<n>)
  bit nt_en = 0;                         // +DDR5_NT_ODT: the device decodes non-target ODT commands
  initial begin
    int v;
    if ($value$plusargs("ECS_ERRS=%d", v)) ecs_errs = v;
    nt_en = $test$plusargs("DDR5_NT_ODT");
  end

  // MRR of register `ma`: the register byte from UI 8..15 of DQ0 (3.4)
  task automatic mrr_val(input int ma, output int val);
    longint t0;
    mrr(ma); t0 = tcmd;
    val = 0;
    for (int k = 8; k < 16; k++) begin
      wait_until(t0 + P_RL * TCK + k * UI + 30);
      val |= int'(dq_i[0] === 1'b1) << (k - 8);
    end
    idle(P_RL + 20 + T_tMRR);
  endtask

  // an RFM / REF command with the busy time bookkeeping of do_refresh (all banks closed first)
  task automatic rfm_cmd(input int kind);   // 0 RFMab, 1 REFab, 2 RFMsb(ba = 3 % BPG)
    close_all();
    ec_begin();
    ec(2, last_pre + T_tRP);
    ec(0, ref_busy); ec(0, xp_until); ec(0, xs_until);
    if (fgr == 2) ec(0, ref_cyc + T_tRFCsb);   // a REFab / RFM after a REFsb owes tRFCsb
    go(ec_tgt());
    case (kind)
      0: begin cmd1(one(1)); ref_cyc = ccmd; ref_busy = ccmd + ((fgr == 0) ? T_tRFC1 : T_tRFC2); ref_is_rfm = 1; end
      1: begin cmd1(one(1) | (14'h1 << 9)); ref_cyc = ccmd; ref_busy = ccmd + ((fgr == 0) ? T_tRFC1 : T_tRFC2); ref_is_rfm = 0; end
      default: begin
        cmd1(one(1) | (14'(3 % P_BPG) << 6) | (14'h1 << 10));
        ref_cyc = ccmd; ref_busy = ccmd + T_tRFC1 + 1; ref_is_rfm = 1; last_refsb_ba = 3 % P_BPG;
      end
    endcase
    next_ref = ccmd + ((fgr == 0 ? P_TREFI1_PS : P_TREFI2_PS) / TCK) / ((fgr == 2) ? P_BPG : 1);
  endtask

  // the long directed tests keep the refresh schedule (4.13.6: at most 5 x tREFI1 between refreshes)
  task automatic ref_if_due();
    if (cyc >= next_ref) do_refresh();
  endtask

  task automatic hammer(input int nb, input int n);
    for (int i = 0; i < n; i++) begin do_act(nb, 0); do_pre(nb); end
  endtask

  // ---- t_mpsm: 4.12 maximum power saving mode
  task automatic t_mpsm();
    quiesce(); close_all(); idle(T_tRP + 2);
    mrw(2, MR2_N | 8'h08); idle(T_tMRD + 4);
    // MPSM idle ignores everything but MRW, PDE and SRE: two ACTs to one bank and two back-to-back REFab would be violations if they executed
    cmd2(f_act1(0, 0, row_of(0)), f_act2(row_of(0))); idle(6);
    cmd2(f_act1(0, 0, row_of(0)), f_act2(row_of(0))); idle(6);
    cmd1(one(1) | (14'h1 << 9)); idle(3);
    cmd1(one(1) | (14'h1 << 9)); idle(8);
    // MPSM power down and deep power down
    cmd1(one(5) | (14'h1 << 10) | (14'h1 << 11)); idle(T_tPD + 4);
    cycle(1, F_NOP); idle(T_tXP + 2);
    multi(one(5) | (14'h1 << 9), T_tCSL + 1); idle(60);
    repeat (3) cycle(1, F_NOP);
    idle(T_tXS + 2);
    // exit: the first valid command owes tMPSMX = tMRD (Table 277)
    mrw(2, MR2_N);
    ec_begin(); ec(30, ccmd + T_tMRD);
    go(ec_tgt());
    cmd2(f_act1(0, 0, row_of(0)), f_act2(row_of(0)));
    idle(T_tRAS + 2);
    cmd1(f_pre(0, 0));
    idle(T_tRP + 2);
    // data retention is not guaranteed in MPSM: forget the scoreboard; no refresh is owed for the time spent there
    for (int i = 0; i < MEMN; i++) mv[i] = 0;
    nwl = 0;
    ref_cyc = NINF; ref_busy = 0; next_ref = cyc + 200;
    for (int b = 0; b < NB; b++) begin b_open[b] = 0; b_pre[b] = ccmd; end
    last_pre = ccmd;
  endtask

  // ---- t_rfm: 4.41 refresh management, RAA counting against MR58
  task automatic t_rfm();
    int v, imt, mmt, mult;
    quiesce(); close_all(); idle(T_tRP + 2);
    ref_if_due();
    mrr_val(58, v);
    chk(v == P_MR58, "MR58 reads the refresh management parameters");
    mrr_val(59, v);
    chk(v == P_MR59, "MR59 reads the RAA decrement");
    imt = 32 + 8 * (((P_MR58 >> 1) & 15) - 4);
    mult = (P_MR58 >> 5) & 7;
    if (fgr != 0) begin imt = imt / 2; mult = mult * 2; end
    mmt = mult * imt;
    // every RAA count to zero: three RFMab (each takes RAAIMT off every bank; the random traffic leaves fewer than 3 x RAAIMT)
    repeat (4) rfm_cmd(0);
    hammer(3, mmt);                     // at RAAMMT
    if (neg == 31 && !neg_fired) begin
      hammer(3, 1);                     // the next ACT is one over: RAAMMT
      neg_fired = 1; $display("DDR5 NEG-FIRED: rule id 31 at cycle %0d", cyc);
      return;
    end
    rfm_cmd(0);                         // RFMab: RAAIMT off every bank
    hammer(3, imt);                     // back at RAAMMT
    ref_if_due();
    rfm_cmd(2);                         // RFMsb of this bank address: RAAIMT off the bank
    hammer(3, imt);
    ref_if_due();
    rfm_cmd(1);                         // REFab: RAAIMT off every bank (MR59 = 00)
    hammer(3, imt);
    ref_if_due();
    rfm_cmd(0);
    do_act(0, 0); do_pre(0);
  endtask

  // ---- t_ecs: 4.36 manual error check and scrub, the error counters and MR16-MR20
  function automatic int ec_bits(input longint ec, input longint min0);
    int r;
    r = 0;
    for (int x = 0; x < 8; x++) begin
      longint lo, hi;
      lo = min0 << x;
      hi = (x == 7) ? 64'h7fffffffffffffff : (2 * lo - 1);
      if (ec >= lo && ec <= hi) r |= 1 << x;
    end
    return r;
  endfunction
  function automatic int rec_bits(input longint best);
    int r;
    r = 0;
    for (int x = 0; x < 6; x++) begin
      longint lo, hi;
      lo = 4 << x;
      hi = (x == 5) ? 64'h7fffffffffffffff : (2 * lo - 1);
      if (best >= lo && best <= hi) r |= 1 << x;
    end
    return r;
  endfunction

  task automatic t_ecs();
    int v16, v17, v18, v19, v20, min0, e20, e19, e16;
    quiesce(); close_all(); idle(T_tRP + 2);
    ref_if_due();
    // MR14 = manual ECS with the error counter counting code words and MR15 = ETC 4 per Gb were programmed at initialization
    // row 1 of bank 0: write the code words 0..63 (all beats known: protected)
    cmd2(f_act1(0, 0, 1), f_act2(1)); idle(T_tRCD + 2);
    for (int g = 0; g < P_ECS_BURSTS; g++) begin
      for (int k = 0; k < 16; k++) wbuf[wslot * 36 + k] = 16'(rnd(65536)) & DMASK;
      cmd2(f_col1(0, 0, 0, 0), f_wr2(g * 16, 0, 0));
      drive_write(tcmd, 16, wslot, -1);
      wslot = (wslot + 1) % 8;
      idle(T_CCD_LW + 14);
    end
    idle(P_WL + 24 + T_tWR);
    cmd1(f_pre(0, 0)); idle(T_tRP + 2);
    b_pre[0] = ccmd; last_pre = ccmd;
    for (int i = 0; i < P_ECS_CW; i++) begin
      if (neg == 0) ref_if_due();
      mpc(MPC_MANUAL_ECS);
      if (neg == 41 && !neg_fired && i == 2) begin
        // a command one clock inside tECSc of the manual ECS operation
        go(ccmd + T_tECSc - 1);
        cmd2(f_act1(0, 0, 1), f_act2(1));
        neg_fired = 1; $display("DDR5 NEG-FIRED: rule id 41 at cycle %0d", cyc);
        idle(T_tRAS + 2); cmd1(f_pre(0, 0)); idle(T_tRP + 2);
        return;
      end
      go(ccmd + T_tECSc);
    end
    min0 = 4 * P_DENS_GB;
    e20 = ec_bits(ecs_errs, min0);
    e19 = (ecs_errs >= min0) ? rec_bits(ecs_errs) : 0;
    e16 = (ecs_errs >= min0) ? 1 : 0;       // the worst row is row 1 (errors injected there only)
    mrr_val(16, v16); mrr_val(17, v17); mrr_val(18, v18); mrr_val(19, v19); mrr_val(20, v20);
    chk(v20 == e20, "ECS error count MR20");
    chk(v19 == e19, "ECS max row error count MR19");
    chk(v16 == e16 && v17 == 0 && v18 == 0, "ECS row address MR16-MR18");
    if (neg == 40 && !neg_fired) begin
      // the ECS mode bits changed after the first operation without a reset: the next operation is undefined
      mrw(14, 8'h80); idle(T_tMRD + 4);
      neg_fired = 1; $display("DDR5 NEG-FIRED: rule id 40 at cycle %0d", cyc);
      mpc(MPC_MANUAL_ECS); go(ccmd + T_tECSc);
    end
    mrw(14, 8'h40); idle(T_tMRD + 4);   // reset the ECS counters, back to automatic mode
    mrw(14, 8'h00); idle(T_tMRD + 4);
  endtask

  // ---- t_ppr: 4.29 hard and soft post package repair
  task automatic ppr_seq(input bit hard, input int nb, input int row, input bit select);
    int bg, ba, w, wc;
    longint t_wr_ps;
    bg = nb / P_BPG; ba = nb % P_BPG;
    mrw(23, hard ? 1 : 2); idle(T_tMRD);
    for (int k = 0; k < 4; k++) begin
      logic [7:0] key;
      case (k) 0: key = 8'hcf; 1: key = 8'h73; 2: key = 8'hbb; default: key = 8'h3b; endcase
      if (neg == 38 && !neg_fired && k == 2) begin key = key ^ 8'h10; neg_fired = 1; $display("DDR5 NEG-FIRED: rule id 38 at cycle %0d", cyc); end
      mrw(24, key); idle(T_tMRD);
    end
    cmd2(f_act1(bg, ba, row), f_act2(row)); go(ccmd + T_tRCD);
    for (int k = 0; k < 16; k++) wbuf[wslot * 36 + k] = select ? 16'h0 : DMASK;
    cmd2(f_col1(0, bg, ba, 0), f_wr2(0, hard, 0));
    drive_write(tcmd, 16, wslot, -1);
    wslot = (wslot + 1) % 8;
    wc = ccmd;
    // programming time: hPPR tPGMa / tPGMb (1 s / 2 s divided by PPR_DIV, in ps), sPPR WL + 8 tCK + tWR
    if (hard) w = (P_TPGM_PS + TCK - 1) / TCK; else w = P_WL + 8 + T_tWR;
    if (neg == (hard ? 33 : 34) && !neg_fired) begin w = w - 1; neg_fired = 1; $display("DDR5 NEG-FIRED: rule id %0d at cycle %0d", neg, cyc); end
    go(wc + w);
    cmd1(f_pre(bg, ba));
    w = T_tRP;
    if (neg == 35 && !neg_fired) begin w = w - 1; neg_fired = 1; $display("DDR5 NEG-FIRED: rule id 35 at cycle %0d", cyc); end
    go(ccmd + w);
    mrw(23, 0);
    // exit to the next valid command: tPGMPST 50 us (hPPR) / tMRD (sPPR)
    if (hard) w = int'((P_TPGMPST_PS + TCK - 1) / TCK); else w = T_tMRD;
    if (neg == (hard ? 36 : 37) && !neg_fired) begin w = w - 1; neg_fired = 1; $display("DDR5 NEG-FIRED: rule id %0d at cycle %0d", neg, cyc); end
    go(ccmd + w);
  endtask

  task automatic rd_unknown(input int nb);
    int bg, ba;
    bg = nb / P_BPG; ba = nb % P_BPG;
    close_all();
    cmd2(f_act1(bg, ba, row_of(0)), f_act2(row_of(0))); go(ccmd + T_tRCD);
    cmd2(f_col1(1, bg, ba, 0), f_rd2(0, 0));
    wait_until(tcmd + P_RL * TCK + 30);
    chk((^dq_i[P_DQ_BITS-1:0]) === 1'bx, "a repaired row reads unknown until it is written");
    idle(P_RL + 24);
    cmd1(f_pre(bg, ba)); idle(T_tRP + 2);
    b_open[nb] = 0; b_pre[nb] = ccmd;
  endtask

  task automatic t_ppr();
    int v;
    quiesce(); close_all(); idle(T_tRP + 2);
    ref_if_due();
    // data to lose: block 1 of bank 2 / row set 0
    open_blk(2); blk_write(2, 16, 0, 0, 0, -1); close_blk(2);
    // hPPR of bank 2, row set 0 (the fail row): permanent, the array is not retained (Table 343)
    ppr_seq(1, 2, row_of(0), 1);
    for (int i = 0; i < MEMN; i++) mv[i] = 0;
    nwl = 0;
    for (int b = 0; b < NB; b++) begin b_open[b] = 0; b_pre[b] = ccmd; end
    last_pre = ccmd;
    mrr_val(54 + (2 / P_BPG) / 2, v);
    chk(((v >> (((2 / P_BPG) % 2) * 4 + 2 % P_BPG)) & 1) == 0, "MR54-57 hPPR resource of the repaired bank is used");
    chk(((v >> (((5 / P_BPG) % 2) * 4 + 5 % P_BPG)) & 1) == 1 || (5 / P_BPG) / 2 != (2 / P_BPG) / 2, "another bank's hPPR resource is still available");
    rd_unknown(2);
    open_blk(2); blk_write(2, 16, 0, 0, 0, -1); blk_read(2, 16, 0); close_blk(2);
    // sPPR of bank 5 (its own hard resource is free): volatile, one row per bank group
    open_blk(5); blk_write(5, 16, 0, 0, 0, -1); close_blk(5);
    ppr_seq(0, 5, row_of(0), 1);
    for (int b = 0; b < NB; b++) begin b_open[b] = 0; b_pre[b] = ccmd; end
    last_pre = ccmd;
    for (int blk = 0; blk < NBLK; blk++) mv[midx(5, 0, blk)] = 0;
    rd_unknown(5);
    open_blk(5); blk_write(5, 16, 0, 0, 0, -1); blk_read(5, 16, 0); close_blk(5);
    // a deselected device (all DQ high) keeps its row
    open_blk(6); blk_write(6, 16, 0, 0, 0, -1); close_blk(6);
    if (neg == 0) begin
      ppr_seq(0, 6, row_of(0), 0);
      for (int b = 0; b < NB; b++) begin b_open[b] = 0; b_pre[b] = ccmd; end
      last_pre = ccmd;
      open_blk(6); blk_read(6, 16, 0); close_blk(6);
    end
  endtask

  // ---- t_odt: 5.3 termination state at the latencies of Table 387
  task automatic odt_chk(input longint tt, input int dq, input int dqs, input int id);
    fork
      automatic longint ft = tt;
      automatic int fd = dq, fs = dqs, fid = id;
      begin
        wait_until(ft);
        n_checks++;
        if ((fd >= 0 && int'(odt_i[2:0]) != fd) || (fs >= 0 && int'(odt_i[5:3]) != fs)) begin
          n_fail++;
          $display("DDR5: ODT MISMATCH check %0d at %0t: dq %0d (want %0d) dqs %0d (want %0d)", fid, $time, odt_i[2:0], fd, odt_i[5:3], fs);
        end
      end
    join_none
  endtask

  // the termination windows of a command whose first cycle edge is at t0: state `s` from `a` to `b` clocks, `base` outside (edge +- TCK/8)
  task automatic odt_win(input longint t0, input int a, input int b, input int base_dq, input int s_dq, input int base_dqs, input int s_dqs, input int id);
    odt_chk(t0 + a * TCK - TCK / 8, base_dq, base_dqs, id * 10 + 1);
    odt_chk(t0 + a * TCK + TCK / 8, s_dq, s_dqs, id * 10 + 2);
    odt_chk(t0 + b * TCK - TCK / 8, s_dq, s_dqs, id * 10 + 3);
    odt_chk(t0 + b * TCK + TCK / 8, base_dq, base_dqs, id * 10 + 4);
  endtask

  task automatic odt_sched_write(input longint t0);
    odt_win(t0, P_WL + odt_on_wr, P_WL + 8 + odt_off_wr, 1, 2, 1, 1, 1);
  endtask
  task automatic odt_sched_read(input longint t0);
    // data: the DRAM drives from RL - 1 to RL + BL/2; strobe from RL - 1 - tRPRE (1 tCK) to RL + BL/2 (0.5 tCK postamble)
    odt_win(t0, P_RL - 1, P_RL + 8, 1, 5, -1, -1, 2);
    odt_chk(t0 + (P_RL - 2) * TCK - TCK / 8, -1, 1, 21);
    odt_chk(t0 + (P_RL - 2) * TCK + TCK / 8, -1, 5, 22);
    odt_chk(t0 + (P_RL + 8) * TCK - TCK / 8, -1, 5, 23);
    odt_chk(t0 + (P_RL + 8) * TCK + TCK / 8, -1, 1, 24);
  endtask

  task automatic t_odt();
    longint t0;
    int nb;
    nb = 4 % NB;
    quiesce(); close_all(); idle(T_tRP + 2);
    ref_if_due();
    chk(odt_i == 6'd0, "ODT outputs are off before RTT_PARK is programmed (Table 9)");
    mpc(8'h5b); idle(T_tMPC_Delay + 4);     // RTT_PARK = 80 ohm (MPC 0101 1xxx)
    mpc(8'h53); idle(T_tMPC_Delay + 4);     // DQS_RTT_PARK = 80 ohm (MPC 0101 0xxx)
    chk(odt_i == {3'd1, 3'd1}, "RTT_PARK and DQS_RTT_PARK on");
    odt_en = 1;
    odt_on_wr = -1; odt_off_wr = 0;         // MR37 default
    open_blk(nb);
    blk_write(nb, 16, 0, 0, 0, -1);
    blk_read(nb, 16, 0);
    close_blk(nb);
    // MR37 on +1 (110) / off +1 (100)
    mrw(37, 8'b100_110); idle(T_tMRD + 4);
    odt_on_wr = 1; odt_off_wr = 1;
    open_blk(nb);
    blk_write(nb, 16, 0, 0, 0, -1);
    close_blk(nb);
    if (neg == 39 && !neg_fired) begin
      // an offset pair with ODTLoff < ODTLon (on +1, off 0): Table 386
      mrw(37, 8'b101_110); idle(T_tMRD + 4);
      neg_fired = 1; $display("DDR5 NEG-FIRED: rule id 39 at cycle %0d", cyc);
    end
    mrw(37, 8'b101_100); idle(T_tMRD + 4);
    odt_on_wr = -1; odt_off_wr = 0;
    odt_en = 0;
    if (nt_en) begin
      // non-target commands (CS_n low in the second cycle only): RTT_NOM_WR / RTT_NOM_RD windows with the default NT offsets (-1 / 0)
      cycle(0, f_col1(0, 0, 0, 0)); t0 = edge_t; cycle(1, F_NOP);
      odt_win(t0, P_WL - 1, P_WL + 8, 1, 3, 1, 1, 3);
      idle(P_WL + 24);
      cycle(0, f_col1(1, 0, 0, 0)); t0 = edge_t; cycle(1, F_NOP);
      odt_win(t0, P_RL - 1, P_RL + 8, 1, 4, 1, 1, 4);
      idle(P_RL + 24);
    end
    // self refresh turns the termination off
    do_sr();
    mpc(8'h58); idle(T_tMPC_Delay + 4);     // RTT_PARK off again
    mpc(8'h50); idle(T_tMPC_Delay + 4);
    chk(odt_i == 6'd0, "ODT outputs off after RTT_PARK / DQS_RTT_PARK are set to RTT_OFF");
  endtask

  // ---------------------------------------------------------------- the program
  int grp [0:5];
  int grp_rs [0:5];
  int grp_blk [0:5];
  int grp_rd [0:5];

  initial begin
    int ng, nb, g, mi, t, cnt_pd, cnt_sr, sd, sv;
    sd = SEED;
    if ($value$plusargs("SEED=%d", sv)) sd = sv;    // +SEED=<n> replaces the SEED parameter (the default stimulus is unchanged without it)
    sd = sd + SEED_ADD;
    rng = 64'h9e3779b97f4a7c15 ^ (64'(sd) * 64'hd1342543de82ef95);
    sync_req = 0;
    done = 0; reset_n = 0; cs_n = (MODSYNC != 0) ? 1'b1 : 1'b0; ca = 0; dq_oe = 0; dqs_oe = 0; dm_oe = 0; dqs_o = 0; dq_o = 0; dm_o = 16'hffff;
    n_reads = 0; n_writes = 0; n_refs = 0; n_tests = 0; n_checks = 0; n_fail = 0; n_det_exp = 0; n_pd = 0; n_sr = 0;
    #1;
    for (int i = 0; i < NB; i++) begin b_open[i] = 0; b_rs[i] = 0; b_act[i] = NINF; b_pre[i] = NINF; b_rd[i] = NINF; b_wend[i] = NINF; end
    for (int i = 0; i < P_BGS; i++) last_act_bg[i] = NINF;
    for (int i = 0; i < MEMN; i++) mv[i] = 0;
    // ---- power up (Table 11; waits shortened by INIT_DIV = 1000 in the shell)
    if (MODSYNC != 0) begin
      // module testbench: DRST_n, the RCD programming and the DRAM reset exit belong to it
      reset_n = 1;
      @(posedge ck); #(TCK * 3 / 4);
      sync(1);
      idle(T_tINIT5 + T_tXPR + 30);
    end else begin
      #(600000);                       // RESET_n low >= tINIT1 (200 ns at INIT_DIV 1000)
      reset_n = 1;
      #(5000000);                      // CS_n low >= tINIT3 (4 us)
      cs_n = 1;
      @(posedge ck); #(TCK * 3 / 4);
      idle(T_tINIT5 + T_tXPR + 30);
    end
    // ---- initialization (3.3.1): DLL reset, ZQ calibration, CL / WR / tRTP / tCCD_L, single-cycle CS_n, 1N
    mpc(MPC_DLL_RESET); idle(T_tMPC_Delay + 4);
    mpc(MPC_ZQ_START); idle(T_tZQCAL + 4);
    mpc(MPC_ZQ_LATCH); idle(T_tZQLAT + 4);
    mrw(0, P_MR0); idle(T_tMRD + 4);
    mrw(6, P_MR6); idle(T_tMRD + 4);
    mrw(13, P_MR13); idle(T_tMRD + 4);
    if (fgr != 0) begin mrw(4, 8'h11); idle(T_tMRD + 4); end
    // ECS mode bits are programmed at initialization and not changed after the first (automatic) ECS operation (4.36.1)
    if (testmask & 32'h1000) begin mrw(14, 8'ha0); idle(T_tMRD + 4); mrw(15, 8'h00); idle(T_tMRD + 4); end
    mrw(2, 8'h10); idle(T_tMRD + 4); cs_single = 1;
    mpc(MPC_SET_1N); m2n = 0; idle(T_tMPC_Delay + 4);
    if (MODSYNC != 0) sync(2);
    // the DLL needs tDLLK after the reset before any read
    idle(P_TDLLK);
    next_ref = cyc + 200;
    // ---- random traffic
    t = 0; cnt_pd = 0; cnt_sr = 0;
    while (t < ntxn) begin
      if (cyc >= next_ref && ntxn > 0) do_refresh();
      if (pd_every != 0 && cnt_pd >= pd_every) begin do_pd(); cnt_pd = 0; end
      if (sr_every != 0 && cnt_sr >= sr_every) begin do_sr(); cnt_sr = 0; end
      ng = 1 + rnd(6);
      if (ng > ntxn - t) ng = ntxn - t;
      if (ng <= 0) break;
      for (g = 0; g < ng; g++) begin
        bit uniq;
        do begin
          nb = rnd(NB);
          if (rnd(100) < 30 && g > 0) nb = grp[g - 1] ^ 1;   // a neighbouring bank: the same bank group half of the time
          uniq = 1;
          for (int j = 0; j < g; j++) if (grp[j] == nb) uniq = 0;
        end while (!uniq);
        grp[g] = nb; grp_rs[g] = rnd(NROW); grp_blk[g] = rnd(NBLK);
        grp_rd[g] = (rnd(100) < 50);
        if (grp_rd[g] && nwl > 0 && rnd(100) < 75) begin
          bit dup;
          mi = wlist[rnd(nwl > 256 ? 256 : nwl)];
          dup = 0;
          for (int j = 0; j < g; j++) if (grp[j] == mi / (NROW * NBLK)) dup = 1;
          if (!dup) begin
            grp[g] = mi / (NROW * NBLK); grp_rs[g] = (mi / NBLK) % NROW; grp_blk[g] = mi % NBLK;
          end
        end
      end
      // phase A: precharge / activate
      for (g = 0; g < ng; g++) begin
        nb = grp[g];
        if (b_open[nb] != 0 && !(b_open[nb] == row_of(grp_rs[g]) + 1)) begin
          do_pre(nb);
        end
        if (b_open[nb] == 0) do_act(nb, grp_rs[g]);
      end
      // phase B: column commands
      for (g = 0; g < ng; g++) do_col(grp_rd[g], grp[g], grp_blk[g]);
      t += ng; cnt_pd += ng; cnt_sr += ng;
    end
    quiesce();
    idle(40);
    close_all();
    idle(T_tRP + 4);
    // ---- directed tests
    if (neg == 0 || testmask != 0) begin
      if (testmask & 32'h001) begin t_wl(); n_tests++; end
      if (testmask & 32'h002) begin t_catm(); n_tests++; end
      if (testmask & 32'h004) begin t_cstm(); n_tests++; end
      if (testmask & 32'h008) begin t_rdpat(); n_tests++; end
      if (testmask & 32'h010) begin t_rdpre(); n_tests++; end
      if (testmask & 32'h020) begin t_crc(); n_tests++; end
      if (testmask & 32'h040 && P_DQ_BITS != 4) begin t_dm(); n_tests++; end
      if (testmask & 32'h080) begin t_bc8(); n_tests++; end
      if (testmask & 32'h100 && P_DQ_BITS == 4) begin t_bl32(); n_tests++; end
      if (testmask & 32'h200) begin t_zq(); n_tests++; end
      if (testmask & 32'h4000) begin t_odt(); n_tests++; end
      if (testmask & 32'h800) begin t_rfm(); n_tests++; end
      if (testmask & 32'h1000) begin t_ecs(); n_tests++; end
      if (testmask & 32'h2000) begin t_ppr(); n_tests++; end
      if (testmask & 32'h400) begin t_mpsm(); n_tests++; end
    end
    quiesce();
    idle(60);
    if (neg != 0 && !neg_fired) begin n_fail++; $display("DDR5 NEG-NOT-FIRED: rule id %0d never became the binding limit", neg); end
    done = 1;
  end

  int wd = 0;
  always @(posedge ck) begin
    wd++;
    if (wd > MAXCYC && !done) begin $display("DDR5: FAIL timeout after %0d cycles", wd); n_fail++; done = 1; end
  end
endmodule
