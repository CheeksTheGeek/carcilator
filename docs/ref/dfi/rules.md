<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data summarised from the DFI specification with short cited references only; the specification text is not reproduced. -->

# DFI protocol rules (catalogue)

Version: **DFI 4.0** (cover date 27 April 2018), see README.md "Source and version". Citation form: `DFI 4.0 sX.Y` = section, `Tn` = table, `note` = table footnote of that
document; `JESD79-4C` for the two DRAM-level rules. The last column (`versions`) lists the DFI revisions whose text carries the rule (docs/ref/dfi/versions.md); the checker implements the 4.0 reading. `Side`: who must obey the rule (`C` controller / MC, `P` PHY). Where the specification says "should" or leaves a
value open and the model fixes it, the sentence says "defined here". The table is machine-read by the catalogue gate (`crates/ddr4-dfi/tests/catalogue.rs`):
the first column must equal the checker's rule registry (`crates/ddr4-dfi/src/rules.rs`) exactly, in this order, and every rule needs a negative test.
No `[verify]` marker remains: each rule of the recall version was confirmed, corrected or deleted (Resolved list below).

| id | side | rule | cite | versions |
|---|---|---|---|---|
| DFI-INIT-2 | C | `dfi_init_start` must stay asserted until `dfi_init_complete` has been asserted together with it for at least one DFI clock | DFI 4.0 Table 15 (`dfi_init_start`), s4.1 | 3.1-4.0 |
| DFI-INIT-3 | C | no DRAM command and no data enable while `dfi_init_complete` is low: command and status signals stay at their defaults until it asserts | DFI 4.0 s4.1 (Figure 4 and text), Table 15 (`dfi_init_complete`) | 2.0-6.0.1* |
| DFI-INIT-4 | P | `dfi_init_complete` falls only as the acknowledge of a frequency change request (`dfi_init_start` rising after initialization) | DFI 4.0 Table 15 (`dfi_init_complete`), s3.5.5, s4.10.1 | 2.1.1-5.2* |
| DFI-INIT-5 | P | the acknowledge of a frequency change (`dfi_init_complete` falling) comes at least one DFI clock before `tinit_start` expires, counted from the rising `dfi_init_start` | DFI 4.0 Table 15 (`dfi_init_start`), Table 16 (`tinit_start`), s4.10.1 | 2.1.1-5.2 |
| DFI-INIT-6 | P | after acknowledging a frequency change, `dfi_init_complete` must not re-assert before `dfi_init_start` has de-asserted | DFI 4.0 Table 15 (`dfi_init_complete`), s4.10.1 | 2.1.1-5.2 |
| DFI-INIT-7 | P | `dfi_init_complete` must re-assert within `tinit_complete` DFI clocks after `dfi_init_start` de-asserts | DFI 4.0 Table 16 (`tinit_complete`), s4.10.1 | 2.1.1-6.0.1 |
| DFI-INIT-8 | C | a frequency change request the PHY did not acknowledge keeps `dfi_init_start` asserted for at least `tinit_start` DFI clocks | DFI 4.0 Table 16 (`tinit_start`), s4.10.2 | 2.1.1-5.2 |
| DFI-INIT-9 | C | no DRAM command before initialization is complete, i.e. before `dfi_init_start` and `dfi_init_complete` have been asserted together for one DFI clock (`dfi_init_start` must be asserted during initialization even when the PHY asserts `dfi_init_complete` without it) | DFI 4.0 Table 15 (`dfi_init_start`), s4.1 (Figure 6 and text) | 3.0-4.0 |
| DFI-INIT-10 | C | `dfi_frequency` stays unchanged while `dfi_init_start` is asserted (checked when `dfi_frequency` is implemented) | DFI 4.0 s3.5.6, s4.10.1, Table 15 (`dfi_frequency`) | 4.0-6.0.1 |
| DFI-FRQ-1 | C | `dfi_freq_ratio`, when implemented, encodes the ratio of the link while `dfi_init_start` is asserted: 00 = 1:1, 01 = 1:2, 10 = 1:4, 11 reserved | DFI 4.0 Table 15 (`dfi_freq_ratio`), s3.5.4, s4.1 | 2.1.1-5.1 |
| DFI-FRQ-2 | C | `dfi_freq_ratio` is defined during initialization and stays constant afterwards | DFI 4.0 Table 15 (`dfi_freq_ratio`), s3.5.4 | 2.1.1-5.1 |
| DFI-CMD-1 | C | no DRAM command while `dfi_reset_n` (the DRAM RESET_n) is low. DRAM rule, not a DFI rule | JESD79-4C Table 35 NOTE 2; DFI 4.0 Table 5 (`dfi_reset_n`) | 3.0-5.2 |
| DFI-CMD-2 | C | with `dfi_act_n` high, `dfi_ras_n`/`dfi_cas_n`/`dfi_we_n` = L/H/H (the model packs them into `dfi_address` bits 16/15/14) is the RFU command and must not be issued. DRAM rule, not a DFI rule | JESD79-4C Table 35 (RFU row); DFI 4.0 Table 5 note d (A16 = ras_n, A15 = cas_n, A14 = we_n) | 3.0-5.2 |
| DFI-PAR-1 | C | with CA parity enabled the parity of every command phase equals the number of high bits (odd = 1) of `dfi_address`, `dfi_bank`, `dfi_bg`, `dfi_act_n`, `dfi_cas_n`, `dfi_cid`, `dfi_ras_n` and `dfi_we_n`; `tparin_lat` is 0 here (defined here) | DFI 4.0 Table 15 (`dfi_parity_in`), s4.11, s4.11.1 | 3.0-5.2 |
| DFI-ALERT-1 | P | with CA parity or CRC enabled `dfi_alert_n` is asserted only within `tphy_paritylat` DFI clocks after a command, or within `tphy_crcmin_lat`..`tphy_crcmax_lat` after a write data enable | DFI 4.0 Table 3, Table 8 (`tphy_crcmin_lat`, `tphy_crcmax_lat`), Table 16 (`tphy_paritylat`), s4.11, s4.11.2 | 3.0-5.2 |
| DFI-WR-1 | C | `dfi_wrdata_en` starts exactly `tphy_wrlat` DFI PHY clocks after the WRITE command (`tphy_wrdata`, the distance from the enable to `dfi_wrdata`, is not part of this distance) | DFI 4.0 Table 8 (`tphy_wrlat`), s4.5.1 step 1.a, s4.9.3 | 2.0-6.0.1* |
| DFI-WR-2 | C | `dfi_wrdata_en` is asserted only for data of a WRITE command: it correlates with the data transfers executed on the DRAM bus | DFI 4.0 s4.5 (second paragraph), s4.5.1 step 3 | 2.0-6.0.1 |
| DFI-WR-3 | C | the enable of one write lasts `dfirw_length` DFI PHY clocks: BL/2 (4 for BL8), plus one clock of CRC data when the MC generates the CRC (`phycrc_mode = 0`) | DFI 4.0 Table 8 note c, s3.2.3, s4.5.1 steps 3-4, s4.5.3.1 | 3.0-6.0.1 |
| DFI-WR-4 | C | `dfi_wrdata_cs` selects a rank (same polarity as `dfi_cs`) during the data enable: it indicates the chip select accessed by the write data | DFI 4.0 Table 7 (`dfi_wrdata_cs`), s3.2.2 | 3.0-6.0.1 |
| DFI-WR-5 | C | with more than one rank `dfi_wrdata_cs` selects, during the enable, the rank of the WRITE command whose data it is | DFI 4.0 Table 7 (`dfi_wrdata_cs`), s4.5.1 step 2 | 3.0-6.0.1 |
| DFI-RD-1 | C | `dfi_rddata_en` starts exactly `trddata_en` DFI PHY clocks after the READ command | DFI 4.0 Table 10 (`dfi_rddata_en`), Table 11 (`trddata_en`), s4.6.1 step 3 | 2.0-6.0.1* |
| DFI-RD-2 | C | `dfi_rddata_en` is asserted only for data of a READ command | DFI 4.0 s4.6 (third paragraph), Table 10 (`dfi_rddata_en`) | 2.0-6.0.1 |
| DFI-RD-3 | C | the enable of one read lasts `dfirw_length` DFI PHY clocks (BL/2, 4 for BL8) | DFI 4.0 Table 10 (`dfi_rddata_en`), Table 11 note c, s4.6.1 steps 3-5 | 3.0-6.0.1 |
| DFI-RD-4 | P | each `dfi_rddata_valid` clock arrives no later than `tphy_rdlat` DFI PHY clocks after its `dfi_rddata_en` clock (earlier is allowed) | DFI 4.0 Table 11 (`tphy_rdlat`), s3.3.3 | 2.0-6.0.1* |
| DFI-RD-5 | P | `dfi_rddata_valid` is a response to `dfi_rddata_en`: one valid clock per enable clock | DFI 4.0 s3.3.3 ("one-to-one correspondence"), Table 10 (`dfi_rddata_valid`) | 2.0-6.0.1 |
| DFI-RD-6 | C | `dfi_rddata_cs` selects, during the enable, the rank of the READ whose data it is (the chip select accessed or trained) | DFI 4.0 Table 10 (`dfi_rddata_cs`), s3.3.2, Figure 62 note | 3.0-6.0.1 |
| DFI-RD-7 | P | with frequency ratio > 1 the valid `dfi_rddata_wN` words of a DFI clock are a run of consecutive words starting at the word after the last one used (wrapping); the pointer resets to word 0 when a read training enable falls, when `dfi_ctrlupd_req` or `dfi_phyupd_ack` asserts and when a frequency change is requested (checked when `DfiCfg::rolling_read`) | DFI 4.0 s4.9.4, s4.9.4.2, s4.10.1, Table 18 (`dfi_rdlvl_en`) | 2.1.1-6.0.1 |
| DFI-UPD-1 | C | `dfi_ctrlupd_req` stays asserted as long as `dfi_ctrlupd_ack` is asserted (no disconnect protocol in the model) | DFI 4.0 Table 13 (`dfi_ctrlupd_req`), s4.7.1, s4.17.1 | 3.0-6.0.1 |
| DFI-UPD-2 | P | `dfi_ctrlupd_ack` is asserted only for a `dfi_ctrlupd_req` (one DFI clock of synchronisation after the request falls is tolerated, defined here) | DFI 4.0 Table 13 (`dfi_ctrlupd_ack`) | 2.0-6.0.1 |
| DFI-UPD-3 | C | `dfi_ctrlupd_req` is asserted for at least `tctrlupd_min` DFI clocks, acknowledged or not | DFI 4.0 Table 13 (`dfi_ctrlupd_req`), Table 14 (`tctrlupd_min`), s4.7.1 | 2.0-6.0.1 |
| DFI-UPD-4 | C | `dfi_phyupd_ack` is asserted within `tphyupd_resp` DFI clocks of `dfi_phyupd_req`, unless `dfi_ctrlupd_req` is asserted at the same time | DFI 4.0 Table 13 (`dfi_phyupd_ack`), Table 14 (`tphyupd_resp`), s4.7.2, s3.4 | 2.1.1-6.0.1* |
| DFI-UPD-5 | C | no DRAM command and no data enable while `dfi_phyupd_ack` is asserted (the DFI bus is idle) | DFI 4.0 Table 13 (`dfi_phyupd_ack`, `dfi_phyupd_req`), s4.7.2 | 3.0-6.0.1 |
| DFI-UPD-6 | C | `dfi_ctrlupd_req` is asserted for at most `tctrlupd_max` DFI clocks | DFI 4.0 Table 13 (`dfi_ctrlupd_req`), Table 14 (`tctrlupd_max`), s4.7.1 (Figure 34) | 2.0-6.0.1 |
| DFI-UPD-7 | P | `dfi_ctrlupd_ack`, if asserted, is asserted before `tctrlupd_min` has elapsed; it cannot be asserted later in the same request | DFI 4.0 Table 13 (`dfi_ctrlupd_ack`) | 2.0-6.0.1 |
| DFI-UPD-8 | P | `dfi_ctrlupd_ack` de-asserts at least one DFI clock before `tctrlupd_max` expires | DFI 4.0 s4.7.1 (second paragraph) | 2.0-6.0.1* |
| DFI-UPD-9 | C | no DRAM command and no data enable while `dfi_ctrlupd_ack` is asserted (the DFI bus is idle) | DFI 4.0 Table 13 (`dfi_ctrlupd_ack`), s4.7.1 | 2.0-6.0.1 |
| DFI-UPD-10 | C | the MC does not assert `dfi_ctrlupd_req` and `dfi_phyupd_ack` at the same time | DFI 4.0 s3.4 (last paragraphs), Table 13 (`dfi_phyupd_ack` note) | 3.0-4.0 |
| DFI-UPD-11 | P | `dfi_phyupd_req` stays asserted until `dfi_phyupd_ack` has been asserted, except when `dfi_ctrlupd_req` is asserted at the same time | DFI 4.0 Table 13 (`dfi_phyupd_req`), s3.4 | 2.0-6.0.1* |
| DFI-UPD-12 | P | `dfi_phyupd_req` de-asserts within `tphyupd_typeX` DFI clocks after `dfi_phyupd_ack` (X = `dfi_phyupd_type`) | DFI 4.0 Table 13 (`dfi_phyupd_ack`), Table 14 (`tphyupd_type0`..`3`), s4.7.2 | 2.0-6.0.1 |
| DFI-UPD-13 | P | `dfi_phyupd_type` stays constant while `dfi_phyupd_req` is asserted | DFI 4.0 Table 13 (`dfi_phyupd_type`) | 2.0-6.0.1 |
| DFI-UPD-15 | C | `dfi_phyupd_ack` de-asserts upon the detection of `dfi_phyupd_req` de-asserting (one DFI clock of synchronisation tolerated, defined here) | DFI 4.0 Table 13 (`dfi_phyupd_ack`), s4.7.2 | 2.0-6.0.1* |
| DFI-UPD-16 | C | `dfi_ctrlupd_req` or `dfi_phyupd_ack` rises only when the DFI bus is idle: no command within `tctrl_delay`, no data enable pending or within `twrdata_delay` of the last write enable, no read data outstanding | DFI 4.0 s3.4, s4.7.1, s4.7.3, Table 8 (`twrdata_delay`), Table 6 (`tctrl_delay`) | 3.0-6.0.1 |
| DFI-LP-1 | P | `dfi_lp_ack` rises only while `dfi_lp_ctrl_req` or `dfi_lp_data_req` is asserted | DFI 4.0 Table 21 (`dfi_lp_ack`), s4.13 | 3.1-4.0 |
| DFI-LP-2 | C | a low power request stays asserted until `dfi_lp_ack` asserts or `tlp_resp` DFI clocks have elapsed | DFI 4.0 s3.7 (third paragraph), Table 21, s4.13 (Figure 81) | 2.1.1-4.0* |
| DFI-LP-3 | P | if `dfi_lp_ack` asserts it does so within `tlp_resp` DFI clocks of the request (the PHY may ignore the request, so no acknowledge is not a violation) | DFI 4.0 Table 21 (`dfi_lp_ack`), Table 22 (`tlp_resp`), s4.13 | 3.1-4.0 |
| DFI-LP-4 | C | no DRAM command while `dfi_lp_ctrl_req` is asserted | DFI 4.0 Table 21 (`dfi_lp_ctrl_req`) | 3.1-4.0 |
| DFI-LP-5 | C | no READ or WRITE command (data interface activity) while `dfi_lp_data_req` is asserted | DFI 4.0 Table 21 (`dfi_lp_data_req`), s4.13 (Figure 84) | 3.1-4.0 |
| DFI-LP-6 | C | `dfi_lp_wakeup` is constant from the request until the acknowledge or `tlp_resp` DFI clocks | DFI 4.0 Table 21 (`dfi_lp_ctrl_req`, `dfi_lp_wakeup`), s4.13 | 2.1.1-4.0* |
| DFI-LP-7 | C | after the acknowledge the MC may increase `dfi_lp_wakeup` but not decrease it while the request is asserted | DFI 4.0 Table 21 (`dfi_lp_wakeup`), s4.13 | 2.1.1-4.0* |
| DFI-LP-8 | C | when `dfi_lp_ctrl_req` and `dfi_lp_data_req` are both asserted they de-assert at the same time | DFI 4.0 s3.7 (third paragraph), s4.13 | 3.1-4.0 |
| DFI-LP-10 | P | once asserted `dfi_lp_ack` remains asserted until the request de-asserts | DFI 4.0 Table 21 (`dfi_lp_ack`) | 3.1-4.0 |
| DFI-TRN-1 | C | no leveling enable (`dfi_wrlvl_en`, `dfi_rdlvl_en`, `dfi_rdlvl_gate_en`) before `dfi_init_complete`: training interface signals stay at default until it asserts | DFI 4.0 s4.1 (last paragraph), s4.12.3 | 2.0-4.0 |
| DFI-TRN-2 | P | `dfi_wrlvl_resp` is driven only while `dfi_wrlvl_en` is asserted (one DFI clock of synchronisation tolerated; the specification says the PHY "should" stop driving, strengthened here) | DFI 4.0 Table 18 (`dfi_wrlvl_resp`), s4.12.4 (last paragraph) | 2.0-4.0 |
| DFI-TRN-3 | P | `dfi_rdlvl_resp` is driven only while `dfi_rdlvl_en` or `dfi_rdlvl_gate_en` is asserted (same tolerance and strengthening as DFI-TRN-2) | DFI 4.0 s3.6.1 (last paragraph), Table 18 (`dfi_rdlvl_resp`) | 2.0-4.0 |
| DFI-TRN-6 | C | the MC holds a leveling enable asserted until the PHY has responded (no disconnect protocol in the model) | DFI 4.0 s3.6.1, s4.12.1, s4.12.4, s4.17.3 | 2.0-4.0 |
| DFI-TRN-7 | P | the PHY responds to a leveling enable within `trdlvl_max` / `twrlvl_max` DFI clocks (the time the MC waits) | DFI 4.0 Table 19 (`trdlvl_max`, `twrlvl_max`), s4.12.3 | 2.0-4.0 |
| DFI-TRN-8 | C | `dfi_wrlvl_strobe` is driven only while `dfi_wrlvl_en` is asserted | DFI 4.0 s3.6.2, Table 18 (`dfi_wrlvl_strobe`), s4.12.5 | 2.0-4.0 |
| DFI-TRN-9 | C | the first `dfi_wrlvl_strobe` comes at least `twrlvl_en` DFI clocks after `dfi_wrlvl_en` rises | DFI 4.0 Table 19 (`twrlvl_en`) | 2.0-4.0 |
| DFI-TRN-11 | C | the first READ command after `dfi_rdlvl_en` / `dfi_rdlvl_gate_en` rises comes at least `trdlvl_en` DFI clocks later | DFI 4.0 Table 19 (`trdlvl_en`) | 2.0-4.0 |
| DFI-TRN-12 | C | READ commands during read leveling are at least `trdlvl_rr` DFI clocks apart | DFI 4.0 Table 19 (`trdlvl_rr`), s4.12.1 | 2.0-4.0 |
| DFI-TRN-13 | C | `dfi_lvl_pattern` holds its value throughout a read training sequence (while `dfi_rdlvl_en` / `dfi_rdlvl_gate_en` is asserted) | DFI 4.0 s3.6.1, s4.12.4.3 (NOTE) | 3.0-4.0 |
| DFI-ERR-1 | P | `dfi_error_info` is not a reserved code (0010..0111) while `dfi_error` is asserted | DFI 4.0 Table 23, Table 46 | 3.0-5.2 |
| DFI-X-1 | C | no unknown (X or Z) bit on a DFI control signal in a cycle: the model never reads an X as 0. Model rule, not in the DFI specification | PLAN.md D4 (not DFI) | model |

