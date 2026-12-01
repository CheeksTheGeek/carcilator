// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Testbench around verilog-pcie's example/Alveo/fpga top-level `fpga` (rtl/fpga_au200.v), unmodified: the pcie4_uscale_plus_0
// instance inside it is our shell (tools/pcie4/gen_shell.py from tools/oss/cfg/vpcie_au250.json). The testbench only drives the
// board pins: 100 MHz reference clock, PERST#, and idle serial lanes (the link is inside the shell).
`timescale 1ps/1ps
module tb;
  reg refclk = 1'b0;
  always #5000 refclk = ~refclk;
  reg perst_n = 1'b0;
  initial #100000 perst_n = 1'b1;
  // simulated-time limit: a hang never passes silently
  initial begin
    #(`OSS_LIMIT_NS * 1000);
    $display("PCIE4: FAIL (testbench time limit %0d ns)", `OSS_LIMIT_NS);
    $fatal(1);
  end
  wire [15:0] tx_p, tx_n;
  fpga dut (
    .pcie_rx_p(16'd0), .pcie_rx_n(16'hffff),
    .pcie_tx_p(tx_p), .pcie_tx_n(tx_n),
    .pcie_refclk_p(refclk), .pcie_refclk_n(~refclk),
    .pcie_reset_n(perst_n)
  );
endmodule
