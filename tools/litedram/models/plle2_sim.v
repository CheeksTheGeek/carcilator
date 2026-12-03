// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Minimal behavioural stand-in for Xilinx PLLE2_ADV, written by us (not derived from the Xilinx model), as tools/litedram/models/mmcm_sim.v is for the MMCM: LiteDRAM's S7PLL uses it as a plain
// clock multiplier with four outputs:  f_vco = f_in * CLKFBOUT_MULT / DIVCLK_DIVIDE ; CLKOUTn = f_vco / CLKOUTn_DIVIDE, 50 % duty, phase CLKOUTn_PHASE degrees of the output period.
// Only the ports LiteDRAM's S7PLL instantiates exist. LOCKED rises 16 input clocks after RST falls. Outputs free-run once locked.
`timescale 1ps / 1ps
module PLLE2_ADV #(
  parameter integer CLKFBOUT_MULT = 5, parameter real CLKIN1_PERIOD = 0.0,
  parameter integer CLKOUT0_DIVIDE = 1, parameter integer CLKOUT0_PHASE = 0,
  parameter integer CLKOUT1_DIVIDE = 1, parameter integer CLKOUT1_PHASE = 0,
  parameter integer CLKOUT2_DIVIDE = 1, parameter integer CLKOUT2_PHASE = 0,
  parameter integer CLKOUT3_DIVIDE = 1, parameter integer CLKOUT3_PHASE = 0,
  parameter integer DIVCLK_DIVIDE = 1, parameter real REF_JITTER1 = 0.0, parameter STARTUP_WAIT = "FALSE"
)(
  input CLKIN1, input CLKFBIN, input RST, input PWRDWN,
  output reg CLKFBOUT, output reg CLKOUT0, output reg CLKOUT1, output reg CLKOUT2, output reg CLKOUT3, output reg LOCKED
);
  real tin, tvco, p0, p1, p2, p3, ph3;
  integer cnt;
  reg running;
  initial begin CLKFBOUT = 0; CLKOUT0 = 0; CLKOUT1 = 0; CLKOUT2 = 0; CLKOUT3 = 0; LOCKED = 0; cnt = 0; running = 0; end
  always @(posedge CLKIN1) begin
    if (RST || PWRDWN) begin cnt = 0; LOCKED <= 0; end
    else begin
      cnt = cnt + 1;
      if (cnt == 16) begin
        tin = (CLKIN1_PERIOD > 0.0) ? CLKIN1_PERIOD * 1000.0 : 10000.0;
        tvco = tin * DIVCLK_DIVIDE / CLKFBOUT_MULT;
        p0 = tvco * CLKOUT0_DIVIDE; p1 = tvco * CLKOUT1_DIVIDE; p2 = tvco * CLKOUT2_DIVIDE; p3 = tvco * CLKOUT3_DIVIDE;
        ph3 = p3 * CLKOUT3_PHASE / 360.0;
        LOCKED <= 1;
        running = 1;
      end
    end
  end
  always @(posedge running) begin CLKOUT0 = 0; forever #(p0 / 2.0) CLKOUT0 = ~CLKOUT0; end
  always @(posedge running) begin CLKOUT1 = 0; forever #(p1 / 2.0) CLKOUT1 = ~CLKOUT1; end
  always @(posedge running) begin CLKOUT2 = 0; forever #(p2 / 2.0) CLKOUT2 = ~CLKOUT2; end
  always @(posedge running) begin CLKOUT3 = 0; #(ph3); forever #(p3 / 2.0) CLKOUT3 = ~CLKOUT3; end
  always @(posedge running) begin CLKFBOUT = 0; forever #(tin * DIVCLK_DIVIDE / 2.0) CLKFBOUT = ~CLKFBOUT; end
endmodule
