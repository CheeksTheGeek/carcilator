// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// RDIMM end to end under Carcilator. The module: the foreign RCD (rcd_dev, JESD82-511..516) with its independent monitor (rcd_mon), two
// sub-channels (mod_chan: the DDR5 reference controller of rtl/ddr5_ref_ctrl driving the RCD and one x8 DRAM component of crates/ddr5 per
// sub-channel), and the sideband (mod_sideband: SPD5118 hub, PMIC, TS5111 on an I2C / I3C bus with the host and the pin monitor).
// Bring-up (what a host does): 1. SPD read through the hub (judged against every SPD5 rule), PMIC select + VR enable, PWR_GOOD, temperature;
// 2. DCK starts, DRST_n released, RCD programmed through the sideband (RW05, RW01, QRST_n / QCS release, DDR host mode with CA pass-through);
// 3. the controllers initialise the DRAMs through the RCD (DLL reset, ZQ, MR0 / MR6 / MR13 / MR2, 1N), the RCD leaves pass-through and
// parity checking is switched on; 4. traffic through the RCD with every read checked against the controller's scoreboard.
// Parameters: GEN (RCD01..06), NTXN, SEEDA / SEEDB. Plusargs: +SB_SCEN=MOD:clean (set below), +RCD_FAULT=<name>, +MOD_SPD_FAULT=<rule>.
// Output: `MOD RDIMM: PASS|FAIL`, `MOD VIOLATION [..] <rule id>` lines, `DDR5 VIOLATIONS: <n>` from the DRAM models, "MOD E2E DONE".
`timescale 1ps/1ps

module tb;
`include "ddr5_params.svh"
  parameter int GEN = 0;
  parameter int NTXN = 200;
  parameter int SEEDA = 1;
  parameter int SEEDB = 2;
  parameter longint WATCH_US = 400000;

  localparam int HI = P_TCK_PS - P_TCK_PS / 2;
  localparam int LO = P_TCK_PS / 2;

  // ---------------------------------------------------------------- sideband: SPD, PMIC, temperature
  wire sb_done;
  wire [7:0] pmic_pins;
  mod_sideband sideband (.done(sb_done), .pmic_pins(pmic_pins));

  // ---------------------------------------------------------------- host clock: starts when the PMIC delivers PWR_GOOD and the SPD is read
  logic ck = 1'b0;
  initial begin
    wait (sb_done === 1'b1);
    #(HI);
    forever begin ck = 1; #(HI); ck = 0; #(LO); end
  end

  // ---------------------------------------------------------------- RCD
  logic drst_n = 1'b0;
  logic [31:0] sb_seq = 32'd0;
  logic sb_c = 1'b0;
  logic [7:0] sb_rw = 8'd0, sb_op = 8'd0;
  logic derr_n = 1'b1;
  wire [1:0] dcs_a, dcs_b;
  wire [6:0] dca_a, dca_b;
  wire dpar_a, dpar_b;
  wire [63:0] po0, po1, po2;
  logic [63:0] do0 = 64'd0, do1 = 64'd0, do2 = 64'd0;
  wire [31:0] rviol;
  wire [31:0] dly = po2[55:24];
  wire [31:0] d_ps = (^dly === 1'bx) ? 32'd0 : dly;

  rcd_dev #(.GEN(GEN), .TCK_PS(P_TCK_PS)) rcd (
    .dck(ck), .drst_n(drst_n), .dcs_a(dcs_a), .dcs_b(dcs_b), .dca_a(dca_a), .dca_b(dca_b), .dpar_a(dpar_a), .dpar_b(dpar_b),
    .derr_n(derr_n), .sb_seq(sb_seq), .sb_c(sb_c), .sb_rw(sb_rw), .sb_op(sb_op), .po0(po0), .po1(po1), .po2(po2));
  always @(po0) do0 <= #(d_ps) po0;
  always @(po1) do1 <= #(d_ps) po1;
  always @(po2) do2 <= #(d_ps) po2;
  rcd_mon #(.GEN(GEN), .TCK_PS(P_TCK_PS)) rcdmon (
    .dck(ck), .drst_n(drst_n), .dcs_a(dcs_a), .dcs_b(dcs_b), .dca_a(dca_a), .dca_b(dca_b), .dpar_a(dpar_a), .dpar_b(dpar_b),
    .derr_n(derr_n), .sb_seq(sb_seq), .sb_c(sb_c), .sb_rw(sb_rw), .sb_op(sb_op),
    .po0(po0), .po1(po1), .po2(po2), .do0(do0), .do1(do1), .do2(do2), .viol(rviol));

  // ---------------------------------------------------------------- sub-channels (RCD outputs: A copy of the QCA, rank 0 QCS, QRST_n)
  function automatic logic [13:0] qca_of(input logic [63:0] w);
    logic [13:0] r;
    for (int i = 0; i < 14; i++) r[i] = w[14 + i] ? 1'bx : w[i];
    return r;
  endfunction
  function automatic logic qcs_of(input logic [63:0] w, input int c);
    return w[8 * c + 2] ? 1'bx : w[8 * c];
  endfunction

  int sreq_a, sreq_b;
  int sync_go = 0;
  wire done_a, done_b;
  int rd_a, wr_a, fail_a, ref_a, rd_b, wr_b, fail_b, ref_b;
  mod_chan #(.CH(0), .SEED(SEEDA), .NTXN(NTXN)) cha (
    .ck(ck), .dly(dly), .qca_d(qca_of(do0)), .qcs_n_d(qcs_of(do2, 0)), .qrst_n_d(do2[16]),
    .dcs_n(dcs_a), .dca(dca_a), .dpar(dpar_a), .sync_req(sreq_a), .sync_go(sync_go),
    .done(done_a), .n_reads(rd_a), .n_writes(wr_a), .n_fail(fail_a), .n_refs(ref_a));
  mod_chan #(.CH(1), .SEED(SEEDB), .NTXN(NTXN)) chb (
    .ck(ck), .dly(dly), .qca_d(qca_of(do1)), .qcs_n_d(qcs_of(do2, 1)), .qrst_n_d(do2[17]),
    .dcs_n(dcs_b), .dca(dca_b), .dpar(dpar_b), .sync_req(sreq_b), .sync_go(sync_go),
    .done(done_b), .n_reads(rd_b), .n_writes(wr_b), .n_fail(fail_b), .n_refs(ref_b));

  // ---------------------------------------------------------------- RCD programming through the sideband (JESD82-511 chapter 7)
  // a control-word write goes in a quarter of a clock after a rising DCK edge (away from the edges, like the host script of the Rust bench)
  task automatic cw(input logic [7:0] rw, input logic [7:0] op);
    #(P_TCK_PS / 4);
    sb_rw = rw; sb_op = op; sb_c = 1'b0; sb_seq = sb_seq + 1;
  endtask
  task automatic cyc(input int n);
    repeat (n) @(posedge ck);
  endtask
  localparam logic [7:0] RW00 = 8'h00, RW01 = 8'h01, RW04 = 8'h04, RW05 = 8'h05;
  localparam logic [7:0] A_RST_CLR = 8'd6, B_RST_CLR = 8'd8, A_QCS_HIGH = 8'd14, B_QCS_HIGH = 8'd15;
  initial begin
    wait (sb_done === 1'b1);
    cyc(8);
    drst_n = 1'b1;                                   // DRST_n released
    cyc(40);
    cw(RW05, 8'h04); cyc(2);                         // clock timing word (tSTAB02 applies)
    cw(RW01, 8'h02); cyc(4);                         // forwarding on, parity checking off
    cw(RW04, A_RST_CLR); cyc(2); cw(RW04, B_RST_CLR); cyc(2);   // QRST_n released: the DRAMs leave reset
    #(6000000);                                      // QCS_n held low through the DRAM reset exit (tINIT3)
    cw(RW04, A_QCS_HIGH); cyc(2); cw(RW04, B_QCS_HIGH); cyc(2);
    #(26000000);                                     // tSTAB02 (25 us) after RW05
    cw(RW00, 8'h05); cyc(2);                         // DDR host mode with CA pass-through for the DRAM initialization
    #(26000000);
    sync_go = 1;
    wait (sreq_a == 2 && sreq_b == 2);               // the controllers finished the initialization
    cw(RW00, 8'h01); cyc(2);                         // leave pass-through
    #(26000000);
    cw(RW01, 8'h03); cyc(10);                        // parity checking on
    sync_go = 2;
  end

  // ---------------------------------------------------------------- end of the run
  logic finished = 1'b0;
  always @(posedge ck) if (done_a && done_b && !finished) begin
    finished = 1'b1;
    if (fail_a == 0 && fail_b == 0 && rd_a > 0 && rd_b > 0)
      $display("MOD RDIMM: PASS (A: %0d reads checked, %0d writes, %0d refreshes; B: %0d reads checked, %0d writes, %0d refreshes)", rd_a, wr_a, ref_a, rd_b, wr_b, ref_b);
    else
      $display("MOD RDIMM: FAIL (A: %0d reads, %0d failures; B: %0d reads, %0d failures)", rd_a, fail_a, rd_b, fail_b);
    #(2000000);
    $display("MOD E2E DONE rcd violations=%0d", rviol);
    $finish;
  end

  initial begin
    #(WATCH_US * 1000000);
    $display("MOD E2E FAIL: watchdog (%0d us) done = %b %b", WATCH_US, done_a, done_b);
    $finish;
  end
endmodule
