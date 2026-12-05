// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-CXL switch testbench: one Rust foreign module (crates/cxl-carc/src/swtop.rs) runs the whole topology (host, single-level switch, two Type 3 devices, three full links)
// with every checker of crates/cxl, and the SystemVerilog switch decode reference (cxl_swdec.sv: Type 1 headers, windows, ACS) sits beside it: the foreign module sends
// every configuration request, memory / I/O request and Upstream TLP of the switch to it as a query (q_*) and gets the decision two clocks later (r_*).
//   +CXL_SW_FAULT=<names>   a fault of the Rust switch model (CXL-SW1 .. SW18, CXL-AC1 .. AC21), see swtop.rs
//   +CXL_SW_DUT=1           the switch's decisions and its Type 1 / ACS registers are the SystemVerilog ones (the Rust model is not consulted); the Rust checker judges them
//   +FAULT=n                a fault of the SystemVerilog decode (cxl_swdec.sv header); only meaningful with +CXL_SW_DUT=1
//   +SEED=n                 moves the window bases, I/O windows, alternate ranges, requester IDs, data and the order of the ACS phases
`timescale 1ps/1ps

module tb;
  parameter integer WATCH  = 2500000;
  parameter integer SETTLE = 4000;
  // the switch's build-time configuration (bit i of a mask: Downstream Port i): the ACS Enhanced Capability, the DSP / USP Memory Target Access Control fields, a 64 KB BAR 0, and the
  // number of Functions of the Upstream Port's device (1: single function, no ACS capability; > 1: Multi-Function Device)
  parameter integer ENH     = 3;
  parameter integer MTA_DSP = 3;
  parameter integer MTA_USP = 3;
  parameter integer DSPBAR  = 3;
  parameter integer NFN     = 3;
  logic clk = 1'b0;
  logic rst_n = 1'b0;
  logic done;
  always #500 clk = ~clk;
  initial begin
    repeat (4) @(posedge clk);
    rst_n = 1'b1;
  end

  integer fault;
  initial begin
    if (!$value$plusargs("FAULT=%d", fault)) fault = 0;
  end

  logic        q_v;
  logic [3:0]  q_kind;
  logic [3:0]  q_port;
  logic [63:0] q_addr;
  logic [31:0] q_val;
  logic [15:0] q_aux;
  logic        r_v;
  logic [63:0] r_val;

  cxl_switch #(.WATCH(WATCH), .SETTLE(SETTLE), .ENH(ENH), .MTA_DSP(MTA_DSP), .MTA_USP(MTA_USP), .DSPBAR(DSPBAR), .NFN(NFN)) sw (.clk(clk), .rst_n(rst_n), .done(done), .q_v(q_v), .q_kind(q_kind), .q_port(q_port), .q_addr(q_addr), .q_val(q_val), .q_aux(q_aux),
                                                    .r_v(r_v), .r_val(r_val));
  cxl_swdec #(.NDSP(2), .PORTNO0(1), .IO16(2), .ENH(ENH), .MTA_DSP(MTA_DSP), .MTA_USP(MTA_USP), .DSPBAR(DSPBAR), .NFN(NFN)) dec (.clk(clk), .rst_n(rst_n), .fault(fault[7:0]), .q_v(q_v), .q_kind(q_kind), .q_port(q_port), .q_addr(q_addr), .q_val(q_val),
                                                    .q_aux(q_aux), .r_v(r_v), .r_val(r_val));
endmodule
