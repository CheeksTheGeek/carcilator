// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Testbench around Xilinx/open-nic-shell's `open_nic_shell` (src/open_nic_shell.sv), unmodified, built for the AU250 (`__au250__`) with
// `__synthesis__` so that the design's QDMA, CMAC and system configuration blocks are the real ones (not the design's own simulation
// bypass). The qdma_no_sriov instance inside it is our shell (tools/qdma/gen_shell.py from tools/oss/cfg/open_nic_qdma.json). The
// testbench drives only board pins: the 100 MHz PCIe reference clock, PERST#, idle serial lanes (the PCIe link is inside the shell, the
// 100G port is the CMAC stand-in, a loopback), the QSFP management pins and the satellite controller UART idle.
// With -DOSS_MON the testbench also prints one line per packet at four points of the packet path (hierarchical references into the
// design: nothing is driven), the debug view used in docs/ref/oss-open-nic.md.
`timescale 1ps/1ps
module tb;
  reg refclk = 1'b0;
  always #5000 refclk = ~refclk;
  reg qsfp_clk = 1'b0;
  always #3200 qsfp_clk = ~qsfp_clk;            // 156.25 MHz
  reg perst_n = 1'b0;
  initial #100000 perst_n = 1'b1;
  // simulated-time limit: a hang never passes silently
  initial begin
    #(`OSS_LIMIT_NS * 1000);
    $display("PCIE4: FAIL (testbench time limit %0d ns)", `OSS_LIMIT_NS);
    $fatal(1);
  end
  wire [15:0] pcie_txp, pcie_txn;
  wire [3:0]  qsfp_txp, qsfp_txn;
  wire        uart_txd;
  wire [1:0]  qsfp_resetl, qsfp_lpmode, qsfp_modsell;
  open_nic_shell dut (
    .qsfp_resetl(qsfp_resetl), .qsfp_modprsl(2'b11), .qsfp_intl(2'b11), .qsfp_lpmode(qsfp_lpmode), .qsfp_modsell(qsfp_modsell),
    .satellite_gpio(4'd0), .satellite_uart_0_rxd(1'b1), .satellite_uart_0_txd(uart_txd),
    .pcie_rxp(pcie_txp), .pcie_rxn(pcie_txn), .pcie_txp(pcie_txp), .pcie_txn(pcie_txn),
    .pcie_refclk_p(refclk), .pcie_refclk_n(~refclk), .pcie_rstn(perst_n),
    .qsfp_rxp(4'd0), .qsfp_rxn(4'hf), .qsfp_txp(qsfp_txp), .qsfp_txn(qsfp_txn),
    .qsfp_refclk_p(qsfp_clk), .qsfp_refclk_n(~qsfp_clk)
  );
`ifdef OSS_MON
  // per packet: the stream out of the QDMA (H2C), into the packet adapter (TX), out of it (RX) and into the QDMA (C2H)
  always @(posedge dut.axis_aclk[0]) begin
    if (dut.axis_qdma_h2c_tvalid[0] && dut.axis_qdma_h2c_tready[0] && dut.axis_qdma_h2c_tlast[0])
      $display("MON %0t h2c  out of the QDMA subsystem: size %0d", $time, dut.axis_qdma_h2c_tuser_size[15:0]);
    if (dut.qdma_if[0].qdma_subsystem_inst.axis_qdma_h2c_tvalid && dut.qdma_if[0].qdma_subsystem_inst.axis_qdma_h2c_tready && dut.qdma_if[0].qdma_subsystem_inst.axis_qdma_h2c_tlast)
      $display("MON %0t h2c  out of the QDMA IP: mty %0d qid %0d", $time, dut.qdma_if[0].qdma_subsystem_inst.axis_qdma_h2c_tuser_mty, dut.qdma_if[0].qdma_subsystem_inst.axis_qdma_h2c_tuser_qid);
    if (dut.axis_adap_tx_250mhz_tvalid[0] && dut.axis_adap_tx_250mhz_tready[0] && dut.axis_adap_tx_250mhz_tlast[0])
      $display("MON %0t tx   into adapter: size %0d src %h dst %h", $time, dut.axis_adap_tx_250mhz_tuser_size[15:0], dut.axis_adap_tx_250mhz_tuser_src[15:0], dut.axis_adap_tx_250mhz_tuser_dst[15:0]);
    if (dut.axis_adap_rx_250mhz_tvalid[0] && dut.axis_adap_rx_250mhz_tready[0] && dut.axis_adap_rx_250mhz_tlast[0])
      $display("MON %0t rx   out of adapter: size %0d", $time, dut.axis_adap_rx_250mhz_tuser_size[15:0]);
    if (dut.axis_qdma_c2h_tvalid[0] && dut.axis_qdma_c2h_tready[0] && dut.axis_qdma_c2h_tlast[0])
      $display("MON %0t c2h  into QDMA subsystem: size %0d", $time, dut.axis_qdma_c2h_tuser_size[15:0]);
  end
`endif
endmodule
