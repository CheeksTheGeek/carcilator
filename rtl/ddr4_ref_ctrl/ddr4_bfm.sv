// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Directed feature tests ("bus functional model") for the E2E-DDR4 gate (docs/design/ddr4.md), written from JESD79-4C. It takes
// over the command bus and the data pins after the random-traffic controller (ddr4_ref_ctrl) has finished, and runs the device's
// feature set end to end through the pins: training (write leveling, MPR read-capture training, read preamble training, VrefDQ),
// data options (DM, write DBI, read DBI, write CRC, CA parity, ODT, CAL, gear-down, PDA, MPSM, DLL off, frequency change,
// temperature controlled refresh, TDQS, sPPR) with a re-initialization of the device for every test.
//
// Timing model: one "slot" is one CK rising edge. A command is set up in slot k, launched on the following CK falling edge and
// sampled by the device at the rising edge k+1 (1N timing as the controller PHY: tIS = tIH = tCK/2). `cyc` counts slots.
// Write data is driven from the controller's CK (tDQSS = 0 at the controller) delayed per byte lane by `wdly[lane]` (the
// write-leveling result); read data is captured on the device's DQS delayed per lane by `cap_dly[lane]` (the MPR read training
// result), inside a window opened at RL - 5/8 tCK. The testbench gives every component a fly-by clock/command skew and a DQ
// skew so that both trainings have something to find.
`timescale 1ps/1ps
module ddr4_bfm #(
  parameter int WIDTH = 8,            // component width 4/8/16
  parameter int NCOMP = 8,
  parameter int RESET_PS = 2000000,
  parameter int CKE_PS = 2000000,
  parameter int TRACE = 0,
  parameter int HOT = 0,              // the devices are built hot (Options::hot, 90 C): the temperature test only checks the hot refresh rate
  parameter int SKEW_BASE = 150,      // component c: CK/CA arrive SKEW_BASE + FLYBY * lane(c) ps late (lane(c) = byte lane of c)
  parameter int FLYBY = 6,
  parameter int DQSQ_BASE = 0,        // component c: DQ trails DQS by DQSQ_BASE + DQSQ_STEP * lane(c) ps on reads
  parameter int DQSQ_STEP = 4,
  parameter int SEED = 1              // base of the directed tests' data / address seeds (+SEED=<n> at run time; SEED itself = the fixed default)
) (
  input  logic        ck,
  input  logic        start,
  output logic        done,
  output int          n_checks,
  output int          n_fail,
  output int          n_tests,
  output int          n_wr,
  output int          n_rd,
  output int          n_wl_sweeps,
  // command bus (launched on the CK falling edge)
  output logic        reset_n,
  output logic        cke,
  output logic        cs_n,
  output logic        act_n,
  output logic [17:0] a,
  output logic [1:0]  bg,
  output logic [1:0]  ba,
  output logic        odt,
  output logic        par,
  output logic        ten,
  // data pins
  inout  wire  [63:0] dq,
  inout  wire  [7:0]  dqs_t,
  inout  wire  [7:0]  dqs_c,
  inout  wire  [7:0]  dm_n,
  input  wire         alert_bus,
  input  logic [80:0] odt_st,         // component 0: {tdqs on, rtt_tdqs, rtt_dqs1, rtt_dqs0, rtt_dq1, rtt_dq0} (ohms, 0 = Hi-Z)
  output logic [7:0]  temp_c,         // case temperature (255 = not controlled)
  output int          ck_hi,
  output int          ck_lo
);
`include "ddr4_params.svh"
  localparam bit X16 = (P_DQ_BITS == 16);
  localparam bit X4  = (P_DQ_BITS == 4);
  localparam int TW  = X4 ? 4 : 8;            // CRC tree width (DQ per tree)
  localparam int NT  = 64 / TW;               // trees per channel
  localparam int RST_CYC = (RESET_PS + P_TCK_PS - 1) / P_TCK_PS + 8;
  localparam int CKE_CYC = (CKE_PS + P_TCK_PS - 1) / P_TCK_PS + 8;
  localparam int MAXSTEPS = 64;

  // ------------------------------------------------------------------ state
  int  tck = P_TCK_PS;
  // timings in nCK at the clock in effect (the frequency-change test switches them to the second operating point)
  int  t_rcd = P_TRCD, t_rp = P_TRP, t_wr = P_TWR, t_rfc = P_TRFC, t_mod = P_TMOD, t_mrd = P_TMRD, t_xs = P_TXS, t_xsdll = P_TXSDLL,
       t_dllk = P_TDLLK, t_cksre = P_TCKSRE, t_ckesr = P_TCKESR, t_cksrx = P_TCKSRX, t_xp = P_TXP;
  int  cyc = 0;
  int  cl_v = P_CL, cwl_v = P_CWL, al_v = P_AL;
  int  icl = P_CL, icwl = P_CWL;       // CL / CWL the next initialization programs (the opcodes in mrv[] must match)
  int  pl_n = 0;                       // CA parity latency in effect (0 = parity off)
  int  cal_n = 0;                      // CAL in effect
  bit  rd_dbi_on = 0, wr_dbi_on = 0, dm_on = 0, crc_on = 0, wpre2 = 0, dlloff = 0;
  int  wl = P_CWL + P_AL, rl = P_CL + P_AL;
  bit  par_on = 0, par_flip = 0, cmdp = 0;
  bit  gd_on = 0;                      // gear-down (2N) command timing
  int  gd_sync = 0;                    // sampled edge of the gear-down sync pulse: 2N commands start on edges of its parity
  int  ce = 0;                         // sampling edge (value of cyc) of the command issued last
  logic [17:0] mrv [0:6];              // the opcodes the next initialization programs (and the current state, updated by mrs())
  logic [17:0] mrs_cur [0:6];

  logic n_cke = 1, n_cs = 1, n_act = 1, n_odt = 0, n_par = 0, n_reset = 1, n_ten = 0;
  logic [17:0] n_a = 18'h1c000;
  logic [1:0] n_bg = 0, n_ba = 0;
  initial begin
    reset_n = 1; cke = 1; cs_n = 1; act_n = 1; a = 18'h1c000; bg = 0; ba = 0; odt = 0; par = 0; ten = 0;
    done = 0; n_checks = 0; n_fail = 0; n_tests = 0; n_wr = 0; n_rd = 0; n_wl_sweeps = 0; temp_c = 8'd255;
    ck_hi = P_TCK_PS - P_TCK_PS / 2; ck_lo = P_TCK_PS / 2;
  end
  always @(negedge ck) begin
    reset_n <= n_reset; cke <= n_cke; cs_n <= n_cs; act_n <= n_act; a <= n_a; bg <= n_bg; ba <= n_ba;
    odt <= n_odt; par <= n_par; ten <= n_ten;
  end

  // ------------------------------------------------------------------ write drivers (per lane delayed) and read capture
  // raw drivers (controller CK domain) -> delayed per lane -> pins
  logic [63:0] dq_raw = 0, dq_del = 0;
  logic [7:0]  dm_raw = 8'hff, dm_del = 8'hff;
  logic [7:0]  dqs_raw = 0, dqs_del = 0;
  logic [7:0]  dq_oe_raw = 0, dq_oe_del = 0;
  logic [7:0]  dm_oe_raw = 0, dm_oe_del = 0;
  logic [7:0]  dqs_oe_raw = 0, dqs_oe_del = 0;
  int wdly [0:7];
  int cap_dly [0:7];
  initial for (int l = 0; l < 8; l++) begin wdly[l] = 0; cap_dly[l] = P_TCK_PS / 4; end

  genvar gl, gb;
  generate for (gl = 0; gl < 8; gl++) begin : g_lane
    always @(dq_raw[8*gl +: 8]) dq_del[8*gl +: 8] <= #(wdly[gl]) dq_raw[8*gl +: 8];
    always @(dm_raw[gl]) dm_del[gl] <= #(wdly[gl]) dm_raw[gl];
    always @(dqs_raw[gl]) dqs_del[gl] <= #(wdly[gl]) dqs_raw[gl];
    always @(dq_oe_raw[gl]) dq_oe_del[gl] <= #(wdly[gl]) dq_oe_raw[gl];
    always @(dm_oe_raw[gl]) dm_oe_del[gl] <= #(wdly[gl]) dm_oe_raw[gl];
    always @(dqs_oe_raw[gl]) dqs_oe_del[gl] <= #(wdly[gl]) dqs_oe_raw[gl];
    for (gb = 0; gb < 8; gb++) begin : g_bit
      assign dq[8*gl + gb] = dq_oe_del[gl] ? dq_del[8*gl + gb] : 1'bz;
    end
    assign dm_n[gl] = dm_oe_del[gl] ? dm_del[gl] : 1'bz;
    assign dqs_t[gl] = dqs_oe_del[gl] ? dqs_del[gl] : 1'bz;
    assign dqs_c[gl] = dqs_oe_del[gl] ? ~dqs_del[gl] : 1'bz;
  end endgenerate

  logic ck90 = 0;
  always @(ck) ck90 <= #(tck / 4) ck;

  // read capture: raw DQS edges inside the window are re-timed by cap_dly[lane] and sample DQ / DBI_n at the delayed edge
  bit cap_win = 0;
  bit cap_rise [0:7];
  logic [7:0] cap_tog_n = 0;
  logic [7:0] cap_tog = 0;
  logic [7:0] cap_q [0:7][0:15];
  logic       cap_m [0:7][0:15];
  int         cap_n [0:7];
  initial for (int l = 0; l < 8; l++) begin cap_rise[l] = 0; cap_n[l] = 0; end
  generate for (gl = 0; gl < 8; gl++) begin : g_cap
    always @(dqs_t[gl]) begin
      if (cap_win && (dqs_t[gl] === 1'b1 || dqs_t[gl] === 1'b0)) begin
        if (dqs_t[gl] === 1'b1) cap_rise[gl] = 1;
        if (cap_rise[gl]) begin
          cap_tog_n[gl] = ~cap_tog_n[gl];
          cap_tog[gl] <= #(cap_dly[gl]) cap_tog_n[gl];
        end
      end
    end
    always @(cap_tog[gl]) begin
      if (cap_n[gl] < 16) begin
        cap_q[gl][cap_n[gl]] = dq[8*gl +: 8];
        cap_m[gl][cap_n[gl]] = dm_n[gl];
        cap_n[gl] = cap_n[gl] + 1;
      end
    end
  end endgenerate

  // ALERT_n monitor: pulses of the wired net (low = a device drives it)
  int  alert_n_cnt = 0;
  time alert_fall_t = 0;
  int  alert_w_ps = 0;                 // width of the last complete pulse
  bit  alert_low = 0;
  int  inj_crc = 0, inj_par = 0;       // errors injected (the devices must each detect them: the gate compares the counts)
  always @(alert_bus) begin
    if (alert_bus === 1'b0) begin
      if (!alert_low) begin alert_low = 1; alert_n_cnt = alert_n_cnt + 1; alert_fall_t = $time; end
    end else if (alert_low) begin
      alert_low = 0; alert_w_ps = $time - alert_fall_t;
    end
  end
  // DQS_t[0] rising edges (read preamble training)
  bit  rpt_mon = 0;
  int  rpt_n = 0;
  time rpt_t [0:15];
  always @(dqs_t[0]) if (rpt_mon && dqs_t[0] === 1'b1 && rpt_n < 16) begin rpt_t[rpt_n] = $time; rpt_n = rpt_n + 1; end

  // ------------------------------------------------------------------ small helpers
  task automatic say(input string s);
    $display("DDR4 BFM [%0d] %s", cyc, s);
  endtask

  task automatic chk(input bit ok, input string what);
    n_checks = n_checks + 1;
    if (!ok) begin
      n_fail = n_fail + 1;
      if (n_fail <= 60) $display("DDR4 BFM FAIL [cyc %0d t=%0t]: %s", cyc, $time, what);
    end
  endtask

  function automatic logic [63:0] rnd(input logic [63:0] s);
    logic [63:0] x;
    x = s;
    x = x ^ (x << 13);
    x = x ^ (x >> 7);
    x = x ^ (x << 17);
    return x;
  endfunction

  // byte lane index of the first byte of the component that carries lane l (x16: two lanes per component, x4: two per lane)
  function automatic int lc_of_lane(input int l);
    return X16 ? 2 * (l / 2) : l;
  endfunction
  function automatic int skew_of_lane(input int l);
    return SKEW_BASE + FLYBY * lc_of_lane(l);
  endfunction
  function automatic int dqsq_of_lane(input int l);
    return DQSQ_BASE + DQSQ_STEP * lc_of_lane(l);
  endfunction

  task automatic set_lat();
    int cl_e;
    cl_e = cl_v;
    wl = cwl_v + al_v + pl_n;
    rl = cl_e + al_v + pl_n;
    if (dlloff) rl = rl - 1;
  endtask

  // ------------------------------------------------------------------ slots and commands
  task automatic pins_des();
    n_cs = 1; n_act = 1; n_a = 18'h1c000; n_bg = 0; n_ba = 0;
  endtask

  task automatic slot();
    logic p;
    p = ^{n_act, n_a[16:0], n_bg, n_ba};
    if (par_on) begin
      n_par = p ^ (cmdp & par_flip);
      if (cmdp) par_flip = 0;
    end else n_par = 0;
    cmdp = 0;
    @(posedge ck);
    cyc = cyc + 1;
  endtask

  task automatic idle(input int n);
    repeat (n) begin pins_des(); slot(); end
  endtask

  // emit the command held in n_act/n_a/n_bg/n_ba: CS_n low in this slot (1N), or CAL slots earlier than the pins, or held for
  // two slots (gear-down); sets ce = the edge at which the command pins are sampled
  task automatic emit();
    logic [17:0] sa; logic sact; logic [1:0] sbg, sba;
    sa = n_a; sact = n_act; sbg = n_bg; sba = n_ba;
    if (cal_n > 0) begin
      pins_des(); n_cs = 0; slot();
      repeat (cal_n - 1) begin pins_des(); slot(); end
      n_a = sa; n_act = sact; n_bg = sbg; n_ba = sba; n_cs = 1; cmdp = 1; slot();
    end else if (gd_on) begin
      // 2N: the command (pins and CS_n) is held for two clocks starting on an edge of the sync pulse's parity
      while (((cyc + 1 - gd_sync) % 2) != 0) begin pins_des(); slot(); end
      n_a = sa; n_act = sact; n_bg = sbg; n_ba = sba;
      n_cs = 0; cmdp = 1; slot();
      n_cs = 0; slot();
      ce = cyc - 1;
    end else begin
      n_cs = 0; cmdp = 1; slot();
    end
    if (!gd_on) ce = cyc;
  endtask

  bit pda_mrs_mode = 0;                // the MRS is PDA-qualified: it may not reach every component (mrs_cur is not updated)
  task automatic c_mrs(input int n, input logic [17:0] op);
    n_act = 1; n_a = {4'b0, op[13:0]}; n_bg = {1'b0, n[2]}; n_ba = n[1:0];
    emit();
    if (n == 4 && !pda_mrs_mode) begin
      // CAL takes effect after the MRS that programs it (that MRS itself uses the old setting)
      case (op[8:6])
        3'd1: cal_n = 3; 3'd2: cal_n = 4; 3'd3: cal_n = 5; 3'd4: cal_n = 6; 3'd5: cal_n = 8; default: cal_n = 0;
      endcase
    end
    if (n < 7 && !pda_mrs_mode) mrs_cur[n] = op;
    if (n == 5) begin
      // parity latency mode: the MRS that enables it is not checked, the one that disables it is
      case (op[2:0])
        3'd1: pl_n = 4; 3'd2: pl_n = 5; 3'd3: pl_n = 6; 3'd4: pl_n = 8; default: pl_n = 0;
      endcase
      par_on = (pl_n != 0);
      set_lat();
    end
  endtask
  task automatic c_act(input int g, input int b, input logic [17:0] row);
    n_act = 0; n_a = row; n_bg = g[1:0]; n_ba = b[1:0];
    emit();
  endtask
  // column command: col in A9:A0, A10 = auto precharge, A12 = BC_n (1 = BL8)
  task automatic c_col(input bit is_wr, input int g, input int b, input int col, input bit bc4, input bit apre);
    n_act = 1; n_a = 18'h1c000; n_a[16:14] = is_wr ? 3'b100 : 3'b101;
    n_a[9:0] = col[9:0]; n_a[10] = apre; n_a[12] = !bc4;
    n_bg = g[1:0]; n_ba = b[1:0];
    emit();
  endtask
  task automatic c_pre(input int g, input int b);
    n_act = 1; n_a = 18'h1c000; n_a[16:14] = 3'b010; n_a[10] = 0; n_bg = g[1:0]; n_ba = b[1:0];
    emit();
  endtask
  task automatic c_prea();
    n_act = 1; n_a = 18'h1c000; n_a[16:14] = 3'b010; n_a[10] = 1; n_bg = 0; n_ba = 0;
    emit();
  endtask
  task automatic c_ref();
    n_act = 1; n_a = 18'h1c000; n_a[16:14] = 3'b001; n_bg = 0; n_ba = 0;
    emit();
  endtask
  task automatic c_zqcl();
    n_act = 1; n_a = 18'h1c000; n_a[16:14] = 3'b110; n_a[10] = 1; n_bg = 0; n_ba = 0;
    emit();
  endtask
  // MPR page-0 style write: WR with the 8 data bits on A7:A0 (MPR mode only), BA1:BA0 = location
  task automatic c_nop();
    n_act = 1; n_a = 18'h1c000; n_bg = 0; n_ba = 0;
    emit();
  endtask

  // REFRESH housekeeping at the start of a test: all banks idle, one refresh (keeps the device's refresh debt near zero)
  task automatic refresh_now();
    c_prea(); idle(t_rp + 2);
    c_ref(); idle(t_rfc + 4);
  endtask

  // mode register write with generous spacing (tMOD plus the parity / CAL extras); mr_wait is the idle after it
  int mr_gap_extra = 0;
  task automatic mrs(input int n, input logic [17:0] op);
    c_mrs(n, op);
    idle(t_mod + 16 + pl_n + cal_n + mr_gap_extra);
  endtask

  // full power-up and initialization (3.3.1) of the device with the opcodes in mrv[] (MR3, MR6, MR5, MR4, MR2, MR1, MR0, ZQCL)
  task automatic init_device();
    int order [0:6];
    order[0] = 3; order[1] = 6; order[2] = 5; order[3] = 4; order[4] = 2; order[5] = 1; order[6] = 0;
    par_on = 0; pl_n = 0; cal_n = 0; gd_on = 0; par_flip = 0; cmdp = 0; rd_dbi_on = 0; wr_dbi_on = 0; dm_on = 0; crc_on = 0;
    wpre2 = 0; dlloff = 0; n_odt = 0;
    for (int l = 0; l < 8; l++) begin wdly[l] = SKEW_BASE; cap_dly[l] = tck * 3 / 20; end
    pins_des();
    n_cke = 0; idle(12);
    n_reset = 0; idle(RST_CYC);
    n_reset = 1; idle(CKE_CYC);
    n_cke = 1; idle(P_TXPR + 2);
    for (int i = 0; i < 7; i++) begin
      c_mrs(order[i], mrv[order[i]]);
      idle(t_mrd - 1 + (i == 6 ? t_mod : 0) + pl_n);
      if (i < 6) idle(8);
    end
    c_zqcl();
    idle(((P_TZQINIT > t_dllk) ? P_TZQINIT : t_dllk) + 2);
    cl_v = icl; cwl_v = icwl; al_v = P_AL;
    set_lat();
  endtask

  task automatic mr_defaults();
    mrv[0] = P_MR0; mrv[1] = P_MR1; mrv[2] = P_MR2; mrv[3] = P_MR3; mrv[4] = P_MR4; mrv[5] = P_MR5; mrv[6] = P_MR6;
    for (int i = 0; i < 7; i++) mrs_cur[i] = mrv[i];
    icl = P_CL; icwl = P_CWL;
  endtask

  // ------------------------------------------------------------------ write data path
  logic [63:0] wd_l [0:9];             // logical write data per beat (64 bits = the 8 byte lanes)
  logic [7:0]  wmask [0:9];            // per beat, bit l = byte lane l is masked (DM mode)
  logic [63:0] w_dq [0:9];             // on the wire (after DBI, with the CRC beats)
  logic [7:0]  w_dm [0:9];
  logic [63:0] rd_l [0:7];             // decoded read data
  int          rd_nb = 8;
  int          crc_tamper = -1;        // flip this wire bit (64 * beat + dq bit) before it is driven (CRC error injection)

  function automatic logic [7:0] crc8_tree(input logic [71:0] d);
    logic [7:0] c;
    logic fb;
    c = 8'h00;
    for (int n = 71; n >= 0; n--) begin
      fb = c[7] ^ d[n];
      c = {c[6:0], 1'b0};
      if (fb) c = c ^ 8'h07;
    end
    return c;
  endfunction

  // the CRC of one tree (tw DQ pins starting at DQ bit lo): D[8k+ui] = DQk at UI ui, D[64+ui] = DM_n/DBI_n; positions not
  // carried are 1 (JESD79-4C 4.16: x4 D[71:32]; DM/DBI disabled D[71:64]; BC4 transfers 4-7)
  function automatic logic [7:0] tree_crc(input int lo, input int tw, input int lane, input bit bc4, input bit dmu);
    logic [71:0] d;
    int un;
    d = {72{1'b1}};
    un = bc4 ? 4 : 8;
    for (int ui = 0; ui < un; ui++) begin
      for (int k = 0; k < tw; k++) d[8*k + ui] = w_dq[ui][lo + k];
      if (dmu) d[64 + ui] = w_dm[ui][lane];
    end
    return crc8_tree(d);
  endfunction

  // build the wire image from wd_l / wmask under the DM / DBI / CRC mode; returns the number of UIs
  function automatic int build_wire(input bit bc4);
    int nb, zeros;
    logic [7:0] by;
    logic dm;
    nb = bc4 ? 4 : 8;
    for (int i = 0; i < 10; i++) begin w_dq[i] = {64{1'b1}}; w_dm[i] = 8'hff; end
    for (int i = 0; i < nb; i++) begin
      for (int l = 0; l < 8; l++) begin
        by = wd_l[i][8*l +: 8];
        dm = 1'b1;
        if (wr_dbi_on) begin
          zeros = 0;
          for (int k = 0; k < 8; k++) if (!by[k]) zeros++;
          if (zeros > 4) begin by = ~by; dm = 1'b0; end
        end else if (dm_on) begin
          dm = ~wmask[i][l];
        end
        w_dq[i][8*l +: 8] = by;
        w_dm[i][l] = dm;
      end
    end
    if (crc_on) begin
      logic [7:0] cr;
      nb = 10;
      for (int t = 0; t < NT; t++) begin
        cr = tree_crc(TW * t, TW, (TW == 8) ? t : t / 2, bc4, (dm_on || wr_dbi_on) && !X4);
        if (X4) begin
          for (int k = 0; k < 4; k++) begin w_dq[8][4*t + k] = cr[k]; w_dq[9][4*t + k] = cr[k + 4]; end
        end else begin
          for (int k = 0; k < 8; k++) w_dq[8][8*t + k] = cr[k];
        end
      end
      if (crc_tamper >= 0) begin
        w_dq[crc_tamper / 64][crc_tamper % 64] = ~w_dq[crc_tamper / 64][crc_tamper % 64];
        crc_tamper = -1;
      end
    end
    return nb;
  endfunction

  // Drive the DQS / DQ / DM_n of a write whose command was sampled at edge `ce` (now): preamble from WL-1 (WL-2 with a 2 tCK
  // preamble), DQ centre-aligned (a quarter clock before each strobe edge), postamble 0.5 tCK. Returns immediately; the
  // driver runs in the background. `lane_mask` selects the byte lanes driven (DQS and DQ).
  task automatic drive_write(input int nb, input logic [7:0] lane_mask, input bit with_dm, input bit pda = 0);
    logic [63:0] dqs_l [0:9];
    logic [7:0]  dms_l [0:9];
    int          nbl, wll, pre;
    bit          dmo, pdao;
    logic [7:0]  lm;
    dqs_l = w_dq; dms_l = w_dm; nbl = nb; wll = wl - (cyc - ce); pre = wpre2 ? 2 : 1; dmo = with_dm; lm = lane_mask; pdao = pda;
    fork
      automatic logic [63:0] fq [0:9] = dqs_l;
      automatic logic [7:0]  fm [0:9] = dms_l;
      automatic int fnb = nbl;
      automatic int fwl = wll;
      automatic int fpre = pre;
      automatic bit fdm = dmo;
      automatic bit fpda = pdao;
      automatic logic [7:0] flm = lm;
      begin : dqs_proc
        repeat (fwl - fpre) @(posedge ck);
        dqs_raw = 8'h00; dqs_oe_raw = flm;
        repeat (fpre) @(posedge ck);
        for (int j = 0; j < fnb / 2; j++) begin
          dqs_raw = 8'hff;
          @(negedge ck);
          dqs_raw = 8'h00;
          if (j < fnb / 2 - 1) @(posedge ck);
        end
        @(posedge ck);
        dqs_oe_raw = 8'h00;
      end
      begin : dq_proc
        repeat (fwl - 1) @(posedge ck);
        if (fpda) begin
          // PDA: DQ0 (all DQ) is a static level from a clock before the first strobe edge to half a clock after the last
          dq_raw = fq[0]; dq_oe_raw = flm; dm_raw = fm[0]; dm_oe_raw = 8'h00;
          repeat (fnb / 2 + 1) @(posedge ck);
          @(negedge ck);
          dq_oe_raw = 8'h00;
        end else begin
        for (int i = 0; i < fnb; i++) begin
          if (i % 2 == 0) @(negedge ck90); else @(posedge ck90);
          dq_raw = fq[i]; dq_oe_raw = flm;
          dm_raw = fm[i]; dm_oe_raw = fdm ? flm : 8'h00;
        end
        if (fnb % 2 == 0) @(negedge ck90); else @(posedge ck90);
        dq_oe_raw = 8'h00; dm_oe_raw = 8'h00;
        end
      end
    join_none
  endtask

  // ------------------------------------------------------------------ read data path
  // capture window for a read sampled at the edge `ce` (now): open 5/8 tCK before the first beat (after the preamble toggle),
  // close half a clock after the last
  task automatic start_capture(input int nb);
    int rll, nbl, tk;
    rll = rl - (cyc - ce); nbl = nb; tk = tck;
    fork
      automatic int frl = rll;
      automatic int fnb = nbl;
      automatic int ftk = tk;
      begin
        repeat (frl - 1) @(posedge ck);
        #(ftk * 3 / 8);
        for (int l = 0; l < 8; l++) begin cap_n[l] = 0; cap_rise[l] = 0; end
        cap_win = 1;
        @(posedge ck);
        repeat (fnb / 2) @(posedge ck);
        #(ftk / 4);
        cap_win = 0;
      end
    join_none
  endtask

  // decode the captured beats into rd_l (read DBI: DBI_n low = inverted byte); returns the number of beats captured by lane 0
  function automatic int decode_read(input int nb);
    int n0;
    n0 = cap_n[0];
    for (int i = 0; i < 8; i++) rd_l[i] = 64'h0;
    for (int l = 0; l < 8; l++)
      for (int i = 0; i < nb && i < 16; i++) begin
        if (rd_dbi_on && cap_m[l][i] === 1'b0) rd_l[i][8*l +: 8] = ~cap_q[l][i];
        else rd_l[i][8*l +: 8] = cap_q[l][i];
      end
    return n0;
  endfunction

  // ------------------------------------------------------------------ memory-level helpers (sequential, generous gaps)
  task automatic open_row(input int g, input int b, input logic [17:0] row);
    c_act(g, b, row);
    idle(t_rcd + 2);
  endtask
  task automatic close_row(input int g, input int b);
    c_pre(g, b);
    idle(t_rp + 2);
  endtask

  logic [63:0] bmix = 64'd0;           // XORed into every directed-test seed: 0 unless +SEED=<n> differs from the parameter
  initial begin
    int v;
    if ($value$plusargs("SEED=%d", v)) bmix = 64'(v - SEED) * 64'h9e3779b97f4a7c15;
  end

  task automatic fill_data(input logic [63:0] seed, input int nb);
    logic [63:0] s;
    s = seed ^ bmix;
    for (int i = 0; i < 10; i++) begin
      s = rnd(s);
      wd_l[i] = s;
      s = rnd(s);
      wmask[i] = s[7:0];
    end
  endtask

  // one write burst to an open row; waits until the data is out and the write recovery has passed
  task automatic do_write(input int g, input int b, input int col, input bit bc4, input bit with_dm);
    int nb;
    nb = build_wire(bc4);
    c_col(1, g, b, col, bc4, 0);
    drive_write(nb, 8'hff, with_dm);
    n_wr = n_wr + 1;
    idle(wl + nb / 2 + 2 + t_wr + 8);
  endtask

  // one read burst of an open row, results decoded into rd_l
  task automatic do_read(input int g, input int b, input int col, input bit bc4, output int ncap);
    int nb;
    nb = bc4 ? 4 : 8;
    c_col(0, g, b, col, bc4, 0);
    start_capture(nb);
    n_rd = n_rd + 1;
    idle(rl + nb / 2 + 8);
    ncap = decode_read(nb);
  endtask

  // compare rd_l with wd_l (logical data); bytes masked by DM keep `old`
  task automatic cmp_read(input string what, input int nb, input bit use_mask, input logic [63:0] old, input int ncap);
    bit ok;
    logic [63:0] e;
    chk(ncap == nb, {what, ": beats captured"});
    for (int i = 0; i < nb; i++) begin
      e = wd_l[i];
      if (use_mask) for (int l = 0; l < 8; l++) if (wmask[i][l]) e[8*l +: 8] = old[8*l +: 8];
      ok = (rd_l[i] === e);
      chk(ok, $sformatf("%s beat %0d: got %h want %h", what, i, rd_l[i], e));
    end
  endtask

  // write + read back one burst with the current options (an open row is required)
  task automatic wr_rd_check(input string what, input int g, input int b, input int col, input bit bc4, input logic [63:0] seed);
    int ncap;
    fill_data(seed, 8);
    do_write(g, b, col, bc4, dm_on);
    do_read(g, b, col, bc4, ncap);
    cmp_read(what, bc4 ? 4 : 8, 0, 64'h0, ncap);
  endtask

  // a small mixed memory test under the current options: rows/banks/bursts, BL8 and BC4
  task automatic mem_test(input string what, input int n, input logic [63:0] seed);
    logic [63:0] s;
    int g, b, col;
    bit bc4;
    s = seed ^ bmix;
    for (int i = 0; i < n; i++) begin
      s = rnd(s);
      g = (P_BANK_GROUPS == 2) ? int'(s[0]) : int'(s[1:0]);
      b = int'(s[3:2]);
      bc4 = (P_BL_MODE == 2) ? 1 : (P_BL_MODE == 1) ? s[4] : 0;
      col = int'(s[13:5]) & 10'h3f8;
      if (bc4) col = col | (s[14] ? 4 : 0);
      open_row(g, b, 18'(s[30:20]));
      wr_rd_check($sformatf("%s #%0d", what, i), g, b, col, bc4, rnd(s));
      close_row(g, b);
    end
  endtask

  // ------------------------------------------------------------------ test bodies (see the end of the file)
  int tmask = -1;
  bit dbg = 0;                         // +DBG: extra trace lines of the tests
  int neg = 0;                         // +NEG=<n>, n >= 11: one deliberate violation of the rule of feature test n (see ddr4_bfm_tests*.svh)
  initial begin
    if (!$value$plusargs("TESTMASK=%h", tmask)) tmask = -1;
    if (!$value$plusargs("NEG=%d", neg)) neg = 0;
    dbg = $test$plusargs("DBG");
  end
`include "ddr4_bfm_tests.svh"

  initial begin
    mr_defaults();
    wait (start === 1'b1);
    run_all_tests();
    $display("DDR4 BFM EXPECTED-DETECTIONS: CRC(error) %0d PARITY(error) %0d", inj_crc, inj_par * NCOMP);
    done = 1;
  end
endmodule
