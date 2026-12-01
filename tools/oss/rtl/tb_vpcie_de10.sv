// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Testbench around verilog-pcie's example/DE10_Agilex/fpga top-level `fpga` (rtl/fpga.v), unmodified: its `pcie` (P-tile Avalon-ST IP) is
// tools/oss/gen_ptile_adapter.py's module around our P-tile shell, its `reset_release` is tools/oss/rtl/reset_release.v. The testbench
// drives only board pins: two 100 MHz reference clocks, PERST#, idle lanes and the GPIO.
`timescale 1ps/1ps
module tb;
  reg refclk = 1'b0;
  always #5000 refclk = ~refclk;
  reg perst_n = 1'b0;
  initial #100000 perst_n = 1'b1;
  initial begin
    #(`OSS_LIMIT_NS * 1000);
    $display("PCIE4: FAIL (testbench time limit %0d ns)", `OSS_LIMIT_NS);
    $fatal(1);
  end
  wire [15:0] tx_p, tx_n;
  wire [3:0] led, led_bracket;
  fpga dut (
    .button(2'b11), .sw(2'b00), .led(led), .led_bracket(led_bracket),
    .pcie_tx_p(tx_p), .pcie_tx_n(tx_n), .pcie_rx_p(16'd0), .pcie_rx_n(16'hffff),
    .pcie_refclk_p({refclk, refclk}), .pcie_perst_n(perst_n),
    .qsfpdda_refclk_p(refclk)
  );
endmodule
