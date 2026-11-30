// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-JAM testbench: the Jam player (foreign module jam_host, crates/stapl-carc) plays a .jam program against the RTL TAP
// (rtl/periph_ref/jtag_tap.sv, the device next to TDI) [-> a model TAP (the device next to TDO)] with the periph JTAG checker on the pins.
//   +JAM_FILE=path   the program          +JAM_INIT=name=value,...  the initialisation list      +JAM_EXPECT=n  the EXIT code of success
//   +FAULT=n         RTL fault of jtag_tap.sv: 1 IDCODE bit 5 inverted, 2 TDO changes on the rising edge, 3 TDO enabled in Run-Test/Idle,
//                    4 two-bit bypass, 5 the IR captures 0011
// Output: the host's "JAM PLAYER PASS / FAIL" line, then "JAM E2E PASS" or "JAM E2E FAIL ..."; one "JTAG VIOLATION [..] <rule id> ..." line per rule violation.
`timescale 1ps/1ps

module tb;
  parameter int DEVICES = 1;         // 1: the RTL TAP alone; 2: a model TAP behind it
  parameter longint HALF_PS = 50000;
  parameter longint WATCH_US = 60000;
  localparam logic [31:0] ID0 = 32'h1CA7C14B;
  localparam logic [31:0] ID1 = 32'h2B5F3077;
  localparam logic [7:0] BSR_IN = 8'hA6;

  logic clk = 1'b0;
  always #5000 clk = ~clk;  // 100 MHz wake clock
  logic rst_n = 1'b0;
  initial begin
    #300000 rst_n = 1'b1;
  end

  wire tck, tms, tdi, drv_trst_n, done, fail;
  wire trst_n = drv_trst_n & rst_n;
  wire tdo0, oe0, tdo1, oe1;
  wire [7:0] bsr_out;
  wire [31:0] user_q, viol;

  logic [3:0] fault;
  integer fv;
  initial begin
    fault = 4'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[3:0];
  end

  wire tdo_chain = (DEVICES > 1) ? tdo1 : tdo0;
  wire oe_chain = (DEVICES > 1) ? oe1 : oe0;

  jam_host #(.HALF_PS(HALF_PS), .START_PS(3000000), .WAKE_PS(10000))
    host (.wake(clk), .tdo(tdo_chain), .tck(tck), .tms(tms), .tdi(tdi), .trst_n(drv_trst_n), .done(done), .fail(fail));

  jtag_tap #(.IDCODE(ID0)) dut (.tck(tck), .tms(tms), .tdi(tdi), .trst_n(trst_n), .tdo(tdo0), .tdo_oe(oe0), .bsr_in(BSR_IN),
                                .bsr_out(bsr_out), .user_q(user_q), .fault(fault));

  if (DEVICES > 1) begin : g_chain
    periph_jtag_tap #(.IDCODE(ID1), .WAKE_PS(10000)) tap1 (.wake(clk), .tck(tck), .tms(tms), .tdi(tdo0), .trst_n(trst_n), .tdo(tdo1), .tdo_oe(oe1));
  end else begin : g_single
    assign tdo1 = 1'b0;
    assign oe1 = 1'b0;
  end

  periph_jtag_mon #(.IR_TOTAL(4 * DEVICES), .DEVICES(DEVICES), .WAKE_PS(10000))
    mon (.wake(clk), .tck(tck), .tms(tms), .tdi(tdi), .tdo(tdo_chain), .tdo_oe(oe_chain), .viol(viol));

  // +JAM_TRACE: the pins at every rising TCK edge (debug aid)
  logic trace = 1'b0;
  initial if ($test$plusargs("JAM_TRACE")) trace = 1'b1;
  always @(posedge tck) if (trace) $display("TCK t=%0t tms=%b tdi=%b tdo0=%b oe0=%b tdo_chain=%b", $time, tms, tdi, tdo0, oe0, tdo_chain);

  initial begin
    #(WATCH_US * 1000000);
    $display("JAM E2E FAIL: watchdog (%0d us) done=%b viol=%0d", WATCH_US, done, viol);
    $finish;
  end

  always @(posedge clk) begin
    if (done) begin
      #2000000;
      if (!fail && viol == 0) $display("JAM E2E PASS");
      else $display("JAM E2E FAIL: player fail=%b checker violations=%0d", fail, viol);
      $finish;
    end
  end
endmodule
