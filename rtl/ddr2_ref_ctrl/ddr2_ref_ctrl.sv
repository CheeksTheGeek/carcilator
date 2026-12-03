// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Reference DDR2 controller for the E2E-DDR2 gate (docs/design/ddr2.md), written from JESD79-2F: one rank, one component. It does the §3.3.1
// initialization (CKE, PRECHARGE ALL, EMR(2), EMR(3), EMR(1) DLL enable, MRS DLL reset, PRECHARGE ALL, 2 REF, MRS, OCD default / drive(1) /
// drive(0) / exit), then random traffic (BL4 / BL8, sequential or interleaved start columns, DM, auto precharge, additive latency, ODT around
// writes) with a scoreboard, periodic refresh, precharge / active power down (CKE low) and self refresh. With +NEG=<n> it finishes with one
// deliberate one-step violation of exactly one rule (see the `neg_*` cases); the device must name exactly that rule.
//
// Timing model: one "slot" is one CK rising edge. A command is set up in slot k, launched on the following CK falling edge and sampled by the
// device at the rising edge k+1 (tIS = tIH = tCK/2). `cyc` counts rising edges. Write DQS / DQ are driven from the controller's CK
// (tDQSS = 0 at the controller) delayed per byte lane by `wdly[lane]`; read data is captured on the device's DQS delayed a quarter clock.
`timescale 1ps/1ps
module ddr2_ref_ctrl #(
  parameter int NTXN = 2000,
  parameter int SEED = 1,
  parameter int PD_EVERY = 0,
  parameter int SR_EVERY = 0,
  parameter int NEG = 0,
  parameter int CLK_PS = 2000000,
  parameter int PALL_PS = 400000,
  parameter int TRACE = 0,
  parameter int OCD_CAL = 1,
  parameter int MAXCYC = 60000000
) (
  input  logic        ck,
  output logic        cke,
  output logic        cs_n,
  output logic        ras_n,
  output logic        cas_n,
  output logic        we_n,
  output logic        odt,
  output logic [15:0] a,
  output logic [2:0]  ba,
  inout  wire  [15:0] dq,
  inout  wire  [1:0]  dqs,
  inout  wire  [1:0]  dqs_n,
  output wire  [1:0]  dm,
  output logic        done,
  output int          n_reads, n_beats, n_writes, n_refs, n_pd, n_sr, n_mism, n_ap, n_hit, n_miss, n_ocd, n_checks, n_fail, n_il
);
`include "ddr2_params.svh"
  localparam int TCK = P_TCK_PS;
  localparam int NL = (P_DQ_BITS == 16) ? 2 : 1;           // strobe lanes
  localparam int LW = (P_DQ_BITS == 4) ? 4 : 8;            // DQ bits per lane
  localparam int RL = P_CL + P_AL;
  localparam int WL = RL - 1;
  localparam int T0 = TCK - TCK / 2;                        // time of the first rising edge of `ck`
  localparam int NROW = 4;
  localparam int NGRP = 16;
  localparam int NB = P_BANKS;
  localparam int HB = P_BL / 2;

  // ------------------------------------------------------------------ pins
  int cyc = 0;
  logic n_cke = 0, n_cs = 1, n_ras = 1, n_cas = 1, n_we = 1, n_odt = 0;
  logic [15:0] n_a = 0;
  logic [2:0] n_ba = 0;
  initial begin
    cke = 0; cs_n = 1; ras_n = 1; cas_n = 1; we_n = 1; odt = 0; a = 0; ba = 0; done = 0;
    n_reads = 0; n_beats = 0; n_writes = 0; n_refs = 0; n_pd = 0; n_sr = 0; n_mism = 0; n_ap = 0; n_hit = 0; n_miss = 0; n_ocd = 0;
    n_checks = 0; n_fail = 0; n_il = 0;
  end
  always @(negedge ck) begin
    cke <= n_cke; cs_n <= n_cs; ras_n <= n_ras; cas_n <= n_cas; we_n <= n_we; odt <= n_odt; a <= n_a; ba <= n_ba;
  end

  // write data drivers: raw (controller clock) -> per lane delayed -> pins
  logic [15:0] dq_raw = 0, dq_del = 0;
  logic [1:0]  dm_raw = 0, dm_del = 0;
  logic [1:0]  dqs_raw = 0, dqs_del = 0;
  logic        dq_oe_raw = 0;
  logic [1:0]  dq_oe_del = 0, dqs_oe_raw = 0, dqs_oe_del = 0;
  int wdly [0:1];
  initial begin wdly[0] = 0; wdly[1] = 0; end
  genvar gl, gb;
  generate for (gl = 0; gl < NL; gl++) begin : g_lane
    always @(dq_raw[LW*gl +: LW]) dq_del[LW*gl +: LW] <= #(wdly[gl]) dq_raw[LW*gl +: LW];
    always @(dm_raw[gl]) dm_del[gl] <= #(wdly[gl]) dm_raw[gl];
    always @(dqs_raw[gl]) dqs_del[gl] <= #(wdly[gl]) dqs_raw[gl];
    always @(dq_oe_raw) dq_oe_del[gl] <= #(wdly[gl]) dq_oe_raw;
    always @(dqs_oe_raw[gl]) dqs_oe_del[gl] <= #(wdly[gl]) dqs_oe_raw[gl];
    for (gb = 0; gb < LW; gb++) begin : g_bit
      assign dq[LW*gl + gb] = dq_oe_del[gl] ? dq_del[LW*gl + gb] : 1'bz;
    end
    assign dqs[gl] = dqs_oe_del[gl] ? dqs_del[gl] : 1'bz;
    assign dqs_n[gl] = dqs_oe_del[gl] ? ~dqs_del[gl] : 1'bz;
  end endgenerate
  generate for (gl = NL; gl < 2; gl++) begin : g_idle
    assign dqs[gl] = 1'bz;
    assign dqs_n[gl] = 1'bz;
  end endgenerate
  generate for (gb = P_DQ_BITS; gb < 16; gb++) begin : g_unused
    assign dq[gb] = 1'bz;
  end endgenerate
  assign dm = dm_del;

  // ------------------------------------------------------------------ read capture (DQS delayed a quarter clock samples DQ)
  bit cap_en = 0;
  logic [LW-1:0] cap_q [0:1][0:7];
  int cap_n [0:1];
  bit cap_rise [0:1];
  initial begin cap_n[0] = 0; cap_n[1] = 0; cap_rise[0] = 0; cap_rise[1] = 0; end
  generate for (gl = 0; gl < NL; gl++) begin : g_cap
    always @(dqs[gl]) begin
      if (cap_en && (dqs[gl] === 1'b1 || dqs[gl] === 1'b0)) begin
        if (dqs[gl] === 1'b1) cap_rise[gl] = 1;
        if (cap_rise[gl]) begin
          #(TCK / 4);
          if (cap_n[gl] < 8) begin cap_q[gl][cap_n[gl]] = dq[LW*gl +: LW]; cap_n[gl] = cap_n[gl] + 1; end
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
  int act_t [0:7], pre_end [0:7], rd_t [0:7], wr_end_t [0:7];
  int open_row [0:7];
  int last_act, last_rd, last_wr, wr_dend, ref_end, mrs_t, pdx_t, srx_t, dllrst_t, odt_lo, odt_until, last_cmd, faw_h [0:3];
  int refi_cyc, next_ref, last_ref_cyc;
  bit pd_active = 0;
  logic [16:0] sb [0:NROW*8*NGRP*8-1];        // {valid, data}: {bank(3), rowsel(2), group(4), column(3)}
  int rowval [0:NROW-1];
  logic [15:0] wd [0:7];
  logic [1:0] wdm_l [0:7];
  int pre_ps, post_ps, lead_ps, hold_ps, fall_ps;   // write strobe / data knobs (ps), one-shot overridden by the negative runs

  task automatic say(input string s);
    if (TRACE != 0) $display("DDR2 CTRL [%0d] %s", cyc, s);
  endtask
  task automatic chk(input bit ok, input string what);
    n_checks = n_checks + 1;
    if (!ok) begin
      n_fail = n_fail + 1;
      if (n_fail <= 40) $display("DDR2 CTRL FAIL [cyc %0d t=%0t]: %s", cyc, $time, what);
    end
  endtask

  // ------------------------------------------------------------------ slots and commands
  task automatic pins_des();
    n_cs = 1; n_ras = 1; n_cas = 1; n_we = 1; n_a = 0; n_ba = 0;
  endtask
  task automatic slot();
    n_odt = ((cyc + 1) >= odt_lo) && ((cyc + 1) < odt_until);
    @(posedge ck);
    cyc = ($time - T0) / TCK + 1;
    if (cyc > MAXCYC) begin $display("DDR2: FAIL (timeout at cycle %0d)", cyc); $finish; end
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

  task automatic c_mrs(input int n, input logic [15:0] op);
    int ce, e;
    e = edge_of(mx(mx(mrs_t + P_TMRD, all_pre_end()), mx(ref_end, mx(pdx_t + P_TXP, srx_t + P_TXSNR))));
    wait_edge(e);
    n_ras = 0; n_cas = 0; n_we = 0; n_ba = n[2:0]; n_a = op;
    emit(ce);
    mrs_t = ce;
    if (n == 0 && op[8]) dllrst_t = ce;
  endtask
  task automatic c_act(input int b, input int row);
    int ce, e;
    e = edge_of(mx(mx(mx(pre_end[b], act_t[b] + P_TRC), mx(last_act + P_TRRD, faw_h[0] + P_TFAW)), gen_gate()));
    wait_edge(e);
    n_ras = 0; n_cas = 1; n_we = 1; n_ba = b[2:0]; n_a = rowval[row] & 16'hffff;
    emit(ce);
    act_t[b] = ce; last_act = ce; open_row[b] = row;
    faw_h[0] = faw_h[1]; faw_h[1] = faw_h[2]; faw_h[2] = faw_h[3]; faw_h[3] = ce;
  endtask
  task automatic c_pre(input int b);
    int ce, e;
    e = edge_of(mx(mx(act_t[b] + P_TRAS, rd_t[b] + P_AL + HB + mx(P_TRTP, 2) - 2), mx(wr_end_t[b] + P_TWRN, gen_gate())));
    wait_edge(e);
    n_ras = 0; n_cas = 1; n_we = 0; n_ba = b[2:0]; n_a = 0;
    emit(ce);
    pre_end[b] = ce + P_TRP; open_row[b] = -1;
  endtask
  task automatic c_prea();
    int ce, e;
    e = 0;
    for (int b = 0; b < NB; b++) if (open_row[b] >= 0) e = mx(e, mx(mx(act_t[b] + P_TRAS, rd_t[b] + P_AL + HB + mx(P_TRTP, 2) - 2), wr_end_t[b] + P_TWRN));
    e = edge_of(mx(e, gen_gate()));
    wait_edge(e);
    n_ras = 0; n_cas = 1; n_we = 0; n_ba = 0; n_a = 16'h0400;
    emit(ce);
    for (int b = 0; b < NB; b++) begin pre_end[b] = mx(pre_end[b], ce + P_TRPA); open_row[b] = -1; end
  endtask
  task automatic c_ref();
    int ce, e;
    e = edge_of(mx(all_pre_end(), gen_gate()));
    for (int b = 0; b < NB; b++) e = (e > act_t[b] + P_TRC) ? e : act_t[b] + P_TRC;
    e = edge_of(e);
    wait_edge(e);
    n_ras = 0; n_cas = 0; n_we = 1; n_ba = 0; n_a = 0;
    emit(ce);
    ref_end = ce + P_TRFC; n_refs = n_refs + 1; last_ref_cyc = ce;
  endtask
  // order of the beats of a burst (Table 10): column offset of beat i for the start column `start`
  function automatic int order_of(input int start, input int i);
    int s;
    if (P_BL == 4) begin
      s = start & 3;
      return (start & 4) | ((P_INTERLEAVE != 0) ? (s ^ i) : ((s + i) & 3));
    end
    return (P_INTERLEAVE != 0) ? (start ^ i) : (((start & 4) ^ (i & 4)) | ((start + i) & 3));
  endfunction
  // column command; returns the sampling edge. is_wr: WR, else RD. start: column offset in the group of 8; ap: auto precharge
  task automatic c_col(input bit is_wr, input int b, input int col, input bit ap, output int ce);
    int e;
    e = act_t[b] + mx(P_TRCD - P_AL, 1);
    e = mx(e, mx(gen_gate(), mx(pdx_t + P_TXARDS, srx_t + P_TXARDS)));
    if (is_wr) begin
      e = mx(e, mx(last_wr + P_TCCD, last_rd + HB + 2));
      // ODT rises tAOND before the data: not within tAXPD of a power-down exit nor during tXSRD of a self-refresh exit
      e = mx(e, mx(pdx_t + P_TAXPD - WL + 2, srx_t + P_TXSRD - WL + 2));
    end else begin
      e = mx(e, mx(last_rd + P_TCCD, last_wr + P_CL - 1 + HB + P_TWTR));
      e = mx(e, mx(srx_t + P_TXSRD, dllrst_t + P_TDLLK));
    end
    e = edge_of(e);
    wait_edge(e);
    n_ras = 1; n_cas = 0; n_we = !is_wr; n_ba = b[2:0];
    n_a = col[9:0];
    n_a[10] = ap;
    if (P_RTT != 0 && is_wr) begin
      // ODT on tAOND (2) clocks ahead of the first data beat, off after the last
      if (odt_until <= (cyc + 1) + WL - 2) odt_lo = (cyc + 1) + WL - 2;
      odt_until = (cyc + 1) + WL + HB + 1;
    end
    emit(ce);
    if (is_wr) begin
      launch_write(P_BL);
      last_wr = ce; wr_dend = ce + WL + HB;
      wr_end_t[b] = wr_dend;
    end else begin
      last_rd = ce; rd_t[b] = ce;
    end
    if (ap) begin
      if (is_wr) pre_end[b] = mx(wr_dend + P_WR, act_t[b] + P_TRAS) + P_TRP;
      else pre_end[b] = mx(ce + P_AL + HB + mx(P_TRTP, 2) - 2, act_t[b] + P_TRAS) + P_TRP;
      open_row[b] = -1;
      n_ap = n_ap + 1;
    end
  endtask

  // power down / self refresh entry and exit
  task automatic odt_clear();
    // termination off before power down / self refresh: ODT low at least tAOFD (3 clocks) and no ODT change within tANPD of the entry
    // (a negative run that overrides the next command's edge skips the wait)
    if (ovr < 0) wait_edge(odt_until + 4);
  endtask
  task automatic c_pde(output int ce);
    int e;
    odt_clear();
    e = mx(mx(last_rd + P_CL + P_AL + HB + 1, wr_dend + 1), mrs_t + P_TMRD);
    e = edge_of(mx(e, mx(mx(srx_t + P_TXSNR, pdx_t + P_TCKE), mx(last_cmd + 1, last_wr + 1))));
    wait_edge(e);
    pins_des();
    n_cke = 0;
    emit(ce);
    n_cs = 1;
    n_pd = n_pd + 1;
  endtask
  task automatic c_pdx(input int ce_pde, output int ce);
    int e;
    e = edge_of(ce_pde + P_TCKE);
    wait_edge(e);
    pins_des();
    n_cke = 1;
    slot();
    ce = cyc;
    pdx_t = ce;
  endtask
  task automatic c_sre(output int ce);
    int e;
    odt_clear();
    e = edge_of(mx(mx(all_pre_end(), gen_gate()), mx(wr_dend + 1, last_rd + RL + HB + 1)));
    wait_edge(e);
    pins_des();
    n_ras = 0; n_cas = 0; n_we = 1;
    n_cke = 0;
    emit(ce);
    pins_des();
  endtask
  task automatic c_srx(input int ce_sre, output int ce);
    int e;
    e = edge_of(ce_sre + P_TCKE);
    wait_edge(e);
    pins_des();
    n_cke = 1;
    slot();
    ce = cyc;
    srx_t = ce;
    n_sr = n_sr + 1;
  endtask

  // ------------------------------------------------------------------ data
  // write data process: DQS preamble one clock before the first beat, DQ a quarter clock ahead of each DQS edge (tDQSS = 0 at the controller)
  task automatic launch_write(input int nb);
    fork
      automatic int fnb = nb;
      begin
        repeat (WL - 1) @(posedge ck);
        #(TCK - pre_ps);
        dqs_raw = 0; dqs_oe_raw = {NL{1'b1}} & 2'b11; dm_raw = wdm_l[0];
        #(pre_ps - lead_ps);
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
    wait_edge(ce + WL + HB + 4);
  endtask

  task automatic txn_read(input int b, input int rs, input int grp, input int start, input bit ap);
    int ce, col;
    logic [LW-1:0] got;
    bit ok;
    col = grp * 8 + start;
    cap_start();
    c_col(0, b, col, ap, ce);
    wait_edge(ce + RL + HB + 4);
    cap_en = 0;
    for (int l = 0; l < NL; l++) chk(cap_n[l] == P_BL, $sformatf("read of %0d beats captured %0d beats on lane %0d", P_BL, cap_n[l], l));
    for (int i = 0; i < P_BL; i++) begin
      logic [16:0] e;
      e = sb[sb_idx(b, rs, grp, order_of(start, i))];
      if (e[16]) begin
        ok = 1;
        for (int l = 0; l < NL; l++) begin
          got = cap_q[l][i];
          if (got !== e[LW*l +: LW]) ok = 0;
        end
        if (!ok) begin
          n_mism = n_mism + 1;
          if (n_mism <= 20) $display("DDR2 CTRL MISMATCH [cyc %0d]: bank %0d rowsel %0d grp %0d start %0d beat %0d want %h got %h/%h", cyc, b, rs, grp, start, i, e[15:0], cap_q[0][i], (NL > 1) ? cap_q[1][i] : 8'h00);
        end
      end
      n_beats = n_beats + 1;
    end
    n_reads = n_reads + 1;
    if (P_INTERLEAVE != 0) n_il = n_il + 1;
  endtask

  // ------------------------------------------------------------------ initialization (§3.3.1)
  task automatic ocd_calibration();
    // EMR(1): OCD calibration default, drive(1) and drive(0) with the outputs checked, adjust mode (BL4), exit
    c_mrs(1, P_EMR1_OCD);
    if (OCD_CAL != 0) begin
      c_mrs(1, P_EMR1_DRV1);
      wait_edge(mrs_t + 4);
      #(TCK / 4);
      chk(dq[LW-1:0] === {LW{1'b1}} && dqs[0] === 1'b1 && dqs_n[0] === 1'b0, "OCD drive(1): DQ and DQS high, DQS# low");
      c_mrs(1, P_EMR1_DRV0);
      wait_edge(mrs_t + 4);
      #(TCK / 4);
      chk(dq[LW-1:0] === {LW{1'b0}} && dqs[0] === 1'b0 && dqs_n[0] === 1'b1, "OCD drive(0): DQ and DQS low, DQS# high");
      if (P_BL != 4) c_mrs(0, P_MR_BL4);
      c_mrs(1, P_EMR1_ADJ);
      n_ocd = n_ocd + 1;
    end
    c_mrs(1, P_EMR1);
    wait_edge(mrs_t + 4);
    #(TCK / 4);
    chk(dq[LW-1:0] === {LW{1'bz}}, "OCD exit: the outputs are off");
    if (OCD_CAL != 0 && P_BL != 4) c_mrs(0, P_MR);
    n_ocd = n_ocd + 1;
  endtask

  task automatic init_device();
    int c0;
    n_cke = 0;
    for (int b = 0; b < 8; b++) begin act_t[b] = -1000; pre_end[b] = -1000; rd_t[b] = -1000; wr_end_t[b] = -1000; open_row[b] = -1; end
    last_act = -1000; last_rd = -1000; last_wr = -1000; wr_dend = -1000; ref_end = 0; mrs_t = -1000; pdx_t = -1000; srx_t = -1000; dllrst_t = -1000;
    odt_lo = 0; odt_until = 0; last_cmd = 0; last_ref_cyc = 0;
    for (int i = 0; i < 4; i++) faw_h[i] = -1000;
    // stable clock (and 200 us) before CKE high with NOP / deselect at the CKE edge
    repeat (CLK_PS / TCK + 6) begin pins_des(); slot(); end
    n_cke = 1;
    pins_des(); slot();
    c0 = cyc;
    wait_edge(c0 + (PALL_PS + TCK - 1) / TCK + 2);
    c_prea();
    c_mrs(2, P_EMR2);
    c_mrs(3, P_EMR3);
    c_mrs(1, P_EMR1);
    c_mrs(0, P_MR_RST);
    c_prea();
    c_ref();
    c_ref();
    c_mrs(0, P_MR);
    wait_edge(dllrst_t + P_TINIT_OCD);
    ocd_calibration();
    wait_edge(dllrst_t + P_TDLLK + 1);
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
    repeat (P_TCKE + rnd(40)) begin pins_des(); slot(); end
    c_pdx(ce, ce2);
    wait_edge(ce2 + P_TXARDS + P_TXP);
  endtask

  task automatic do_self_refresh();
    int ce, ce2;
    c_prea();
    c_sre(ce);
    repeat (P_TCKE + 20 + rnd(60)) begin pins_des(); slot(); end
    c_srx(ce, ce2);
    wait_edge(ce2 + P_TXSNR);
    // exit housekeeping: the extra REF (§3.10), then the 200 clocks before any read
    c_ref();
    wait_edge(srx_t + P_TXSRD);
    next_ref = cyc + 1 + refi_cyc;
  endtask

  // ------------------------------------------------------------------ negative runs (+NEG=n): one deliberate one-step violation each
  task automatic neg_run(input int n);
    int ce, ce2, b;
    odt_clear();
    c_prea();
    wait_edge(cyc + 1 + P_TRPA + 2);
    // all constraints of the neighbouring rules hold: only the rule under test is one step short
    case (n)
      1: begin c_act(0, 0); ovr = act_t[0] + mx(P_TRCD - P_AL, 1) - 1; c_col(0, 0, 0, 0, ce); end
      2: begin c_act(0, 0); ovr = act_t[0] + P_TRAS + 5; c_pre(0); ovr = pre_end[0] - 1; c_act(0, 1); end
      3: begin c_act(0, 0); ovr = act_t[0] + P_TRAS - 1; c_pre(0); end
      4: begin c_act(0, 0); ovr = last_act + P_TRRD - 1; c_act(1, 0); end
      5: begin
           c_act(0, 0); c_act(1, 0); c_act(2, 0); c_act(3, 0);
           ovr = faw_h[0] + P_TFAW - 1; c_act(4, 0);
         end
      6: begin
           c_act(0, 0); wait_edge(act_t[0] + P_TRCD); c_col(0, 0, 0, 0, ce);
           ovr = ce + P_TCCD - 1; c_col(0, 0, 8, 0, ce2);
         end
      7: begin
           c_act(0, 0); wait_edge(act_t[0] + P_TRCD);
           for (int i = 0; i < 8; i++) begin wd[i] = i; wdm_l[i] = 0; end
           c_col(1, 0, 0, 0, ce);
           ovr = last_wr + P_CL - 1 + HB + P_TWTR - 1; c_col(0, 0, 0, 0, ce2);
         end
      8: begin
           c_act(0, 0); wait_edge(act_t[0] + P_TRCD);
           for (int i = 0; i < 8; i++) begin wd[i] = i; wdm_l[i] = 0; end
           c_col(1, 0, 0, 0, ce);
           ovr = wr_dend + P_TWRN - 1; c_pre(0);
         end
      9: begin
           c_act(0, 0); wait_edge(act_t[0] + P_TRAS);
           c_col(0, 0, 0, 0, ce);
           ovr = ce + P_AL + HB + mx(P_TRTP, 2) - 2 - 1; c_pre(0);
         end
      10: begin c_ref(); ovr = ref_end - 1; c_act(0, 0); end
      11: begin c_mrs(2, P_EMR2); ovr = mrs_t + P_TMRD - 1; c_mrs(2, P_EMR2); end
      12: begin c_sre(ce); repeat (P_TCKE + 4) begin pins_des(); slot(); end c_srx(ce, ce2); ovr = srx_t + P_TXSNR - 1; c_act(0, 0); end
      13: begin c_pde(ce); repeat (8) begin pins_des(); slot(); end c_pdx(ce, ce2); ovr = pdx_t + P_TXP - 1; c_act(0, 0); end
      14: begin
            c_act(0, 0); wait_edge(act_t[0] + P_TRCD);
            for (int i = 0; i < 8; i++) begin wd[i] = i; wdm_l[i] = 0; end
            c_col(1, 0, 0, 1, ce);
            ovr = wr_dend + P_WR + P_TRP - 1; c_act(0, 1);
          end
      15: begin
            c_act(0, 0); wait_edge(act_t[0] + P_TRAS);
            c_prea();
            ovr = pre_end[0] - 1; c_act(1, 0);
          end
      16: begin
            c_pde(ce);
            ovr = ce + P_TCKE - 1; c_pdx(ce, ce2); wait_edge(ce2 + P_TXP + 2);
          end
      17: begin
            // active power down, fast exit: a read tXARD - 1 after the exit (requires MR A12 = 0, the default of the build)
            c_act(0, 0); wait_edge(act_t[0] + P_TRCD + 4);
            c_pde(ce); repeat (4) begin pins_des(); slot(); end
            c_pdx(ce, ce2);
            ovr = pdx_t + P_TXARD - 1;
            cap_start(); c_col(0, 0, 0, 0, ce);
            wait_edge(ce + RL + HB + 4); cap_en = 0;
          end
      18: begin
            c_mrs(0, P_MR_RST);
            c_act(0, 0);
            ovr = dllrst_t + P_TDLLK - 1; cap_start(); c_col(0, 0, 0, 0, ce);
            wait_edge(ce + RL + HB + 4); cap_en = 0;
          end
      19: begin
            // ODT changes tANPD - 1 clocks before the power down entry
            odt_lo = cyc + 3; odt_until = cyc + 6;
            ovr = odt_lo + P_TANPD - 1; c_pde(ce); repeat (4) begin pins_des(); slot(); end
            c_pdx(ce, ce2);
          end
      20: begin
            c_pde(ce); repeat (4) begin pins_des(); slot(); end
            c_pdx(ce, ce2);
            odt_lo = pdx_t + P_TAXPD - 1; odt_until = odt_lo + 3;
            wait_edge(odt_until + 4);
          end
      21: begin
            // ODT low only 2 clocks (tAOFD = 2.5 needs 3) before the self refresh entry
            odt_lo = cyc + 2; odt_until = cyc + 4;
            wait_edge(odt_until);
            ovr = odt_until + 2; c_sre(ce); repeat (4) begin pins_des(); slot(); end
            c_srx(ce, ce2); wait_edge(ce2 + P_TXSNR); c_ref();
          end
      22: begin
            // EMRS that changes Rtt, then ODT high inside the tMOD window
            c_mrs(1, (P_EMR1 & ~16'h0044) | ((P_RTT == 150) ? 16'h0004 : 16'h0040));
            odt_lo = mrs_t + P_TMOD_MAX - 1; odt_until = odt_lo + 3;
            wait_edge(odt_until + 4);
            c_mrs(1, P_EMR1);
          end
      23: begin
            c_sre(ce); repeat (P_TCKE + 4) begin pins_des(); slot(); end c_srx(ce, ce2);
            wait_edge(ce2 + P_TXSNR);
            c_sre(ce); repeat (P_TCKE + 4) begin pins_des(); slot(); end c_srx(ce, ce2);
            wait_edge(ce2 + P_TXSNR); c_ref();
          end
      24: begin
            c_act(0, 0); wait_edge(act_t[0] + P_TRCD);
            cap_start(); c_col(0, 0, 0, 0, ce);
            ovr = ce + RL + HB - 1; c_pde(ce2); repeat (4) begin pins_des(); slot(); end
            c_pdx(ce2, ce);
            wait_edge(cyc + RL + 8); cap_en = 0;
          end
      25: begin
            c_act(0, 0);
            ovr = act_t[0] + 10; c_sre(ce); repeat (4) begin pins_des(); slot(); end
            c_srx(ce, ce2); wait_edge(ce2 + P_TXSNR); c_prea();
          end
      26: begin
            // the next REF one clock after 9 x tREFI since the last one
            wait_edge(last_ref_cyc + 9 * (P_TREFI_PS / TCK) + 1);
            c_ref();
          end
      27: begin c_mrs(1, P_EMR1_DRV1); ovr = mrs_t + P_TMRD + 1; c_act(0, 0); c_mrs(1, P_EMR1); end
      28: begin c_mrs(3, 16'h0001); end
      29: begin pre_ps = TCK; wdly[0] = TCK / 4 + 1; wdly[1] = TCK / 4 + 1; run_write_neg(); end
      30: begin pre_ps = (TCK * 35 + 99) / 100 - 1; run_write_neg(); end
      31: begin post_ps = (TCK * 40 + 99) / 100 - 1; hold_ps = TCK / 4; run_write_neg(); end
      32: begin lead_ps = P_TDS_PS - 1; hold_ps = TCK / 2; run_write_neg(); end
      33: begin lead_ps = TCK / 2 - P_TDH_PS + 1; hold_ps = P_TDH_PS - 1; run_write_neg(); end
      34: begin
            c_ref();
            c_act(0, 0);
            wait_edge(act_t[0] + (70_000_000 + TCK - 1) / TCK + 1);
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
    wait_edge(ce + WL + HB + 8);
  endtask

  // ------------------------------------------------------------------ main
  int nt, rs, b, grp, st;
  bit ap;
  initial begin
    int v, ce, ce2, nx, sd;
    sd = SEED;
    if ($value$plusargs("SEED=%d", v)) sd = v;      // +SEED=<n> replaces the SEED parameter (the default stimulus is unchanged without it)
    seed_s = 64'h9E3779B97F4A7C15 ^ (sd * 64'h1000193);
    if ($value$plusargs("NEG=%d", v)) neg = v;
    if ($value$plusargs("NTXN=%d", v)) ntxn = v;
    if ($value$plusargs("REFPD=%d", v)) refpd = v;
    for (int i = 0; i < NROW * 8 * NGRP * 8; i++) sb[i] = 17'd0;
    rowval[0] = 16'h0000; rowval[1] = 16'h0155; rowval[2] = 16'h02aa; rowval[3] = 16'h07ff;
    pre_ps = TCK; post_ps = TCK / 2; lead_ps = TCK / 4; hold_ps = TCK / 4; fall_ps = 0;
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
      else txn_read(b, rs, grp, st, ap);
    end
    c_prea();
    wait_edge(cyc + 1 + P_TRPA);
    say("traffic done");
    if (neg != 0) neg_run(neg);
    idle(20);
    done = 1;
    chk(n_mism == 0, "scoreboard mismatches");
    if (n_fail == 0 && n_mism == 0)
      $display("DDR2: PASS (%0d reads (%0d beats) checked, %0d writes, %0d refreshes, %0d power-downs, %0d self refreshes, %0d OCD, %0d auto precharges, %0d interleaved reads, %0d checks)",
               n_reads, n_beats, n_writes, n_refs, n_pd, n_sr, n_ocd, n_ap, n_il, n_checks);
    else
      $display("DDR2: FAIL (%0d mismatches, %0d failed checks)", n_mism, n_fail);
    #(10 * TCK);
    $finish;
  end
endmodule
