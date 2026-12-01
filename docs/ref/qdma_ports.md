# qdma (QDMA Subsystem for PCI Express, PG302) user-side ports (generated from the Vivado 2025.2 IP)

Ground truth for the port-exact SystemVerilog shell: Vivado 2025.2 generated the AMD `qdma` IP (v5.1) for `xcu250-figd2104-2L-e`
in the variants below (Advanced mode, Gen3, QDMA functional mode); this table is each instantiation template's port list (name, direction,
width; `-` = the port does not exist in that variant). Regenerate with `tools/qdma/ports.sh`.

| variant | AXI data width | DMA interface | SR-IOV | descriptor bypass | queues | link |
|---|---|---|---|---|---|---|
| `qdma_mm_st512` | 512_bit | AXI_MM_and_AXI_Stream_with_Completion | false | None (rd_out=false wr_out=false) | 512 | 8.0_GT/s X16 |
| `qdma_mm_st512_sriov` | 512_bit | AXI_MM_and_AXI_Stream_with_Completion | true | None (rd_out=false wr_out=false) | 512 | 8.0_GT/s X16 |
| `qdma_mm512` | 512_bit | AXI_MM | false | None (rd_out=false wr_out=false) | 512 | 8.0_GT/s X16 |
| `qdma_st512` | 512_bit | AXI_Stream_with_Completion | false | None (rd_out=false wr_out=false) | 512 | 8.0_GT/s X16 |
| `qdma_mm_st256` | 256_bit | AXI_MM_and_AXI_Stream_with_Completion | false | None (rd_out=false wr_out=false) | 512 | 8.0_GT/s X8 |
| `qdma_mm_st128` | 128_bit | AXI_MM_and_AXI_Stream_with_Completion | false | None (rd_out=false wr_out=false) | 512 | 8.0_GT/s X4 |
| `qdma_mm_st512_byp` | 512_bit | AXI_MM_and_AXI_Stream_with_Completion | false | Descriptor_bypass_and_internal (rd_out=true wr_out=true) | 512 | 8.0_GT/s X16 |
| `qdma_st512_byp` | 512_bit | AXI_Stream_with_Completion | false | Descriptor_bypass_and_internal (rd_out=true wr_out=true) | 512 | 8.0_GT/s X16 |

220 distinct ports over all variants.

