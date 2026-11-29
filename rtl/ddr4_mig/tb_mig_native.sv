// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// E2E testbench of the MIG-shaped shell on the native application interface: user-style random traffic (writes with byte masks,
// reads, write data with the command or before it (PG150 allows up to two clocks after it too)) against a scoreboard, instantiating the shell exactly like the AMD IP
// (module ddr4_0 from tools/mig/gen_shell.py). The DRAM side is eight (nine with -DECC) DDR4 component models (module ddr4_comp,
// tools/ddr4/gen_shell.py) on the shell's c0_ddr4_* pins; with +DDR4_PATH=fast the pins are not used (the devices stay idle).
//
// Prints   MIG: PASS (<reads> reads checked, <writes> writes, <ui cycles> ui cycles)   or   MIG: FAIL ...
// Plusargs: +NTXN=<n>, +SEED=<n>, +MIG_NEG=<1..10> (controller timing bug), +MISUSE=<1..5> (application protocol misuse, PG150 rules
//   of docs/ref/mig_ddr4_ports.md: 1 reserved app_cmd MIG-CMD-2, 2 request withdrawn MIG-CMD-1, 3 write data without app_wdf_end
//   MIG-WR-1, 4 write data 8 clocks after its command MIG-WR-2, 5 unknown app_addr MIG-X-1).
// Ranks: -D NRANK=<1|2|4> -D CKW=<CK pairs> -D TCKPS=<tCK>: the shell has one cs_n / cke / odt per rank (the DIMM configurations), the components
// are NRANK x LANES, the application address carries the rank above the row (PG150 Table 4-10).
`timescale 1ps/1ps
`ifndef NRANK
`define NRANK 1
`endif
`ifndef CKW
`define CKW 1
`endif
`ifndef TCKPS
`define TCKPS 750
`endif
// -D X16: four x16 components per rank (mig_x64_x16part: one bank group bit); -D BGW=<bank group bits>; -D SECLK: the single-ended system clock (c0_sys_clk_i)
`ifndef BGW
`define BGW 2
`endif
// -D EYEBRD: the DRAM components carry the DQ data eye and the per bit board of docs/design/ddr4-mig.md (training): needs a component shell generated
// with `gen_shell.py --eye` (tools/mig/build.sh does that for -D EYEBRD); -D G2400 / G3200: the speed grade of the shell and the components
`ifdef EYEBRD
`define EYEP , .EYE(1), .EYE_LANE(LANE), .EYE_OFF_STEP(8), .EYE_LATE_STEP(LATE_STEP), .EYE_HOLD(HOLD_PS), .WR_SK_BASE(WSB), .WR_SK_STEP(WSS), .RD_SK_STEP(RSS)
`define EYEPORT , .CALIB_DONE(calib)
`else
`define EYEP
`define EYEPORT
`endif
module tb;
  parameter int NTXN = 2000;
  parameter int SEED = 1;
  parameter int RESET_PS = 2000000;
  parameter int CKE_PS = 2000000;
  parameter int TCK_PS = `TCKPS;
  localparam int NR = `NRANK;
  localparam int CKW = `CKW;
  localparam int RB = (NR == 4) ? 2 : (NR == 2) ? 1 : 0;
  localparam int BGW = `BGW;
  // the board (the PHY's calibration engine trains against it, crates/ddr4-dfi/src/train.rs): the clock and the command bus reach component k of a
  // rank FLYBY_BASE + FLYBY_STEP * lane ps late (fly-by routing), its read data trails DQS by DQSQ_BASE + DQSQ_STEP * lane ps; BAD_LANE: a lane whose
  // read data is 1500 ps late (an untrainable board: the capture cannot reach it)
  parameter int FLYBY_BASE = 150;
  parameter int FLYBY_STEP = 6;
  parameter int DQSQ_BASE = 100;
  parameter int DQSQ_STEP = 12;
  parameter int BAD_LANE = -1;
  localparam string GRADE_S = (TCK_PS == 1071) ? "DDR4-1866M" : (TCK_PS == 833) ? "DDR4-2400R" : (TCK_PS == 625) ? "DDR4-3200AA" : "DDR4-2666U";
  // the board of an EYEBRD run (the same pattern as crates/ddr4-dfi/tests/eye_train.rs): DQ b of lane l reaches the component WSB + WSS * ((5 b + 3 l) mod 8)
  // ps after its DQS and the PHY RSS * ((3 b + l) mod 8) ps after the lane's read data; the components' receivers sit +-16 ps off their strobe (tDQS2DQ),
  // read data is final LATE_STEP * b ps after the strobe edge and valid until HOLD_PS (0.8 UI)
  localparam int WSB = (TCK_PS > 700) ? 20 : 15;
  localparam int WSS = (TCK_PS > 700) ? 19 : 12;
  localparam int RSS = (TCK_PS > 700) ? 11 : 5;
  localparam int LATE_STEP = (TCK_PS > 700) ? 5 : 2;
  localparam int HOLD_PS = TCK_PS * 4 / 10;
  parameter int MAXUI = 2000000;
