# AMD DDR4 SDRAM (MIG) IP, UltraScale+: user-side ports (generated from the Vivado 2025.2 IP)

Ground truth for the port-exact SystemVerilog shell `rtl/ddr4_mig/ddr4_mig.sv`. Vivado 2025.2 generated the AMD DDR4 SDRAM
memory interface IP (`ddr4`, v2.2) for `xcu250-figd2104-2L-e` in the configurations below; this table is each instantiation
template's port list (name, direction, width). Only port names, directions and widths were read; no vendor RTL or simulation
model was copied or run. Regenerate with `tools/mig/run_vivado.sh tools/mig/configs.tcl <work>` then
`python3 -I tools/mig/ports_table.py <work> docs/ref/mig_ddr4_ports.md`. Behaviour (the app-interface protocol) is from the
public PG150 and is summarised after the table; rules there have stable IDs `MIG-*`.

## Configurations

| key | mig_x64_native | mig_x72_native | mig_x64_axi | mig_x72_axi | mig_x64_x16part | mig_x64_se | mig_x64_dual | mig_x72_rdimm | mig_x72_quad |
|---|---|---|---|---|---|---|---|---|---|
| `C0.DDR4_MemoryPart` | MT40A512M8RH-075E | MT40A512M8RH-075E | MT40A512M8RH-075E | MT40A512M8RH-075E | MT40A256M16GE-075E | MT40A512M8RH-075E | MTA8ATF51264AZ-2G1 | MTA18ASF1G72PDZ-2G1 | MTA36ASF4G72LZ-2G3 |
| `C0.DDR4_DataWidth` | 64 | 72 | 64 | 72 | 64 | 64 | 64 | 72 | 72 |
| `C0.DDR4_Ecc` | false | true | false | true | false | false | false | true | true |
| `C0.DDR4_AxiSelection` | false | false | true | true | false | false | false | false | false |
| `C0.DDR4_AxiDataWidth` | 64 | 64 | 512 | 512 | 64 | 64 | 64 | 64 | 64 |
| `C0.DDR4_AxiAddressWidth` | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 | 32 |
| `C0.DDR4_AxiIDWidth` | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 | 4 |
| `C0.DDR4_PhyClockRatio` | 4:1 | 4:1 | 4:1 | 4:1 | 4:1 | 4:1 | 4:1 | 4:1 | 4:1 |
| `C0.DDR4_TimePeriod` | 750 | 750 | 750 | 750 | 750 | 750 | 1071 | 1071 | 1071 |
| `C0.DDR4_CasLatency` | 18 | 18 | 18 | 18 | 18 | 18 | 13 | 13 | 13 |
| `C0.DDR4_CasWriteLatency` | 14 | 14 | 14 | 14 | 14 | 14 | 10 | 10 | 10 |
| `C0.DDR4_UserRefresh_ZQCS` | false | false | false | false | true | false | false | false | false |
| `C0.DDR4_Capacity` | 512 | 512 | 512 | 512 | 512 | 512 | 512 | 512 | 512 |
| `C0.DDR4_Mem_Add_Map` | ROW_COLUMN_BANK | ROW_COLUMN_BANK | ROW_COLUMN_BANK | ROW_COLUMN_BANK | ROW_COLUMN_BANK | ROW_COLUMN_BANK | ROW_COLUMN_BANK | ROW_COLUMN_BANK | ROW_COLUMN_BANK |
| `C0.DDR4_DataMask` | DM_NO_DBI | NO_DM_NO_DBI | DM_NO_DBI | NO_DM_NO_DBI | DM_NO_DBI | DM_NO_DBI | DM_NO_DBI | NO_DM_NO_DBI | NONE |
| `C0.DDR4_Ordering` | Normal | Normal | Normal | Normal | Normal | Normal | Normal | Normal | Normal |
| `C0.DDR4_AxiArbitrationScheme` | RD_PRI_REG | RD_PRI_REG | RD_PRI_REG | RD_PRI_REG | RD_PRI_REG | RD_PRI_REG | RD_PRI_REG | RD_PRI_REG | RD_PRI_REG |
| `System_Clock` | Differential | Differential | Differential | Differential | Differential | No_Buffer | Differential | Differential | Differential |
| `C0.DDR4_InputClockPeriod` | 14251 | 14251 | 14251 | 14251 | 14251 | 14251 | 9996 | 9996 | 9996 |
| `C0.DDR4_CKE_SKEW_0` | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |

