// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Carcilator finding O1 (docs/ref/carcilator-findings.md): `always @*` whose inputs never change after their initialisers.
//   iverilog:                         nxt=x av=x   (LRM 9.2.2.2.2: the block waits for a change of what it reads)
//   Verilator:                        nxt=0 av=1   (combinational logic is settled at start)
//   carcilator (default, four-state): nxt=x av=x   (as iverilog)
//   carcilator --two-state:           nxt=0 av=0   (X reads as 0; neither of the above)
//   carcilator --legacy-star-init:    nxt=0 av=1   (the documented switch for Verilator's behaviour)
// Source: verilog-pcie rtl/dma_if_pcie_rd.v (active_tx_count_av_next = active_tx_count_next < TX_LIMIT).
// Run: tools/oss/repro/run.sh star_init_two_state [--two-state | --legacy-star-init]
`timescale 1ns/1ps
module t;
  reg [5:0] cnt = 6'd0;
  reg [5:0] nxt;
  reg av;
  reg inc = 1'b0;
  always @* begin
    nxt = cnt + inc;
    av = nxt < 32;
  end
  initial begin
    #1 $display("nxt=%0d av=%b", nxt, av);
    #1 $finish;
  end
endmodule