63 rules.

## Interface parameters with no rule

`tcmd_lat`, `tctrl_delay`, `tphy_wrdata`, `tphy_wrcslat`, `tphy_wrcsgap`, `tphy_rdcslat`, `tphy_rdcsgap` (the model uses 0 or fixes them, README.md), `tctrlupd_interval`
(the model controller never requests updates), `tdram_clk_disable` / `tdram_clk_enable` (PHY behaviour at the DRAM pins, not observable on the DFI), `tlp_wakeup`
("exceeding the maximum is not considered an error", T22), `terror_resp` (needs the cause of the error), `tinit_start_min`, `tinit_complete_min` (CA training only),
`twrlvl_ww`, `trdlvl_resp`, `twrlvl_resp` (PHY-initiated requests are never raised; the model controller holds the strobe), the write DQ, CA, DB training,
PHY master, disconnect, geardown and data-slice interfaces (not used by the DDR4 PHY model).

## Resolved: every correction of the recall version (old text in quotes; the recall version had 33 rules)

Counts: 21 confirmed (with new citation), 7 corrected (checker and negative test changed), 4 deleted, 1 unchanged model rule; 34 rules added.

Confirmed (the specification says it; the old row now carries a section / table citation):

* DFI-INIT-2 ("`dfi_init_start` must stay asserted until `dfi_init_complete` is asserted", [verify]): T15 `dfi_init_start`, s4.1. Now "asserted together with it for one DFI clock".
* DFI-INIT-3 ("no DRAM command (`dfi_cs_n` low) may be issued before `dfi_init_complete`"): s4.1 Figure 4 text. Extended to data enables.
* DFI-CMD-1 ("no DRAM command while `dfi_reset_n` is low", cite "DFI control interface"): not a DFI rule; JESD79-4C Table 35 NOTE 2 (RESET_n must be high during any function). Kept, marked as a DRAM rule.
* DFI-CMD-2 ("with `dfi_act_n` high, RAS_n/CAS_n/WE_n = L/H/H is reserved"): JESD79-4C Table 35 RFU row; DFI T5 note d gives the A16 / A15 / A14 mapping.
* DFI-WR-2, DFI-WR-3: s4.5 / s4.5.1 and T8 note c (`dfirw_length`). WR-3 now adds the CRC data clock (`phycrc_mode = 0`, s4.5.3.1).
* DFI-WR-4 ("`dfi_wrdata_cs_n` must select a rank during the enable", [verify]): T7 `dfi_wrdata_cs`, s3.2.2. DFI-WR-5 ([verify]): T7, s4.5.1 step 2.
* DFI-RD-1, DFI-RD-2, DFI-RD-3, DFI-RD-5: T10, T11, s4.6.1, s3.3.3. DFI-RD-4: T11 `tphy_rdlat` (a maximum, earlier is allowed, s3.3.3). DFI-RD-6 ([verify]): T10 `dfi_rddata_cs`, s3.3.2.
* DFI-UPD-2 ("`dfi_ctrlupd_ack` must not be asserted without `dfi_ctrlupd_req`"): T13. DFI-UPD-4 ("within `tphyupd_resp`"): T13, T14, s4.7.2; the exception when `dfi_ctrlupd_req` is asserted at the same time (T13 NOTE, s3.4) was missing.
* DFI-UPD-3 ("`dfi_ctrlupd_req` must be asserted for at least `tctrlupd_min` DFI clocks", [verify]): T13, T14 (min 1). The old check applied only to acknowledged requests; the guarantee holds for every request (T13 `dfi_ctrlupd_req`, Figure 34), so the rule now applies to all.
* DFI-UPD-5 ("no DRAM command and no data enable while `dfi_phyupd_ack` is asserted", [verify]): T13 `dfi_phyupd_ack` ("the DFI bus must remain in the idle state"), s4.7.2.
* DFI-TRN-1: s4.1 last paragraph, s4.12.3. DFI-TRN-2, DFI-TRN-3: T18 resp, s3.6.1, s4.12.4: the specification says the PHY "should" stop driving the response when the enable falls; the model strengthens it to a rule with one clock of synchronisation (defined here).