## Ports (100 distinct names; `-` = absent in that configuration)

| port | dir | mig_x64_native | mig_x72_native | mig_x64_axi | mig_x72_axi | mig_x64_x16part | mig_x64_se | mig_x64_dual | mig_x72_rdimm | mig_x72_quad |
|---|---|---|---|---|---|---|---|---|---|---|
| `c0_init_calib_complete` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `dbg_clk` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_sys_clk_p` | input | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 |
| `c0_sys_clk_n` | input | 1 | 1 | 1 | 1 | 1 | - | 1 | 1 | 1 |
| `dbg_bus` | output | 512 | 512 | 512 | 512 | 512 | 512 | 512 | 512 | 512 |
| `c0_ddr4_adr` | output | 17 | 17 | 17 | 17 | 17 | 17 | 17 | 17 | 17 |
| `c0_ddr4_ba` | output | 2 | 2 | 2 | 2 | 2 | 2 | 2 | 2 | 2 |
| `c0_ddr4_cke` | output | 1 | 1 | 1 | 1 | 1 | 1 | 2 | 2 | 4 |
| `c0_ddr4_cs_n` | output | 1 | 1 | 1 | 1 | 1 | 1 | 2 | 2 | 4 |
| `c0_ddr4_dm_dbi_n` | inout | 8 | 9 | 8 | 9 | 8 | 8 | 8 | 9 | - |
| `c0_ddr4_dq` | inout | 64 | 72 | 64 | 72 | 64 | 64 | 64 | 72 | 72 |
| `c0_ddr4_dqs_c` | inout | 8 | 9 | 8 | 9 | 8 | 8 | 8 | 9 | 18 |
| `c0_ddr4_dqs_t` | inout | 8 | 9 | 8 | 9 | 8 | 8 | 8 | 9 | 18 |
| `c0_ddr4_odt` | output | 1 | 1 | 1 | 1 | 1 | 1 | 2 | 2 | 4 |
| `c0_ddr4_bg` | output | 2 | 2 | 2 | 2 | 1 | 2 | 2 | 2 | 2 |
| `c0_ddr4_reset_n` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_act_n` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_ck_c` | output | 1 | 1 | 1 | 1 | 1 | 1 | 2 | 1 | 2 |
| `c0_ddr4_ck_t` | output | 1 | 1 | 1 | 1 | 1 | 1 | 2 | 1 | 2 |
| `c0_ddr4_ui_clk` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_ui_clk_sync_rst` | output | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_app_en` | input | 1 | 1 | - | - | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_app_hi_pri` | input | 1 | 1 | - | - | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_app_wdf_end` | input | 1 | 1 | - | - | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_app_wdf_wren` | input | 1 | 1 | - | - | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_app_rd_data_end` | output | 1 | 1 | - | - | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_app_rd_data_valid` | output | 1 | 1 | - | - | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_app_rdy` | output | 1 | 1 | - | - | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_app_wdf_rdy` | output | 1 | 1 | - | - | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_app_addr` | input | 29 | 29 | - | - | 28 | 29 | 30 | 30 | 33 |
| `c0_ddr4_app_cmd` | input | 3 | 3 | - | - | 3 | 3 | 3 | 3 | 3 |
| `c0_ddr4_app_wdf_data` | input | 512 | 512 | - | - | 512 | 512 | 512 | 512 | 512 |
| `c0_ddr4_app_wdf_mask` | input | 64 | 64 | - | - | 64 | 64 | 64 | 64 | 64 |
| `c0_ddr4_app_rd_data` | output | 512 | 512 | - | - | 512 | 512 | 512 | 512 | 512 |
| `sys_rst` | input | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_ecc_err_addr` | output | - | 52 | - | - | - | - | - | 52 | 52 |
| `c0_ddr4_ecc_single` | output | - | 8 | - | - | - | - | - | 8 | 8 |
| `c0_ddr4_ecc_multiple` | output | - | 8 | - | - | - | - | - | 8 | 8 |
| `c0_ddr4_app_correct_en_i` | input | - | 1 | - | - | - | - | - | 1 | 1 |
| `c0_ddr4_aresetn` | input | - | - | 1 | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_awid` | input | - | - | 4 | 4 | - | - | - | - | - |
| `c0_ddr4_s_axi_awaddr` | input | - | - | 32 | 32 | - | - | - | - | - |
| `c0_ddr4_s_axi_awlen` | input | - | - | 8 | 8 | - | - | - | - | - |
| `c0_ddr4_s_axi_awsize` | input | - | - | 3 | 3 | - | - | - | - | - |
| `c0_ddr4_s_axi_awburst` | input | - | - | 2 | 2 | - | - | - | - | - |
| `c0_ddr4_s_axi_awlock` | input | - | - | 1 | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_awcache` | input | - | - | 4 | 4 | - | - | - | - | - |
| `c0_ddr4_s_axi_awprot` | input | - | - | 3 | 3 | - | - | - | - | - |
| `c0_ddr4_s_axi_awqos` | input | - | - | 4 | 4 | - | - | - | - | - |
| `c0_ddr4_s_axi_awvalid` | input | - | - | 1 | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_awready` | output | - | - | 1 | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_wdata` | input | - | - | 512 | 512 | - | - | - | - | - |
| `c0_ddr4_s_axi_wstrb` | input | - | - | 64 | 64 | - | - | - | - | - |
| `c0_ddr4_s_axi_wlast` | input | - | - | 1 | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_wvalid` | input | - | - | 1 | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_wready` | output | - | - | 1 | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_bready` | input | - | - | 1 | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_bid` | output | - | - | 4 | 4 | - | - | - | - | - |
| `c0_ddr4_s_axi_bresp` | output | - | - | 2 | 2 | - | - | - | - | - |
| `c0_ddr4_s_axi_bvalid` | output | - | - | 1 | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_arid` | input | - | - | 4 | 4 | - | - | - | - | - |
| `c0_ddr4_s_axi_araddr` | input | - | - | 32 | 32 | - | - | - | - | - |
| `c0_ddr4_s_axi_arlen` | input | - | - | 8 | 8 | - | - | - | - | - |
| `c0_ddr4_s_axi_arsize` | input | - | - | 3 | 3 | - | - | - | - | - |
| `c0_ddr4_s_axi_arburst` | input | - | - | 2 | 2 | - | - | - | - | - |
| `c0_ddr4_s_axi_arlock` | input | - | - | 1 | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_arcache` | input | - | - | 4 | 4 | - | - | - | - | - |
| `c0_ddr4_s_axi_arprot` | input | - | - | 3 | 3 | - | - | - | - | - |
| `c0_ddr4_s_axi_arqos` | input | - | - | 4 | 4 | - | - | - | - | - |
| `c0_ddr4_s_axi_arvalid` | input | - | - | 1 | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_arready` | output | - | - | 1 | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_rready` | input | - | - | 1 | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_rlast` | output | - | - | 1 | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_rvalid` | output | - | - | 1 | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_rresp` | output | - | - | 2 | 2 | - | - | - | - | - |
| `c0_ddr4_s_axi_rid` | output | - | - | 4 | 4 | - | - | - | - | - |
| `c0_ddr4_s_axi_rdata` | output | - | - | 512 | 512 | - | - | - | - | - |
| `c0_ddr4_s_axi_ctrl_awvalid` | input | - | - | - | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_ctrl_awready` | output | - | - | - | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_ctrl_awaddr` | input | - | - | - | 32 | - | - | - | - | - |
| `c0_ddr4_s_axi_ctrl_wvalid` | input | - | - | - | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_ctrl_wready` | output | - | - | - | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_ctrl_wdata` | input | - | - | - | 32 | - | - | - | - | - |
| `c0_ddr4_s_axi_ctrl_bvalid` | output | - | - | - | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_ctrl_bready` | input | - | - | - | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_ctrl_bresp` | output | - | - | - | 2 | - | - | - | - | - |
| `c0_ddr4_s_axi_ctrl_arvalid` | input | - | - | - | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_ctrl_arready` | output | - | - | - | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_ctrl_araddr` | input | - | - | - | 32 | - | - | - | - | - |
| `c0_ddr4_s_axi_ctrl_rvalid` | output | - | - | - | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_ctrl_rready` | input | - | - | - | 1 | - | - | - | - | - |
| `c0_ddr4_s_axi_ctrl_rdata` | output | - | - | - | 32 | - | - | - | - | - |
| `c0_ddr4_s_axi_ctrl_rresp` | output | - | - | - | 2 | - | - | - | - | - |
| `c0_ddr4_interrupt` | output | - | - | - | 1 | - | - | - | - | - |
| `c0_ddr4_app_ref_req` | input | - | - | - | - | 1 | - | - | - | - |
| `c0_ddr4_app_ref_ack` | output | - | - | - | - | 1 | - | - | - | - |
| `c0_ddr4_app_zq_req` | input | - | - | - | - | 1 | - | - | - | - |
| `c0_ddr4_app_zq_ack` | output | - | - | - | - | 1 | - | - | - | - |
| `c0_sys_clk_i` | input | - | - | - | - | - | 1 | - | - | - |
| `c0_ddr4_parity` | output | - | - | - | - | - | - | - | 1 | 1 |
<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->

