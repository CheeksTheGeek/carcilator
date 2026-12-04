// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-USB4LL testbench: the usb4-ll reference Port A + link checker (usb4_ll_host, a Carcilator foreign module of crates/usb4-ll-carc) <-> Port B.
// PARTNER = 0: the SystemVerilog link partner usb4_ll_ref (Gen 3 without RS-FEC on one lane with a CL1 / CL2 responder; with GEN4 = 1 Gen 4 on two lanes with RS-FEC, CL0 and the CL0s responder); PARTNER = 1: a second foreign Port (Rust to Rust: Gen 2 / Gen 3 / Gen 4,
// RS-FEC, bonding, CL0s / CL1 / CL2).
//   +FAULT=n         partner defect (usb4_ll_ref: see its header; with PARTNER = 1 the fault is a usb4_ll::port::fault id given as the parameter FAULTB)
//   +U4L_QUIET  +U4L_WATCH_MS=n
// Output: "USB4LL E2E PASS" or "USB4LL E2E FAIL ..." and "USB4LL RULES" (printed by the foreign module, which then calls $finish), and a watchdog failure if nothing ends the run.
`timescale 1ps/1ps

module tb;
  parameter integer PARTNER = 0;
  parameter integer LANES = 1;
  parameter integer GEN3 = 1;
  parameter integer GEN4 = 0;
  parameter integer CABLE_GEN4 = 0;
  parameter integer RSFEC = 0;
  parameter integer TSCALE = 20;
  parameter integer BOND = 0;
  parameter integer CL0S = 0;
  parameter integer CL1 = 0;
  parameter integer CL2 = 0;
  parameter integer CLX_US = 0;
  parameter integer CLX_EXIT_US = 0;
  parameter integer FAULT = 0;
  parameter integer FAULTB = 0;
  parameter integer RUN_US = 30;
  parameter integer REC_US = 0;
  parameter integer CLXB_US = 0;
  parameter integer CLXB_EXIT_US = 0;
  parameter integer RTS = 0;
  parameter integer ASYM = 0;
  parameter integer ASYM_US = 0;
  parameter integer RXC_US = 0;
  parameter integer ERR_US = 0;
  parameter integer SKEW_NS = 0;
  parameter integer SYNC_ERR_US = 0;
  parameter integer PMS = 1;        // PM Secondary bit of Port A / of Port B (PMSB)
  parameter integer PMSB = 1;
  parameter integer CLX_AT_US = 0;  // both Ports request no CLx state before this time (their requests cross)
  parameter integer NOOBJ = 0;      // the checker knows that neither Port objects to any CLx state
  parameter integer CL1B = -1;      // Port B's CL1 / CL2 Enable bits when they differ from Port A's (-1: the same)
  parameter integer CL2B = -1;
  parameter integer TSN_US = 0;     // both Ports ask for a Time Sync Notification Ordered Set this often
  parameter integer WATCH_US = 200000;
  localparam longint WATCH_PS = WATCH_US * 64'd1000000;

  logic lclk = 1'b0;
  logic rst_n = 1'b0;
  wire [15:0] tick_ps;
  initial begin
    #10000 rst_n = 1'b1;
  end
  // lclk: the period of the generation in force (A's tick_ps output): 6600 ps at Gen 2 / Gen 3, 1094 ps at Gen 4
  always begin
    #((tick_ps == 16'd0) ? 3300 : (tick_ps >> 1)) lclk = 1'b1;
    #((tick_ps == 16'd0) ? 3300 : (tick_ps - (tick_ps >> 1))) lclk = 1'b0;
  end

  wire [2:0] a_k0, a_k1, a_k2, b_k0, b_k1, b_k2;
  wire [3:0] a_s0, a_s1, a_s2, b_s0, b_s1, b_s2;
  wire [127:0] a_d0, a_d1, a_d2, b_d0, b_d1, b_d2;
  wire a_f0, a_f1, a_f2, b_f0, b_f1, b_f2;
  wire a_sb, b_sb, a_ssc, b_ssc;

  usb4_ll_host #(.DFP(1), .LANES(LANES), .GEN3(GEN3), .GEN4(GEN4), .CABLE_GEN4(CABLE_GEN4), .RSFEC(RSFEC), .TSCALE(TSCALE), .BOND(BOND), .CL0S(CL0S), .CL1(CL1), .CL2(CL2),
                 .CLX_US(CLX_US), .CLX_EXIT_US(CLX_EXIT_US), .FAULT(FAULT), .RUN_US(RUN_US), .REC_US(REC_US), .PEER(0), .PMS(PMS), .PMS_PEER(PMSB), .CLX_AT_US(CLX_AT_US), .NOOBJ(NOOBJ), .TSN_US(TSN_US),
                 .RTS(RTS), .ASYM(ASYM), .ASYM_US(ASYM_US), .RXC_US(RXC_US), .ERR_US(ERR_US), .SKEW_NS(SKEW_NS), .SYNC_ERR_US(SYNC_ERR_US)) host (
    .lclk(lclk), .rst_n(rst_n),
    .b_k0(b_k0), .b_s0(b_s0), .b_d0(b_d0), .b_f0(b_f0), .b_k1(b_k1), .b_s1(b_s1), .b_d1(b_d1), .b_f1(b_f1), .b_k2(b_k2), .b_s2(b_s2), .b_d2(b_d2), .b_f2(b_f2),
    .b_sb(b_sb), .b_ssc(b_ssc),
    .a_k0(a_k0), .a_s0(a_s0), .a_d0(a_d0), .a_f0(a_f0), .a_k1(a_k1), .a_s1(a_s1), .a_d1(a_d1), .a_f1(a_f1), .a_k2(a_k2), .a_s2(a_s2), .a_d2(a_d2), .a_f2(a_f2),
    .a_sb(a_sb), .a_ssc(a_ssc), .tick_ps(tick_ps));

  generate
    if (PARTNER == 0) begin : g_sv
      usb4_ll_ref #(.TSCALE(TSCALE), .GEN4(GEN4)) dut (
        .clk(lclk), .rst_n(rst_n), .a_k0(a_k0), .a_s0(a_s0), .a_d0(a_d0), .a_f0(a_f0), .a_sb(a_sb), .a_ssc(a_ssc), .a_k1(a_k1), .a_d1(a_d1), .a_f1(a_f1), .tick_ps(tick_ps),
        .b_k0(b_k0), .b_s0(b_s0), .b_d0(b_d0), .b_f0(b_f0), .b_k1(b_k1), .b_s1(b_s1), .b_d1(b_d1), .b_f1(b_f1), .b_sb(b_sb), .b_ssc(b_ssc));
      assign b_k2 = 3'd0; assign b_s2 = 4'd0; assign b_d2 = 128'd0; assign b_f2 = 1'b0;
    end else begin : g_rust
      usb4_ll_host #(.DFP(0), .LANES(LANES), .GEN3(GEN3), .GEN4(GEN4), .CABLE_GEN4(CABLE_GEN4), .RSFEC(RSFEC), .TSCALE(TSCALE), .BOND(0), .CL0S(CL0S), .CL1((CL1B < 0) ? CL1 : CL1B), .CL2((CL2B < 0) ? CL2 : CL2B),
                     .PMS(PMSB), .CLX_AT_US(CLX_AT_US), .TSN_US(TSN_US),
                     .CLX_US(CLXB_US), .CLX_EXIT_US(CLXB_EXIT_US), .FAULT(FAULTB), .RUN_US(RUN_US), .REC_US(0), .PEER(1), .ASYM(ASYM), .RTS(RTS)) peer (
        .lclk(lclk), .rst_n(rst_n),
        .b_k0(a_k0), .b_s0(a_s0), .b_d0(a_d0), .b_f0(a_f0), .b_k1(a_k1), .b_s1(a_s1), .b_d1(a_d1), .b_f1(a_f1), .b_k2(a_k2), .b_s2(a_s2), .b_d2(a_d2), .b_f2(a_f2),
        .b_sb(a_sb), .b_ssc(a_ssc),
        .a_k0(b_k0), .a_s0(b_s0), .a_d0(b_d0), .a_f0(b_f0), .a_k1(b_k1), .a_s1(b_s1), .a_d1(b_d1), .a_f1(b_f1), .a_k2(b_k2), .a_s2(b_s2), .a_d2(b_d2), .a_f2(b_f2),
        .a_sb(b_sb), .a_ssc(b_ssc), .tick_ps());
    end
  endgenerate

  initial if ($test$plusargs("SBDBG")) begin
    forever begin
      @(b_sb or a_sb);
      if ($time < 400000000) $display("SB t=%0t a=%b b=%b", $time, a_sb, b_sb);
    end
  end
  longint cycles = 0;
  always @(posedge lclk) begin
    cycles <= cycles + 1;
  end
  initial begin
    #(WATCH_PS);
    $display("USB4LL E2E FAIL: watchdog (%0d ps) without the foreign module ending the run", WATCH_PS);
    $finish;
  end
endmodule
