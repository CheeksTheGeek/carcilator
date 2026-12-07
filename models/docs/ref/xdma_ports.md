# xdma (DMA/Bridge Subsystem for PCI Express, PG195) user-side ports (generated from the Vivado 2025.2 IP)

Ground truth for the port-exact SystemVerilog shell: Vivado 2025.2 generated the AMD `xdma` IP (v4.2) for `xcu250-figd2104-2L-e`
in the variants below (Advanced mode; DMA functional mode, `bridge*` = AXI_Bridge functional mode); this table is each instantiation template's port list (name, direction,
width; `-` = the port does not exist in that variant). Regenerate with `tools/xdma/ports.sh`.

| variant | AXI data width | interface | link | AXI-Lite master | AXI-Stream bypass | AXI-Lite slave |
|---|---|---|---|---|---|---|
| `xdma_mm64` | 64_bit | AXI_Memory_Mapped | 5.0_GT/s X1 | true | false | true |
| `xdma_mm128` | 128_bit | AXI_Memory_Mapped | 8.0_GT/s X4 | true | false | true |
| `xdma_mm256` | 256_bit | AXI_Memory_Mapped | 8.0_GT/s X8 | true | false | true |
| `xdma_mm512` | 512_bit | AXI_Memory_Mapped | 8.0_GT/s X16 | true | false | true |
| `xdma_mm64_min` | 64_bit | AXI_Memory_Mapped | 5.0_GT/s X1 | false | false | false |
| `xdma_mm128_bypass` | 128_bit | AXI_Memory_Mapped | 8.0_GT/s X4 | true | true | true |
| `xdma_mm128_msix` | 128_bit | AXI_Memory_Mapped | 8.0_GT/s X4 | true | false | true |
| `xdma_st64` | 64_bit | AXI_Stream | 5.0_GT/s X1 | true | false | true |
| `xdma_st128` | 128_bit | AXI_Stream | 8.0_GT/s X4 | true | false | true |
| `xdma_st256` | 256_bit | AXI_Stream | 8.0_GT/s X8 | true | false | true |
| `xdma_st512` | 512_bit | AXI_Stream | 8.0_GT/s X16 | true | false | true |
| `xdma_st64_min` | 64_bit | AXI_Stream | 5.0_GT/s X1 | false | false | false |
| `xdma_mm128_dscbyp` | 128_bit | AXI_Memory_Mapped | 8.0_GT/s X4 | true | false | true |
| `xdma_st128_dscbyp` | 128_bit | AXI_Stream | 8.0_GT/s X4 | true | false | true |
| `xdma_mm128_4ch` | 128_bit | AXI_Memory_Mapped | 8.0_GT/s X4 | true | false | true |
| `xdma_st128_4ch` | 128_bit | AXI_Stream | 8.0_GT/s X4 | true | false | true |
| `xdma_bridge128` | 128_bit | AXI_Memory_Mapped | 8.0_GT/s X4 | false | false | true |

228 distinct ports over all variants.

