// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Testbench around verilog-pcie's example/Alveo/fpga top-level `fpga` of the AU280 build (rtl/fpga_au280.v), unmodified: the
// pcie4c_uscale_plus_0 instance inside it (the UltraScale+ PCIE4C block, as the AU280 / AU50 / AU55 tops use) is our shell
// (tools/pcie4/gen_shell.py from tools/oss/cfg/vpcie_au280.json). The testbench only drives board pins: 100 MHz reference clock,
// PERST#, idle serial lanes (the link is inside the shell); `hbm_cattrip` is the design's own constant-0 output.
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
  wire        cattrip;
  fpga dut (
    .hbm_cattrip(cattrip),
    .pcie_rx_p(16'd0), .pcie_rx_n(16'hffff),
    .pcie_tx_p(tx_p), .pcie_tx_n(tx_n),
    .pcie_refclk_1_p(refclk), .pcie_refclk_1_n(~refclk),
    .pcie_reset_n(perst_n)
  );
  // the design's own view of the endpoint's Device Control: pcie_us_cfg reads Extended Tag Field Enable (bit 8) through cfg_mgmt at the
  // capability offset 0x70 (UltraScale+) + 8; it reads 1 only if the shell's PCI Express capability is where PG213 puts it
  always @(posedge dut.core_inst.example_core_pcie_us_inst.ext_tag_enable)
    $display("PCIE4: vpcie: ext_tag_enable read as 1 by pcie_us_cfg at %0t ps", $time);
endmodule