## Application-interface protocol (PG150, public)

Source: AMD PG150 "UltraScale Architecture FPGAs Memory Interface Solutions v7.1" (xilinx.com, 24 June 2015), Chapter 4
"Designing with the Core": Table 4-7 (User Interface), Tables 4-10/4-11 (DDR4 ROW_COLUMN_BANK mapping), Table 4-12
(app_cmd), and the sections "Command Path", "Write Path", "Read Path". The PDF is kept outside git
(`/mnt/ssd/carc-models-specs/pg150/`, not redistributed). It is the 2015 text of the MIS core; the current product guide (PG150
1.4 on docs.amd.com, a JavaScript site that could not be read here) may differ; rows marked `[newer?]` are the ones to
re-check there. Port names and widths are from the Vivado tables above (they win on any disagreement). All signals are
sampled on the rising edge of `ui_clk`.

| id | rule | PG150 v7.1 |
|---|---|---|
| MIG-CLK-1 | `ui_clk` is one quarter of the DRAM clock (4:1). | Table 4-7 `ui_clk` |
| MIG-CLK-2 | `ui_clk_sync_rst` is the active-high user interface reset, synchronous to `ui_clk`. | Table 4-7 |
| MIG-CAL-1 | `init_calib_complete` rises when calibration is finished; the application has NO need to wait for it before sending commands (`app_rdy` is low until the controller can accept them). Not a rule: the model accepts commands whenever `app_rdy` is high. | "init_calib_complete" |
| MIG-CMD-1 | A command is accepted on an edge where `app_en` and `app_rdy` are both high; while `app_rdy` is low the request (`app_cmd`, `app_addr`, `app_autoprecharge`) must be retried: held with `app_en` high until `app_rdy`. | "Command Path", Table 4-7 `app_rdy` |
| MIG-CMD-2 | `app_cmd` codes: write 3'b000, read 3'b001, wr_bytes 3'b011; other codes are undefined. | Table 4-12 |
| MIG-WR-4 | With ECC enabled, `wr_bytes` triggers a read-modify-write in the controller and is required for writes with any non-zero `app_wdf_mask` bit; a write with no mask bit set is a plain write. (The model also accepts `wr_bytes` on a non-ECC channel and treats it as a masked write.) | Table 4-12 text, AXI shim: "If ECC is enabled, all write commands with any of the mask bits enabled are issued as read-modify-write" |
| MIG-CMD-3 | In the 4:1 ratio one command moves one BL8 burst: `app_wdf_data` / `app_rd_data` are 512 bits (8 beats of the 64-bit channel), `app_wdf_mask` is 64 bits (one bit per byte, 1 = byte keeps its value). | Table 4-7, "Write Path" |
| MIG-ADDR-1 | `ROW_COLUMN_BANK`: `app_addr = {row, col[COL-1:3], bank, bank group, col[2:0]}`, the bank group in `app_addr[3 +: BG_W]`, so a stream stepping by 8 interleaves the bank groups (4 Gb x8 example: row [28:14], column [13:7] and [2:0], bank [6:5], bank group [4:3]). The model implements exactly this map. | Tables 4-10, 4-11 |
| MIG-WR-1 | Write data is registered in the write FIFO when `app_wdf_wren` and `app_wdf_rdy` are both high; `app_wdf_end` marks the last data cycle of the request (4:1 BL8: the single word) and is held with `app_wdf_wren`. | Table 4-7, "Write Path" |
| MIG-WR-2 | The write data may be presented with the command, before it, or after it; after is limited to two clock cycles ("the maximum delay is two clock cycles"). Commands and data are independent streams (`app_en` waits on `app_rdy`, `app_wdf_wren` on `app_wdf_rdy`). | "Command Path" Figure 4-3 |
| MIG-WR-3 | If `app_wdf_rdy` is deasserted the user logic holds `app_wdf_wren`, `app_wdf_end` and the valid `app_wdf_data` until `app_wdf_rdy` is asserted. | "Write Path" |
| MIG-RD-1 | `app_rd_data_valid` marks valid read data; `app_rd_data_end` marks the last cycle of the request's data (4:1 BL8: one cycle) and is not needed by user logic. | Table 4-7, "Read Path" |
| MIG-RD-2 | Read data is returned in the requested order. | "Read Path" |
| MIG-REF-1 | `app_ref_req` / `app_zq_req` (present with "Enable User Refresh and ZQCS Input") are pulsed for one cycle and then deasserted at least until `app_ref_ack` / `app_zq_ack` acknowledges that the command has been sent. | Table 4-7, "app_ref_req" |
| MIG-X-1 | Model rule (PLAN.md D4, not in PG150): an X or Z on `app_en`, `app_cmd`, `app_addr`, `app_wdf_wren` or `app_wdf_end` in a cycle is an application error, never read as 0. | - |
| MIG-X-2 | Model rule (PLAN.md D4, not in PG150): an X or Z on an AXI4 slave `s_axi_*valid`, `s_axi_bready`, `s_axi_rready`, or on the address-channel fields / `wstrb` / `wlast` of a channel whose valid is set, in a cycle is an application error; the channel is treated as idle, never read as 0. Unknown `s_axi_wdata` bits are carried to the DRAM pins as unknowns and read back as X (not an error). | - |
| MIG-ECC-1 | ECC configuration: single-bit errors corrected and flagged on `ecc_single` (per beat), double-bit on `ecc_multiple`, `ecc_err_addr` the address, `app_correct_en_i` enables correction; the 8 check bits are not part of `app_wdf_data`. `[newer?]` the register-level behaviour (AXI4-Lite control) is not modelled. | Table 4-7 `c0_ddr4_app_correct_en_i` |
| MIG-AXI-1 | The AXI4 slave interface (`c0_ddr4_s_axi_*`) is a standard AXI4 slave on the 512-bit data width: FIXED / INCR / WRAP bursts, `wstrb` byte enables, one `bresp` per write burst, `rid` / `rlast` / `rresp` per read burst. `[verify]` against the AXI section (Tables 4-16, 4-17). | Tables 4-16, 4-17 |
| MIG-AXI-2 | `c0_ddr4_aresetn` (active low) resets the AXI slave; in the AXI configuration the native `app_*` ports do not exist. The model returns reads in order (a legal AXI ordering). | Table 4-17 |
| MIG-AXI-3 | With ECC the AXI4-Lite control interface (`c0_ddr4_s_axi_ctrl_*`) exposes the ECC status / injection registers and `c0_ddr4_interrupt`; the model implements a stub. `[verify]` Table 4-18. | Table 4-18 |
| MIG-PIN-1 | The DRAM pins (`c0_ddr4_*`) follow JESD79-4C: `adr[16:0]` carries A16..A0 with A16/A15/A14 doubling as RAS_n/CAS_n/WE_n; `dm_dbi_n`, `dq`, `dqs_t`, `dqs_c` are bidirectional, one DQS pair and one DM/DBI per byte; x72 adds one byte (ECC). | Vivado templates |

Withdrawn after reading PG150: the first draft of this table (written from memory before the PDF was found) had a rule
"nothing before init_calib_complete" and one "app_addr[2:0] must be 0". PG150 says the application need not wait for calibration and
defines `app_addr[2:0]` as the column bits within the burst, so both were wrong; the model's checker does not contain them.