Corrected (the old rule was wrong or imprecise; checker and negative test changed):

* DFI-INIT-4 ("`dfi_init_complete` must stay asserted while `dfi_init_start` is asserted", [verify]): wrong, T15 `dfi_init_complete` / s4.10.1: a frequency change request asserts `dfi_init_start` while complete is high and the PHY acknowledges by de-asserting `dfi_init_complete`. Now: complete falls only as the acknowledge of such a request (INIT-4), within `tinit_start` (INIT-5), re-rises only after `dfi_init_start` fell (INIT-6) and within `tinit_complete` (INIT-7). The model PHY also changed: it dropped `dfi_init_complete` whenever the controller dropped `dfi_init_start`; it now keeps it.
* DFI-WR-1 ("exactly `tphy_wrlat` memory clocks after a WRITE command"): the checker expected the enable at `tphy_wrlat + tphy_wrdata`; the specification defines `tphy_wrlat` from the command to the enable and `tphy_wrdata` from the enable to the data (T8, s4.5.1). The checker no longer adds `tphy_wrdata`.
* DFI-UPD-1 ("`dfi_ctrlupd_req` must stay asserted until `dfi_ctrlupd_ack` is asserted"): wrong, the PHY may ignore the request and the MC may withdraw it after `tctrlupd_min` (T13, Figure 34, s4.7.1). Now: the request is held as long as the acknowledge is asserted. The model PHY now ends its acknowledge itself (it held it as long as the request, which no controller could then obey).
* DFI-LP-1 ("`dfi_lp_ack` must not be asserted without `dfi_lp_ctrl_req`"): the acknowledge answers either request (`dfi_lp_ctrl_req` or `dfi_lp_data_req`) and rises only while one is asserted; it may stay up to `tlp_wakeup` after the request falls (T21, s4.13).
* DFI-LP-2 ("`dfi_lp_ctrl_req` must stay asserted until `dfi_lp_ack` is asserted"): a request may be withdrawn after `tlp_resp` without acknowledge (s3.7, Figure 81). Now "until the acknowledge or `tlp_resp` clocks".
* DFI-LP-3 ("`dfi_lp_ack` must follow `dfi_lp_ctrl_req` within `tlp_resp` DFI clocks"): the PHY "is not required to acknowledge" (T21): no acknowledge is legal; a late acknowledge is not. The old checker reported a missing acknowledge. The model default `tlp_resp` 8 was outside the table's range 1..=7 (T22); now 7.
* DFI-LP-4 ("no DRAM command and no data enable while `dfi_lp_ack` is asserted"): the specification ties the idle promise to the request: `dfi_lp_ctrl_req` = no more commands on the control interface, `dfi_lp_data_req` = none on the data interface (T21). Now LP-4 (commands while `dfi_lp_ctrl_req`) and LP-5 (READ / WRITE while `dfi_lp_data_req`).
* README (not a rule): `dfi_freq_ratio` was recorded as "01 = 1:1, 10 = 1:2, 11 = 1:4"; T15 says 00 = 1:1, 01 = 1:2, 10 = 1:4, 11 reserved. The model's `DfiCfg` never drove the signal; FRQ-1 / FRQ-2 now check it when implemented.

