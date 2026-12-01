// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// Testbench of the USB 2.0 extension protocols: the tick bench (usb2x_bench, a Carcilator foreign module of crates/usb-carc) and the
// reference RTL of the mode (`DUT, compiled in with -DDUT=<module>) on two 32-bit words:
//   a (bench -> RTL) and b (RTL -> bench); the meaning of the bits is documented in each RTL file.
//   +FAULT=n   RTL defect (the rtl file lists them)     +HFAULT=n and per-mode plusargs: read by the bench (crates/usb/src/bench.rs)
// The clock is the bench's time base: one cycle = TICK_PS (the bench computes now = n * TICK_PS). Output: "USB2X E2E PASS" or
// "USB2X E2E FAIL ..." and "USB2X RULES" (printed by the foreign module, which then calls $finish), a watchdog failure otherwise.
`timescale 1ps/1ps

module tb;
  parameter int MODE = 1;
  parameter int TICK_PS = 100000;
  parameter longint WATCH_US = 60000000;

  logic clk = 1'b0;
  always begin
    clk = 1'b1;
    #(TICK_PS / 2);
    clk = 1'b0;
    #(TICK_PS - TICK_PS / 2);
  end
  logic rst = 1'b1;
  initial begin
    repeat (8) @(posedge clk);
    rst <= 1'b0;
  end

  logic [3:0] fault;
  integer fv;
  initial begin
    fault = 4'd0;
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[3:0];
  end

  wire [31:0] a, b;

  usb2x_bench #(.MODE(MODE), .TICK_PS(TICK_PS)) bench (.clk(clk), .rst(rst), .b_in(b), .a_out(a));

  `DUT #(.TICK_PS(TICK_PS)) dut (.clk(clk), .rst(rst), .a(a), .b(b), .fault(fault));

  initial begin
    #(WATCH_US * 1000000);
    $display("USB2X E2E FAIL: watchdog (%0d us) without the bench ending", WATCH_US);
    $finish;
  end
endmodule
