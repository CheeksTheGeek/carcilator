// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-USBPD testbench: the RTL port (usbpd_port.sv: Type-C, BMC PHY, protocol layer, policy engine) <-> the link partner and checker (usbpd_lp, a Carcilator foreign module of
// crates/usbpd-carc). The partner is the golden Type-C / PD node of crates/usbpd on the other end of the cable; the rule checker watches both ends of the CC wire, VBUS and VCONN.
//   +FAULT=n     the DUT's defect (see the header of usbpd_port.sv)          +RACT=n +RACT_MS=n   an AMS the DUT starts by itself after its first contract
//   +SNKMV=mv    the voltage a Sink DUT asks for                             +SCEN=name +LPFAULT=n +USBPD_SETTLE=ms +USBPD_QUIET   (partner side, see crates/usbpd-carc)
// Output: "USBPD E2E PASS" or "USBPD E2E FAIL ..." and "USBPD RULES <ids>" (printed by the foreign module, which then calls $finish); a watchdog failure if nothing ends the run.
`timescale 1ps/1ps

module tb;
  parameter integer ROLE      = 0;          // the DUT: 0 Source, 1 Sink, 2 DRP
  parameter integer LP_ROLE   = 1;          // the partner: 0 Source, 1 Sink, 2 DRP
  parameter integer FLIP      = 0;          // cable orientation
  parameter integer PLUG_RA   = 1;
  parameter integer RUN_MS    = 3000;
  parameter integer SEED      = 1;
  parameter integer EPR       = 0;
  parameter integer VCONN_REQ = 1;
  parameter integer PD        = 1;
  parameter integer EXPECT    = 1;
  parameter longint WATCH_MS  = 20000;

  logic clk = 1'b0;
  always begin
    #166666 clk = 1'b1;
    #166667 clk = 1'b0;
  end

  wire s1_lo, s2_lo;
  logic frs_en = 1'b0, busy_en = 1'b0, pps_en = 1'b0, avs_en = 1'b0, epr_en = 1'b0;
  logic [7:0] fault = 8'd0, ract = 8'd0;
  logic [15:0] ract_ms = 16'd300, snk_mv = 16'd9000;
  integer fv;
  initial begin
    if ($value$plusargs("FAULT=%d", fv)) fault = fv[7:0];
    if ($value$plusargs("RACT=%d", fv)) ract = fv[7:0];
    if ($value$plusargs("RACT_MS=%d", fv)) ract_ms = fv[15:0];
    if ($value$plusargs("SNKMV=%d", fv)) snk_mv = fv[15:0];
    if ($value$plusargs("FRS=%d", fv)) frs_en = fv[0];
    if ($value$plusargs("PPS=%d", fv)) pps_en = fv[0];
    if ($value$plusargs("BUSY=%d", fv)) busy_en = fv[0];
    if ($value$plusargs("AVS=%d", fv)) avs_en = fv[0];
    if ($value$plusargs("EPRMODE=%d", fv)) epr_en = fv[0];
  end

  wire [1:0] c1_rp, c2_rp;
  wire c1_rd, c1_ra, c1_oe, c1_tx, c2_rd, c2_ra, c2_oe, c2_tx;
  wire [1:0] s1_snk, s1_src, s2_snk, s2_src;
  wire s1_line, s2_line;
  wire [15:0] vbus_out, l_vbus;
  wire [1:0] vconn_out, l_vconn;
  wire ready;

  usbpd_port #(.ROLE(ROLE)) dut (
    .clk(clk), .fault(fault), .ract(ract), .ract_ms(ract_ms), .snk_mv(snk_mv), .busy_en(busy_en), .pps_en(pps_en), .avs_en(avs_en), .epr_en(epr_en), .frs_en(frs_en), .s1_lo(s1_lo), .s2_lo(s2_lo),
    .c1_rp(c1_rp), .c1_rd(c1_rd), .c1_ra(c1_ra), .c1_oe(c1_oe), .c1_tx(c1_tx), .c2_rp(c2_rp), .c2_rd(c2_rd), .c2_ra(c2_ra), .c2_oe(c2_oe), .c2_tx(c2_tx),
    .s1_snk(s1_snk), .s1_src(s1_src), .s1_line(s1_line), .s2_snk(s2_snk), .s2_src(s2_src), .s2_line(s2_line),
    .vbus_out(vbus_out), .l_vbus(l_vbus), .vconn_out(vconn_out), .l_vconn(l_vconn), .ready(ready));

  usbpd_lp #(.LP_ROLE(LP_ROLE), .DUT_CLASS(ROLE), .FLIP(FLIP), .PLUG_RA(PLUG_RA), .RUN_MS(RUN_MS), .SEED(SEED), .EPR(EPR), .VCONN_REQ(VCONN_REQ), .PD(PD), .EXPECT(EXPECT)) lp (
    .clk(clk),
    .d1_rp(c1_rp), .d1_rd(c1_rd), .d1_ra(c1_ra), .d1_oe(c1_oe), .d1_tx(c1_tx), .d2_rp(c2_rp), .d2_rd(c2_rd), .d2_ra(c2_ra), .d2_oe(c2_oe), .d2_tx(c2_tx),
    .d_vbus(vbus_out), .d_vconn(vconn_out),
    .s1_snk(s1_snk), .s1_src(s1_src), .s1_line(s1_line), .s1_lo(s1_lo), .s2_snk(s2_snk), .s2_src(s2_src), .s2_line(s2_line), .s2_lo(s2_lo), .l_vbus(l_vbus), .l_vconn(l_vconn));

  longint cycles = 0;
  always @(posedge clk) begin
    cycles <= cycles + 1;
    if (cycles == WATCH_MS * 3000) begin
      $display("USBPD E2E FAIL: watchdog (%0d ms) without the run ending", WATCH_MS);
      $finish;
    end
  end
endmodule
