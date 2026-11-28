# AMD DDR4 SDRAM (MIG) IP, UltraScale+: user-side ports (generated from the Vivado 2025.2 IP)

Ground truth for the port-exact SystemVerilog shell `rtl/ddr4_mig/ddr4_mig.sv`. Vivado 2025.2 generated the AMD DDR4 SDRAM
memory interface IP (`ddr4`, v2.2) for `xcu250-figd2104-2L-e` in the configurations below; this table is each instantiation
template's port list (name, direction, width). Only port names, directions and widths were read; no vendor RTL or simulation
model was copied or run. Regenerate with `tools/mig/run_vivado.sh tools/mig/configs.tcl <work>` then
`python3 -I tools/mig/ports_table.py <work> docs/ref/mig_ddr4_ports.md`. Behaviour (the app-interface protocol) is from the
public PG150 and is summarised after the table; rules there have stable IDs `MIG-*`.

## Configurations

| key | mig_x64_native | mig_x72_native | mig_x64_axi | mig_x72_axi | mig_x64_x16part | mig_x64_se |
|---|---|---|---|---|---|---|
| `C0.DDR4_MemoryPart` | MT40A512M8RH-075E | MT40A512M8RH-075E | MT40A512M8RH-075E | MT40A512M8RH-075E | MT40A256M16GE-075E | MT40A512M8RH-075E |
| `C0.DDR4_DataWidth` | 64 | 72 | 64 | 72 | 64 | 64 |
| `C0.DDR4_Ecc` | false | true | false | true | false | false |
| `C0.DDR4_AxiSelection` | false | false | true | true | false | false |
| `C0.DDR4_AxiDataWidth` | 64 | 64 | 512 | 512 | 64 | 64 |
| `C0.DDR4_AxiAddressWidth` | 32 | 32 | 32 | 32 | 32 | 32 |
| `C0.DDR4_AxiIDWidth` | 4 | 4 | 4 | 4 | 4 | 4 |
| `C0.DDR4_PhyClockRatio` | 4:1 | 4:1 | 4:1 | 4:1 | 4:1 | 4:1 |
| `C0.DDR4_TimePeriod` | 750 | 750 | 750 | 750 | 750 | 750 |
| `C0.DDR4_CasLatency` | 18 | 18 | 18 | 18 | 18 | 18 |
| `C0.DDR4_CasWriteLatency` | 14 | 14 | 14 | 14 | 14 | 14 |
| `C0.DDR4_UserRefresh_ZQCS` | false | false | false | false | true | false |
| `C0.DDR4_Capacity` | 512 | 512 | 512 | 512 | 512 | 512 |
| `C0.DDR4_Mem_Add_Map` | ROW_COLUMN_BANK | ROW_COLUMN_BANK | ROW_COLUMN_BANK | ROW_COLUMN_BANK | ROW_COLUMN_BANK | ROW_COLUMN_BANK |
| `C0.DDR4_DataMask` | DM_NO_DBI | NO_DM_NO_DBI | DM_NO_DBI | NO_DM_NO_DBI | DM_NO_DBI | DM_NO_DBI |
| `C0.DDR4_Ordering` | Normal | Normal | Normal | Normal | Normal | Normal |
| `C0.DDR4_AxiArbitrationScheme` | RD_PRI_REG | RD_PRI_REG | RD_PRI_REG | RD_PRI_REG | RD_PRI_REG | RD_PRI_REG |
| `System_Clock` | Differential | Differential | Differential | Differential | Differential | No_Buffer |
| `C0.DDR4_InputClockPeriod` | 14251 | 14251 | 14251 | 14251 | 14251 | 14251 |
| `C0.DDR4_CKE_SKEW_0` | 0 | 0 | 0 | 0 | 0 | 0 |

## Ports (99 distinct names; `-` = absent in that configuration)

