// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-CTVPD testbench: the RTL CTVPD (ctvpd_ref.sv) <-> the environment and the rule checker (usbpd_ctvpd, a Carcilator foreign module of crates/usbpd-carc): a Charge-Through
// Source that attaches and goes, the host that supplies VCONN (and loses it). +FAULT=n is the CTVPD's defect (see the header of ctvpd_ref.sv); +ATT_MS, +DET_MS, +VC_MS, +PIN
// (0: the Source's Rp is on CC1) are the environment's script. Output: "USBPD E2E PASS" or "USBPD E2E FAIL ..." and "USBPD RULES <ids>"; a watchdog failure if nothing ends the run.
`timescale 1ps/1ps

module tb;
  parameter integer RUN_MS   = 1200;
  parameter longint WATCH_MS = 20000;

  logic clk = 1'b0;
  always begin
    #166666 clk = 1'b1;
    #166667 clk = 1'b0;
  end

  logic [7:0] fault = 8'd0;
  integer fv;
  initial begin
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
  end

  wire [1:0] h_cc, c1_cc, c2_cc, c1_snk, c2_snk;
  wire vbus_pass, vconn;
  wire [15:0] ct_vbus;

  ctvpd_ref dut (.clk(clk), .fault(fault), .c1_snk(c1_snk), .c2_snk(c2_snk), .ct_vbus(ct_vbus), .vconn(vconn), .h_cc(h_cc), .c1_cc(c1_cc), .c2_cc(c2_cc), .vbus_pass(vbus_pass));

  usbpd_ctvpd #(.RUN_MS(RUN_MS)) env (
    .clk(clk), .h_cc(h_cc), .c1_cc(c1_cc), .c2_cc(c2_cc), .vbus_pass(vbus_pass), .c1_snk(c1_snk), .c2_snk(c2_snk), .ct_vbus(ct_vbus), .vconn(vconn));

  longint cycles = 0;
  always @(posedge clk) begin
    cycles <= cycles + 1;
    if (cycles == WATCH_MS * 3000) begin
      $display("USBPD E2E FAIL: watchdog (%0d ms) without the run ending", WATCH_MS);
      $finish;
    end
  end
endmodule
