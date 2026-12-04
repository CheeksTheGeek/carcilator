// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-USB4INT testbench: the USB4 integration environment (usb4_int_env, a Carcilator foreign module of crates/usb4-int-carc) runs a scenario of the Transport / Router layer
// (crates/usb4) over Logical Layer Ports (crates/usb4-ll) and prints "USB4INT E2E PASS" or "USB4INT E2E FAIL ..." and "USB4INT RULES" (the rule IDs of both checkers), then $finish.
// The testbench only gives it a 1 MHz clock and a reset: the environment keeps its own simulated time (the SCEN parameter picks the scenario, see crates/usb4-int-carc/src/lib.rs).
//   +U4I_SEED=n  +U4I_LLFAULT=n  +U4I_TFAULT=n  +U4I_NFAULT=n  +U4I_RFAULT=n  +U4I_QUIET
`timescale 1ps/1ps

module tb;
  parameter integer SCEN = 0;
  parameter integer GEN4 = 0;
  parameter integer RSFEC = 1;
  parameter integer TSCALE = 20;
  parameter integer PKTS = 24;
  parameter integer GAP_US = 0;
  parameter integer DEVS = 2;
  parameter integer WATCH_US = 1000;

  logic clk = 1'b0;
  logic rst_n = 1'b0;
  wire done;
  initial begin
    #2000000 rst_n = 1'b1;
  end
  always #500000 clk = ~clk;

  usb4_int_env #(.SCEN(SCEN), .GEN4(GEN4), .RSFEC(RSFEC), .TSCALE(TSCALE), .PKTS(PKTS), .GAP_US(GAP_US), .DEVS(DEVS)) env (.clk(clk), .rst_n(rst_n), .done(done));

  initial begin
    #(WATCH_US * 64'd1000000);
    $display("USB4INT E2E FAIL [tb]: watchdog (the environment did not finish)");
    $finish;
  end
endmodule
