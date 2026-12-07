// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Reference DDR (DDR1) controller for the E2E-DDR1 gate (docs/design/ddr1.md), written from JESD79F: one rank, one component. It does the
// initialization (CKE, PRECHARGE ALL, EMRS DLL enable, MRS DLL reset, 200 clocks, PRECHARGE ALL, 2 AUTO REFRESH, MRS), then random traffic
// (BL2 / BL4 / BL8, sequential or interleaved start columns, DM, auto precharge, CL 2 / 2.5 / 3, read bursts truncated by a following READ or by a
// BURST TERMINATE) with a scoreboard, periodic refresh, precharge / active power down (CKE low) and self refresh. With +NEG=<n> it finishes with one
// deliberate one-step violation of exactly one rule (see the `neg_run` cases); the device must name exactly that rule.
//
// Timing model: one "slot" is one CK rising edge. A command is set up in slot k, launched on the following CK falling edge and sampled by the device
// at the rising edge k+1 (tIS = tIH = tCK/2). `cyc` counts rising edges. Write DQS is driven low from the command edge (tWPRES = 0), its first
// rising edge one clock after the command (tDQSS = 1 tCK nominal, `dqss_ps` shifts it), DQ a quarter clock ahead of each DQS edge; read data is
// captured on the device's DQS delayed a quarter clock.
`timescale 1ps/1ps
module ddr1_ref_ctrl #(
  parameter int NTXN = 2000,
  parameter int SEED = 1,
  parameter int PD_EVERY = 0,
  parameter int SR_EVERY = 0,
  parameter int NEG = 0,
  parameter int CLK_PS = 2000000,
  parameter int TRACE = 0,
  parameter int MAXCYC = 60000000
) (
  input  logic        ck,
  output logic        cke,
  output logic        cs_n,
  output logic        ras_n,
  output logic        cas_n,
  output logic        we_n,
  output logic [15:0] a,
  output logic [2:0]  ba,
  inout  wire  [15:0] dq,
  inout  wire  [1:0]  dqs,
  output wire  [1:0]  dm,
  output logic        done,
  output int          n_reads, n_beats, n_writes, n_refs, n_pd, n_sr, n_mism, n_ap, n_hit, n_miss, n_trunc, n_checks, n_fail, n_il
);
`include "ddr1_params.svh"
  localparam int TCK = P_TCK_PS;
  localparam int NL = (P_DQ_BITS == 16) ? 2 : 1;           // strobe lanes
  localparam int LW = (P_DQ_BITS == 4) ? 4 : 8;            // DQ bits per lane
  localparam int T0 = TCK - TCK / 2;                        // time of the first rising edge of `ck`
  localparam int NROW = 4;
  localparam int NGRP = 16;
  localparam int NB = P_BANKS;
  localparam int HB = P_BL / 2;
  localparam int RLC = (P_CLX2 + 1) / 2;                    // read latency in whole clocks (rounded up)

  // ------------------------------------------------------------------ pins
  int cyc = 0;
  logic n_cke = 0, n_cs = 1, n_ras = 1, n_cas = 1, n_we = 1;
  logic [15:0] n_a = 0;
  logic [2:0] n_ba = 0;
  initial begin
    cke = 0; cs_n = 1; ras_n = 1; cas_n = 1; we_n = 1; a = 0; ba = 0; done = 0;
    n_reads = 0; n_beats = 0; n_writes = 0; n_refs = 0; n_pd = 0; n_sr = 0; n_mism = 0; n_ap = 0; n_hit = 0; n_miss = 0; n_trunc = 0;
    n_checks = 0; n_fail = 0; n_il = 0;
  end
  always @(negedge ck) begin
    cke <= n_cke; cs_n <= n_cs; ras_n <= n_ras; cas_n <= n_cas; we_n <= n_we; a <= n_a; ba <= n_ba;
  end

  // write data drivers (one strobe per lane)
  logic [15:0] dq_raw = 0;
  logic [1:0]  dm_raw = 0;
  logic [1:0]  dqs_raw = 0;
  logic        dq_oe_raw = 0;
  logic [1:0]  dqs_oe_raw = 0;
  genvar gl, gb;
  generate for (gl = 0; gl < NL; gl++) begin : g_lane
    for (gb = 0; gb < LW; gb++) begin : g_bit
      assign dq[LW*gl + gb] = dq_oe_raw ? dq_raw[LW*gl + gb] : 1'bz;
    end
    assign dqs[gl] = dqs_oe_raw[gl] ? dqs_raw[gl] : 1'bz;
  end endgenerate
  generate for (gl = NL; gl < 2; gl++) begin : g_idle
    assign dqs[gl] = 1'bz;
  end endgenerate
  generate for (gb = P_DQ_BITS; gb < 16; gb++) begin : g_unused
    assign dq[gb] = 1'bz;
  end endgenerate
  assign dm = dm_raw;

  // ------------------------------------------------------------------ read capture (DQS delayed a quarter clock samples DQ)
  bit cap_en = 0;
  logic [LW-1:0] cap_q [0:1][0:15];
  int cap_n [0:1];
  bit cap_rise [0:1];
  initial begin cap_n[0] = 0; cap_n[1] = 0; cap_rise[0] = 0; cap_rise[1] = 0; end
  generate for (gl = 0; gl < NL; gl++) begin : g_cap
    always @(dqs[gl]) begin
      if (cap_en && (dqs[gl] === 1'b1 || dqs[gl] === 1'b0)) begin
        if (dqs[gl] === 1'b1) cap_rise[gl] = 1;
        if (cap_rise[gl]) begin
          #(TCK / 4);
          if (cap_n[gl] < 16) begin cap_q[gl][cap_n[gl]] = dq[LW*gl +: LW]; cap_n[gl] = cap_n[gl] + 1; end
        end
      end
    end
  end endgenerate
  task automatic cap_start();
    for (int l = 0; l < 2; l++) begin cap_n[l] = 0; cap_rise[l] = 0; end
    cap_en = 1;
  endtask

  // ------------------------------------------------------------------ state
  longint seed_s;
  function automatic longint xs(input longint s);
    longint x;
    x = s;
    x = x ^ (x << 13);
    x = x ^ (x >>> 7);
    x = x ^ (x << 17);
    return x;
  endfunction
  function automatic int rnd(input int n);
    seed_s = xs(seed_s);
    return int'((seed_s >>> 8) & 64'h7fffffff) % n;
  endfunction

  int neg = NEG;
  int ntxn = NTXN;
  int refpd = 0;
  int ovr = -1;                         // one-shot override of the next command's edge (negative runs)
  int act_t [0:3], pre_end [0:3], wr_end_t [0:3];
  int open_row [0:3];
  int last_act, last_rd, last_wr, wr_dend, ref_end, mrs_t, pdx_t, srx_t, dllrst_t, last_cmd;
  int refi_cyc, next_ref, last_ref_cyc;
  logic [16:0] sb [0:NROW*4*NGRP*8-1];        // {valid, data}: {bank(2), rowsel(2), group(4), column(3)}
  int rowval [0:NROW-1];
  logic [15:0] wd [0:7];
  logic [1:0] wdm_l [0:7];
  int dqss_ps, pre_late_ps, post_ps, lead_ps, hold_ps, fall_ps;   // write strobe / data knobs (ps), one-shot overridden by the negative runs

  task automatic say(input string s);
    if (TRACE != 0) $display("DDR1 CTRL [%0d] %s", cyc, s);
  endtask
  task automatic chk(input bit ok, input string what);
    n_checks = n_checks + 1;
    if (!ok) begin
      n_fail = n_fail + 1;
      if (n_fail <= 40) $display("DDR1 CTRL FAIL [cyc %0d t=%0t]: %s", cyc, $time, what);
    end
  endtask

  // ------------------------------------------------------------------ slots and commands
  task automatic pins_des();
    n_cs = 1; n_ras = 1; n_cas = 1; n_we = 1; n_a = 0; n_ba = 0;
  endtask
  task automatic slot();
    @(posedge ck);
    cyc = ($time - T0) / TCK + 1;
    if (cyc > MAXCYC) begin $display("DDR1: FAIL (timeout at cycle %0d)", cyc); $finish; end
  endtask
  task automatic idle(input int n);
    repeat (n) begin pins_des(); slot(); end
  endtask
  // idle until the next command slot is edge `e` (an edge in the past: now)
  task automatic wait_edge(input int e);
    while (cyc + 1 < e) begin pins_des(); slot(); end
  endtask
  // the edge a command is issued at: `want`, or the one-shot override of a negative run
  function automatic int edge_of(input int want);
    int e;
    e = (ovr >= 0) ? ovr : want;
    ovr = -1;
    return e;
  endfunction
  function automatic int mx(input int x, input int y);
    return (x > y) ? x : y;
  endfunction
  // emit the command held in n_*: CS_n low in this slot; returns the sampling edge
  task automatic emit(output int ce);
    n_cs = 0;
    slot();
    ce = cyc;
    last_cmd = cyc;
  endtask
  function automatic int all_pre_end();
    int e;
    e = 0;
    for (int b = 0; b < NB; b++) e = mx(e, pre_end[b]);
    return e;
  endfunction
  // the earliest edge after any power-down / self-refresh exit, mode register set and refresh
  function automatic int gen_gate();
    return mx(mx(mrs_t + P_TMRD, ref_end), mx(pdx_t + P_TXP, srx_t + P_TXSNR));
  endfunction
  // the cycle the data output of the last read has completed (whole clocks)
  function automatic int rd_done();
    return last_rd + (P_CLX2 + P_BL + 1) / 2;
  endfunction

  task automatic c_mrs(input int n, input logic [15:0] op);
    int ce, e;
    e = edge_of(mx(mx(mrs_t + P_TMRD, all_pre_end()), mx(gen_gate(), dllrst_t + P_TDLLK)));
    wait_edge(e);
    n_ras = 0; n_cas = 0; n_we = 0; n_ba = n[2:0]; n_a = op;
    emit(ce);
    mrs_t = ce;
    if (n == 0 && op[8]) dllrst_t = ce;
  endtask
  task automatic c_act(input int b, input int row);
    int ce, e;
    e = edge_of(mx(mx(pre_end[b], act_t[b] + P_TRC), mx(last_act + P_TRRD, gen_gate())));
    wait_edge(e);
    n_ras = 0; n_cas = 1; n_we = 1; n_ba = b[2:0]; n_a = rowval[row] & 16'hffff;
    emit(ce);
    act_t[b] = ce; last_act = ce; open_row[b] = row;
  endtask
  task automatic c_pre(input int b);
    int ce, e;
    e = edge_of(mx(mx(act_t[b] + P_TRAS, wr_end_t[b] + P_TWRN), gen_gate()));
    wait_edge(e);
    n_ras = 0; n_cas = 1; n_we = 0; n_ba = b[2:0]; n_a = 0;
    emit(ce);
    pre_end[b] = ce + P_TRP; open_row[b] = -1;
  endtask
  task automatic c_prea();
    int ce, e;
    e = 0;
    for (int b = 0; b < NB; b++) if (open_row[b] >= 0) e = mx(e, mx(act_t[b] + P_TRAS, wr_end_t[b] + P_TWRN));
    e = edge_of(mx(e, mx(gen_gate(), mx(rd_done() - P_BL / 2 + 1, dllrst_t + P_TDLLK))));
    wait_edge(e);
    n_ras = 0; n_cas = 1; n_we = 0; n_ba = 0; n_a = 16'h0400;
    emit(ce);
    for (int b = 0; b < NB; b++) begin pre_end[b] = mx(pre_end[b], ce + P_TRP); open_row[b] = -1; end
  endtask
  task automatic c_ref();
    int ce, e;
    e = mx(all_pre_end(), gen_gate());
    for (int b = 0; b < NB; b++) e = mx(e, act_t[b] + P_TRC);
    e = edge_of(mx(e, dllrst_t + P_TDLLK));
    wait_edge(e);
    n_ras = 0; n_cas = 0; n_we = 1; n_ba = 0; n_a = 0;
    emit(ce);
    ref_end = ce + P_TRFC; n_refs = n_refs + 1; last_ref_cyc = ce;
  endtask
  task automatic c_bst(output int ce);
    int e;
    e = edge_of(last_rd + 1);
    wait_edge(e);
    n_ras = 1; n_cas = 1; n_we = 0; n_ba = 0; n_a = 0;
    emit(ce);
  endtask
  // order of the beats of a burst (Table 3): column offset of beat i for the start column `start`
  function automatic int order_of(input int start, input int i);
    if (P_BL == 2) return (start & 6) | ((start & 1) ^ i);
    if (P_BL == 4) return (start & 4) | ((P_INTERLEAVE != 0) ? ((start & 3) ^ i) : ((start + i) & 3));
    return (P_INTERLEAVE != 0) ? (start ^ i) : ((start + i) & 7);
  endfunction
  // column command; returns the sampling edge. is_wr: WR, else RD. col: column; ap: auto precharge
  task automatic c_col(input bit is_wr, input int b, input int col, input bit ap, output int ce);
    int e;
    e = act_t[b] + P_TRCD;
    e = mx(e, mx(gen_gate(), dllrst_t + P_TDLLK));
    if (is_wr) e = mx(e, rd_done());
    else begin
      e = mx(e, last_wr + 1 + HB + P_TWTR);
      e = mx(e, srx_t + P_TXSRD);
    end
    e = edge_of(e);
    wait_edge(e);
    n_ras = 1; n_cas = 0; n_we = !is_wr; n_ba = b[2:0];
    n_a = col[9:0];
    n_a[10] = ap;
    n_a[11] = col[10];
    n_a[12] = col[11];
    emit(ce);
    if (is_wr) begin
      launch_write(P_BL);
      last_wr = ce; wr_dend = ce + 1 + HB;
      wr_end_t[b] = wr_dend;
    end else begin
      last_rd = ce;
    end
    if (ap) begin
      if (is_wr) pre_end[b] = mx(wr_dend + P_TWRN, act_t[b] + P_TRAS) + P_TRP;
      else pre_end[b] = mx(ce + HB, act_t[b] + P_TRAS) + P_TRP;
      open_row[b] = -1;
      n_ap = n_ap + 1;
    end
  endtask

  // power down / self refresh entry and exit
  task automatic c_pde(output int ce);
    int e;
    e = mx(mx(rd_done() + 1, wr_dend + 1), mrs_t + P_TMRD);
    e = edge_of(mx(e, mx(srx_t + P_TXSNR, last_cmd + 1)));
    wait_edge(e);
    pins_des();
    n_cke = 0;
    emit(ce);
    n_cs = 1;
    n_pd = n_pd + 1;
  endtask
  task automatic c_pdx(input int ce_pde, output int ce);
    int e;
    e = edge_of(ce_pde + 2);
    wait_edge(e);
    pins_des();
    n_cke = 1;
    slot();
    ce = cyc;
    pdx_t = ce;
  endtask
  task automatic c_sre(output int ce);
    int e;
    e = edge_of(mx(mx(all_pre_end(), gen_gate()), mx(wr_dend + 1, rd_done() + 1)));
    wait_edge(e);
    pins_des();
    n_ras = 0; n_cas = 0; n_we = 1;
    n_cke = 0;
    emit(ce);
    pins_des();
  endtask
  task automatic c_srx(input int ce_sre, output int ce);
    int e;
    e = edge_of(ce_sre + 2);
    wait_edge(e);
    pins_des();
    n_cke = 1;
    slot();
    ce = cyc;
    srx_t = ce;
    n_sr = n_sr + 1;
  endtask

  // ------------------------------------------------------------------ data
  // write data process: DQS low from the command edge (the caller is at the command edge), first rising edge one clock after the command (+ dqss_ps),
  // DQ `lead_ps` ahead of each DQS edge
  task automatic launch_write(input int nb);
    fork
      automatic int fnb = nb;
      begin
        #(pre_late_ps);
        dqs_raw = 0; dqs_oe_raw = {NL{1'b1}} & 2'b11; dm_raw = wdm_l[0];
        #(TCK + dqss_ps - pre_late_ps - lead_ps);
        dq_raw = wd[0]; dm_raw = wdm_l[0]; dq_oe_raw = 1;
        #(lead_ps);
        for (int i = 0; i < fnb; i++) begin
          dqs_raw = {2{(i % 2) == 0}};
          if (i + 1 < fnb) begin
            #(TCK / 2 - lead_ps + ((i % 2 == 0) ? fall_ps : -fall_ps));
            dq_raw = wd[i + 1]; dm_raw = wdm_l[i + 1];
            #(lead_ps);
          end
        end
        #(hold_ps);
        dq_oe_raw = 0;
        if (post_ps > hold_ps) #(post_ps - hold_ps);
        dqs_oe_raw = 0; dqs_raw = 0; dm_raw = 0;
      end
    join_none
  endtask

  function automatic int sb_idx(input int b, input int rs, input int grp, input int col);
    return ((b * NROW + rs) * NGRP + grp) * 8 + col;
  endfunction

  logic [15:0] dmask;
  initial dmask = (P_DQ_BITS == 16) ? 16'hffff : (P_DQ_BITS == 8) ? 16'h00ff : 16'h000f;

  // one write burst starting at column offset `start` of group `grp`; dmbeat >= 0: that beat is masked
  task automatic txn_write(input int b, input int rs, input int grp, input int start, input bit ap, input int dmbeat);
    int ce, col;
    col = grp * 8 + start;
    for (int i = 0; i < 8; i++) begin
      wd[i] = rnd(65536) & dmask;
      wdm_l[i] = 0;
    end
    for (int i = 0; i < P_BL; i++) if (i == dmbeat) wdm_l[i] = 2'b11;
    c_col(1, b, col, ap, ce);
    for (int i = 0; i < P_BL; i++) begin
      if (wdm_l[i] == 0) sb[sb_idx(b, rs, grp, order_of(start, i))] = {1'b1, wd[i]};
    end
    n_writes = n_writes + 1;
    wait_edge(ce + 1 + HB + 4);
  endtask

  // compare the captured beats cap_q[.][first .. first + n - 1] with the scoreboard of burst `start` of the group
  task automatic check_beats(input int b, input int rs, input int grp, input int start, input int first, input int n, input int from);
    logic [LW-1:0] got;
    bit ok;
    for (int i = 0; i < n; i++) begin
      logic [16:0] e;
      e = sb[sb_idx(b, rs, grp, order_of(start, from + i))];
      if (e[16]) begin
        ok = 1;
        for (int l = 0; l < NL; l++) begin
          got = cap_q[l][first + i];
          if (got !== e[LW*l +: LW]) ok = 0;
        end
        if (!ok) begin
          n_mism = n_mism + 1;
          if (n_mism <= 20) $display("DDR1 CTRL MISMATCH [cyc %0d]: bank %0d rowsel %0d grp %0d start %0d beat %0d want %h got %h/%h", cyc, b, rs, grp, start, from + i, e[15:0], cap_q[0][first + i], (NL > 1) ? cap_q[1][first + i] : 8'h00);
        end
      end
      n_beats = n_beats + 1;
    end
  endtask

  task automatic txn_read(input int b, input int rs, input int grp, input int start, input bit ap);
    int ce, col;
    col = grp * 8 + start;
    cap_start();
    c_col(0, b, col, ap, ce);
    wait_edge(ce + RLC + HB + 4);
    cap_en = 0;
    for (int l = 0; l < NL; l++) chk(cap_n[l] == P_BL, $sformatf("read of %0d beats captured %0d beats on lane %0d", P_BL, cap_n[l], l));
    check_beats(b, rs, grp, start, 0, P_BL, 0);
    n_reads = n_reads + 1;
    if (P_INTERLEAVE != 0) n_il = n_il + 1;
  endtask

  // two reads of the same row: the second READ (or a BURST TERMINATE) X clocks after the first truncates it to X data pairs (2 X beats)
  task automatic txn_read_trunc(input int b, input int rs, input int grp, input int s1, input int s2, input int x, input bit use_bst);
    int ce, ce2, nb;
    cap_start();
    c_col(0, b, grp * 8 + s1, 0, ce);
    ovr = ce + x;
    if (use_bst) begin
      c_bst(ce2);
      nb = 2 * x;
    end else begin
      c_col(0, b, grp * 8 + s2, 0, ce2);
      nb = 2 * x + P_BL;
    end
    wait_edge(ce2 + RLC + HB + 4);
    cap_en = 0;
    for (int l = 0; l < NL; l++) chk(cap_n[l] == nb, $sformatf("truncated read (X = %0d, bst %0d) captured %0d beats on lane %0d, want %0d", x, use_bst, cap_n[l], l, nb));
    check_beats(b, rs, grp, s1, 0, 2 * x, 0);
    if (!use_bst) check_beats(b, rs, grp, s2, 2 * x, P_BL, 0);
    n_reads = n_reads + 1;
    n_trunc = n_trunc + 1;
  endtask

  // ------------------------------------------------------------------ initialization
  task automatic init_device();
    int c0;
    n_cke = 0;
    for (int b = 0; b < 4; b++) begin act_t[b] = -1000; pre_end[b] = -1000; wr_end_t[b] = -1000; open_row[b] = -1; end
    last_act = -1000; last_rd = -1000; last_wr = -1000; wr_dend = -1000; ref_end = 0; mrs_t = -1000; pdx_t = -1000; srx_t = -1000; dllrst_t = -1000;
    last_cmd = 0; last_ref_cyc = 0;
    // stable clock (and 200 us) before NOP and CKE high
    repeat (CLK_PS / TCK + 6) begin pins_des(); slot(); end
    n_cke = 1;
    pins_des(); slot();
    c0 = cyc;
    wait_edge(c0 + 2);
    c_prea();
    c_mrs(1, P_EMR);
    c_mrs(0, P_MR_RST);
    wait_edge(dllrst_t + P_TDLLK);
    c_prea();
    c_ref();
    c_ref();
    c_mrs(0, P_MR);
    wait_edge(mrs_t + P_TMRD);
    say("initialized");
  endtask

  // ------------------------------------------------------------------ refresh, power down, self refresh
  task automatic do_refresh();
    c_prea();
    c_ref();
    next_ref = next_ref + refi_cyc;
  endtask

  task automatic do_power_down(input bit active);
    int ce, ce2;
    c_prea();
    if (active) c_act(rnd(NB), rnd(NROW));
    c_pde(ce);
    repeat (2 + rnd(40)) begin pins_des(); slot(); end
    c_pdx(ce, ce2);
    wait_edge(ce2 + P_TXP + 1);
  endtask

  task automatic do_self_refresh();
    int ce, ce2;
    c_prea();
    c_sre(ce);
    repeat (2 + 20 + rnd(60)) begin pins_des(); slot(); end
    c_srx(ce, ce2);
    wait_edge(ce2 + P_TXSNR);
    // exit housekeeping: the recommended extra AUTO REFRESH, then the 200 clocks before any read
    c_ref();
    wait_edge(srx_t + P_TXSRD);
    next_ref = cyc + 1 + refi_cyc;
  endtask

  // ------------------------------------------------------------------ negative runs (+NEG=n): one deliberate one-step violation each
  task automatic neg_run(input int n);
    int ce, ce2;
    c_prea();
    wait_edge(cyc + 1 + P_TRP + 2);
    // all constraints of the neighbouring rules hold: only the rule under test is one step short
    case (n)
      1: begin c_act(0, 0); ovr = act_t[0] + P_TRCD - 1; c_col(0, 0, 0, 0, ce); end
      2: begin c_act(0, 0); ovr = act_t[0] + P_TRAS + 3; c_pre(0); ovr = pre_end[0] - 1; c_act(0, 1); end
      3: begin c_act(0, 0); ovr = act_t[0] + P_TRAS - 1; c_pre(0); end
      4: begin c_act(0, 0); ovr = last_act + P_TRRD - 1; c_act(1, 0); end
      5: begin
           c_act(0, 0); wait_edge(act_t[0] + P_TRCD);
           for (int i = 0; i < 8; i++) begin wd[i] = i; wdm_l[i] = 0; end
           c_col(1, 0, 0, 0, ce);
           ovr = last_wr + 1 + HB + P_TWTR - 1; c_col(0, 0, 0, 0, ce2);
         end
      6: begin
           c_act(0, 0); wait_edge(act_t[0] + P_TRCD);
           for (int i = 0; i < 8; i++) begin wd[i] = i; wdm_l[i] = 0; end
           c_col(1, 0, 0, 0, ce);
           ovr = wr_dend + P_TWRN - 1; c_pre(0);
         end
      7: begin c_ref(); ovr = ref_end - 1; c_act(0, 0); end
      8: begin c_mrs(1, P_EMR); ovr = mrs_t + P_TMRD - 1; c_mrs(1, P_EMR); end
      9: begin c_sre(ce); repeat (4) begin pins_des(); slot(); end c_srx(ce, ce2); ovr = srx_t + P_TXSNR - 1; c_act(0, 0); end
      10: begin
            c_act(0, 0); wait_edge(act_t[0] + P_TRCD);
            for (int i = 0; i < 8; i++) begin wd[i] = i; wdm_l[i] = 0; end
            c_col(1, 0, 0, 1, ce);
            ovr = wr_dend + P_TWRN + P_TRP - 1; c_act(0, 1);
          end
      11: begin c_act(0, 0); ovr = act_t[0] + P_TRCD - 1; c_col(0, 0, 0, 1, ce); end
      12: begin
            c_mrs(0, P_MR_RST);
            ovr = dllrst_t + P_TDLLK - 1; c_act(0, 0);
          end
      13: begin c_bst(ce); end
      14: begin
            // the next REF one clock after 9 x tREFI since the last one
            wait_edge(last_ref_cyc + 9 * (P_TREFI_PS / TCK) + 1);
            c_ref();
          end
      15: begin c_act(0, 0); ovr = act_t[0] + 4; c_sre(ce); repeat (4) begin pins_des(); slot(); end
            c_srx(ce, ce2); wait_edge(ce2 + P_TXSNR); c_prea(); end
      16: begin
            c_act(0, 0); wait_edge(act_t[0] + P_TRCD);
            cap_start(); c_col(0, 0, 0, 0, ce);
            ovr = rd_done() - 1; c_pde(ce2); repeat (4) begin pins_des(); slot(); end
            c_pdx(ce2, ce);
            wait_edge(cyc + RLC + 8); cap_en = 0;
          end
      17: begin c_mrs(1, 16'h0004); end
      18: begin dqss_ps = P_TDQSS_MAX_PS - TCK + 1; run_write_neg(); end
      19: begin pre_late_ps = 1; run_write_neg(); end
      20: begin post_ps = P_TWPST_MIN_PS - 1; hold_ps = TCK / 4; run_write_neg(); end
      21: begin lead_ps = P_TDS_PS - 1; hold_ps = TCK / 2; run_write_neg(); end
      22: begin lead_ps = TCK / 2 - P_TDH_PS + 1; hold_ps = P_TDH_PS - 1; run_write_neg(); end
      23: begin
            c_ref();
            c_act(0, 0);
            wait_edge(act_t[0] + (P_TRAS_MAX_PS + TCK - 1) / TCK + 1);
            c_pre(0);
            c_ref();
          end
      default: say("unknown NEG");
    endcase
    idle(P_TRC + 20);
  endtask

  // a single write burst with the write-strobe knobs set by the caller
  task automatic run_write_neg();
    int ce;
    c_act(0, 0); wait_edge(act_t[0] + P_TRCD);
    for (int i = 0; i < 8; i++) begin wd[i] = i; wdm_l[i] = 0; end
    c_col(1, 0, 0, 0, ce);
    wait_edge(ce + 1 + HB + 8);
  endtask

  // ------------------------------------------------------------------ main
  int nt, rs, b, grp, st, st2, kx;
  bit ap;
  initial begin
    int v, sd;
    sd = SEED;
    if ($value$plusargs("SEED=%d", v)) sd = v;      // +SEED=<n> replaces the SEED parameter (the default stimulus is unchanged without it)
    seed_s = 64'h9E3779B97F4A7C15 ^ (sd * 64'h1000193);
    if ($value$plusargs("NEG=%d", v)) neg = v;
    if ($value$plusargs("NTXN=%d", v)) ntxn = v;
    if ($value$plusargs("REFPD=%d", v)) refpd = v;
    for (int i = 0; i < NROW * 4 * NGRP * 8; i++) sb[i] = 17'd0;
    rowval[0] = 16'h0000; rowval[1] = 16'h0155; rowval[2] = 16'h02aa; rowval[3] = 16'h07ff;
    dqss_ps = 0; pre_late_ps = 0; post_ps = TCK / 2; lead_ps = TCK / 4; hold_ps = TCK / 4; fall_ps = 0;
    refi_cyc = P_TREFI_PS / TCK - P_TRFC - 8;
    cyc = 0;
    init_device();
    next_ref = cyc + refi_cyc;
    for (nt = 0; nt < ntxn; nt++) begin
      if (cyc + 1 >= next_ref) begin
        do_refresh();
        // +REFPD=1 / 2: power down / self refresh straight after a refresh
        if (refpd == 1) do_power_down(rnd(2));
        if (refpd == 2) do_self_refresh();
      end
      if (PD_EVERY != 0 && nt % PD_EVERY == PD_EVERY - 1) do_power_down(rnd(2));
      if (SR_EVERY != 0 && nt % SR_EVERY == SR_EVERY - 1) do_self_refresh();
      b = rnd(NB); rs = rnd(NROW); grp = rnd(NGRP);
      ap = (rnd(4) == 0);
      if (open_row[b] == rs) n_hit = n_hit + 1;
      else begin
        n_miss = n_miss + 1;
        if (open_row[b] >= 0) c_pre(b);
        c_act(b, rs);
      end
      st = rnd(8);
      if (rnd(2) == 0) txn_write(b, rs, grp, st, ap, (rnd(8) == 0) ? rnd(P_BL) : -1);
      else if (HB > 1 && rnd(4) == 0) begin
        kx = 1 + rnd(HB - 1);
        st2 = rnd(8);
        txn_read_trunc(b, rs, grp, st, st2, kx, rnd(2) == 0);
      end else txn_read(b, rs, grp, st, ap);
    end
    c_prea();
    wait_edge(cyc + 1 + P_TRP);
    say("traffic done");
    if (neg != 0) neg_run(neg);
    idle(20);
    done = 1;
    chk(n_mism == 0, "scoreboard mismatches");
    if (n_fail == 0 && n_mism == 0)
      $display("DDR1: PASS (%0d reads (%0d beats) checked, %0d writes, %0d refreshes, %0d power-downs, %0d self refreshes, %0d truncated reads, %0d auto precharges, %0d interleaved reads, %0d checks)",
               n_reads, n_beats, n_writes, n_refs, n_pd, n_sr, n_trunc, n_ap, n_il, n_checks);
    else
      $display("DDR1: FAIL (%0d mismatches, %0d failed checks)", n_mism, n_fail);
    #(10 * TCK);
    $finish;
  end
endmodule
