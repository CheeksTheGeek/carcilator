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
