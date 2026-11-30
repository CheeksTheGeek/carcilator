// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// DDR5 reference controller / pin-level BFM for the E2E-DDR5 gate (docs/design/ddr5.md): one rank, one component, 1N command timing after
// initialization (2N until MPC "set 1N"). Phases:
//   1. power-up (RESET_n, CS_n low, tINIT waits shortened by the shell's INIT_DIV), DLL reset, ZQ calibration, MR0/MR6/MR13/MR2, 1N;
//   2. random traffic: groups of 1..6 transactions (ACTs of the group are issued back to back, then the column commands), page hits
//      and misses, reads checked against a scoreboard, REFab (or FGR REFab / REFsb) every tREFI, power-down and self refresh every
//      PD_EVERY / SR_EVERY transactions;
//   3. directed tests (+TESTMASK): write leveling, CA training, CS training, read training pattern, read preamble training, write CRC
//      with injected errors, DM, BC8, BL32 (x4), manual ZQ.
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
  parameter int MAXCYC = 40000000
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
  output logic done,
  output int n_reads, n_writes, n_refs, n_tests, n_checks, n_fail, n_det_exp, n_pd, n_sr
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
    end else ec(13, ref_cyc + (fgr == 0 ? T_tRFC1 : T_tRFC2));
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

  // ---------------------------------------------------------------- the program
  int grp [0:5];
  int grp_rs [0:5];
  int grp_blk [0:5];
  int grp_rd [0:5];

  initial begin
    int ng, nb, g, mi, t, cnt_pd, cnt_sr, sd, sv;
    sd = SEED;
    if ($value$plusargs("SEED=%d", sv)) sd = sv;    // +SEED=<n> replaces the SEED parameter (the default stimulus is unchanged without it)
    rng = 64'h9e3779b97f4a7c15 ^ (64'(sd) * 64'hd1342543de82ef95);
    done = 0; reset_n = 0; cs_n = 0; ca = 0; dq_oe = 0; dqs_oe = 0; dm_oe = 0; dqs_o = 0; dq_o = 0; dm_o = 16'hffff;
    n_reads = 0; n_writes = 0; n_refs = 0; n_tests = 0; n_checks = 0; n_fail = 0; n_det_exp = 0; n_pd = 0; n_sr = 0;
    #1;
    for (int i = 0; i < NB; i++) begin b_open[i] = 0; b_rs[i] = 0; b_act[i] = NINF; b_pre[i] = NINF; b_rd[i] = NINF; b_wend[i] = NINF; end
    for (int i = 0; i < P_BGS; i++) last_act_bg[i] = NINF;
    for (int i = 0; i < MEMN; i++) mv[i] = 0;
    // ---- power up (Table 11; waits shortened by INIT_DIV = 1000 in the shell)
    #(600000);                       // RESET_n low >= tINIT1 (200 ns at INIT_DIV 1000)
    reset_n = 1;
    #(5000000);                      // CS_n low >= tINIT3 (4 us)
    cs_n = 1;
    @(posedge ck); #(TCK * 3 / 4);
    idle(T_tINIT5 + T_tXPR + 30);
    // ---- initialization (3.3.1): DLL reset, ZQ calibration, CL / WR / tRTP / tCCD_L, single-cycle CS_n, 1N
    mpc(MPC_DLL_RESET); idle(T_tMPC_Delay + 4);
    mpc(MPC_ZQ_START); idle(T_tZQCAL + 4);
    mpc(MPC_ZQ_LATCH); idle(T_tZQLAT + 4);
    mrw(0, P_MR0); idle(T_tMRD + 4);
    mrw(6, P_MR6); idle(T_tMRD + 4);
    mrw(13, P_MR13); idle(T_tMRD + 4);
    if (fgr != 0) begin mrw(4, 8'h11); idle(T_tMRD + 4); end
    mrw(2, 8'h10); idle(T_tMRD + 4); cs_single = 1;
    mpc(MPC_SET_1N); m2n = 0; idle(T_tMPC_Delay + 4);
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