`ifdef ECC
  localparam int LANES = 9;
`else
  localparam int LANES = 8;
`endif
  localparam int NP = 48;

  // system clock and reset (the shell generates its own memory clock; the system clock is only the board's reference)
  logic sys_clk_p = 0, sys_clk_n = 1;
  initial forever begin #1667 sys_clk_p = ~sys_clk_p; sys_clk_n = ~sys_clk_n; end
  logic sys_rst = 1;
  initial begin #200000 sys_rst = 0; end

  wire [16:0] adr;
  wire [1:0] ba;
  wire [`BGW-1:0] bg;
  wire [NR-1:0] cke, cs_n, odt;
  wire [CKW-1:0] ck_c, ck_t;
  wire reset_n, act_n;
  wire [LANES-1:0] dm, dqs_c, dqs_t;
  wire [8*LANES-1:0] dq;
  wire ui, ui_rst, calib;
  logic app_en = 0, app_hi_pri = 0, wdf_wren = 0, wdf_end = 0;
  logic [2:0] app_cmd = 0;
  logic [28+RB:0] app_addr = 0;
  logic [511:0] wdf_data = 0;
  logic [63:0] wdf_mask = 0;
  wire app_rdy, wdf_rdy, rd_valid, rd_end;
  wire [511:0] rd_data;
`ifdef ECC
  wire [51:0] ecc_err_addr; wire [7:0] ecc_single, ecc_multiple;
`endif

  ddr4_0 #(