Deleted (the specification does not say it, or says the opposite):

* DFI-INIT-1 ("`dfi_init_complete` must not assert before `dfi_init_start` has been asserted"): s4.1 Figure 6: the PHY may assert `dfi_init_complete` without regard to `dfi_init_start`; what the specification requires is that the MC asserts `dfi_init_start` during initialization (new DFI-INIT-9).
* DFI-CMD-3 ("no DRAM command while `dfi_dram_clk_disable` is asserted for that phase", [verify]): not stated; `dfi_dram_clk_disable` only has the timing parameters `tdram_clk_disable` / `tdram_clk_enable` (s3.5.3, s4.8).
* DFI-TRN-4 ("no data enable while any leveling enable is asserted", [verify]): wrong for read training, where the MC asserts `dfi_rddata_en` with the READ / MRR commands (s4.12.4, Figures 62, 66, 68; the NOTE in T18 `dfi_rdlvl_req` is per slice). Write leveling does not mention `dfi_wrdata_en`.
* DFI-TRN-5 ("at most one of `dfi_wrlvl_en`, `dfi_rdlvl_en`, `dfi_rdlvl_gate_en`", [verify]): the specification only says the MC completes in-flight transactions before a training operation (s4.12.1) and defines per-slice enables; no mutual exclusion across operations.

