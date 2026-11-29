<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->

# DFI protocol rules (catalogue)

Citation form: `DFI <interface>` = the interface chapter of the DFI specification (4.0 / 5.x numbering of that chapter could
not be checked, see README.md "Source status"); `[verify]` = wording, value or phase convention to be re-checked against
the PDF. `Side`: who must obey the rule (`C` controller, `P` PHY). The table is machine-read by the catalogue gate
(`crates/ddr4-dfi/tests/catalogue.rs`): the first column must equal the checker's rule registry exactly.

| id | side | rule | cite |
|---|---|---|---|
| DFI-INIT-1 | P | `dfi_init_complete` must not assert before `dfi_init_start` has been asserted | DFI status interface |
| DFI-INIT-2 | C | `dfi_init_start` must stay asserted until `dfi_init_complete` is asserted | DFI status interface [verify] |
| DFI-INIT-3 | C | no DRAM command (`dfi_cs_n` low) may be issued before `dfi_init_complete` | DFI status interface |
| DFI-INIT-4 | P | `dfi_init_complete` must stay asserted while `dfi_init_start` is asserted | DFI status interface [verify] |
| DFI-CMD-1 | C | no DRAM command (`dfi_cs_n` low) while `dfi_reset_n` is low | DFI control interface |
| DFI-CMD-2 | C | with `dfi_act_n` high, RAS_n/CAS_n/WE_n (address bits 16/15/14) = L/H/H is a reserved encoding and must not be issued | DFI control interface, JESD79-4C Table 35 |
| DFI-CMD-3 | C | no DRAM command while `dfi_dram_clk_disable` is asserted for that phase | DFI status interface [verify] |
| DFI-WR-1 | C | `dfi_wrdata_en` must start exactly `tphy_wrlat` memory clocks after a WRITE command | DFI write data interface |
| DFI-WR-2 | C | `dfi_wrdata_en` must not be asserted when no WRITE command is pending for it | DFI write data interface |
| DFI-WR-3 | C | the enable of one write must last exactly BL/2 memory clocks (BL8: 4) | DFI write data interface |
| DFI-WR-4 | C | `dfi_wrdata_cs_n` must select a rank during the enable | DFI write data interface [verify] |
| DFI-WR-5 | C | with more than one rank `dfi_wrdata_cs_n` must select, during the enable, the rank of the WRITE command | DFI write data interface [verify] |
| DFI-RD-1 | C | `dfi_rddata_en` must start exactly `trddata_en` memory clocks after a READ command | DFI read data interface |
| DFI-RD-2 | C | `dfi_rddata_en` must not be asserted when no READ command is pending for it | DFI read data interface |
| DFI-RD-3 | C | the enable of one read must last exactly BL/2 memory clocks | DFI read data interface |
| DFI-RD-4 | P | `dfi_rddata_valid` must arrive no later than `tphy_rdlat` after the matching `dfi_rddata_en` phase | DFI read data interface |
| DFI-RD-5 | P | `dfi_rddata_valid` must not be asserted without a matching `dfi_rddata_en` | DFI read data interface |
| DFI-RD-6 | C | `dfi_rddata_cs_n` must select, during the enable, the rank of the READ command | DFI read data interface [verify] |
| DFI-UPD-1 | C | `dfi_ctrlupd_req` must stay asserted until `dfi_ctrlupd_ack` is asserted | DFI update interface |
| DFI-UPD-2 | P | `dfi_ctrlupd_ack` must not be asserted without `dfi_ctrlupd_req` | DFI update interface |
| DFI-UPD-3 | C | `dfi_ctrlupd_req` must be asserted for at least `tctrlupd_min` DFI clocks | DFI update interface [verify] |
| DFI-UPD-4 | C | `dfi_phyupd_ack` must be asserted within `tphyupd_resp` DFI clocks of `dfi_phyupd_req` | DFI update interface |
| DFI-UPD-5 | C | no DRAM command and no data enable while `dfi_phyupd_ack` is asserted | DFI update interface [verify] |
| DFI-LP-1 | P | `dfi_lp_ack` must not be asserted without `dfi_lp_ctrl_req` | DFI low power control interface |
| DFI-LP-2 | C | `dfi_lp_ctrl_req` must stay asserted until `dfi_lp_ack` is asserted | DFI low power control interface |
| DFI-LP-3 | P | `dfi_lp_ack` must follow `dfi_lp_ctrl_req` within `tlp_resp` DFI clocks | DFI low power control interface |
| DFI-LP-4 | C | no DRAM command and no data enable while `dfi_lp_ack` is asserted | DFI low power control interface |
| DFI-TRN-1 | C | no leveling enable (`dfi_wrlvl_en`, `dfi_rdlvl_en`, `dfi_rdlvl_gate_en`) before `dfi_init_complete` | DFI training interface |
| DFI-TRN-2 | P | `dfi_wrlvl_resp` must not be set while `dfi_wrlvl_en` is low | DFI training interface |
| DFI-TRN-3 | P | `dfi_rdlvl_resp` must not be set while neither `dfi_rdlvl_en` nor `dfi_rdlvl_gate_en` is high | DFI training interface |
| DFI-TRN-4 | C | no data enable (`dfi_wrdata_en`, `dfi_rddata_en`) while any leveling enable is asserted | DFI training interface [verify] |
| DFI-TRN-5 | C | at most one of `dfi_wrlvl_en`, `dfi_rdlvl_en`, `dfi_rdlvl_gate_en` asserted at a time | DFI training interface [verify] |
| DFI-X-1 | C | no unknown (X or Z) bit on a DFI control signal (command, enable, status or update signals) in a cycle: the model never reads an X as 0 (PLAN.md D4) | model rule, not in the DFI spec |

33 rules.
