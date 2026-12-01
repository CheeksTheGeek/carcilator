// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Behavioural stand-ins for the clocking and buffer primitives / IP that Xilinx/open-nic-shell instantiates, written from the public
// documents named below (no vendor simulation model, no generated IP output product):
//  * BUFG, IBUF, OBUF (UltraScale Architecture Libraries Guide UG974): pass-through buffers.
//  * qdma_subsystem_clk_div and clk_wiz_50Mhz: the Clocking Wizard IP (PG065) in the configurations of the design's
//    `vivado_ip/qdma_subsystem_clk_div.tcl` (250 MHz in; 125 MHz and 100 MHz out, no reset, no locked) and `clk_wiz_50Mhz.tcl` (50 MHz
//    out, with `resetn` and `locked`). Function only: an output clock of the requested frequency and `locked` after a start-up time
//    (PG065: the output clocks are valid when `locked` is high); no jitter, phase or PLL model. The 125 MHz clock is the 250 MHz input
//    divided by two (phase aligned, as the configuration's USE_PHASE_ALIGNMENT asks); the 100 MHz one and the 50 MHz one run free.
`timescale 1ns/1ps

module BUFG (input wire I, output wire O);
  assign O = I;
endmodule

module IBUF (input wire I, output wire O);
  assign O = I;
endmodule

module OBUF (input wire I, output wire O);
  assign O = I;
endmodule

module qdma_subsystem_clk_div (
  input  wire clk_in1,
  output wire clk_out1,
  output wire clk_out2
);
  reg half = 1'b0;
  reg c100 = 1'b0;
  always @(posedge clk_in1) half <= ~half;
  always #5 c100 = ~c100;                       // 100 MHz
  assign clk_out1 = half;
  assign clk_out2 = c100;
endmodule

module clk_wiz_50Mhz (
  input  wire clk_in1,
  input  wire resetn,
  output wire clk_out1,
  output wire locked
);
  reg c50 = 1'b0;
  always #10 c50 = ~c50;                        // 50 MHz
  assign clk_out1 = c50;
  // locked 16 output clocks after the reset is released (PG065: `locked` follows the input reset, with the lock time of the MMCM)
  reg [4:0] lock_cnt = 5'd0;
  always @(posedge c50 or negedge resetn) begin
    if (!resetn) lock_cnt <= 5'd0;
    else if (lock_cnt != 5'd16) lock_cnt <= lock_cnt + 5'd1;
  end
  assign locked = (lock_cnt == 5'd16);
endmodule