| port | dir | mig_x64_native | mig_x72_native | mig_x64_axi | mig_x72_axi | mig_x64_x16part | mig_x64_se |
|---|---|---|---|---|---|---|---|
| `c0_init_calib_complete` | output | 1 | 1 | 1 | 1 | 1 | 1 |
| `dbg_clk` | output | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_sys_clk_p` | input | 1 | 1 | 1 | 1 | 1 | - |
| `c0_sys_clk_n` | input | 1 | 1 | 1 | 1 | 1 | - |
| `dbg_bus` | output | 512 | 512 | 512 | 512 | 512 | 512 |
| `c0_ddr4_adr` | output | 17 | 17 | 17 | 17 | 17 | 17 |
| `c0_ddr4_ba` | output | 2 | 2 | 2 | 2 | 2 | 2 |
| `c0_ddr4_cke` | output | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_cs_n` | output | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_dm_dbi_n` | inout | 8 | 9 | 8 | 9 | 8 | 8 |
| `c0_ddr4_dq` | inout | 64 | 72 | 64 | 72 | 64 | 64 |
| `c0_ddr4_dqs_c` | inout | 8 | 9 | 8 | 9 | 8 | 8 |
| `c0_ddr4_dqs_t` | inout | 8 | 9 | 8 | 9 | 8 | 8 |
| `c0_ddr4_odt` | output | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_bg` | output | 2 | 2 | 2 | 2 | 1 | 2 |
| `c0_ddr4_reset_n` | output | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_act_n` | output | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_ck_c` | output | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_ck_t` | output | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_ui_clk` | output | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_ui_clk_sync_rst` | output | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_app_en` | input | 1 | 1 | - | - | 1 | 1 |
| `c0_ddr4_app_hi_pri` | input | 1 | 1 | - | - | 1 | 1 |
| `c0_ddr4_app_wdf_end` | input | 1 | 1 | - | - | 1 | 1 |
| `c0_ddr4_app_wdf_wren` | input | 1 | 1 | - | - | 1 | 1 |
| `c0_ddr4_app_rd_data_end` | output | 1 | 1 | - | - | 1 | 1 |
| `c0_ddr4_app_rd_data_valid` | output | 1 | 1 | - | - | 1 | 1 |
| `c0_ddr4_app_rdy` | output | 1 | 1 | - | - | 1 | 1 |
| `c0_ddr4_app_wdf_rdy` | output | 1 | 1 | - | - | 1 | 1 |
| `c0_ddr4_app_addr` | input | 29 | 29 | - | - | 28 | 29 |
| `c0_ddr4_app_cmd` | input | 3 | 3 | - | - | 3 | 3 |
| `c0_ddr4_app_wdf_data` | input | 512 | 512 | - | - | 512 | 512 |
| `c0_ddr4_app_wdf_mask` | input | 64 | 64 | - | - | 64 | 64 |
| `c0_ddr4_app_rd_data` | output | 512 | 512 | - | - | 512 | 512 |
| `sys_rst` | input | 1 | 1 | 1 | 1 | 1 | 1 |
| `c0_ddr4_ecc_err_addr` | output | - | 52 | - | - | - | - |
| `c0_ddr4_ecc_single` | output | - | 8 | - | - | - | - |
| `c0_ddr4_ecc_multiple` | output | - | 8 | - | - | - | - |
| `c0_ddr4_app_correct_en_i` | input | - | 1 | - | - | - | - |
| `c0_ddr4_aresetn` | input | - | - | 1 | 1 | - | - |
| `c0_ddr4_s_axi_awid` | input | - | - | 4 | 4 | - | - |
| `c0_ddr4_s_axi_awaddr` | input | - | - | 32 | 32 | - | - |
| `c0_ddr4_s_axi_awlen` | input | - | - | 8 | 8 | - | - |
| `c0_ddr4_s_axi_awsize` | input | - | - | 3 | 3 | - | - |
| `c0_ddr4_s_axi_awburst` | input | - | - | 2 | 2 | - | - |
| `c0_ddr4_s_axi_awlock` | input | - | - | 1 | 1 | - | - |
| `c0_ddr4_s_axi_awcache` | input | - | - | 4 | 4 | - | - |
| `c0_ddr4_s_axi_awprot` | input | - | - | 3 | 3 | - | - |
| `c0_ddr4_s_axi_awqos` | input | - | - | 4 | 4 | - | - |
| `c0_ddr4_s_axi_awvalid` | input | - | - | 1 | 1 | - | - |
| `c0_ddr4_s_axi_awready` | output | - | - | 1 | 1 | - | - |
| `c0_ddr4_s_axi_wdata` | input | - | - | 512 | 512 | - | - |
| `c0_ddr4_s_axi_wstrb` | input | - | - | 64 | 64 | - | - |
| `c0_ddr4_s_axi_wlast` | input | - | - | 1 | 1 | - | - |
| `c0_ddr4_s_axi_wvalid` | input | - | - | 1 | 1 | - | - |
| `c0_ddr4_s_axi_wready` | output | - | - | 1 | 1 | - | - |
| `c0_ddr4_s_axi_bready` | input | - | - | 1 | 1 | - | - |
| `c0_ddr4_s_axi_bid` | output | - | - | 4 | 4 | - | - |
| `c0_ddr4_s_axi_bresp` | output | - | - | 2 | 2 | - | - |
| `c0_ddr4_s_axi_bvalid` | output | - | - | 1 | 1 | - | - |
| `c0_ddr4_s_axi_arid` | input | - | - | 4 | 4 | - | - |
| `c0_ddr4_s_axi_araddr` | input | - | - | 32 | 32 | - | - |
| `c0_ddr4_s_axi_arlen` | input | - | - | 8 | 8 | - | - |
| `c0_ddr4_s_axi_arsize` | input | - | - | 3 | 3 | - | - |
| `c0_ddr4_s_axi_arburst` | input | - | - | 2 | 2 | - | - |
| `c0_ddr4_s_axi_arlock` | input | - | - | 1 | 1 | - | - |
| `c0_ddr4_s_axi_arcache` | input | - | - | 4 | 4 | - | - |
| `c0_ddr4_s_axi_arprot` | input | - | - | 3 | 3 | - | - |
| `c0_ddr4_s_axi_arqos` | input | - | - | 4 | 4 | - | - |
| `c0_ddr4_s_axi_arvalid` | input | - | - | 1 | 1 | - | - |
| `c0_ddr4_s_axi_arready` | output | - | - | 1 | 1 | - | - |
| `c0_ddr4_s_axi_rready` | input | - | - | 1 | 1 | - | - |
| `c0_ddr4_s_axi_rlast` | output | - | - | 1 | 1 | - | - |
| `c0_ddr4_s_axi_rvalid` | output | - | - | 1 | 1 | - | - |
| `c0_ddr4_s_axi_rresp` | output | - | - | 2 | 2 | - | - |
| `c0_ddr4_s_axi_rid` | output | - | - | 4 | 4 | - | - |
| `c0_ddr4_s_axi_rdata` | output | - | - | 512 | 512 | - | - |
| `c0_ddr4_s_axi_ctrl_awvalid` | input | - | - | - | 1 | - | - |
| `c0_ddr4_s_axi_ctrl_awready` | output | - | - | - | 1 | - | - |
| `c0_ddr4_s_axi_ctrl_awaddr` | input | - | - | - | 32 | - | - |
| `c0_ddr4_s_axi_ctrl_wvalid` | input | - | - | - | 1 | - | - |
| `c0_ddr4_s_axi_ctrl_wready` | output | - | - | - | 1 | - | - |
| `c0_ddr4_s_axi_ctrl_wdata` | input | - | - | - | 32 | - | - |
| `c0_ddr4_s_axi_ctrl_bvalid` | output | - | - | - | 1 | - | - |
| `c0_ddr4_s_axi_ctrl_bready` | input | - | - | - | 1 | - | - |
| `c0_ddr4_s_axi_ctrl_bresp` | output | - | - | - | 2 | - | - |
| `c0_ddr4_s_axi_ctrl_arvalid` | input | - | - | - | 1 | - | - |
| `c0_ddr4_s_axi_ctrl_arready` | output | - | - | - | 1 | - | - |
| `c0_ddr4_s_axi_ctrl_araddr` | input | - | - | - | 32 | - | - |
| `c0_ddr4_s_axi_ctrl_rvalid` | output | - | - | - | 1 | - | - |
| `c0_ddr4_s_axi_ctrl_rready` | input | - | - | - | 1 | - | - |
| `c0_ddr4_s_axi_ctrl_rdata` | output | - | - | - | 32 | - | - |
| `c0_ddr4_s_axi_ctrl_rresp` | output | - | - | - | 2 | - | - |
| `c0_ddr4_interrupt` | output | - | - | - | 1 | - | - |
| `c0_ddr4_app_ref_req` | input | - | - | - | - | 1 | - |
| `c0_ddr4_app_ref_ack` | output | - | - | - | - | 1 | - |
| `c0_ddr4_app_zq_req` | input | - | - | - | - | 1 | - |
| `c0_ddr4_app_zq_ack` | output | - | - | - | - | 1 | - |
| `c0_sys_clk_i` | input | - | - | - | - | - | 1 |

