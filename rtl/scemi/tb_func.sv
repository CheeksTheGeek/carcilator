// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Testbench of the function-based example: two transactor instances (two DPI scopes, tb.xa and tb.xb), the host service.
// The host program (Rust, crates/scemi-carc/src/func_hosts.rs) streams messages with calls to the exported function xa_put of each scope.
`timescale 1ps/1ps

module tb;
  logic clk = 1'b0;
  always #5000 clk = ~clk;
  logic rst = 1'b1;
  initial begin
    repeat (8) @(posedge clk);
    rst <= 1'b0;
  end

  func_xactor #(.ID(1)) xa (.clk(clk), .rst(rst));
  func_xactor #(.ID(2)) xb (.clk(clk), .rst(rst));

  scemi_func_host #(.WATCHDOG_CYCLES(2000000)) host (.clk(clk));
endmodule
