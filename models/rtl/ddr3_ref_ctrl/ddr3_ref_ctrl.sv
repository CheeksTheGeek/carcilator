// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Reference DDR3 controller for the E2E-DDR3 gate (docs/design/ddr3.md), written from JESD79-3F: one rank, one component. It does the §3.3.1
// initialization (RESET#, CKE, MRS MR2/MR3/MR1/MR0, ZQCL), write leveling (§4.8) against a fly-by clock skew, an MPR read (§4.10), then random
// traffic (BL8 / BC4 on the fly, DM, auto precharge, sequential read order, dynamic and static ODT) with a scoreboard, periodic refresh and ZQCS,
// precharge / active power down (CKE low) and self refresh. With +NEG=<n> it finishes with one deliberate one-clock violation of exactly one rule
// (see the `neg_*` tasks); the device must name exactly that rule.
//
// Timing model: one "slot" is one CK rising edge. A command is set up in slot k, launched on the following CK falling edge and sampled by the
// device at the rising edge k+1 (tIS = tIH = tCK/2; the device sees CK and the command pins `SKEW` ps late, tb_ddr3.sv). `cyc` counts rising edges.
// Write DQS / DQ are driven from the controller's CK (tDQSS = 0 at the controller) delayed per byte lane by `wdly[lane]` (the write-leveling
// result); read data is captured on the device's DQS delayed by a quarter clock.
`timescale 1ps/1ps
module ddr3_ref_ctrl #(
  parameter int NTXN = 2000,
  parameter int SEED = 1,
  parameter int PD_EVERY = 0,
  parameter int SR_EVERY = 0,
  parameter int NEG = 0,
  parameter int RESET_PS = 2000000,
  parameter int CKE_PS = 2000000,
  parameter int TRACE = 0,
  parameter int MAXCYC = 60000000
) (
  input  logic        ck,
  output logic        reset_n,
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
  output int          n_reads, n_beats, n_writes, n_refs, n_pd, n_sr, n_mism, n_ap, n_hit, n_miss, n_bc4, n_checks, n_fail, n_wl, n_mpr
);
`include "ddr3_params.svh"
  localparam int TCK = P_TCK_PS;
  localparam int NL = (P_DQ_BITS == 16) ? 2 : 1;           // strobe lanes
  localparam int LW = (P_DQ_BITS == 4) ? 4 : 8;            // DQ bits per lane
  localparam int RL = P_CL + P_AL;
  localparam int WL = P_CWL + P_AL;
  localparam int T0 = TCK - TCK / 2;                        // time of the first rising edge of `ck`
  localparam int NROW = 4;
  localparam int NGRP = 16;

  // ------------------------------------------------------------------ pins
  int cyc = 0;
  logic n_cke = 0, n_cs = 1, n_ras = 1, n_cas = 1, n_we = 1, n_odt = 0, n_reset = 0;
  logic [15:0] n_a = 0;
  logic [2:0] n_ba = 0;
  initial begin
    reset_n = 0; cke = 0; cs_n = 1; ras_n = 1; cas_n = 1; we_n = 1; odt = 0; a = 0; ba = 0; done = 0;
    n_reads = 0; n_beats = 0; n_writes = 0; n_refs = 0; n_pd = 0; n_sr = 0; n_mism = 0; n_ap = 0; n_hit = 0; n_miss = 0; n_bc4 = 0;
    n_checks = 0; n_fail = 0; n_wl = 0; n_mpr = 0;
  end
  always @(negedge ck) begin
    reset_n <= n_reset; cke <= n_cke; cs_n <= n_cs; ras_n <= n_ras; cas_n <= n_cas; we_n <= n_we; odt <= n_odt; a <= n_a; ba <= n_ba;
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
  int act_t [0:7], pre_t [0:7], rd_t [0:7], wr_end_t [0:7];
  int open_row [0:7];
  int last_act, last_rd, last_wr, wr_dend, ref_end, zq_end, mrs_t, pdx_t, srx_t, odt_until, last_cmd, faw_h [0:3];
  int rd_end_t;
  bit zq_done = 0;
  int refi_cyc, next_ref;
  logic [16:0] sb [0:NROW*8*NGRP*8-1];        // {valid, data}: {bank(3), rowsel(2), group(4), beat(3)}
  int rowval [0:NROW-1];
  logic [15:0] wd [0:7];
  logic [1:0] wdm_l [0:7];
  int wnb;
  logic [15:0] mr_cur [0:3];

  task automatic say(input string s);
    if (TRACE != 0) $display("DDR3 CTRL [%0d] %s", cyc, s);
  endtask
  task automatic chk(input bit ok, input string what);
    n_checks = n_checks + 1;
    if (!ok) begin
      n_fail = n_fail + 1;
      if (n_fail <= 40) $display("DDR3 CTRL FAIL [cyc %0d t=%0t]: %s", cyc, $time, what);
    end
  endtask

  // ------------------------------------------------------------------ slots and commands
  task automatic pins_des();
    n_cs = 1; n_ras = 1; n_cas = 1; n_we = 1; n_a = 0; n_ba = 0;
  endtask
  task automatic slot();
    n_odt = ((cyc + 1) < odt_until);
    @(posedge ck);
    cyc = ($time - T0) / TCK + 1;
    if (cyc > MAXCYC) begin $display("DDR3: FAIL (timeout at cycle %0d)", cyc); $finish; end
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

  task automatic c_mrs(input int n, input logic [15:0] op);
    int ce, e;
    e = edge_of(mx(mrs_t + P_TMRD, 0));
    wait_edge(e);
    n_ras = 0; n_cas = 0; n_we = 0; n_ba = n[2:0]; n_a = op;
    emit(ce);
    mrs_t = ce;
    if (n < 4) mr_cur[n] = op;
  endtask
  task automatic c_act(input int b, input int row);
    int ce, e;
    e = edge_of(mx(mx(mx(pre_t[b] + P_TRP, act_t[b] + P_TRC), mx(last_act + P_TRRD, faw_h[0] + P_TFAW)), mx(mx(ref_end, zq_end), mx(mrs_t + P_TMOD, mx(pdx_t + P_TXP, srx_t + P_TXS)))));
    wait_edge(e);
    n_ras = 0; n_cas = 1; n_we = 1; n_ba = b[2:0]; n_a = rowval[row] & 16'hffff;
    emit(ce);
    act_t[b] = ce; last_act = ce; open_row[b] = row;
    faw_h[0] = faw_h[1]; faw_h[1] = faw_h[2]; faw_h[2] = faw_h[3]; faw_h[3] = ce;
  endtask
  task automatic c_pre(input int b);
    int ce, e;
    e = edge_of(mx(mx(act_t[b] + P_TRAS, rd_t[b] + P_TRTP + P_AL), mx(wr_end_t[b] + P_TWRN, mx(pdx_t + P_TXP, srx_t + P_TXS))));
    wait_edge(e);
    n_ras = 0; n_cas = 1; n_we = 0; n_ba = b[2:0]; n_a = 0;
    emit(ce);
    pre_t[b] = ce; open_row[b] = -1;
  endtask
  task automatic c_prea();
    int ce, e;
    e = 0;
    for (int b = 0; b < 8; b++) if (open_row[b] >= 0) e = mx(e, mx(mx(act_t[b] + P_TRAS, rd_t[b] + P_TRTP + P_AL), wr_end_t[b] + P_TWRN));
    // no command inside tRFC / tZQCS / tMOD of an earlier REF / ZQ / MRS (JESD79-3F 4.15): a PREA right after a REF is a violation
    e = mx(e, mx(ref_end, mx(zq_end, mrs_t + P_TMOD)));
    e = edge_of(mx(e, mx(pdx_t + P_TXP, srx_t + P_TXS)));
    wait_edge(e);
    n_ras = 0; n_cas = 1; n_we = 0; n_ba = 0; n_a = 16'h0400;
    emit(ce);
    for (int b = 0; b < 8; b++) begin pre_t[b] = mx(pre_t[b], ce); open_row[b] = -1; end
  endtask
  task automatic c_ref();
    int ce, e;
    e = 0;
    for (int b = 0; b < 8; b++) e = mx(e, mx(pre_t[b] + P_TRP, act_t[b] + P_TRC));
    e = edge_of(mx(mx(e, mx(ref_end, zq_end)), mx(mrs_t + P_TMOD, mx(pdx_t + P_TXP, srx_t + P_TXS))));
    wait_edge(e);
    n_ras = 0; n_cas = 0; n_we = 1; n_ba = 0; n_a = 0;
    emit(ce);
    ref_end = ce + P_TRFC; n_refs = n_refs + 1;
  endtask
  task automatic c_zq(input bit long);
    int ce, e;
    e = 0;
    for (int b = 0; b < 8; b++) e = mx(e, pre_t[b] + P_TRP);
    e = edge_of(mx(mx(e, mx(ref_end, zq_end)), mx(mrs_t + P_TMOD, mx(pdx_t + P_TXP, srx_t + P_TXS))));
    wait_edge(e);
    n_ras = 1; n_cas = 1; n_we = 0; n_ba = 0; n_a = long ? 16'h0400 : 0;
    emit(ce);
    zq_end = ce + (long ? (zq_done ? P_TZQOPER : P_TZQINIT) : P_TZQCS);
    if (long) zq_done = 1;
  endtask
  // column command; returns the sampling edge. is_wr: WR, else RD. bc4: A12 = 0 (OTF) / fixed mode. grp, beat: column; ap: auto precharge
  task automatic c_col(input bit is_wr, input int b, input int col, input bit bc4, input bit ap, output int ce);
    int e;
    e = act_t[b] + P_TRCD - P_AL;
    e = mx(e, mx(pdx_t + P_TXP, mx(srx_t + P_TXSDLL, mrs_t + P_TMOD)));
    if (is_wr) e = mx(e, mx(last_wr + P_TCCD, last_rd + RL + P_TCCD + 2 - WL));
    else e = mx(e, mx(last_rd + P_TCCD, wr_dend + P_TWTR));
    e = edge_of(e);
    wait_edge(e);
    n_ras = 1; n_cas = 0; n_we = !is_wr; n_ba = b[2:0];
    n_a = col[9:0];
    n_a[10] = ap;
    n_a[12] = (P_BL_MODE == 1) ? !bc4 : 1'b1;
    if (is_wr && P_RTT_NOM != 0) odt_until = (cyc + 1) + (bc4 ? P_ODTH4 : P_ODTH8);
    emit(ce);
    if (is_wr) begin
      launch_write(bc4 ? 4 : 8);
      last_wr = ce; wr_dend = ce + WL + ((P_BL_MODE == 2) ? 2 : 4);
      wr_end_t[b] = wr_dend;
    end else begin
      last_rd = ce; rd_t[b] = ce;
    end
    if (ap) begin
      pre_t[b] = is_wr ? mx(wr_dend + P_WR, act_t[b] + P_TRAS) : mx(ce + P_AL + P_TRTP, act_t[b] + P_TRAS);
      open_row[b] = -1;
      n_ap = n_ap + 1;
    end
  endtask

  // power down / self refresh entry and exit
  task automatic odt_clear();
    // termination off before power down / self refresh / ZQ: ODT low long enough and the dynamic RTT_WR window over
    wait_edge(mx(odt_until + WL + 2, last_wr + WL + 8));
  endtask
  task automatic c_pde(output int ce);
    int e;
    odt_clear();
    e = edge_of(mx(mx(last_act + P_TACTPDEN, mx(last_rd + P_TRDPDEN, last_wr + P_TWRAPDEN)), mx(ref_end - P_TRFC + P_TREFPDEN, mrs_t + P_TMRSPDEN)));
    for (int b = 0; b < 8; b++) e = mx(e, pre_t[b] + P_TPRPDEN);
    e = mx(e, mx(zq_end, mx(srx_t + P_TXSDLL, pdx_t + P_TCKE)));
    wait_edge(e);
    pins_des();
    n_cke = 0;
    emit(ce);
    n_cs = 1;
    n_pd = n_pd + 1;
  endtask
  task automatic c_pdx(input int ce_pde, output int ce);
    int e;
    e = edge_of(ce_pde + P_TPD);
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
    e = 0;
    for (int b = 0; b < 8; b++) e = mx(e, pre_t[b] + P_TRP);
    e = edge_of(mx(mx(e, mx(ref_end, zq_end)), mx(mrs_t + P_TMOD, mx(pdx_t + P_TXP, srx_t + P_TXS))));
    wait_edge(e);
    pins_des();
    n_ras = 0; n_cas = 0; n_we = 1;
    n_cke = 0;
    emit(ce);
    pins_des();
    n_pd = n_pd;
  endtask
  task automatic c_srx(input int ce_sre, output int ce);
    int e;
    e = edge_of(ce_sre + P_TCKESR);
    wait_edge(e);
    pins_des();
    n_cke = 1;
    slot();
    ce = cyc;
    srx_t = ce;
    n_sr = n_sr + 1;
  endtask

  // ------------------------------------------------------------------ data
  // write data process: DQS preamble from the edge before the first beat, DQ a quarter clock ahead of each DQS edge (tDQSS = 0 at the controller)
  task automatic launch_write(input int nb);
    wnb = nb;
    fork
      automatic int fnb = nb;
      begin
        repeat (WL - 1) @(posedge ck);
        dqs_raw = 0; dqs_oe_raw = {NL{1'b1}} & 2'b11; dm_raw = wdm_l[0];
        #(3 * TCK / 4);
        dq_raw = wd[0]; dm_raw = wdm_l[0]; dq_oe_raw = 1;
        for (int i = 0; i < fnb; i++) begin
          #(TCK / 4);
          dqs_raw = {2{(i % 2) == 0}};
          if (i + 1 < fnb) begin
            #(TCK / 4);
            dq_raw = wd[i + 1]; dm_raw = wdm_l[i + 1];
          end
        end
        #(TCK / 4);
        dq_oe_raw = 0;
        #(TCK / 4);
        dqs_oe_raw = 0; dqs_raw = 0; dm_raw = 0;
      end
    join_none
  endtask

  // scoreboard index and sequential burst order (Table 3, MR0 A3 = 0)
  function automatic int sb_idx(input int b, input int rs, input int grp, input int beat);
    return ((b * NROW + rs) * NGRP + grp) * 8 + beat;
  endfunction
  function automatic int order_of(input int start, input int i);
    return ((start & 4) ^ (i & 4)) | ((start + i) & 3);
  endfunction

  logic [15:0] dmask;
  initial dmask = (P_DQ_BITS == 16) ? 16'hffff : (P_DQ_BITS == 8) ? 16'h00ff : 16'h000f;

  // one write: BL8 or BC4 (OTF A12 = 0 / fixed), rows open as needed
  task automatic txn_write(input int b, input int rs, input int grp, input bit bc4, input int half, input bit ap, input int dmbeat);
    int ce, nb, col;
    nb = bc4 ? 4 : 8;
    col = grp * 8 + (bc4 ? half * 4 : 0);
    for (int i = 0; i < 8; i++) begin
      wd[i] = rnd(65536) & dmask;
      wdm_l[i] = 0;
    end
    for (int i = 0; i < nb; i++) if (i == dmbeat) wdm_l[i] = 2'b11;
    c_col(1, b, col, bc4, ap, ce);
    for (int i = 0; i < nb; i++) begin
      int beat;
      beat = (bc4 ? half * 4 : 0) + i;
      if (wdm_l[i] == 0) sb[sb_idx(b, rs, grp, beat)] = {1'b1, wd[i]};
    end
    n_writes = n_writes + 1;
    if (bc4) n_bc4 = n_bc4 + 1;
    wait_edge(ce + WL + 6);
  endtask

  task automatic txn_read(input int b, input int rs, input int grp, input int start, input bit bc4, input bit ap);
    int ce, nb, col;
    logic [LW-1:0] got;
    logic [15:0] exp;
    bit ok;
    nb = bc4 ? 4 : 8;
    col = grp * 8 + start;
    cap_start();
    c_col(0, b, col, bc4, ap, ce);
    wait_edge(ce + RL + 7);
    cap_en = 0;
    for (int l = 0; l < NL; l++) chk(cap_n[l] == nb, $sformatf("read of %0d beats captured %0d beats on lane %0d", nb, cap_n[l], l));
    for (int i = 0; i < nb; i++) begin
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
          if (n_mism <= 20) $display("DDR3 CTRL MISMATCH [cyc %0d]: bank %0d rowsel %0d grp %0d start %0d beat %0d want %h got %h/%h", cyc, b, rs, grp, start, i, e[15:0], cap_q[0][i], (NL > 1) ? cap_q[1][i] : 8'h00);
        end
      end
      n_beats = n_beats + 1;
    end
    n_reads = n_reads + 1;
  endtask

  // ------------------------------------------------------------------ init and training
  task automatic init_device();
    int c0, ce;
    n_reset = 0; n_cke = 0;
    repeat (RESET_PS / TCK + 4) begin pins_des(); slot(); end
    n_reset = 1;
    repeat (CKE_PS / TCK + 4) begin pins_des(); slot(); end
    n_cke = 1;
    pins_des(); slot();
    c0 = cyc;
    for (int b = 0; b < 8; b++) begin act_t[b] = -1000; pre_t[b] = -1000; rd_t[b] = -1000; wr_end_t[b] = -1000; open_row[b] = -1; end
    last_act = -1000; last_rd = -1000; last_wr = -1000; wr_dend = -1000; ref_end = 0; zq_end = 0; mrs_t = -1000; pdx_t = -1000; srx_t = -1000;
    odt_until = 0; last_cmd = 0;
    for (int i = 0; i < 4; i++) faw_h[i] = -1000;
    wait_edge(c0 + P_TXPR);
    mrs_t = -1000;
    // MR2 without dynamic ODT first (write leveling needs it off), MR3, MR1, MR0 with DLL reset
    c_mrs(2, P_MR2 & ~16'h0600);
    c_mrs(3, P_MR3);
    c_mrs(1, P_MR1);
    c_mrs(0, P_MR0);
    wait_edge(mrs_t + P_TMOD);
    c_zq(1);
    wait_edge(zq_end);
    wait_edge(mrs_t + P_TDLLK + 1);
    say("initialized");
  endtask

  // write leveling (§4.8): sweep the DQS delay against the device's CK and keep the first delay that returns 1
  task automatic write_leveling();
    int ce, k, nstep, first1 [0:1];
    logic fb [0:1][0:23];
    int step;
    step = TCK / 16;
    nstep = 24;
    odt_clear();
    c_mrs(1, P_MR1_WL);
    ce = mrs_t;
    wait_edge(ce + P_TWLDQSEN + 2);
    dqs_raw = 0; dqs_oe_raw = {NL{1'b1}} & 2'b11;
    wait_edge(ce + P_TWLMRD + 3);
    for (k = 0; k < nstep; k++) begin
      #(k * step);
      dqs_raw = 2'b11;
      #(TCK / 4);
      for (int l = 0; l < NL; l++) fb[l][k] = dq[LW * l];
      #(TCK / 4);
      dqs_raw = 2'b00;
      @(posedge ck);
      cyc = ($time - T0) / TCK + 1;
      repeat (2) begin @(posedge ck); cyc = ($time - T0) / TCK + 1; end
    end
    dqs_oe_raw = 0;
    pins_des(); slot();
    for (int l = 0; l < NL; l++) begin
      first1[l] = -1;
      // the first delay that returns a stable 1 after the 0s (the unknown samples inside tWLS / tWLH of the CK crossing are skipped)
      for (k = 1; k < nstep - 1; k++) if (first1[l] < 0 && fb[l][0] === 1'b0 && fb[l][k] === 1'b1 && fb[l][k+1] === 1'b1) first1[l] = k;
      chk(first1[l] >= 0, $sformatf("write leveling: lane %0d never returned a 0 to 1 transition", l));
      wdly[l] = (first1[l] >= 0) ? mx(first1[l] * step - P_TWLS_PS - step / 2, 0) : 0;
      say($sformatf("lane %0d write leveling delay %0d ps", l, wdly[l]));
    end
    n_wl = n_wl + 1;
    // exit
    c_mrs(1, P_MR1);
    wait_edge(mrs_t + P_TMOD);
  endtask

  // MPR read (§4.10): pattern 0,1,0,1,... on every DQ, BL8 then BC4
  task automatic mpr_read();
    int ce;
    bit bc4;
    odt_clear();
    c_mrs(3, P_MR3_MPR);
    wait_edge(mrs_t + P_TMOD);
    for (int pass = 0; pass < 2; pass++) begin
      bc4 = (pass == 1) && (P_BL_MODE != 2);
      cap_start();
      // MPR read: no row, A[1:0] = 00
      begin
        int e;
        e = edge_of(mx(last_rd + P_TCCD, mrs_t + P_TMOD));
        wait_edge(e);
        n_ras = 1; n_cas = 0; n_we = 1; n_ba = 0; n_a = 0;
        n_a[12] = (P_BL_MODE == 1) ? !bc4 : 1'b1;
        emit(ce);
        last_rd = ce;
      end
      wait_edge(ce + RL + 7);
      cap_en = 0;
      for (int l = 0; l < NL; l++) begin
        for (int i = 0; i < ((bc4 || P_BL_MODE == 2) ? 4 : 8); i++) begin
          chk(cap_q[l][i] === ((i % 2 == 1) ? {LW{1'b1}} : {LW{1'b0}}), $sformatf("MPR lane %0d beat %0d = %h", l, i, cap_q[l][i]));
        end
      end
      n_mpr = n_mpr + 1;
    end
    wait_edge(ce + RL + 5 + P_TMPRR);
    c_mrs(3, P_MR3);
    wait_edge(mrs_t + P_TMOD);
  endtask

  // ------------------------------------------------------------------ refresh, ZQ, power down, self refresh
  task automatic do_refresh();
    c_prea();
    c_ref();
    next_ref = next_ref + refi_cyc;
    if (n_refs % 4 == 0) begin
      odt_clear();
      c_zq(0);
    end
  endtask

  task automatic do_power_down(input bit active);
    int ce, ce2;
    c_prea();
    if (active) c_act(rnd(8), rnd(NROW));
    c_pde(ce);
    repeat (8 + rnd(40)) begin pins_des(); slot(); end
    c_pdx(ce, ce2);
    wait_edge(ce2 + P_TXP);
    if (!active) wait_edge(ce2 + P_TXPDLL);
  endtask

  task automatic do_self_refresh();
    int ce, ce2;
    c_prea();
    c_sre(ce);
    repeat (P_TCKESR + 20 + rnd(60)) begin pins_des(); slot(); end
    c_srx(ce, ce2);
    wait_edge(ce2 + P_TXS);
    // exit housekeeping: the extra REF (§4.16), then the DLL lock time before any read
    c_ref();
    wait_edge(srx_t + P_TXSDLL);
    next_ref = cyc + 1 + refi_cyc;
  endtask

  // ------------------------------------------------------------------ negative runs (+NEG=n): one deliberate one-clock violation each
  task automatic neg_run(input int n);
    int ce, ce2, b;
    odt_clear();
    c_prea();
    wait_edge(cyc + 1 + P_TRP + 2);
    // all constraints of the neighbouring rules hold: only the rule under test is one clock short
    case (n)
      1: begin c_act(0, 0); ovr = act_t[0] + P_TRCD - 1; c_col(0, 0, 0, 0, 0, ce); end
      2: begin c_act(0, 0); ovr = act_t[0] + P_TRAS + 5; c_pre(0); ovr = pre_t[0] + P_TRP - 1; c_act(0, 1); end
      3: begin c_act(0, 0); ovr = act_t[0] + P_TRAS - 1; c_pre(0); end
      4: begin c_act(0, 0); ovr = last_act + P_TRRD - 1; c_act(1, 0); end
      5: begin
           c_act(0, 0); c_act(1, 0); c_act(2, 0); c_act(3, 0);
           ovr = faw_h[0] + P_TFAW - 1; c_act(4, 0);
         end
      6: begin
           c_act(0, 0); wait_edge(act_t[0] + P_TRCD); c_col(0, 0, 0, 0, 0, ce);
           ovr = ce + P_TCCD - 1; c_col(0, 0, 8, 0, 0, ce2);
         end
      7: begin
           c_act(0, 0); wait_edge(act_t[0] + P_TRCD);
           for (int i = 0; i < 8; i++) begin wd[i] = i; wdm_l[i] = 0; end
           c_col(1, 0, 0, 0, 0, ce);
           ovr = wr_dend + P_TWTR - 1; c_col(0, 0, 0, 0, 0, ce2);
         end
      8: begin
           c_act(0, 0); wait_edge(act_t[0] + P_TRCD);
           for (int i = 0; i < 8; i++) begin wd[i] = i; wdm_l[i] = 0; end
           c_col(1, 0, 0, 0, 0, ce);
           ovr = wr_dend + P_TWRN - 1; c_pre(0);
         end
      9: begin
           c_act(0, 0); wait_edge(act_t[0] + P_TRAS);
           c_col(0, 0, 0, 0, 0, ce);
           ovr = ce + P_TRTP - 1; c_pre(0);
         end
      10: begin c_ref(); ovr = ref_end - 1; c_act(0, 0); end
      11: begin c_mrs(2, mr_cur[2]); ovr = mrs_t + P_TMRD - 1; c_mrs(2, mr_cur[2]); end
      12: begin c_mrs(2, mr_cur[2]); ovr = mrs_t + P_TMOD - 1; c_act(0, 0); end
      13: begin c_sre(ce); repeat (P_TCKESR + 4) begin pins_des(); slot(); end c_srx(ce, ce2); ovr = srx_t + P_TXS - 1; c_act(0, 0); end
      14: begin c_pde(ce); repeat (8) begin pins_des(); slot(); end c_pdx(ce, ce2); ovr = pdx_t + P_TXP - 1; c_act(0, 0); end
      15: begin c_zq(0); ovr = zq_end - 1; c_act(0, 0); end
      16: begin
            // ODT low one clock before ODTH4 after it was registered high (RTT_Nom enabled)
            odt_until = cyc + P_ODTH4;
            wait_edge(odt_until + 8);
          end
      17: begin
            c_mrs(0, P_MR0);
            c_act(0, 0);
            ovr = mrs_t + P_TDLLK - 1; c_col(0, 0, 0, 0, 0, ce);
          end
      18: begin
            c_act(0, 0); wait_edge(act_t[0] + P_TRCD);
            for (int i = 0; i < 8; i++) begin wd[i] = i; wdm_l[i] = 0; end
            c_col(1, 0, 0, 0, 1, ce);
            ovr = wr_dend + P_TDAL - 1; c_act(0, 1);
          end
      19: begin
            c_mrs(2, P_MR2 & ~16'h0600);
            wait_edge(mrs_t + P_TMOD);
            c_mrs(1, P_MR1_WL);
            ce = mrs_t;
            wait_edge(ce + P_TWLDQSEN + 2);
            dqs_raw = 0; dqs_oe_raw = {NL{1'b1}} & 2'b11;
            wait_edge(ce + P_TWLMRD - 1);
            #(TCK / 2);
            dqs_raw = 2'b11;
            #(TCK / 2);
            dqs_raw = 2'b00;
            wait_edge(cyc + 4);
            dqs_oe_raw = 0;
            c_mrs(1, P_MR1);
          end
      20: begin c_sre(ce); ovr = ce + P_TCKESR - 1; c_srx(ce, ce2); wait_edge(ce2 + P_TXSDLL + 2); end
      21: begin c_pde(ce); ovr = ce + P_TPD - 1; c_pdx(ce, ce2); wait_edge(ce2 + P_TXP + 2); end
      22: begin
            c_act(0, 0); wait_edge(act_t[0] + P_TRCD);
            c_col(0, 0, 0, 0, 0, ce);
            wait_edge(ce + P_TRDPDEN - 1);
            pins_des(); n_cke = 0; slot();
            repeat (6) begin pins_des(); slot(); end
          end
      default: say("unknown NEG");
    endcase
    idle(P_TRC + 20);
  endtask

  // ------------------------------------------------------------------ main
  int nt, rs, b, grp, k, st;
  bit bc4, ap;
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
    for (int i = 0; i < 4; i++) mr_cur[i] = 0;
    refi_cyc = P_TREFI_PS / TCK - P_TRFC - 8;
    cyc = 0;
    init_device();
    next_ref = cyc + refi_cyc;
    write_leveling();
    mpr_read();
    // re-program MR2 with dynamic ODT (RTT_WR) now that write leveling is over
    odt_clear();
    c_mrs(2, P_MR2);
    wait_edge(mrs_t + P_TMOD);
    for (nt = 0; nt < ntxn; nt++) begin
      if (cyc + 1 >= next_ref) begin
        do_refresh();
        // +REFPD=1 / 2: power down / self refresh straight after a refresh (the coincidence PD_EVERY / SR_EVERY hit only rarely in a long run)
        if (refpd == 1) do_power_down(rnd(2));
        if (refpd == 2) do_self_refresh();
      end
      if (PD_EVERY != 0 && nt % PD_EVERY == PD_EVERY - 1) do_power_down(rnd(2));
      if (SR_EVERY != 0 && nt % SR_EVERY == SR_EVERY - 1) do_self_refresh();
      b = rnd(8); rs = rnd(NROW); grp = rnd(NGRP);
      bc4 = (P_BL_MODE == 2) ? 1'b1 : (P_BL_MODE == 1) ? (rnd(4) == 0) : 1'b0;
      ap = (rnd(4) == 0);
      if (open_row[b] == rs) n_hit = n_hit + 1;
      else begin
        n_miss = n_miss + 1;
        if (open_row[b] >= 0) c_pre(b);
        c_act(b, rs);
      end
      if (rnd(2) == 0) begin
        txn_write(b, rs, grp, bc4, rnd(2), ap, (rnd(8) == 0) ? rnd(4) : -1);
      end else begin
        st = bc4 ? rnd(4) : rnd(8);
        // BC4 reads start in the half chosen by A2 as well; any start inside the group
        txn_read(b, rs, grp, bc4 ? (rnd(2) * 4 + rnd(4)) : st, bc4, ap);
      end
    end
    c_prea();
    wait_edge(cyc + 1 + P_TRP);
    say("traffic done");
    if (neg != 0) neg_run(neg);
    idle(20);
    done = 1;
    chk(n_mism == 0, "scoreboard mismatches");
    if (n_fail == 0 && n_mism == 0)
      $display("DDR3: PASS (%0d reads (%0d beats) checked, %0d writes, %0d refreshes, %0d power-downs, %0d self refreshes, %0d BC4, %0d auto precharges, %0d WL, %0d MPR, %0d checks)",
               n_reads, n_beats, n_writes, n_refs, n_pd, n_sr, n_bc4, n_ap, n_wl, n_mpr, n_checks);
    else
      $display("DDR3: FAIL (%0d mismatches, %0d failed checks)", n_mism, n_fail);
    #(10 * TCK);
    $finish;
  end
endmodule
