// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Carcilator finding O1: a statement in a statically false `if` branch whose part-select width is zero (CL_PORTS = $clog2(1) = 0)
// is rejected with `%Error-UNSUPPORTED: ... Unsupported in carcilator: type '<error>'`; Verilator 5.032 and iverilog build and run it
// (the branch is dead, PORTS > 1 is constant false). Source: corundum fpga/common/rtl/mqnic_rx_queue_map.v:259 with PORTS = 1.
// Run: tools/oss/repro/run.sh dead_branch_zero_width_select        (expected: prints `idx=5`; carcilator errors at build)
`timescale 1ns/1ps
module t;
  parameter PORTS = 1;
  localparam CL_PORTS = $clog2(PORTS);
  parameter W = 4;
  reg [W+CL_PORTS-1:0] idx;
  reg [CL_PORTS > 0 ? CL_PORTS-1 : 0 : 0] req_id = 0;
  reg clk = 0;
  always #1 clk = ~clk;
  always @(posedge clk) begin
    idx[W-1:0] <= 4'd5;
    if (PORTS > 1) begin
      idx[W +: CL_PORTS] <= req_id;
    end
  end
  initial begin
    #5 $display("idx=%0d", idx);
    $finish;
  end
endmodule
