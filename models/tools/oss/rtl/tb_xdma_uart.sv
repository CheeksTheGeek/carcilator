// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Testbench around maswx/xdma_uart's `xdma_uart_top` (fpga/rtl/xdma_uart.v), unmodified: the xdma_0 instance inside it is our shell
// (tools/xdma/gen_shell.py from tools/oss/cfg/xdma_uart.json) and its axi_uartlite_0 is tools/oss/rtl/standins/oss_uartlite.sv. The
// testbench drives only board pins: the 100 MHz PCIe reference clock, PERST# and idle serial lanes (the link is inside the shell).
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
  wire        link_up;
  xdma_uart_top dut (
    .pcie_ref_clk_p(refclk), .pcie_ref_clk_n(~refclk),
    .pcie_lane_rxp(16'd0), .pcie_lane_rxn(16'hffff), .pcie_lane_txp(tx_p), .pcie_lane_txn(tx_n),
    .pcie_perst_n(perst_n), .pcie_link_up(link_up)
  );
endmodule