| port | dir | mm64 | mm128 | mm256 | mm512 | mm64_min | mm128_bypass | mm128_msix | st64 | st128 | st256 | st512 | st64_min | mm128_dscbyp | st128_dscbyp | mm128_4ch | st128_4ch | bridge128 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `sys_clk` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `sys_clk_gt` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `sys_rst_n` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `user_lnk_up` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `pci_exp_txp` | output | 1 | 4 | 8 | 16 | 1 | 4 | 4 | 1 | 4 | 8 | 16 | 1 | 4 | 4 | 4 | 4 | 4 |
| `pci_exp_txn` | output | 1 | 4 | 8 | 16 | 1 | 4 | 4 | 1 | 4 | 8 | 16 | 1 | 4 | 4 | 4 | 4 | 4 |
| `pci_exp_rxp` | input | 1 | 4 | 8 | 16 | 1 | 4 | 4 | 1 | 4 | 8 | 16 | 1 | 4 | 4 | 4 | 4 | 4 |
| `pci_exp_rxn` | input | 1 | 4 | 8 | 16 | 1 | 4 | 4 | 1 | 4 | 8 | 16 | 1 | 4 | 4 | 4 | 4 | 4 |
| `axi_aclk` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `axi_aresetn` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `usr_irq_req` | input | 1 | 1 | 1 | 1 | 1 | 1 | 4 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `usr_irq_ack` | output | 1 | 1 | 1 | 1 | 1 | 1 | 4 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `msi_enable` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `msi_vector_width` | output | 3 | 3 | 3 | 3 | 3 | 3 | 3 | 3 | 3 | 3 | 3 | 3 | 3 | 3 | 3 | 3 | 3 |
| `m_axi_awready` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - | - | - | - | - | 1 | - | 1 | - | - |
| `m_axi_wready` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - | - | - | - | - | 1 | - | 1 | - | - |
| `m_axi_bid` | input | 4 | 4 | 4 | 4 | 4 | 4 | 4 | - | - | - | - | - | 4 | - | 4 | - | - |
| `m_axi_bresp` | input | 2 | 2 | 2 | 2 | 2 | 2 | 2 | - | - | - | - | - | 2 | - | 2 | - | - |
| `m_axi_bvalid` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - | - | - | - | - | 1 | - | 1 | - | - |
| `m_axi_arready` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - | - | - | - | - | 1 | - | 1 | - | - |
| `m_axi_rid` | input | 4 | 4 | 4 | 4 | 4 | 4 | 4 | - | - | - | - | - | 4 | - | 4 | - | - |
| `m_axi_rdata` | input | 64 | 128 | 256 | 512 | 64 | 128 | 128 | - | - | - | - | - | 128 | - | 128 | - | - |
| `m_axi_rresp` | input | 2 | 2 | 2 | 2 | 2 | 2 | 2 | - | - | - | - | - | 2 | - | 2 | - | - |
| `m_axi_rlast` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - | - | - | - | - | 1 | - | 1 | - | - |
| `m_axi_rvalid` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - | - | - | - | - | 1 | - | 1 | - | - |
| `m_axi_awid` | output | 4 | 4 | 4 | 4 | 4 | 4 | 4 | - | - | - | - | - | 4 | - | 4 | - | - |
| `m_axi_awaddr` | output | 64 | 64 | 64 | 64 | 64 | 64 | 64 | - | - | - | - | - | 64 | - | 64 | - | - |
| `m_axi_awlen` | output | 8 | 8 | 8 | 8 | 8 | 8 | 8 | - | - | - | - | - | 8 | - | 8 | - | - |
| `m_axi_awsize` | output | 3 | 3 | 3 | 3 | 3 | 3 | 3 | - | - | - | - | - | 3 | - | 3 | - | - |
| `m_axi_awburst` | output | 2 | 2 | 2 | 2 | 2 | 2 | 2 | - | - | - | - | - | 2 | - | 2 | - | - |
| `m_axi_awprot` | output | 3 | 3 | 3 | 3 | 3 | 3 | 3 | - | - | - | - | - | 3 | - | 3 | - | - |
| `m_axi_awvalid` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - | - | - | - | - | 1 | - | 1 | - | - |
| `m_axi_awlock` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - | - | - | - | - | 1 | - | 1 | - | - |
| `m_axi_awcache` | output | 4 | 4 | 4 | 4 | 4 | 4 | 4 | - | - | - | - | - | 4 | - | 4 | - | - |
| `m_axi_wdata` | output | 64 | 128 | 256 | 512 | 64 | 128 | 128 | - | - | - | - | - | 128 | - | 128 | - | - |
| `m_axi_wstrb` | output | 8 | 16 | 32 | 64 | 8 | 16 | 16 | - | - | - | - | - | 16 | - | 16 | - | - |
| `m_axi_wlast` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - | - | - | - | - | 1 | - | 1 | - | - |
| `m_axi_wvalid` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - | - | - | - | - | 1 | - | 1 | - | - |
| `m_axi_bready` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - | - | - | - | - | 1 | - | 1 | - | - |
| `m_axi_arid` | output | 4 | 4 | 4 | 4 | 4 | 4 | 4 | - | - | - | - | - | 4 | - | 4 | - | - |
| `m_axi_araddr` | output | 64 | 64 | 64 | 64 | 64 | 64 | 64 | - | - | - | - | - | 64 | - | 64 | - | - |
| `m_axi_arlen` | output | 8 | 8 | 8 | 8 | 8 | 8 | 8 | - | - | - | - | - | 8 | - | 8 | - | - |
| `m_axi_arsize` | output | 3 | 3 | 3 | 3 | 3 | 3 | 3 | - | - | - | - | - | 3 | - | 3 | - | - |
| `m_axi_arburst` | output | 2 | 2 | 2 | 2 | 2 | 2 | 2 | - | - | - | - | - | 2 | - | 2 | - | - |
| `m_axi_arprot` | output | 3 | 3 | 3 | 3 | 3 | 3 | 3 | - | - | - | - | - | 3 | - | 3 | - | - |
| `m_axi_arvalid` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - | - | - | - | - | 1 | - | 1 | - | - |
| `m_axi_arlock` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - | - | - | - | - | 1 | - | 1 | - | - |
| `m_axi_arcache` | output | 4 | 4 | 4 | 4 | 4 | 4 | 4 | - | - | - | - | - | 4 | - | 4 | - | - |
| `m_axi_rready` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - | - | - | - | - | 1 | - | 1 | - | - |
| `m_axil_awaddr` | output | 32 | 32 | 32 | 32 | - | 32 | 32 | 32 | 32 | 32 | 32 | - | 32 | 32 | 32 | 32 | - |
| `m_axil_awprot` | output | 3 | 3 | 3 | 3 | - | 3 | 3 | 3 | 3 | 3 | 3 | - | 3 | 3 | 3 | 3 | - |
| `m_axil_awvalid` | output | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | - |
| `m_axil_awready` | input | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | - |
| `m_axil_wdata` | output | 32 | 32 | 32 | 32 | - | 32 | 32 | 32 | 32 | 32 | 32 | - | 32 | 32 | 32 | 32 | - |
| `m_axil_wstrb` | output | 4 | 4 | 4 | 4 | - | 4 | 4 | 4 | 4 | 4 | 4 | - | 4 | 4 | 4 | 4 | - |
| `m_axil_wvalid` | output | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | - |
| `m_axil_wready` | input | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | - |
| `m_axil_bvalid` | input | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | - |
| `m_axil_bresp` | input | 2 | 2 | 2 | 2 | - | 2 | 2 | 2 | 2 | 2 | 2 | - | 2 | 2 | 2 | 2 | - |
| `m_axil_bready` | output | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | - |
| `m_axil_araddr` | output | 32 | 32 | 32 | 32 | - | 32 | 32 | 32 | 32 | 32 | 32 | - | 32 | 32 | 32 | 32 | - |
| `m_axil_arprot` | output | 3 | 3 | 3 | 3 | - | 3 | 3 | 3 | 3 | 3 | 3 | - | 3 | 3 | 3 | 3 | - |
| `m_axil_arvalid` | output | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | - |
| `m_axil_arready` | input | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | - |
| `m_axil_rdata` | input | 32 | 32 | 32 | 32 | - | 32 | 32 | 32 | 32 | 32 | 32 | - | 32 | 32 | 32 | 32 | - |
| `m_axil_rresp` | input | 2 | 2 | 2 | 2 | - | 2 | 2 | 2 | 2 | 2 | 2 | - | 2 | 2 | 2 | 2 | - |
| `m_axil_rvalid` | input | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | - |
| `m_axil_rready` | output | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | - |
| `cfg_mgmt_addr` | input | 19 | 19 | 19 | 19 | 19 | 19 | 19 | 19 | 19 | 19 | 19 | 19 | 19 | 19 | 19 | 19 | - |
| `cfg_mgmt_write` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - |
| `cfg_mgmt_write_data` | input | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | - |
| `cfg_mgmt_byte_enable` | input | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 | - |
| `cfg_mgmt_read` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - |
| `cfg_mgmt_read_data` | output | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | - |
| `cfg_mgmt_read_write_done` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | - |
| `s_axil_awaddr` | input | 32 | 32 | 32 | 32 | - | 32 | 32 | 32 | 32 | 32 | 32 | - | 32 | 32 | 32 | 32 | 32 |
| `s_axil_awprot` | input | 3 | 3 | 3 | 3 | - | 3 | 3 | 3 | 3 | 3 | 3 | - | 3 | 3 | 3 | 3 | 3 |
| `s_axil_awvalid` | input | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axil_awready` | output | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axil_wdata` | input | 32 | 32 | 32 | 32 | - | 32 | 32 | 32 | 32 | 32 | 32 | - | 32 | 32 | 32 | 32 | 32 |
| `s_axil_wstrb` | input | 4 | 4 | 4 | 4 | - | 4 | 4 | 4 | 4 | 4 | 4 | - | 4 | 4 | 4 | 4 | 4 |
| `s_axil_wvalid` | input | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axil_wready` | output | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axil_bvalid` | output | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axil_bresp` | output | 2 | 2 | 2 | 2 | - | 2 | 2 | 2 | 2 | 2 | 2 | - | 2 | 2 | 2 | 2 | 2 |
| `s_axil_bready` | input | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axil_araddr` | input | 32 | 32 | 32 | 32 | - | 32 | 32 | 32 | 32 | 32 | 32 | - | 32 | 32 | 32 | 32 | 32 |
| `s_axil_arprot` | input | 3 | 3 | 3 | 3 | - | 3 | 3 | 3 | 3 | 3 | 3 | - | 3 | 3 | 3 | 3 | 3 |
| `s_axil_arvalid` | input | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axil_arready` | output | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axil_rdata` | output | 32 | 32 | 32 | 32 | - | 32 | 32 | 32 | 32 | 32 | 32 | - | 32 | 32 | 32 | 32 | 32 |
| `s_axil_rresp` | output | 2 | 2 | 2 | 2 | - | 2 | 2 | 2 | 2 | 2 | 2 | - | 2 | 2 | 2 | 2 | 2 |
| `s_axil_rvalid` | output | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axil_rready` | input | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `m_axib_awid` | output | - | - | - | - | - | 4 | - | - | - | - | - | - | - | - | - | - | 4 |
| `m_axib_awaddr` | output | - | - | - | - | - | 64 | - | - | - | - | - | - | - | - | - | - | 32 |
| `m_axib_awlen` | output | - | - | - | - | - | 8 | - | - | - | - | - | - | - | - | - | - | 8 |
| `m_axib_awsize` | output | - | - | - | - | - | 3 | - | - | - | - | - | - | - | - | - | - | 3 |
| `m_axib_awburst` | output | - | - | - | - | - | 2 | - | - | - | - | - | - | - | - | - | - | 2 |
| `m_axib_awprot` | output | - | - | - | - | - | 3 | - | - | - | - | - | - | - | - | - | - | 3 |
| `m_axib_awvalid` | output | - | - | - | - | - | 1 | - | - | - | - | - | - | - | - | - | - | 1 |
| `m_axib_awready` | input | - | - | - | - | - | 1 | - | - | - | - | - | - | - | - | - | - | 1 |
| `m_axib_awlock` | output | - | - | - | - | - | 1 | - | - | - | - | - | - | - | - | - | - | 1 |
| `m_axib_awcache` | output | - | - | - | - | - | 4 | - | - | - | - | - | - | - | - | - | - | 4 |
| `m_axib_wdata` | output | - | - | - | - | - | 128 | - | - | - | - | - | - | - | - | - | - | 128 |
| `m_axib_wstrb` | output | - | - | - | - | - | 16 | - | - | - | - | - | - | - | - | - | - | 16 |
| `m_axib_wlast` | output | - | - | - | - | - | 1 | - | - | - | - | - | - | - | - | - | - | 1 |
| `m_axib_wvalid` | output | - | - | - | - | - | 1 | - | - | - | - | - | - | - | - | - | - | 1 |
| `m_axib_wready` | input | - | - | - | - | - | 1 | - | - | - | - | - | - | - | - | - | - | 1 |
| `m_axib_bid` | input | - | - | - | - | - | 4 | - | - | - | - | - | - | - | - | - | - | 4 |
| `m_axib_bresp` | input | - | - | - | - | - | 2 | - | - | - | - | - | - | - | - | - | - | 2 |
| `m_axib_bvalid` | input | - | - | - | - | - | 1 | - | - | - | - | - | - | - | - | - | - | 1 |
| `m_axib_bready` | output | - | - | - | - | - | 1 | - | - | - | - | - | - | - | - | - | - | 1 |
| `m_axib_arid` | output | - | - | - | - | - | 4 | - | - | - | - | - | - | - | - | - | - | 4 |
| `m_axib_araddr` | output | - | - | - | - | - | 64 | - | - | - | - | - | - | - | - | - | - | 32 |
| `m_axib_arlen` | output | - | - | - | - | - | 8 | - | - | - | - | - | - | - | - | - | - | 8 |
| `m_axib_arsize` | output | - | - | - | - | - | 3 | - | - | - | - | - | - | - | - | - | - | 3 |
| `m_axib_arburst` | output | - | - | - | - | - | 2 | - | - | - | - | - | - | - | - | - | - | 2 |
| `m_axib_arprot` | output | - | - | - | - | - | 3 | - | - | - | - | - | - | - | - | - | - | 3 |
| `m_axib_arvalid` | output | - | - | - | - | - | 1 | - | - | - | - | - | - | - | - | - | - | 1 |
| `m_axib_arready` | input | - | - | - | - | - | 1 | - | - | - | - | - | - | - | - | - | - | 1 |
| `m_axib_arlock` | output | - | - | - | - | - | 1 | - | - | - | - | - | - | - | - | - | - | 1 |
| `m_axib_arcache` | output | - | - | - | - | - | 4 | - | - | - | - | - | - | - | - | - | - | 4 |
| `m_axib_rid` | input | - | - | - | - | - | 4 | - | - | - | - | - | - | - | - | - | - | 4 |
| `m_axib_rdata` | input | - | - | - | - | - | 128 | - | - | - | - | - | - | - | - | - | - | 128 |
| `m_axib_rresp` | input | - | - | - | - | - | 2 | - | - | - | - | - | - | - | - | - | - | 2 |
| `m_axib_rlast` | input | - | - | - | - | - | 1 | - | - | - | - | - | - | - | - | - | - | 1 |
| `m_axib_rvalid` | input | - | - | - | - | - | 1 | - | - | - | - | - | - | - | - | - | - | 1 |
| `m_axib_rready` | output | - | - | - | - | - | 1 | - | - | - | - | - | - | - | - | - | - | 1 |
| `msix_enable` | output | - | - | - | - | - | - | 1 | - | - | - | - | - | - | - | - | - | - |
| `s_axis_c2h_tdata_0` | input | - | - | - | - | - | - | - | 64 | 128 | 256 | 512 | 64 | - | 128 | - | 128 | - |
| `s_axis_c2h_tlast_0` | input | - | - | - | - | - | - | - | 1 | 1 | 1 | 1 | 1 | - | 1 | - | 1 | - |
| `s_axis_c2h_tvalid_0` | input | - | - | - | - | - | - | - | 1 | 1 | 1 | 1 | 1 | - | 1 | - | 1 | - |
| `s_axis_c2h_tready_0` | output | - | - | - | - | - | - | - | 1 | 1 | 1 | 1 | 1 | - | 1 | - | 1 | - |
| `s_axis_c2h_tkeep_0` | input | - | - | - | - | - | - | - | 8 | 16 | 32 | 64 | 8 | - | 16 | - | 16 | - |
| `m_axis_h2c_tdata_0` | output | - | - | - | - | - | - | - | 64 | 128 | 256 | 512 | 64 | - | 128 | - | 128 | - |
| `m_axis_h2c_tlast_0` | output | - | - | - | - | - | - | - | 1 | 1 | 1 | 1 | 1 | - | 1 | - | 1 | - |
| `m_axis_h2c_tvalid_0` | output | - | - | - | - | - | - | - | 1 | 1 | 1 | 1 | 1 | - | 1 | - | 1 | - |
| `m_axis_h2c_tready_0` | input | - | - | - | - | - | - | - | 1 | 1 | 1 | 1 | 1 | - | 1 | - | 1 | - |
| `m_axis_h2c_tkeep_0` | output | - | - | - | - | - | - | - | 8 | 16 | 32 | 64 | 8 | - | 16 | - | 16 | - |
| `c2h_dsc_byp_ready_0` | output | - | - | - | - | - | - | - | - | - | - | - | - | 1 | 1 | 1 | - | - |
| `c2h_dsc_byp_src_addr_0` | input | - | - | - | - | - | - | - | - | - | - | - | - | 64 | 64 | 64 | - | - |
| `c2h_dsc_byp_dst_addr_0` | input | - | - | - | - | - | - | - | - | - | - | - | - | 64 | 64 | 64 | - | - |
| `c2h_dsc_byp_len_0` | input | - | - | - | - | - | - | - | - | - | - | - | - | 28 | 28 | 28 | - | - |
| `c2h_dsc_byp_ctl_0` | input | - | - | - | - | - | - | - | - | - | - | - | - | 16 | 16 | 16 | - | - |
| `c2h_dsc_byp_load_0` | input | - | - | - | - | - | - | - | - | - | - | - | - | 1 | 1 | 1 | - | - |
| `h2c_dsc_byp_ready_0` | output | - | - | - | - | - | - | - | - | - | - | - | - | 1 | 1 | 1 | - | - |
| `h2c_dsc_byp_src_addr_0` | input | - | - | - | - | - | - | - | - | - | - | - | - | 64 | 64 | 64 | - | - |
| `h2c_dsc_byp_dst_addr_0` | input | - | - | - | - | - | - | - | - | - | - | - | - | 64 | 64 | 64 | - | - |
| `h2c_dsc_byp_len_0` | input | - | - | - | - | - | - | - | - | - | - | - | - | 28 | 28 | 28 | - | - |
| `h2c_dsc_byp_ctl_0` | input | - | - | - | - | - | - | - | - | - | - | - | - | 16 | 16 | 16 | - | - |
| `h2c_dsc_byp_load_0` | input | - | - | - | - | - | - | - | - | - | - | - | - | 1 | 1 | 1 | - | - |
| `c2h_dsc_byp_ready_2` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - | - |
| `c2h_dsc_byp_src_addr_2` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 64 | - | - |
| `c2h_dsc_byp_dst_addr_2` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 64 | - | - |
| `c2h_dsc_byp_len_2` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 28 | - | - |
| `c2h_dsc_byp_ctl_2` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 16 | - | - |
| `c2h_dsc_byp_load_2` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - | - |
| `h2c_dsc_byp_ready_1` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - | - |
| `h2c_dsc_byp_src_addr_1` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 64 | - | - |
| `h2c_dsc_byp_dst_addr_1` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 64 | - | - |
| `h2c_dsc_byp_len_1` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 28 | - | - |
| `h2c_dsc_byp_ctl_1` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 16 | - | - |
| `h2c_dsc_byp_load_1` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - | - |
| `s_axis_c2h_tdata_1` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 128 | - |
| `s_axis_c2h_tlast_1` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `s_axis_c2h_tvalid_1` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `s_axis_c2h_tready_1` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `s_axis_c2h_tkeep_1` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 16 | - |
| `m_axis_h2c_tdata_1` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 128 | - |
| `m_axis_h2c_tlast_1` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `m_axis_h2c_tvalid_1` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `m_axis_h2c_tready_1` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `m_axis_h2c_tkeep_1` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 16 | - |
| `s_axis_c2h_tdata_2` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 128 | - |
| `s_axis_c2h_tlast_2` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `s_axis_c2h_tvalid_2` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `s_axis_c2h_tready_2` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `s_axis_c2h_tkeep_2` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 16 | - |
| `m_axis_h2c_tdata_2` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 128 | - |
| `m_axis_h2c_tlast_2` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `m_axis_h2c_tvalid_2` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `m_axis_h2c_tready_2` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `m_axis_h2c_tkeep_2` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 16 | - |
| `s_axis_c2h_tdata_3` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 128 | - |
| `s_axis_c2h_tlast_3` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `s_axis_c2h_tvalid_3` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `s_axis_c2h_tready_3` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `s_axis_c2h_tkeep_3` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 16 | - |
| `m_axis_h2c_tdata_3` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 128 | - |
| `m_axis_h2c_tlast_3` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `m_axis_h2c_tvalid_3` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `m_axis_h2c_tready_3` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 | - |
| `m_axis_h2c_tkeep_3` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 16 | - |
| `cfg_ltssm_state` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 6 |
| `axi_ctl_aresetn` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 |
| `interrupt_out` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 |
| `s_axib_awid` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 4 |
| `s_axib_awaddr` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 32 |
| `s_axib_awregion` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 4 |
| `s_axib_awlen` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 8 |
| `s_axib_awsize` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 3 |
| `s_axib_awburst` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 2 |
| `s_axib_awvalid` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 |
| `s_axib_wdata` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 128 |
| `s_axib_wstrb` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 16 |
| `s_axib_wlast` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 |
| `s_axib_wvalid` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 |
| `s_axib_bready` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 |
| `s_axib_arid` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 4 |
| `s_axib_araddr` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 32 |
| `s_axib_arregion` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 4 |
| `s_axib_arlen` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 8 |
| `s_axib_arsize` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 3 |
| `s_axib_arburst` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 2 |
| `s_axib_arvalid` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 |
| `s_axib_rready` | input | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 |
| `s_axib_awready` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 |
| `s_axib_wready` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 |
| `s_axib_bid` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 4 |
| `s_axib_bresp` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 2 |
| `s_axib_bvalid` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 |
| `s_axib_arready` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 |
| `s_axib_rid` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 4 |
| `s_axib_rdata` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 128 |
| `s_axib_rresp` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 2 |
| `s_axib_rlast` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 |
| `s_axib_rvalid` | output | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | - | 1 |