| port | dir | mm_st512 | mm_st512_sriov | mm512 | st512 | mm_st256 | mm_st128 | mm_st512_byp | st512_byp |
|---|---|---|---|---|---|---|---|---|---|
| `sys_clk` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `sys_clk_gt` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `sys_rst_n` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `user_lnk_up` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `pci_exp_txp` | output | 16 | 16 | 16 | 16 | 8 | 4 | 16 | 16 |
| `pci_exp_txn` | output | 16 | 16 | 16 | 16 | 8 | 4 | 16 | 16 |
| `pci_exp_rxp` | input | 16 | 16 | 16 | 16 | 8 | 4 | 16 | 16 |
| `pci_exp_rxn` | input | 16 | 16 | 16 | 16 | 8 | 4 | 16 | 16 |
| `axi_aclk` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `axi_aresetn` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `usr_irq_in_vld` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `usr_irq_in_vec` | input | 11 | 11 | 11 | 11 | 11 | 11 | 11 | 11 |
| `usr_irq_in_fnc` | input | 8 | 8 | 8 | 8 | 8 | 8 | 8 | 8 |
| `usr_irq_out_ack` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `usr_irq_out_fail` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `tm_dsc_sts_vld` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `tm_dsc_sts_port_id` | output | 3 | 3 | 3 | 3 | 3 | 3 | 3 | 3 |
| `tm_dsc_sts_qen` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `tm_dsc_sts_byp` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `tm_dsc_sts_dir` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `tm_dsc_sts_mm` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `tm_dsc_sts_error` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `tm_dsc_sts_qid` | output | 11 | 11 | 11 | 11 | 11 | 11 | 11 | 11 |
| `tm_dsc_sts_avl` | output | 16 | 16 | 16 | 16 | 16 | 16 | 16 | 16 |
| `tm_dsc_sts_qinv` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `tm_dsc_sts_irq_arm` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `tm_dsc_sts_rdy` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `tm_dsc_sts_pidx` | output | 16 | 16 | 16 | 16 | 16 | 16 | 16 | 16 |
| `dsc_crdt_in_crdt` | input | 16 | 16 | 16 | 16 | 16 | 16 | 16 | 16 |
| `dsc_crdt_in_qid` | input | 11 | 11 | 11 | 11 | 11 | 11 | 11 | 11 |
| `dsc_crdt_in_dir` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `dsc_crdt_in_fence` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `dsc_crdt_in_vld` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `dsc_crdt_in_rdy` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `m_axi_awready` | input | 1 | 1 | 1 | - | 1 | 1 | 1 | - |
| `m_axi_wready` | input | 1 | 1 | 1 | - | 1 | 1 | 1 | - |
| `m_axi_bid` | input | 4 | 4 | 4 | - | 4 | 4 | 4 | - |
| `m_axi_bresp` | input | 2 | 2 | 2 | - | 2 | 2 | 2 | - |
| `m_axi_bvalid` | input | 1 | 1 | 1 | - | 1 | 1 | 1 | - |
| `m_axi_arready` | input | 1 | 1 | 1 | - | 1 | 1 | 1 | - |
| `m_axi_rid` | input | 4 | 4 | 4 | - | 4 | 4 | 4 | - |
| `m_axi_rdata` | input | 512 | 512 | 512 | - | 256 | 128 | 512 | - |
| `m_axi_rresp` | input | 2 | 2 | 2 | - | 2 | 2 | 2 | - |
| `m_axi_rlast` | input | 1 | 1 | 1 | - | 1 | 1 | 1 | - |
| `m_axi_rvalid` | input | 1 | 1 | 1 | - | 1 | 1 | 1 | - |
| `m_axi_awid` | output | 4 | 4 | 4 | - | 4 | 4 | 4 | - |
| `m_axi_awaddr` | output | 64 | 64 | 64 | - | 64 | 64 | 64 | - |
| `m_axi_awuser` | output | 32 | 32 | 32 | - | 32 | 32 | 32 | - |
| `m_axi_awlen` | output | 8 | 8 | 8 | - | 8 | 8 | 8 | - |
| `m_axi_awsize` | output | 3 | 3 | 3 | - | 3 | 3 | 3 | - |
| `m_axi_awburst` | output | 2 | 2 | 2 | - | 2 | 2 | 2 | - |
| `m_axi_awprot` | output | 3 | 3 | 3 | - | 3 | 3 | 3 | - |
| `m_axi_awvalid` | output | 1 | 1 | 1 | - | 1 | 1 | 1 | - |
| `m_axi_awlock` | output | 1 | 1 | 1 | - | 1 | 1 | 1 | - |
| `m_axi_awcache` | output | 4 | 4 | 4 | - | 4 | 4 | 4 | - |
| `m_axi_wdata` | output | 512 | 512 | 512 | - | 256 | 128 | 512 | - |
| `m_axi_wuser` | output | 64 | 64 | 64 | - | 32 | 16 | 64 | - |
| `m_axi_wstrb` | output | 64 | 64 | 64 | - | 32 | 16 | 64 | - |
| `m_axi_wlast` | output | 1 | 1 | 1 | - | 1 | 1 | 1 | - |
| `m_axi_wvalid` | output | 1 | 1 | 1 | - | 1 | 1 | 1 | - |
| `m_axi_bready` | output | 1 | 1 | 1 | - | 1 | 1 | 1 | - |
| `m_axi_arid` | output | 4 | 4 | 4 | - | 4 | 4 | 4 | - |
| `m_axi_araddr` | output | 64 | 64 | 64 | - | 64 | 64 | 64 | - |
| `m_axi_aruser` | output | 32 | 32 | 32 | - | 32 | 32 | 32 | - |
| `m_axi_arlen` | output | 8 | 8 | 8 | - | 8 | 8 | 8 | - |
| `m_axi_arsize` | output | 3 | 3 | 3 | - | 3 | 3 | 3 | - |
| `m_axi_arburst` | output | 2 | 2 | 2 | - | 2 | 2 | 2 | - |
| `m_axi_arprot` | output | 3 | 3 | 3 | - | 3 | 3 | 3 | - |
| `m_axi_arvalid` | output | 1 | 1 | 1 | - | 1 | 1 | 1 | - |
| `m_axi_arlock` | output | 1 | 1 | 1 | - | 1 | 1 | 1 | - |
| `m_axi_arcache` | output | 4 | 4 | 4 | - | 4 | 4 | 4 | - |
| `m_axi_rready` | output | 1 | 1 | 1 | - | 1 | 1 | 1 | - |
| `m_axil_awaddr` | output | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 |
| `m_axil_awuser` | output | 55 | 55 | 55 | 55 | 55 | 55 | 55 | 55 |
| `m_axil_awprot` | output | 3 | 3 | 3 | 3 | 3 | 3 | 3 | 3 |
| `m_axil_awvalid` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `m_axil_awready` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `m_axil_wdata` | output | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 |
| `m_axil_wstrb` | output | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 |
| `m_axil_wvalid` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `m_axil_wready` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `m_axil_bvalid` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `m_axil_bresp` | input | 2 | 2 | 2 | 2 | 2 | 2 | 2 | 2 |
| `m_axil_bready` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `m_axil_araddr` | output | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 |
| `m_axil_aruser` | output | 55 | 55 | 55 | 55 | 55 | 55 | 55 | 55 |
| `m_axil_arprot` | output | 3 | 3 | 3 | 3 | 3 | 3 | 3 | 3 |
| `m_axil_arvalid` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `m_axil_arready` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `m_axil_rdata` | input | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 |
| `m_axil_rresp` | input | 2 | 2 | 2 | 2 | 2 | 2 | 2 | 2 |
| `m_axil_rvalid` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `m_axil_rready` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `m_axis_h2c_tdata` | output | 512 | 512 | - | 512 | 256 | 128 | 512 | 512 |
| `m_axis_h2c_tcrc` | output | 32 | 32 | - | 32 | 32 | 32 | 32 | 32 |
| `m_axis_h2c_tuser_qid` | output | 11 | 11 | - | 11 | 11 | 11 | 11 | 11 |
| `m_axis_h2c_tuser_port_id` | output | 3 | 3 | - | 3 | 3 | 3 | 3 | 3 |
| `m_axis_h2c_tuser_err` | output | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `m_axis_h2c_tuser_mdata` | output | 32 | 32 | - | 32 | 32 | 32 | 32 | 32 |
| `m_axis_h2c_tuser_mty` | output | 6 | 6 | - | 6 | 6 | 6 | 6 | 6 |
| `m_axis_h2c_tuser_zero_byte` | output | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `m_axis_h2c_tvalid` | output | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `m_axis_h2c_tlast` | output | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `m_axis_h2c_tready` | input | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axis_c2h_tdata` | input | 512 | 512 | - | 512 | 256 | 128 | 512 | 512 |
| `s_axis_c2h_tcrc` | input | 32 | 32 | - | 32 | 32 | 32 | 32 | 32 |
| `s_axis_c2h_ctrl_marker` | input | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axis_c2h_ctrl_port_id` | input | 3 | 3 | - | 3 | 3 | 3 | 3 | 3 |
| `s_axis_c2h_ctrl_ecc` | input | 7 | 7 | - | 7 | 7 | 7 | 7 | 7 |
| `s_axis_c2h_ctrl_len` | input | 16 | 16 | - | 16 | 16 | 16 | 16 | 16 |
| `s_axis_c2h_ctrl_qid` | input | 11 | 11 | - | 11 | 11 | 11 | 11 | 11 |
| `s_axis_c2h_ctrl_has_cmpt` | input | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axis_c2h_mty` | input | 6 | 6 | - | 6 | 6 | 6 | 6 | 6 |
| `s_axis_c2h_tvalid` | input | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axis_c2h_tlast` | input | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axis_c2h_tready` | output | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axis_c2h_cmpt_tdata` | input | 512 | 512 | - | 512 | 512 | 512 | 512 | 512 |
| `s_axis_c2h_cmpt_size` | input | 2 | 2 | - | 2 | 2 | 2 | 2 | 2 |
| `s_axis_c2h_cmpt_dpar` | input | 16 | 16 | - | 16 | 16 | 16 | 16 | 16 |
| `s_axis_c2h_cmpt_tvalid` | input | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axis_c2h_cmpt_ctrl_qid` | input | 11 | 11 | - | 11 | 11 | 11 | 11 | 11 |
| `s_axis_c2h_cmpt_ctrl_cmpt_type` | input | 2 | 2 | - | 2 | 2 | 2 | 2 | 2 |
| `s_axis_c2h_cmpt_ctrl_wait_pld_pkt_id` | input | 16 | 16 | - | 16 | 16 | 16 | 16 | 16 |
| `s_axis_c2h_cmpt_ctrl_port_id` | input | 3 | 3 | - | 3 | 3 | 3 | 3 | 3 |
| `s_axis_c2h_cmpt_ctrl_marker` | input | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axis_c2h_cmpt_ctrl_user_trig` | input | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axis_c2h_cmpt_ctrl_col_idx` | input | 3 | 3 | - | 3 | 3 | 3 | 3 | 3 |
| `s_axis_c2h_cmpt_ctrl_err_idx` | input | 3 | 3 | - | 3 | 3 | 3 | 3 | 3 |
| `s_axis_c2h_cmpt_tready` | output | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `s_axis_c2h_cmpt_ctrl_no_wrb_marker` | input | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `axis_c2h_status_drop` | output | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `axis_c2h_status_valid` | output | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `axis_c2h_status_cmp` | output | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `axis_c2h_status_error` | output | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `axis_c2h_status_last` | output | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `axis_c2h_status_qid` | output | 11 | 11 | - | 11 | 11 | 11 | 11 | 11 |
| `axis_c2h_dmawr_cmp` | output | 1 | 1 | - | 1 | 1 | 1 | 1 | 1 |
| `soft_reset_n` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `phy_ready` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `qsts_out_op` | output | 8 | 8 | 8 | 8 | 8 | 8 | 8 | 8 |
| `qsts_out_data` | output | 64 | 64 | 64 | 64 | 64 | 64 | 64 | 64 |
| `qsts_out_port_id` | output | 3 | 3 | 3 | 3 | 3 | 3 | 3 | 3 |
| `qsts_out_qid` | output | 13 | 13 | 13 | 13 | 13 | 13 | 13 | 13 |
| `qsts_out_vld` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `qsts_out_rdy` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `usr_flr_fnc` | output | - | 8 | - | - | - | - | - | - |
| `usr_flr_set` | output | - | 1 | - | - | - | - | - | - |
| `usr_flr_done_fnc` | input | - | 8 | - | - | - | - | - | - |
| `usr_flr_done_vld` | input | - | 1 | - | - | - | - | - | - |
| `h2c_byp_out_dsc` | output | - | - | - | - | - | - | 256 | 256 |
| `h2c_byp_out_st_mm` | output | - | - | - | - | - | - | 1 | 1 |
| `h2c_byp_out_dsc_sz` | output | - | - | - | - | - | - | 2 | 2 |
| `h2c_byp_out_qid` | output | - | - | - | - | - | - | 11 | 11 |
| `h2c_byp_out_error` | output | - | - | - | - | - | - | 1 | 1 |
| `h2c_byp_out_func` | output | - | - | - | - | - | - | 8 | 8 |
| `h2c_byp_out_cidx` | output | - | - | - | - | - | - | 16 | 16 |
| `h2c_byp_out_port_id` | output | - | - | - | - | - | - | 3 | 3 |
| `h2c_byp_out_vld` | output | - | - | - | - | - | - | 1 | 1 |
| `h2c_byp_out_rdy` | input | - | - | - | - | - | - | 1 | 1 |
| `h2c_byp_out_fmt` | output | - | - | - | - | - | - | 4 | 4 |
| `c2h_byp_out_dsc` | output | - | - | - | - | - | - | 256 | 256 |
| `c2h_byp_out_st_mm` | output | - | - | - | - | - | - | 1 | 1 |
| `c2h_byp_out_qid` | output | - | - | - | - | - | - | 11 | 11 |
| `c2h_byp_out_dsc_sz` | output | - | - | - | - | - | - | 2 | 2 |
| `c2h_byp_out_error` | output | - | - | - | - | - | - | 1 | 1 |
| `c2h_byp_out_func` | output | - | - | - | - | - | - | 8 | 8 |
| `c2h_byp_out_cidx` | output | - | - | - | - | - | - | 16 | 16 |
| `c2h_byp_out_port_id` | output | - | - | - | - | - | - | 3 | 3 |
| `c2h_byp_out_vld` | output | - | - | - | - | - | - | 1 | 1 |
| `c2h_byp_out_rdy` | input | - | - | - | - | - | - | 1 | 1 |
| `c2h_byp_out_fmt` | output | - | - | - | - | - | - | 4 | 4 |
| `c2h_byp_out_pfch_tag` | output | - | - | - | - | - | - | 7 | 7 |
| `c2h_byp_in_mm_radr` | input | - | - | - | - | - | - | 64 | - |
| `c2h_byp_in_mm_wadr` | input | - | - | - | - | - | - | 64 | - |
| `c2h_byp_in_mm_len` | input | - | - | - | - | - | - | 16 | - |
| `c2h_byp_in_mm_mrkr_req` | input | - | - | - | - | - | - | 1 | - |
| `c2h_byp_in_mm_port_id` | input | - | - | - | - | - | - | 3 | - |
| `c2h_byp_in_mm_sdi` | input | - | - | - | - | - | - | 1 | - |
| `c2h_byp_in_mm_qid` | input | - | - | - | - | - | - | 11 | - |
| `c2h_byp_in_mm_error` | input | - | - | - | - | - | - | 1 | - |
| `c2h_byp_in_mm_func` | input | - | - | - | - | - | - | 8 | - |
| `c2h_byp_in_mm_cidx` | input | - | - | - | - | - | - | 16 | - |
| `c2h_byp_in_mm_vld` | input | - | - | - | - | - | - | 1 | - |
| `c2h_byp_in_mm_no_dma` | input | - | - | - | - | - | - | 1 | - |
| `c2h_byp_in_mm_rdy` | output | - | - | - | - | - | - | 1 | - |
| `c2h_byp_in_st_csh_addr` | input | - | - | - | - | - | - | 64 | 64 |
| `c2h_byp_in_st_csh_port_id` | input | - | - | - | - | - | - | 3 | 3 |
| `c2h_byp_in_st_csh_qid` | input | - | - | - | - | - | - | 11 | 11 |
| `c2h_byp_in_st_csh_error` | input | - | - | - | - | - | - | 1 | 1 |
| `c2h_byp_in_st_csh_func` | input | - | - | - | - | - | - | 8 | 8 |
| `c2h_byp_in_st_csh_vld` | input | - | - | - | - | - | - | 1 | 1 |
| `c2h_byp_in_st_csh_rdy` | output | - | - | - | - | - | - | 1 | 1 |
| `c2h_byp_in_st_csh_pfch_tag` | input | - | - | - | - | - | - | 7 | 7 |
| `h2c_byp_in_mm_radr` | input | - | - | - | - | - | - | 64 | - |
| `h2c_byp_in_mm_wadr` | input | - | - | - | - | - | - | 64 | - |
| `h2c_byp_in_mm_len` | input | - | - | - | - | - | - | 16 | - |
| `h2c_byp_in_mm_mrkr_req` | input | - | - | - | - | - | - | 1 | - |
| `h2c_byp_in_mm_port_id` | input | - | - | - | - | - | - | 3 | - |
| `h2c_byp_in_mm_sdi` | input | - | - | - | - | - | - | 1 | - |
| `h2c_byp_in_mm_qid` | input | - | - | - | - | - | - | 11 | - |
| `h2c_byp_in_mm_error` | input | - | - | - | - | - | - | 1 | - |
| `h2c_byp_in_mm_func` | input | - | - | - | - | - | - | 8 | - |
| `h2c_byp_in_mm_cidx` | input | - | - | - | - | - | - | 16 | - |
| `h2c_byp_in_mm_no_dma` | input | - | - | - | - | - | - | 1 | - |
| `h2c_byp_in_mm_vld` | input | - | - | - | - | - | - | 1 | - |
| `h2c_byp_in_mm_rdy` | output | - | - | - | - | - | - | 1 | - |
| `h2c_byp_in_st_addr` | input | - | - | - | - | - | - | 64 | 64 |
| `h2c_byp_in_st_len` | input | - | - | - | - | - | - | 16 | 16 |
| `h2c_byp_in_st_eop` | input | - | - | - | - | - | - | 1 | 1 |
| `h2c_byp_in_st_sop` | input | - | - | - | - | - | - | 1 | 1 |
| `h2c_byp_in_st_mrkr_req` | input | - | - | - | - | - | - | 1 | 1 |
| `h2c_byp_in_st_port_id` | input | - | - | - | - | - | - | 3 | 3 |
| `h2c_byp_in_st_sdi` | input | - | - | - | - | - | - | 1 | 1 |
| `h2c_byp_in_st_qid` | input | - | - | - | - | - | - | 11 | 11 |
| `h2c_byp_in_st_error` | input | - | - | - | - | - | - | 1 | 1 |
| `h2c_byp_in_st_func` | input | - | - | - | - | - | - | 8 | 8 |
| `h2c_byp_in_st_cidx` | input | - | - | - | - | - | - | 16 | 16 |
| `h2c_byp_in_st_no_dma` | input | - | - | - | - | - | - | 1 | 1 |
| `h2c_byp_in_st_vld` | input | - | - | - | - | - | - | 1 | 1 |
| `h2c_byp_in_st_rdy` | output | - | - | - | - | - | - | 1 | 1 |

## Differences against `qdma_mm_st512`

* `qdma_mm_st512_sriov`: adds 4 ports (`usr_flr_fnc`, `usr_flr_set`, `usr_flr_done_fnc`, `usr_flr_done_vld`), removes 0, changes the width of 0.
* `qdma_mm512`: adds 0 ports, removes 44, changes the width of 0.
* `qdma_st512`: adds 0 ports, removes 38, changes the width of 0.
* `qdma_mm_st256`: adds 0 ports, removes 0, changes the width of 10 (data-path and lane ports).
* `qdma_mm_st128`: adds 0 ports, removes 0, changes the width of 10 (data-path and lane ports).
* `qdma_mm_st512_byp`: adds 71 ports, removes 0, changes the width of 0.
* `qdma_st512_byp`: adds 45 ports, removes 38, changes the width of 0.