## Application-interface protocol (PG150, public; summarised, rule IDs are ours)

Source: AMD PG150 "UltraScale Architecture-Based FPGAs Memory IP", chapter "Core Architecture / User Interface" (native
interface, AXI4 slave interface). The PDF is not redistributed; the text below is a paraphrase of behaviour, to be re-checked
against the owner's copy of PG150 where marked `[verify]`. Port names are from the Vivado tables above (they win on any
disagreement). `ui_clk` is the 4:1 user clock (one fourth of the DDR clock); everything below is sampled on its rising edge.

| id | rule |
|---|---|
| MIG-CLK-1 | `c0_ddr4_ui_clk` is the user-interface clock, 1/4 of the DRAM clock in the 4:1 ratio. The application is clocked by it. |
| MIG-CLK-2 | `c0_ddr4_ui_clk_sync_rst` is high from reset until the controller leaves reset, and is synchronous to `ui_clk`; `sys_rst` (active high by default) resets the core. |
| MIG-CAL-1 | `c0_init_calib_complete` rises when DRAM initialisation and calibration are done; the application must not issue commands or write data before it is high. |
| MIG-CMD-1 | A native command is accepted on a `ui_clk` edge where `app_en` and `app_rdy` are both high; `app_cmd`, `app_addr` and `app_hi_pri` must be held stable while `app_en` is high until the accepting edge (the request must not be withdrawn). |
| MIG-CMD-2 | `app_cmd` 3'b000 = write, 3'b001 = read; other codes are reserved (3'b011 / 3'b100.. are not used in the non-ECC native interface). [verify] |
| MIG-CMD-3 | In the 4:1 ratio one command moves one BL8 burst: `app_wdf_data` / `app_rd_data` are 512 bits = 8 beats of the 64-bit channel (beat 0 in bits 63:0). `app_wdf_mask` is 64 bits (one bit per data byte, 1 = byte not written). |
| MIG-CMD-4 | `app_addr` selects one BL8 burst: the three low column bits are the beat within the burst and must be 0 (a command's address is BL8-aligned). |
| MIG-WR-1 | A write data word is accepted on an edge where `app_wdf_wren` and `app_wdf_rdy` are both high; `app_wdf_end` must be high with the (single, in 4:1) data word of the burst. |
| MIG-WR-2 | Write data may be presented before, with, or after the write command (the controller holds the command until its data has arrived); data words are consumed in command order. The number of data words accepted must equal the number of write commands. [verify the exact skew limit: PG150 bounds how far the data may precede or follow the command] |
| MIG-WR-3 | `app_wdf_rdy` low means the write data FIFO is full; `app_wdf_wren` must not be treated as accepted. `app_rdy` low means the command queue (or the data it waits for) is full: the command is not accepted. |
| MIG-RD-1 | Read data is returned on `app_rd_data` with `app_rd_data_valid` high for one `ui_clk` per burst, and `app_rd_data_end` high with it (4:1: the burst is a single word). |
| MIG-RD-2 | Read data is returned in the order the read commands were accepted (the controller may reorder DRAM commands internally, the user interface restores order). |
| MIG-RD-3 | There is no read-data tag: the application associates data with commands by order alone. |
| MIG-REF-1 | Periodic refresh and ZQ calibration (ZQCS) are performed by the controller without application involvement. With `UserRefresh_ZQCS` the ports `app_ref_req/ack` and `app_zq_req/ack` let the application request them: a request is held until the matching ack pulses. |
| MIG-ECC-1 | ECC configuration (72-bit): single-bit errors are corrected and flagged on `ecc_single` (per beat), double on `ecc_multiple`, `ecc_err_addr` gives the address; `app_correct_en_i` enables correction. The 8 ECC bits are not part of `app_wdf_data`. |
| MIG-AXI-1 | The AXI4 slave interface (`c0_ddr4_s_axi_*`) is a standard AXI4 slave: INCR/FIXED/WRAP bursts up to 256 beats, `awsize`/`arsize` up to the data width (64 B at 512 bits), `wstrb` byte enables, one `bresp` per write burst and `rid`/`rlast`/`rresp` per read burst, OKAY responses. The AXI4 address space is byte addressed. |
| MIG-AXI-2 | Read responses with the same ID are returned in order. Reads with different IDs may be returned out of order (the AXI wrapper's internal tag RAM; `RD_PRI_REG` arbitration). The write response is issued after the burst's data has been accepted by the controller. |
| MIG-AXI-3 | `c0_ddr4_aresetn` (active low) resets the AXI slave. In the AXI configuration the native `app_*` ports do not exist. |
| MIG-AXI-4 | With ECC the AXI4-Lite control interface (`c0_ddr4_s_axi_ctrl_*`) exposes the ECC status / injection registers and `c0_ddr4_interrupt`. |
| MIG-PIN-1 | The DRAM pins (`c0_ddr4_*`) follow JESD79-4C: `adr[16:0]` carries A16..A0 with A16/A15/A14 doubling as RAS_n/CAS_n/WE_n; `dm_dbi_n`, `dq`, `dqs_t`, `dqs_c` are bidirectional, one DQS pair and one DM/DBI per byte; x72 adds one byte (ECC). |