Unchanged: DFI-X-1 (a model rule, flagged as such; PLAN.md D4).

Added (34): INIT-5..10, FRQ-1..2, PAR-1, ALERT-1, RD-7, UPD-6..13, UPD-15, UPD-16, LP-5..8, LP-10, TRN-6..9, TRN-11..13, ERR-1.

Specification-internal inconsistencies noted, resolved by the more specific sentence:

* Update acknowledge window: T13 (`dfi_ctrlupd_ack`) says the acknowledge must come before `tctrlupd_min` and cannot be asserted after it; s4.7.1 says "before `tctrlupd_max` expires". The model follows T13 (the stricter; DFI-UPD-7) and keeps s4.7.1's "de-assert at least one cycle before `tctrlupd_max` expires" (DFI-UPD-8). DFI 5.0 repeats the same text.
* `dfi_parity_in` covers `dfi_cid` in T15 but s4.11 omits it from the list; T15 is the table that defines the signal (DFI-PAR-1).
* T16 says `tphy_paritylat` min 4; the alert window (DFI-ALERT-1) uses that value as the model's `tphy_paritylat`.

Deliberate corrections found by the mutation run (docs/ref/dfi/mutation.md; the checker is the 4.0 reading, "within N cycles" = the first clock with the new level is at most N clocks after the cause):

* DFI-INIT-7: `dfi_init_complete` still low in the clock `tinit_complete` after `dfi_init_start` fell is a violation (was: one clock later).
* DFI-UPD-4: an acknowledge in the clock after `tphyupd_resp` is late (the acknowledge was counted before it was timed).
* DFI-UPD-12: `dfi_phyupd_req` still asserted in the clock `tphyupd_typeX` after the acknowledge is a violation (was: one clock later).
* DFI-TRN-7: a response in the clock after `trdlvl_max` / `twrlvl_max` is a late response (same ordering).
No result of the model PHY, the MIG shell or the E2E benches changed (cargo test of ddr4-dfi and ddr4-mig, release).