`ifdef G2400
    .GRADE("DDR4-2400R"),
`endif
`ifdef G3200
    .GRADE("DDR4-3200AA"),
`endif
    .RESET_PS(RESET_PS), .CKE_PS(CKE_PS), .TCK_PS(TCK_PS)) dut (
`ifdef SECLK
    .c0_init_calib_complete(calib), .dbg_clk(), .c0_sys_clk_i(sys_clk_p), .dbg_bus(),
`else
    .c0_init_calib_complete(calib), .dbg_clk(), .c0_sys_clk_p(sys_clk_p), .c0_sys_clk_n(sys_clk_n), .dbg_bus(),
`endif
    .c0_ddr4_adr(adr), .c0_ddr4_ba(ba), .c0_ddr4_cke(cke), .c0_ddr4_cs_n(cs_n), .c0_ddr4_dm_dbi_n(dm), .c0_ddr4_dq(dq),
    .c0_ddr4_dqs_c(dqs_c), .c0_ddr4_dqs_t(dqs_t), .c0_ddr4_odt(odt), .c0_ddr4_bg(bg), .c0_ddr4_reset_n(reset_n),
    .c0_ddr4_act_n(act_n), .c0_ddr4_ck_c(ck_c), .c0_ddr4_ck_t(ck_t), .c0_ddr4_ui_clk(ui), .c0_ddr4_ui_clk_sync_rst(ui_rst),
    .c0_ddr4_app_en(app_en), .c0_ddr4_app_hi_pri(app_hi_pri), .c0_ddr4_app_wdf_end(wdf_end), .c0_ddr4_app_wdf_wren(wdf_wren),
    .c0_ddr4_app_rd_data_end(rd_end), .c0_ddr4_app_rd_data_valid(rd_valid), .c0_ddr4_app_rdy(app_rdy),
`ifdef X16
    .c0_ddr4_app_ref_req(1'b0), .c0_ddr4_app_ref_ack(), .c0_ddr4_app_zq_req(1'b0), .c0_ddr4_app_zq_ack(),
`endif
    .c0_ddr4_app_wdf_rdy(wdf_rdy), .c0_ddr4_app_addr(app_addr), .c0_ddr4_app_cmd(app_cmd), .c0_ddr4_app_wdf_data(wdf_data),
`ifdef ECC
    .c0_ddr4_app_wdf_mask(wdf_mask), .c0_ddr4_app_rd_data(rd_data), .sys_rst(sys_rst),
    .c0_ddr4_ecc_err_addr(ecc_err_addr), .c0_ddr4_ecc_single(ecc_single), .c0_ddr4_ecc_multiple(ecc_multiple),
    .c0_ddr4_app_correct_en_i(1'b1));
`else
    .c0_ddr4_app_wdf_mask(wdf_mask), .c0_ddr4_app_rd_data(rd_data), .sys_rst(sys_rst));
`endif

  // the DRAM components: one x8 per byte lane and rank; the data nets are shared by the ranks
  wire alert_bus;
  wire [80:0] odt_st [0:NR-1][0:LANES-1];
  wire [1:0] drv_c [0:NR-1][0:LANES-1];
  genvar c, rk;
  generate
    for (rk = 0; rk < NR; rk++) begin : g_rank
`ifdef X16
      for (c = 0; c < LANES / 2; c++) begin : g_dev
        localparam int LANE = 2 * c;
        localparam int SK = FLYBY_BASE + FLYBY_STEP * LANE;
        localparam int DQSQ = (LANE == BAD_LANE) ? 1500 : DQSQ_BASE + DQSQ_STEP * LANE;
        wire d_ck_t, d_ck_c, d_cke, d_cs_n, d_odt, d_act_n;
        wire [16:0] d_adr;
        wire [BGW-1:0] d_bg;
        wire [1:0] d_ba;
        assign #(SK) d_ck_t = ck_t[rk * CKW / NR];
        assign #(SK) d_ck_c = ck_c[rk * CKW / NR];
        assign #(SK) d_cke = cke[rk];
        assign #(SK) d_cs_n = cs_n[rk];
        assign #(SK) d_odt = odt[rk];
        assign #(SK) d_act_n = act_n;
        assign #(SK) d_adr = adr;
        assign #(SK) d_bg = bg;
        assign #(SK) d_ba = ba;
        ddr4_comp #(.GRADE(GRADE_S), .TCK_PS(TCK_PS), .FAST_RESET_PS(RESET_PS), .FAST_CKE_PS(CKE_PS), .tDQSQ_PS(DQSQ) `EYEP) dev (
          .CK_t(d_ck_t), .CK_c(d_ck_c), .CKE(d_cke), .CS_n(d_cs_n), .ODT(d_odt), .ACT_n(d_act_n),
          .RAS_n_A16(d_adr[16]), .CAS_n_A15(d_adr[15]), .WE_n_A14(d_adr[14]), .BG(d_bg[0]), .BA(d_ba),
          .A({d_adr[13], d_adr[11], d_adr[9:0]}), .A10_AP(d_adr[10]), .A12_BC_n(d_adr[12]), .RESET_n(reset_n),
          .DQ(dq[16*c+15:16*c]), .DQSL_t(dqs_t[2*c]), .DQSL_c(dqs_c[2*c]), .DQSU_t(dqs_t[2*c+1]), .DQSU_c(dqs_c[2*c+1]),
          .DML_n_DBIL_n(dm[2*c]), .DMU_n_DBIU_n(dm[2*c+1]),
          .PAR(1'b0), .ALERT_n(alert_bus), .TEN(1'b0), .TEMP_C(8'd255), .ODT_STATE(odt_st[rk][c]), .DRV_STATE(drv_c[rk][c]) `EYEPORT);
      end
`else
      for (c = 0; c < LANES; c++) begin : g_dev
        localparam int LANE = c;
        localparam int SK = FLYBY_BASE + FLYBY_STEP * LANE;
        localparam int DQSQ = (LANE == BAD_LANE) ? 1500 : DQSQ_BASE + DQSQ_STEP * LANE;
        wire tdqs_c_nc;
        wire d_ck_t, d_ck_c, d_cke, d_cs_n, d_odt, d_act_n;
        wire [16:0] d_adr;
        wire [BGW-1:0] d_bg;
        wire [1:0] d_ba;
        assign #(SK) d_ck_t = ck_t[rk * CKW / NR];
        assign #(SK) d_ck_c = ck_c[rk * CKW / NR];
        assign #(SK) d_cke = cke[rk];
        assign #(SK) d_cs_n = cs_n[rk];
        assign #(SK) d_odt = odt[rk];
        assign #(SK) d_act_n = act_n;
        assign #(SK) d_adr = adr;
        assign #(SK) d_bg = bg;
        assign #(SK) d_ba = ba;
        ddr4_comp #(.GRADE(GRADE_S), .TCK_PS(TCK_PS), .FAST_RESET_PS(RESET_PS), .FAST_CKE_PS(CKE_PS), .tDQSQ_PS(DQSQ) `EYEP) dev (
          .CK_t(d_ck_t), .CK_c(d_ck_c), .CKE(d_cke), .CS_n(d_cs_n), .ODT(d_odt), .ACT_n(d_act_n),
          .RAS_n_A16(d_adr[16]), .CAS_n_A15(d_adr[15]), .WE_n_A14(d_adr[14]), .BG(d_bg), .BA(d_ba),
          .A({d_adr[13], d_adr[11], d_adr[9:0]}), .A10_AP(d_adr[10]), .A12_BC_n(d_adr[12]), .RESET_n(reset_n),
          .DQ(dq[8*c+7:8*c]), .DQS_t(dqs_t[c]), .DQS_c(dqs_c[c]), .DM_n_DBI_n_TDQS_t(dm[c]), .TDQS_c(tdqs_c_nc),
          .PAR(1'b0), .ALERT_n(alert_bus), .TEN(1'b0), .TEMP_C(8'd255), .ODT_STATE(odt_st[rk][c]), .DRV_STATE(drv_c[rk][c]) `EYEPORT);
      end
`endif
    end
  endgenerate

  // ---------------------------------------------------------------- rank monitors (NR > 1)
  // RANK_BUS: two ranks, or a rank and the controller's PHY, driving DQS / DQ together. RANK_ODT: the termination of every rank at every clock
  // (JESD79-4C 5, see rtl/ddr4_ref_ctrl/tb_ddr4.sv): 0 inside a read's disable window, RTT_WR inside a write's window, RTT_NOM when the ODT pin
  // was sampled high WL - 2 clocks earlier, else the rank's own RTT_PARK (60 / 120 / 40 / 80 ohm for rank 0..3).
  localparam int CLV = (TCK_PS == 1071) ? 13 : 17;
  localparam int CWLV = (TCK_PS == 1071) ? 10 : 12;
  int n_bus_bad = 0, n_odt_chk = 0, n_odt_bad = 0, n_rank_cas = 0, last_rank_cas = 0;
  bit fastp;                                   // +DDR4_PATH=fast: no pins, the rank monitors have nothing to watch
  initial fastp = $test$plusargs("DDR4_PATH=fast");
  generate if (NR > 1) begin : g_rankmon
    wire [NR-1:0] drv;
    for (genvar r = 0; r < NR; r++) begin : g_d
      wire [LANES-1:0] any_l;
      for (genvar l = 0; l < LANES; l++) begin : g_l
        assign any_l[l] = |drv_c[r][l];
      end
      assign drv[r] = |any_l;
    end
    logic pend = 0;
    wire phy_drv = |dut.phy.dqs_oe;
    logic phy_post = 0;
    always @(negedge phy_drv) begin phy_post = 1; #(TCK_PS / 2); phy_post = 0; end
    always @(drv or phy_drv or phy_post) if (!pend) begin
      pend = 1;
      #1;
      pend = 0;
      // (calibration is excluded: write leveling has the device answer on DQ while the PHY drives DQS, MPR reads have the device drive both)
      if (calib === 1'b1 && ($countones(drv) + ((phy_drv === 1'b1 || phy_post) ? 1 : 0)) > 1) begin
        n_bus_bad++;
        if (n_bus_bad <= 10) $display("DDR4 RANK_BUS violated: at %0t drivers: ranks %b, controller %b (two drivers on DQS/DQ)", $time, drv, phy_drv);
      end
    end
    // the pins as the devices sample them: the rank monitor reads the shell's pins before every rising CK edge
    localparam int HN = 256;
    int PARK_OHM [0:3] = '{60, 120, 40, 80};
    int ecyc = 0, skip_until = 0;
    int rq_due [0:63];
    int rq_rk [0:63];
    int rq_n = 0;
    logic h_odt [0:NR-1][0:HN-1];
    logic h_rd [0:NR-1][0:HN-1];
    logic h_wr [0:NR-1][0:HN-1];
    logic parked = 0;
    initial for (int r = 0; r < NR; r++) for (int i = 0; i < HN; i++) begin h_odt[r][i] = 0; h_rd[r][i] = 0; h_wr[r][i] = 0; end
    always @(posedge ck_t[0]) begin
      ecyc++;
      for (int r = 0; r < NR; r++) begin
        h_odt[r][ecyc % HN] = (odt[r] === 1'b1);
        h_rd[r][(ecyc + HN / 2) % HN] = 0;
        h_wr[r][(ecyc + HN / 2) % HN] = 0;
      end
      if (cke[0] !== 1'b1) skip_until = ecyc + 200;
      for (int r = 0; r < NR; r++)
        if (cs_n[r] === 1'b0 && act_n === 1'b1 && (adr[16:14] === 3'b100 || adr[16:14] === 3'b101)) begin
          rq_due[rq_n % 64] = ecyc + ((adr[16:14] === 3'b101) ? CLV : CWLV) + 1;
          rq_rk[rq_n % 64] = r;
          rq_n++;
          if (r != last_rank_cas) n_rank_cas++;
          last_rank_cas = r;
          for (int k = 0; k < 6; k++) begin
            if (adr[16:14] === 3'b101) h_rd[r][(ecyc + CLV - 2 + k) % HN] = 1;
            else h_wr[r][(ecyc + CWLV - 2 + k) % HN] = 1;
          end
        end
    end
    always @(negedge ck_t[0]) if (calib && ecyc > 100) begin
      if (!parked) begin
        parked = 1;
        for (int r = 0; r < NR; r++) begin
          n_odt_chk++;
          if (int'(odt_st[r][0][15:0]) !== PARK_OHM[r]) begin
            n_odt_bad++;
            $display("DDR4 RANK_ODT violated: at %0t rank %0d idle RTT_DQ %0d ohm, expected its RTT_PARK %0d", $time, r, int'(odt_st[r][0][15:0]), PARK_OHM[r]);
          end
        end
      end
      if (ecyc > skip_until)
        for (int i = (rq_n > 48 ? rq_n - 48 : 0); i < rq_n; i++)
          if (rq_due[i % 64] == ecyc)
            for (int r = 0; r < NR; r++)
              if (r != rq_rk[i % 64] && !h_rd[r][ecyc % HN] && !h_wr[r][ecyc % HN]) begin
                n_odt_chk++;
                if (int'(odt_st[r][0][15:0]) !== 60) begin
                  n_odt_bad++;
                  if (n_odt_bad <= 10) $display("DDR4 RANK_ODT violated: at %0t clock %0d rank %0d is not terminated (%0d ohm, RTT_NOM 60 expected) during the burst of rank %0d", $time, ecyc, r, int'(odt_st[r][0][15:0]), rq_rk[i % 64]);
                end
              end
      if (ecyc > skip_until)
        for (int r = 0; r < NR; r++) begin
          int got, exp_v;
          got = int'(odt_st[r][0][15:0]);
          if (h_rd[r][ecyc % HN]) exp_v = 0;
          else if (h_wr[r][ecyc % HN]) exp_v = 120;
          else if (h_odt[r][(ecyc - (CWLV - 2) + HN) % HN]) exp_v = 60;
          else exp_v = PARK_OHM[r];
          n_odt_chk++;
          if (got !== exp_v) begin
            n_odt_bad++;
            if (n_odt_bad <= 10) $display("DDR4 RANK_ODT violated: at %0t clock %0d rank %0d RTT_DQ %0d ohm, expected %0d", $time, ecyc, r, got, exp_v);
          end
        end
    end
  end endgenerate

  // ---------------------------------------------------------------- user logic
  logic [31:0] xs = 32'h2545f491 ^ SEED;
  function automatic logic [31:0] rnd();
    xs ^= xs << 13; xs ^= xs >> 17; xs ^= xs << 5;
    return xs;
  endfunction

  int ntxn = NTXN;
  int misuse = 0, neg_dummy;
  logic [28+RB:0] pool [0:NP-1];
  logic pool_valid [0:NP-1];
  logic [511:0] model [0:NP-1];
  logic [511:0] wq_d [0:63];
  logic [63:0] wq_m [0:63];
  int wq_h = 0, wq_t = 0;
  logic [511:0] eq [0:127];
  int eq_h = 0, eq_t = 0;
  logic cur_v = 0, cur_wr = 0;
  int cur_p = 0;
  logic [511:0] cur_d;
  logic [63:0] cur_m;
  logic wd_v = 0, wd_pend = 0;
  int wd_hold = 0;
  int issued = 0, n_reads = 0, n_writes = 0, errs = 0, ui_cycles = 0;
  int misused = 0;
  logic done = 0;

  initial begin
    int v;
    if ($value$plusargs("NTXN=%d", v)) ntxn = v;
    if ($value$plusargs("SEED=%d", v)) xs = 32'h2545f491 ^ v;
    if ($value$plusargs("MISUSE=%d", v)) misuse = v;
    for (int i = 0; i < NP; i++) pool_valid[i] = 0;
    for (int i = 0; i < NP; i++) begin
      logic [31:0] r1, r2;
      r1 = rnd(); r2 = rnd();
      // row (low 2 bits of 15) | column block | bank | bank group: addr = {row[14:0], col[9:3], ba[1:0], bg[1:0], col[2:0]}
      pool[i] = {(r2[3:2] & 2'((1 << RB) - 1)), {(15 - BGW){1'b0}}, r2[1:0], r1[6:0], r1[8:7], r1[8 + BGW:9], 3'b000};
    end
  end

  always @(posedge ui) if (!ui_rst) begin
    ui_cycles <= ui_cycles + 1;
    if (ui_cycles > MAXUI) begin
      $display("MIG: FAIL (timeout after %0d ui cycles: %0d of %0d transactions issued, %0d reads outstanding)", ui_cycles, issued, ntxn, eq_t - eq_h);
      $finish;
    end
    // acceptance of what was driven in the previous cycle
    if (app_en && app_rdy) begin
      if (cur_wr) begin
        for (int b = 0; b < 64; b++) if (!cur_m[b]) model[cur_p][8*b +: 8] = cur_d[8*b +: 8];
        pool_valid[cur_p] = 1;
        n_writes++;
      end else begin
        eq[eq_t % 128] = model[cur_p];
        eq_t++;
      end
      cur_v = 0;
    end
    if (wdf_wren && wdf_rdy) wd_v = 0;
    // read data
    if (rd_valid && misused == 0) begin
      if (eq_h == eq_t) begin
        errs++;
        $display("MIG: FAIL read data without an outstanding read at %0t", $time);
      end else begin
        if (rd_data !== eq[eq_h % 128]) begin
          errs++;
          if (errs < 5) $display("MIG: FAIL read mismatch at %0t: got %h want %h", $time, rd_data, eq[eq_h % 128]);
        end
        eq_h++;
        n_reads++;
      end
    end
    // next command: a write presents its data with the command (or, once, late for the MISUSE=4 run)
    if (!cur_v && !wd_v && !wd_pend && issued < ntxn && calib && (rnd() % 100) < 70) begin
      int p;
      p = rnd() % NP;
      cur_p = p;
      cur_wr = !pool_valid[p] || (rnd() % 100) < 50;
      cur_v = 1;
      issued++;
      cur_d = {rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd(), rnd()};
      cur_m = 64'h0;
      if (cur_wr && pool_valid[p] && (rnd() % 4) == 0) cur_m = {rnd(), rnd()} & {rnd(), rnd()};
      if (cur_wr) begin
        wd_pend = 1;
        wd_hold = (misuse == 4 && misused == 0 && issued > 20) ? 8 : 0;
        if (wd_hold != 0) misused = ui_cycles;
      end
    end
    if (wd_pend && !wd_v) begin
      if (wd_hold > 0) wd_hold--;
      else begin
        wdf_data <= cur_d;
        wdf_mask <= cur_m;
        wd_v = 1;
        wd_pend = 0;
      end
    end
    app_en <= cur_v;
`ifdef ECC
    app_cmd <= !cur_wr ? 3'd1 : (cur_m != 64'h0) ? 3'd3 : 3'd0;   // wr_bytes: read-modify-write of the masked bytes
`else
    app_cmd <= cur_wr ? 3'd0 : 3'd1;
`endif
    app_addr <= pool[cur_p];
    wdf_wren <= wd_v && !wd_pend;
    wdf_end <= wd_v && !wd_pend;
    // application protocol misuse (fault runs): once, after the traffic has started; the run then goes on for 300 cycles
    if (misuse != 0 && misused == 0) begin
      case (misuse)
        1: if (issued > 20) begin misused = ui_cycles; app_en <= 1; app_cmd <= 3'd5; app_addr <= pool[2]; end
        2: if (issued > 20 && app_en && !app_rdy) begin misused = ui_cycles; app_en <= 0; end
        3: if (issued > 20) begin misused = ui_cycles; wdf_wren <= 1; wdf_end <= 0; wdf_data <= 0; end
        5: if (issued > 20) begin misused = ui_cycles; app_en <= 1; app_cmd <= 3'd1; app_addr <= 29'bx; end
        default: ;
      endcase
    end
    // finish
    if (issued == ntxn && !cur_v && !wd_v && !wd_pend && eq_h == eq_t && !done && misuse == 0) begin
      done = 1;
      if (NR > 1) $display("MIG: ranks %0d: %0d CAS commands changed rank, %0d ODT checks (%0d failed), %0d bus conflicts", NR, n_rank_cas, n_odt_chk, n_odt_bad, n_bus_bad);
      if (errs == 0 && n_reads > 0 && n_writes > 0 && n_bus_bad == 0 && n_odt_bad == 0 && (NR == 1 || fastp || (n_rank_cas > 0 && n_odt_chk > 0)))
        $display("MIG: PASS (%0d reads checked, %0d writes, %0d ui cycles)", n_reads, n_writes, ui_cycles);
      else
        $display("MIG: FAIL (%0d errors, %0d reads, %0d writes)", errs, n_reads, n_writes);
      $finish;
    end
    if (misuse != 0 && misused != 0 && ui_cycles > misused + 300 && !done) begin
      done = 1;
      $display("MIG: MISUSE run %0d finished (%0d ui cycles)", misuse, ui_cycles);
      $finish;
    end
  end
endmodule
