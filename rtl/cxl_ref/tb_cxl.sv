// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-CXL testbench: the host port (cxl_host, a Carcilator foreign module of crates/cxl-carc: Flex Bus training, ARB/MUX, link layers, transaction layers, every checker of
// crates/cxl) <-> the RTL reference device (cxl_dev.sv) over the Flex Bus link interface (one 32-bit beat per clock per direction).
//   +FAULT=n         RTL fault, see the header of cxl_dev.sv (parameter FAULT)
//   +CXL_QUIET       do not print each violation
//   +CXL_CORRUPT_UP=n,m / +CXL_CORRUPT_DN=n,m   corrupt the n-th 68B cachemem frame the device / host sends
// Output: "CXL E2E PASS" or "CXL E2E FAIL ..." (printed by the foreign module, which then calls $finish) and "CXL RULES" (the set of violated rule IDs).
`timescale 1ps/1ps

module tb;
  parameter integer CAPS       = 32'h0000_001E;
  parameter integer PCIE_FLIT  = 0;
  parameter integer SPEED      = 320;
  parameter integer HOSTKIND   = 0;
  parameter integer DEVKIND    = 0;
  parameter integer WATCH      = 200000;
  parameter integer SETTLE     = 4000;
  parameter integer PROG       = 0;
  parameter integer SEED       = 1;
  parameter integer L0_BEATS   = 64;
  parameter integer SPEED_BEATS = 32;
  parameter integer DEVTYPE    = 2;
  parameter integer PROGRAMMABLE = 0;
  parameter integer LL68 = 0;
  parameter integer IDE = 0;

  logic clk = 1'b0;
  logic rst_n = 1'b0;
  always #500 clk = ~clk;
  initial begin
    repeat (4) @(posedge clk);
    rst_n = 1'b1;
  end

  integer fault;
  initial begin
    if (!$value$plusargs("FAULT=%d", fault)) fault = 0;
  end

  integer viral_ps;
  logic   viral = 1'b0;
  initial if (!$value$plusargs("VIRAL_PS=%d", viral_ps)) viral_ps = 0;
  always @(posedge clk) if (viral_ps != 0 && $time >= viral_ps) viral <= 1'b1;

  logic        h_v, d_v;
  logic [1:0]  h_k, d_k;
  logic        h_s, d_s;
  logic [31:0] h_d, d_d;
  logic [3:0]  dbg_state;
  logic [1:0]  dbg_active;

  cxl_host #(.CAPS(CAPS), .PCIE_FLIT(PCIE_FLIT), .SPEED(SPEED), .HOSTKIND(HOSTKIND), .DEVKIND(DEVKIND), .WATCH(WATCH), .SETTLE(SETTLE), .PROG(PROG), .SEED(SEED)) host (
    .clk(clk), .rst_n(rst_n),
    .rx_v(d_v), .rx_k(d_k), .rx_s(d_s), .rx_d(d_d),
    .tx_v(h_v), .tx_k(h_k), .tx_s(h_s), .tx_d(h_d));

  cxl_dev #(.CAPS(CAPS), .PCIE_FLIT(PCIE_FLIT), .L0_BEATS(L0_BEATS), .SPEED_BEATS(SPEED_BEATS), .DEVTYPE(DEVTYPE), .PROGRAMMABLE(PROGRAMMABLE), .LL68(LL68), .IDE(IDE)) dev (
    .clk(clk), .rst_n(rst_n), .fault(fault[7:0]), .viral(viral),
    .rx_v(h_v), .rx_k(h_k), .rx_s(h_s), .rx_d(h_d),
    .tx_v(d_v), .tx_k(d_k), .tx_s(d_s), .tx_d(d_d),
    .dbg_state(dbg_state), .dbg_active(dbg_active));
endmodule
