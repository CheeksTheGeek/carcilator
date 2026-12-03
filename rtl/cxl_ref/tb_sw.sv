// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//
// E2E-CXL switch testbench: one Rust foreign module (crates/cxl-carc/src/swtop.rs) runs the whole topology (host, single-level switch, two Type 3 devices, three full links)
// with every checker of crates/cxl. Plusarg +CXL_SW_FAULT=wrong_way|tag_changed|forward_miss|cfg_out_of_range arms a switch fault (CXL-SW1 .. SW4).
`timescale 1ps/1ps

module tb;
  parameter integer WATCH  = 2500000;
  parameter integer SETTLE = 4000;
  logic clk = 1'b0;
  logic rst_n = 1'b0;
  logic done;
  always #500 clk = ~clk;
  initial begin
    repeat (4) @(posedge clk);
    rst_n = 1'b1;
  end
  cxl_switch #(.WATCH(WATCH), .SETTLE(SETTLE)) sw (.clk(clk), .rst_n(rst_n), .done(done));
endmodule
