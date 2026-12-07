<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data summarised from the DFI specification with short cited references only; the specification text is not reproduced. -->

# DFI 5.x / 6.0 protocol rules of the generic checker (catalogue)

Version: **DFI 6.0.1** (DDR PHY Interface, Version 6.0.1, 10 June 2026, 229 pages; `/root/hw-specs/dfi/DDR_PHY_Interface_Specification_v6.0.1.pdf`).
Citation form: `DFI 6.0.1 sX.Y` = section, `Tn` = table, `Fn` = figure of that document. Why 6.0.1: it is the only revision that defines LPDDR6, and it keeps the
5.x interface families for DDR5 and LPDDR5 (separate command and data frequency ratios from 5.2, independent control and data low power handshakes and the
WCK control interface from 5.0) but not their signal-level form: `dfi_cmdaddr`, `dfi_cmd_en`, `dfi_sleep`, `dfi_phy_error` and the WCK toggle encoding of LPDDR5 with 2:1
WCK:CK (T34 note b) are 6.0.x (docs/ref/dfi/versions.md; the `versions` column says where each rule's text also holds); it removed DDR1-4 and LPDDR1-4, so DDR4 stays in docs/ref/dfi/rules.md (DFI 4.0). `Side`: who must obey the rule (`C` controller / MC, `P` PHY).
"Defined here" marks a value or a strengthening the specification leaves open. The table is machine-read by `crates/dfi/tests/catalogue.rs`: the first
column must equal the registry `crates/dfi/src/rules.rs` exactly, in this order, and `crates/dfi/tests/negatives.rs` needs one negative run per rule.

| id | side | rule | cite | versions |
|---|---|---|---|---|
| DFI6-INIT-1 | C | no command and no data enable while `dfi_init_complete` is low: the command and status signals stay at their defaults until it asserts (also during a frequency change or sleep, when it is de-asserted) | DFI 6.0.1 s4.1, T36 (`dfi_init_complete`) | 2.0-6.0.1* |
| DFI6-INIT-2 | C | while `dfi_init_start` is asserted `dfi_cmd_freq_ratio` and `dfi_data_freq_ratio` carry valid values: not the reserved 'b110 / 'b111 and encoding the ratios of the link | DFI 6.0.1 T36 (`dfi_cmd_freq_ratio`, `dfi_data_freq_ratio`, `dfi_init_start`), s3.5.3; the ratio of the link is the checker's configuration (defined here) | 5.2-6.0.1 |
| DFI6-INIT-3 | P | after `dfi_init_start` rises with `dfi_init_complete` high (frequency change, or sleep when `dfi_sleep` is high) the PHY de-asserts `dfi_init_complete` within `tinit_start` (`tsleep_start`) clocks | DFI 6.0.1 T36 (`dfi_init_start`), T37 (`tinit_start`, `tsleep_start`), s3.5.4, s3.5.6 | 2.1.1-6.0.1* |
| DFI6-INIT-4 | P | `dfi_init_complete` falls only as the acknowledge of such a request, not on its own | DFI 6.0.1 T36 (`dfi_init_complete`), s3.5.1 | 2.1.1-6.0.1* |
| DFI6-INIT-5 | P | once de-asserted, `dfi_init_complete` is not re-asserted while `dfi_init_start` is still asserted | DFI 6.0.1 T36 (`dfi_init_complete`, `dfi_init_start`), s4.9.1 | 2.1.1-6.0.1 |
| DFI6-INIT-6 | P | `dfi_init_complete` re-asserts within `tinit_complete` (`tsleep_complete`) clocks after `dfi_init_start` de-asserts | DFI 6.0.1 T36 (`dfi_init_complete`), T37 (`tinit_complete`, `tsleep_complete`) | 2.1.1-6.0.1* |
| DFI6-INIT-7 | C | once `dfi_init_start` is asserted the MC does not change `dfi_frequency`, `dfi_cmd_freq_ratio`, `dfi_data_freq_ratio` or `dfi_freq_fsp` until it de-asserts | DFI 6.0.1 s4.9.1 (third paragraph), T36 (`dfi_frequency`) | 4.0-6.0.1 |
| DFI6-INIT-8 | C | after `dfi_init_start` and `dfi_init_complete` have both been asserted (initialization, or a frequency change request on a running link) the MC sends no command and no data enable while `dfi_init_start` is still asserted with `dfi_init_complete` high: it de-asserts `dfi_init_start` first | DFI 6.0.1 s3.5.1, s4.1 (and T36 `dfi_init_start`) | 5.2-6.0.1 |
| DFI6-CA-1 | C | a command occupies `cmd_phases` consecutive command clocks (DDR5 2, or 4 in 2N mode; LPDDR6 2 in DDR and 4 in SDR command mode; LPDDR5 1). DDR5: `dfi_cs` active in the first clock only (no `dfi_cs` assertion inside the span). LPDDR6: `dfi_cs` active in every clock of the command ("CS is driven high for 2 DFI Command cycles"; 4 in SDR mode) and unchanged within it | DFI 6.0.1 s3.1.2.3, T54, s4.3.5.3 (F39: `dfi_cs` low on the first phase) for DDR5; s4.3.5.2 (F31 to F38) for LPDDR6 | 6.0.1 |
| DFI6-CA-2 | C | DDR5 2N mode without RCD: the MC holds the CA signals for at least one command clock after `dfi_cs` is active (each command word on two clocks) | DFI 6.0.1 T25 (`dfi_2n_mode`), s3.1.2.3, T54 | 6.0.1 |
| DFI6-CA-3 | C | DDR5 with RCD in 2N mode: `dfi_cmdaddr[13:7]` carries a replica of `dfi_cmdaddr[6:0]` | DFI 6.0.1 s3.1.2.3, T20 | 6.0.1 |
| DFI6-CMDEN-1 | C | with the command bus enable in use every command clock (the clocks of a command, `dfi_cs` or not) is preceded by `dfi_cmd_en` asserted `tphy_cmd_en` command clocks earlier (0: the same clock); one assertion may span several commands | DFI 6.0.1 s3.1.4, s4.3.2, T25 (`dfi_cmd_en`), T26 (`tphy_cmd_en`) | 6.0.1 |
| DFI6-WR-1 | C | `dfi_wrdata_en` starts exactly `tphy_wrlat` data clocks after the write command, counted from the timing reference clock of T54 (the clock of CMD2 / CMD4, not of CMD1) | DFI 6.0.1 T29 (`tphy_wrlat`), T54, s4.4.1 | 5.2-6.0.1 |
| DFI6-WR-2 | C | `dfi_wrdata_en` is asserted only for data of a WRITE command | DFI 6.0.1 T28 (`dfi_wrdata_en`), s4.4.1 | 5.2-6.0.1 |
| DFI6-WR-3 | C | the enable of one write lasts `dfirw_length` data clocks (BL/2, plus the CRC clocks of the protocol) | DFI 6.0.1 T29 note c, s4.4.1 | 5.2-6.0.1 |
| DFI6-WR-4 | C | `dfi_wrdata_cs` selects the rank of the WRITE during its enable (same polarity as `dfi_cs`) | DFI 6.0.1 T28 (`dfi_wrdata_cs`), s3.2.1 | 5.2-6.0.1 |
| DFI6-RD-1 | C | `dfi_rddata_en` starts exactly `trddata_en` data clocks after the read command (reference clock of T54) | DFI 6.0.1 T31 (`dfi_rddata_en`), T32, T54, s4.5.1 | 5.2-6.0.1 |
| DFI6-RD-2 | C | `dfi_rddata_en` is asserted only for data of a READ command | DFI 6.0.1 T31 (`dfi_rddata_en`), s4.5.1 | 5.2-6.0.1 |
| DFI6-RD-3 | C | the enable of one read lasts `dfirw_length` data clocks | DFI 6.0.1 T31 (`dfi_rddata_en`), T29 note c (`dfirw_length`), s4.5.1 | 5.2-6.0.1 |
| DFI6-RD-4 | P | each `dfi_rddata_valid` clock arrives no later than `tphy_rdlat` data clocks after its `dfi_rddata_en` clock (earlier is allowed) | DFI 6.0.1 T32 (`tphy_rdlat`), T31 (`dfi_rddata`), s3.3.6 | 5.2-6.0.1 |
| DFI6-RD-5 | P | `dfi_rddata_valid` is a response to `dfi_rddata_en`: one valid clock per enable clock (paired in order; inside one DFI clock the position of a valid word does not matter: with the rolling order a read that starts in data phase p returns its first word on the word of the pointer, which may be below p) | DFI 6.0.1 T31 (`dfi_rddata_valid`), s3.3.6 | 5.2-6.0.1 |
| DFI6-RD-6 | C | `dfi_rddata_cs` selects the rank of the READ during its enable | DFI 6.0.1 T31 (`dfi_rddata_cs`), s3.3.1 | 5.2-6.0.1 |
| DFI6-RD-7 | P | with the rotating read data order (frequency ratio > 1) the valid `dfi_rddata_valid_wN` words of a DFI clock are the cyclic run that starts at the word after the last one used; the pointer is 0 at initialization and after any assertion of `dfi_init_start`, `dfi_ctrlupd_req`, `dfi_phyupd_ack` or `dfi_phymngd_ack` (checked when `LinkCfg::rolling_read` is set; defined here: the rising edge of those signals) | DFI 6.0.1 s4.8.4, s4.8.4.2, s4.9.1 | 5.2-6.0.1 |
| DFI6-WCK-1 | C | the WCK control interface is for LPDDR5 and LPDDR6 only: no `dfi_wck_en` on DDR5 | DFI 6.0.1 T13 (`dfi_wck_*`: "Required for LPDDR5 and LPDDR6"), T34, s3.4 | 5.0-6.0.1 |
| DFI6-WCK-2 | C | when the DFI changes ownership between the MC and the PHY (initialization, frequency change, PHY managed, PHY update, controller update) the WCK is DISABLED; here checked for `dfi_init_start`, `dfi_ctrlupd_ack` and `dfi_phyupd_ack` | DFI 6.0.1 s4.6 (second paragraph), s4.9.1 (WCK disabled during a frequency change), T34 (`dfi_wck_en`) | 6.0.1 |
| DFI6-WCK-3 | C | a data transfer needs the WCK: `dfi_wck_en` is asserted in the data clock in which each enabled data clock of `dfi_wrdata_en` / `dfi_rddata_en` is at the DRAM pins, i.e. `wck_wr_lead` / `wck_rd_lead` data clocks after the enable clock (defined here: 0 for a PHY that passes the data at once, the lead of the PHY otherwise: a PHY with a write latency lead of N data clocks has the enable N clocks ahead of the pins; the specification leaves the WCK sequence to the memory protocol, s4.6 first paragraph, and gives `tphy_wcklat` no minimum, T35; F86 / F87 / F88 / F89 relate the WCK to the command, not to the data enable) | DFI 6.0.1 s3.4 (first paragraph), s4.6, F86 to F89, T35 | 6.0.1 |
| DFI6-LPC-1 | P | `dfi_lp_ctrl_ack` rises only while `dfi_lp_ctrl_req` is asserted | DFI 6.0.1 T39 (`dfi_lp_ctrl_ack`), s4.11 | 5.0-6.0.1* |
| DFI6-LPC-2 | C | `dfi_lp_ctrl_req` stays asserted until the acknowledge or `tlp_resp` clocks (an ignored request is asserted for at least `tlp_resp` clocks) | DFI 6.0.1 T39 (`dfi_lp_ctrl_ack`, `dfi_lp_ctrl_req`) | 5.0-6.0.1* |
| DFI6-LPC-3 | P | if the PHY acknowledges, `dfi_lp_ctrl_ack` asserts within `tlp_resp` clocks of the request (no acknowledge is legal) | DFI 6.0.1 T39 (`dfi_lp_ctrl_ack`), T40 (`tlp_resp`) | 5.0-6.0.1* |
| DFI6-LPC-4 | P | once asserted `dfi_lp_ctrl_ack` remains asserted until `dfi_lp_ctrl_req` de-asserts | DFI 6.0.1 T39 (`dfi_lp_ctrl_ack`) | 5.0-6.0.1* |
| DFI6-LPC-5 | P | `dfi_lp_ctrl_ack` de-asserts within `tlp_ctrl_wakeup` clocks after the request de-asserts; `tlp_ctrl_wakeup` is the option selected by `dfi_lp_ctrl_wakeup` at that time | DFI 6.0.1 T39 (`dfi_lp_ctrl_ack`, `dfi_lp_ctrl_wakeup`), T40 (`tlp_ctrl_wakeup_option`) | 5.0-6.0.1* |
| DFI6-LPC-6 | C | `dfi_lp_ctrl_wakeup` is constant until `dfi_lp_ctrl_ack` asserts | DFI 6.0.1 T39 (`dfi_lp_ctrl_wakeup`, `dfi_lp_ctrl_req`) | 5.0-6.0.1* |
| DFI6-LPC-7 | C | after the acknowledge the MC may increase `dfi_lp_ctrl_wakeup` but not decrease it | DFI 6.0.1 T39 (`dfi_lp_ctrl_wakeup`) | 5.0-6.0.1* |
| DFI6-LPC-8 | C | no command while `dfi_lp_ctrl_req` is asserted | DFI 6.0.1 T39 (`dfi_lp_ctrl_req`) | 5.0-6.0.1* |
| DFI6-LPD-1 | P | `dfi_lp_data_ack` rises only while `dfi_lp_data_req` is asserted | DFI 6.0.1 T39 (`dfi_lp_data_ack`), s4.11 | 5.0-6.0.1* |
| DFI6-LPD-2 | C | `dfi_lp_data_req` stays asserted until the acknowledge or `tlp_resp` clocks | DFI 6.0.1 T39 (`dfi_lp_data_ack`, `dfi_lp_data_req`) | 5.0-6.0.1* |
| DFI6-LPD-3 | P | if the PHY acknowledges, `dfi_lp_data_ack` asserts within `tlp_resp` clocks of the request | DFI 6.0.1 T39 (`dfi_lp_data_ack`), T40 (`tlp_resp`) | 5.0-6.0.1* |
| DFI6-LPD-4 | P | once asserted `dfi_lp_data_ack` remains asserted until `dfi_lp_data_req` de-asserts | DFI 6.0.1 T39 (`dfi_lp_data_ack`) | 5.0-6.0.1* |
| DFI6-LPD-5 | P | `dfi_lp_data_ack` de-asserts within `tlp_data_wakeup` clocks after the request de-asserts | DFI 6.0.1 T39 (`dfi_lp_data_ack`, `dfi_lp_data_wakeup`), T40 (`tlp_data_wakeup_option`) | 5.0-6.0.1* |
| DFI6-LPD-6 | C | `dfi_lp_data_wakeup` is constant until `dfi_lp_data_ack` asserts | DFI 6.0.1 T39 (`dfi_lp_data_wakeup`, `dfi_lp_data_req`) | 5.0-6.0.1* |
| DFI6-LPD-7 | C | after the acknowledge the MC may increase `dfi_lp_data_wakeup` but not decrease it | DFI 6.0.1 T39 (`dfi_lp_data_wakeup`) | 5.0-6.0.1* |
| DFI6-LPD-8 | C | no data enable while `dfi_lp_data_req` is asserted | DFI 6.0.1 T39 (`dfi_lp_data_req`) | 5.0-6.0.1* |
| DFI6-UPD-1 | P | `dfi_ctrlupd_ack` is asserted only for a `dfi_ctrlupd_req` | DFI 6.0.1 T42 (`dfi_ctrlupd_ack`) | 5.0-6.0.1* |
| DFI6-UPD-2 | C | no command and no data enable while `dfi_ctrlupd_ack` is asserted (the DFI bus is idle) | DFI 6.0.1 T42 (`dfi_ctrlupd_ack`) | 5.0-6.0.1* |
| DFI6-UPD-3 | C | `dfi_ctrlupd_req` is asserted for at least `tctrlupd_min` clocks | DFI 6.0.1 T42 (`dfi_ctrlupd_req`), T43 (`tctrlupd_min`) | 5.0-6.0.1* |
| DFI6-UPD-4 | C | `dfi_ctrlupd_req` is asserted for at most `tctrlupd_max` clocks | DFI 6.0.1 T42 (`dfi_ctrlupd_req`), T43 (`tctrlupd_max`) | 5.0-6.0.1* |
| DFI6-UPD-5 | C | `dfi_phyupd_ack` within `tphyupd_resp` clocks of `dfi_phyupd_req`, unless `dfi_ctrlupd_req` or `dfi_init_start` is asserted along with it (`dfi_phymngd_req` is not modelled) | DFI 6.0.1 T42 (`dfi_phyupd_ack`), T43 (`tphyupd_resp`), s4.12 | 5.0-6.0.1* |
| DFI6-UPD-6 | C | no command and no data enable while `dfi_phyupd_ack` is asserted | DFI 6.0.1 T42 (`dfi_phyupd_ack`, `dfi_phyupd_req`) | 5.0-6.0.1* |
| DFI6-PHM-1 | C | `dfi_phymngd_ack` is asserted within `tphymngd_resp` clocks of `dfi_phymngd_req`, unless `dfi_init_start`, `dfi_lp_ctrl_req`, `dfi_lp_data_req`, `dfi_lp_ctrl_ack` or `dfi_lp_data_ack` is active along with the request | DFI 6.0.1 T45 (`tphymngd_resp`), s3.8.1 | 5.2-6.0.1* |
| DFI6-PHM-2 | P | `dfi_phymngd_type`, `dfi_phymngd_state_sel` and `dfi_phymngd_cs_state` stay constant while `dfi_phymngd_req` is asserted | DFI 6.0.1 T44 (`dfi_phymngd_type`, `dfi_phymngd_state_sel`, `dfi_phymngd_cs_state`) | 5.2-6.0.1 |
| DFI6-PHM-3 | P | `dfi_phymngd_req` de-asserts within `tphymngd_typeX` clocks after `dfi_phymngd_ack` (X = `dfi_phymngd_type`) | DFI 6.0.1 T45 (`tphymngd_type0`..`3`) | 5.2-6.0.1 |
| DFI6-PHM-4 | C | while `dfi_phymngd_ack` is asserted the PHY manages the bus: the MC sends no data enable and no command except a refresh (judged at the start of a command, `CmdKind::Refresh` from the classifier) | DFI 6.0.1 s3.8 (second paragraph), T44 (`dfi_phymngd_ack`) | 5.2-6.0.1 |
| DFI6-MSG-1 | P | `dfi_ctrlmsg_ack`, when asserted for a request, rises within `tctrlmsg_resp` clocks of `dfi_ctrlmsg_req` (no acknowledge is legal: the request is withdrawn) | DFI 6.0.1 T47 (`dfi_ctrlmsg_ack`), T48 (`tctrlmsg_resp`) | 5.0-6.0.1 |
| DFI6-MSG-2 | C | an acknowledged `dfi_ctrlmsg_req` stays asserted until `dfi_ctrlmsg_ack` has de-asserted | DFI 6.0.1 T47 (`dfi_ctrlmsg_req`) | 5.0-6.0.1 |
| DFI6-MSG-3 | P | once asserted `dfi_ctrlmsg_ack` de-asserts within `tctrlmsg_max` clocks | DFI 6.0.1 T47 (`dfi_ctrlmsg_ack`), T48 (`tctrlmsg_max`) | 5.0-6.0.1 |

55 rules.

## Not covered by the generic checker (and why)

The checker is an attach point, not a PHY: HBM4 and the MRDIMM mux mode (s3.1.2, T21, T22) have no device crate yet; CS geardown (`dfi_cs_geardown`, s3.1.7), the LPDDR6 requirement that a 1:1 command goes on the even cycle (other ratios: the same phase) with reference to the CK synchronization command (s4.3.5.2, s4.20: needs the device's CK sync command, which the classifier does not report), the LPDDR6 non-target write indication (CS low at the second clock of a WRITE: JESD209-6 NT-ODT; DFI 6.0.1 s4.3.5.2 drives CS high in both clocks), CA
parity and write / read data CRC / ECC / parity timing (s3.1.3, s3.2.3, s3.2.5, s4.3.1, s4.4.5, s4.4.6), the `dfi_alert` windows and the error interface (s3.10,
T49 / T50: `tphyerror_resp` is the delay from the transaction that caused the error, which needs the cause), PHY-initiated update types (`tphyupd_typeX`,
`dfi_phyupd_type` stability), the multi-channel parameters (s3.14) and the WCK timing parameters `tphy_wcklat`, `tphy_wckcslat` (T35, "?" minimum: they depend on the
memory's WCK synchronisation commands) are not checked; each needs the memory's own definition of the quantity (parity bits, CRC polynomial, the codeword reference
point), which the device crates carry. A device crate adds its rules to this registry with the same ID pattern (`DFI6-<group>-<n>`) and a negative run.
`tphy_wrlat` and `trddata_en` of 0 are rejected by `Checker::new` (a command is only known once its last word is sampled). The sleep protocol (`dfi_sleep`,
`tsleep_start`, `tsleep_complete`) is part of DFI6-INIT-3 / -4 / -6. The PHY managed handshake covers the handshake and the idle bus (DFI6-PHM-*); the inactive
chip select guidelines (s3.8.1) and `syscs_state` are system state the DFI does not make checkable. `dfi_ctrlmsg` / `dfi_ctrlmsg_data` encodings (T46) are
device specific; only the handshake is checked (DFI6-MSG-*).

## Unit conventions used by the checker (defined here)

* Data-clock parameters (`tphy_wrlat`, `trddata_en`, `tphy_rdlat`, `dfirw_length`) are multiplied by the ticks of a data clock; command-clock quantities (the T54 reference
  point) by the ticks of a command clock; a DFI clock has `lcm(Rc, Rd)` ticks. This is the reading of s3.1.1, s3.2.6, s3.3.8 and the "Data clock" unit
  of T29 / T32.
* Status, low power and update windows are "Control clock" cycles in T37, T40, T43, T45 and T48; the Control clock domain is the DFI clock (DFI 6.0.1 s2.1: "the
  Control clock domain: this clock domain is always the same frequency as the DFI clock domain"), so the checker counts them in DFI clocks.
* "Within N cycles" (INIT-3, INIT-6, LPC-5, LPD-5, UPD-5, PHM-1, PHM-3, MSG-1, MSG-3, LPC-3, LPD-3): the first clock in which the signal has its new level is at
  most N clocks after the clock of the cause (the clock the request is first seen high / low). Meeting the limit exactly is legal, missing it by one clock is
  the violation (tests/boundaries.rs; the mutation gate offsets every limit by one). A first version of the checker accepted one clock more for INIT-3, INIT-6,
  LPC-5 / LPD-5, UPD-5 and PHM-1 (the acknowledge was tested before it was timed); the mutation run found it.
* `dfi_cs` polarity is normalised (bit r set = rank r selected).
* The meaning of a command (READ / WRITE / other) is supplied by the device crate through the `Classifier` trait.
