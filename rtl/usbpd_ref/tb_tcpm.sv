// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-TCPCI testbench: an RTL TCPM (tcpm_ref.sv, an I2C controller) <-> the TCPCI model with its port partner and the rule checker (usbpd_tcpc, a Carcilator foreign module of
// crates/usbpd-carc). The I2C bus is the wired AND of the two sides' pull-downs. +FAULT=n is the TCPM's misuse of the interface (see the header of tcpm_ref.sv).
// Output: "USBPD E2E PASS" or "USBPD E2E FAIL ..." and "USBPD RULES <ids>" (printed by the foreign module, which then calls $finish); a watchdog failure if nothing ends the run.
`timescale 1ps/1ps

module tb;
  parameter integer LP_ROLE   = 0;          // the partner: 0 Source
  parameter integer FLIP      = 0;
  parameter integer PLUG_RA   = 1;
  parameter integer RUN_MS    = 3000;
  parameter integer SEED      = 1;
  parameter integer EXPECT    = 1;
  parameter longint WATCH_MS  = 20000;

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

  wire m_scl_lo, m_sda_lo, t_scl_lo, t_sda_lo, alert_n, done;
  wire scl = ~(m_scl_lo | t_scl_lo);
  wire sda = ~(m_sda_lo | t_sda_lo);

  tcpm_ref tcpm (.fault(fault), .scl(scl), .sda(sda), .alert_n(alert_n), .scl_lo(m_scl_lo), .sda_lo(m_sda_lo), .done(done));

  usbpd_tcpc #(.LP_ROLE(LP_ROLE), .FLIP(FLIP), .PLUG_RA(PLUG_RA), .RUN_MS(RUN_MS), .SEED(SEED), .EXPECT(EXPECT)) tcpc (
    .clk(clk), .scl(scl), .sda(sda), .scl_lo(t_scl_lo), .sda_lo(t_sda_lo), .alert_n(alert_n));

  longint cycles = 0;
  always @(posedge clk) begin
    cycles <= cycles + 1;
    if (cycles == WATCH_MS * 3000) begin
      $display("USBPD E2E FAIL: watchdog (%0d ms) without the run ending", WATCH_MS);
      $finish;
    end
  end
endmodule
