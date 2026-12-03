// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-CXL testbench, Rust model on both sides: the host port (ROLE 0) and the device port (ROLE 1) are two instances of the cxl_host foreign module of crates/cxl-carc,
// wired back to back at the Flex Bus link interface. The host instance judges the link with every checker of crates/cxl (it sees both directions) and ends the run; the
// device instance only plays the Upstream Port (REPORT 0). Faults are armed per side by plusarg: +CXL_FAULT_DN=<names> / +CXL_FAULT_UP=<names> (cxl::faults::NAMES).
//   +CXL_CORRUPT_UP=n,m / +CXL_CORRUPT_DN=n,m   corrupt the n-th 68B cachemem frame the device / host sends
// Output: "CXL E2E PASS" or "CXL E2E FAIL ..." and "CXL RULES" from the host instance.
`timescale 1ps/1ps

module tb;
  parameter integer CAPS       = 32'h0000_001E;
  parameter integer PCIE_FLIT  = 0;
  parameter integer SPEED      = 320;
  parameter integer WATCH      = 200000;
  parameter integer SETTLE     = 4000;
  parameter integer PROG       = 0;
  parameter integer SEED       = 1;

  logic clk = 1'b0;
  logic rst_n = 1'b0;
  always #500 clk = ~clk;
  initial begin
    repeat (4) @(posedge clk);
    rst_n = 1'b1;
  end

  logic        h_v, d_v;
  logic [1:0]  h_k, d_k;
  logic        h_s, d_s;
  logic [31:0] h_d, d_d;

  cxl_host #(.CAPS(CAPS), .PCIE_FLIT(PCIE_FLIT), .SPEED(SPEED), .WATCH(WATCH), .SETTLE(SETTLE), .PROG(PROG), .SEED(SEED), .ROLE(0), .REPORT(1)) host (
    .clk(clk), .rst_n(rst_n),
    .rx_v(d_v), .rx_k(d_k), .rx_s(d_s), .rx_d(d_d),
    .tx_v(h_v), .tx_k(h_k), .tx_s(h_s), .tx_d(h_d));

  cxl_host #(.CAPS(CAPS), .PCIE_FLIT(PCIE_FLIT), .SPEED(SPEED), .WATCH(WATCH), .SETTLE(SETTLE), .PROG(PROG), .SEED(SEED), .ROLE(1), .REPORT(0)) dev (
    .clk(clk), .rst_n(rst_n),
    .rx_v(h_v), .rx_k(h_k), .rx_s(h_s), .rx_d(h_d),
    .tx_v(d_v), .tx_k(d_k), .tx_s(d_s), .tx_d(d_d));
endmodule
