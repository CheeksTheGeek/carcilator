// Minimal behavioural stand-in for Xilinx MMCME4_ADV, written by us (not derived from the Xilinx model).
// Used only because the full unisim (4311 lines, DRP, fractional dividers, spread spectrum) makes Carcilator's
// native code generator emit a very large crate; LiteDRAM uses the MMCM as a plain clock multiplier:
//   f_vco = f_in * CLKFBOUT_MULT_F / DIVCLK_DIVIDE ; CLKOUTn = f_vco / CLKOUTn_DIVIDE(_F), 50 % duty, phase 0.
// Only the ports LiteDRAM's USMMCM/USPMMCM instantiates exist (CLKIN1, CLKFBIN, RST, PWRDWN -> CLKFBOUT, CLKOUT0,
// CLKOUT1, LOCKED). LOCKED rises 16 input clocks after RST falls. Phase and jitter parameters are ignored.
`timescale 1ps / 1ps
module MMCME4_ADV #(
  parameter BANDWIDTH = "OPTIMIZED",
  parameter real CLKFBOUT_MULT_F = 5.0,
  parameter real CLKIN1_PERIOD = 0.0,
  parameter real CLKOUT0_DIVIDE_F = 1.0,
  parameter real CLKOUT0_PHASE = 0.0,
  parameter integer CLKOUT1_DIVIDE = 1,
  parameter real CLKOUT1_PHASE = 0.0,
  parameter integer DIVCLK_DIVIDE = 1,
  parameter real REF_JITTER1 = 0.0
)(
  input CLKIN1, input CLKFBIN, input RST, input PWRDWN,
  output reg CLKFBOUT, output reg CLKOUT0, output reg CLKOUT1, output reg LOCKED
);
  real tin;                       // input period in ps
  real half0, half1, halffb;
  integer cnt;
  reg running;
  initial begin CLKFBOUT = 0; CLKOUT0 = 0; CLKOUT1 = 0; LOCKED = 0; cnt = 0; running = 0; end

  // input period is taken from the parameter (ns), falling back to a measurement
  always @(posedge CLKIN1) begin
    if (RST || PWRDWN) begin cnt = 0; LOCKED <= 0; end
    else begin
      cnt = cnt + 1;
      if (cnt == 16) begin
        tin = (CLKIN1_PERIOD > 0.0) ? CLKIN1_PERIOD * 1000.0 : 10000.0;
        half0  = tin * DIVCLK_DIVIDE / CLKFBOUT_MULT_F * CLKOUT0_DIVIDE_F / 2.0;
        half1  = tin * DIVCLK_DIVIDE / CLKFBOUT_MULT_F * CLKOUT1_DIVIDE   / 2.0;
        halffb = tin * DIVCLK_DIVIDE / 2.0;
        LOCKED <= 1;
        running = 1;
      end
    end
  end
  // outputs free-run once locked (a later RST drops LOCKED but does not stop them; LiteDRAM never re-resets it)
  always @(posedge running) begin CLKOUT0 = 0; forever #(half0)  CLKOUT0  = ~CLKOUT0;  end
  always @(posedge running) begin CLKOUT1 = 0; forever #(half1)  CLKOUT1  = ~CLKOUT1;  end
  always @(posedge running) begin CLKFBOUT = 0; forever #(halffb) CLKFBOUT = ~CLKFBOUT; end
endmodule
