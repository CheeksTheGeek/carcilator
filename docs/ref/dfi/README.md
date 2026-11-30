<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data summarised from the DFI specification (DFI Group / Cadence) with short cited references only; the specification text is licensed and is not reproduced. -->

# DFI (DDR PHY Interface) reference for the `ddr4-dfi` model

## Source and version

The specifications live in `/root/hw-specs/dfi/` (DFI 2.0, 2.1.1, 3.0, 3.1, 4.0, 5.0, 5.1, 5.2, 6.0.1 and Arm DEN003973 Rev 1.7 = DFI 1.0).
Text extracts (`pdftotext -layout`) are in `/mnt/ssd/carc-models-specs/dfi/`, outside git. Every rule in `rules.md` cites the section / table of the
DFI 4.0 specification (27 April 2018, 190 pages); `Tn` = Table n, `sX.Y` = section X.Y of that document.

**Version implemented by the DDR4 PHY model and checker: DFI 4.0.** Reasons, from the specifications themselves:

* DFI 3.0 added DDR4 (CRC, CA parity, DBI, leveling); DFI 4.0 completed the DDR4 feature set (3DS, per-slice read leveling, write DQ training, geardown,
  disconnect protocol, frequency indicator, feature matrix T2) and is the last version whose interface set is the one the MIG-shaped shell exposes
  (a single `dfi_lp_ack`, one `dfi_lp_wakeup`, `dfi_error`, one `dfi_phyupd_*` and `dfi_ctrlupd_*` pair; `rtl/ddr4_mig/ddr4_dfi.svh`).
* DFI 5.0 is the 4.0 text with formatting and content corrections plus DDR5 / LPDDR5 additions and a renumbering (3D stack moves to s4.5, the frequency
  change protocol to s4.11); 5.1 / 5.2 split the low power interface into independent control and data handshakes (`dfi_lp_ctrl_ack`, `dfi_lp_data_ack`,
  `dfi_lp_ctrl_wakeup`, `dfi_lp_data_wakeup`, `tlp_ctrl_wakeup`, `tlp_data_wakeup`; `tlp_resp` up to 16 instead of 1..7), add `dfi_freq_fsp`,
  MC to PHY message interface, 2N mode, WCK control; DFI 6.0 removed DDR1-4 and LPDDR1-4 (its list of memories: DDR5 and RDIMM / LRDIMM / MRDIMM
  variants, LPDDR5, LPDDR6, HBM4). DDR4 is therefore specified by DFI 3.0 to 5.2; the 5.x deltas that matter to the DDR4 rules were read (low
  power, status, update) and are listed under "Differences of DFI 5.x" below. The DDR5 / LPDDR generalisation is `crates/dfi` (docs/design/dfi.md).
* The numeric conventions the model uses (units of the latencies, phases) are stated by s4.9 and the notes of T6, T8 and T11 (see "Frequency ratio and phases" below).

## Signal names

DFI 4.0 names, and what the model / RTL calls them. The old catalogue wrote `dfi_cs_n`, `dfi_wrdata_cs_n`, `dfi_rddata_cs_n`, `dfi_err` and listed
`dfi_data_byte_disable`; none of these is a DFI 4.0 name (T5, T7, T10, T23; the data byte disable signal was removed in 4.0, s3.5.8).

| DFI 4.0 name | model / RTL name | note |
|---|---|---|
| `dfi_cs` | `Cmd::cs` mask, RTL `dfi_cs_n` | active level follows the memory signal (T5), i.e. low = rank selected |
| `dfi_wrdata_cs`, `dfi_rddata_cs` | `PhaseCtl::wrdata_cs` / `rddata_cs`, RTL `*_cs_n` | polarity of `dfi_cs` (T7, T10) |
| `dfi_act_n`, `dfi_ras_n`, `dfi_cas_n`, `dfi_we_n` | `Cmd::act_n`; `Cmd::address` bits 16 / 15 / 14 | T5 note d maps `dfi_ras_n` to A16, `dfi_cas_n` to A15, `dfi_we_n` to A14 for ACT; the DFI also carries them as separate signals, the model packs them as the spec's own mapping |
| `dfi_error`, `dfi_error_info` | `PhyCycle::err`, `err_info`; RTL `dfi_err` | T23 |
| `dfi_phyupd_type` 2 bits, `dfi_lp_wakeup` 4 bits, `dfi_frequency` 5 bits, `dfi_freq_ratio` 2 bits | same | T13, T21, T15 |
| `dfi_freq_ratio` encoding | 0 = 1:1, 1 = 1:2, 2 = 1:4 | T15: 'b00 / 'b01 / 'b10, 'b11 reserved |

## Frequency ratio and phases (confirmed against s4.9)

* The DFI PHY clock equals the DRAM clock = half the data rate; the DFI clock is 1 / R of it, R = 1, 2, 4 (s4.9). Phase `p` of DFI cycle `n` is memory
  clock `R*n + p` (s4.9.1). Control, write data and read data enable signals carry a `_pN` suffix; read data, valid, dbi carry `_wN` (data words); alert carries `_aN` (s4.9.2).
* **Confirmed (was `[verify]`):** `tctrl_delay`, `tphy_*`, `trddata_en` are in DFI PHY clock cycles for frequency ratio systems (T8 note b, T11
  note b, T6 note b), so the model's resolution of every latency to memory clocks / phases is the specification's. Update, low power, status
  and training windows are in DFI clocks.
* Commands may be issued on any phase and the PHY must accept them on all phases; `dfi_cke` and `dfi_odt` are driven on all phases (s4.9.2). PHY-driven
  signals change only in phase 0 (s4.9.2): the model samples them once per DFI cycle.
* A write data word is the two beats of one memory clock (one `dfi_wrdata_pN`); `dfi_wrdata_en_pN` is asserted for each such phase (s4.9.3).

## Interfaces: used by the DDR4 PHY model and not used

| interface | DFI 4.0 | state in the model |
|---|---|---|
| control (`dfi_address`, `bank`, `bg`, `act_n`, `ras/cas/we`, `cs`, `cke`, `odt`, `reset_n`, `cid`) | s3.1, T5-T6, s4.2 | modelled; `cid` carried (3DS selection in s4.3.2 is not exercised); `tcmd_lat` = 0 (defined here) |
| write data (`dfi_wrdata`, `_en`, `_cs`, `_mask`) | s3.2, T7-T9, s4.5 | modelled |
| read data (`dfi_rddata`, `_en`, `_cs`, `_valid`) | s3.3, T10-T12, s4.6, s4.9.4 | modelled; `dfi_rddata_dnv` is LPDDR2 only, `dfi_rddata_dbi` is carried (not generated) |
| update (`ctrlupd`, `phyupd`) | s3.4, T13-T14, s4.7 | modelled |
| status (`init_start/complete`, `freq_ratio`, `frequency`, `dram_clk_disable`, `parity_in`, `alert_n`) | s3.5, T15-T17, s4.1, s4.10, s4.11 | modelled except `dfi_dram_clk_disable` (carried, not acted on: gap) |
| training: write leveling, gate and read data eye | s3.6, T18-T20, s4.12 | modelled as MC-initiated, PHY-evaluating (the model PHY runs the whole sequence and answers); PHY-initiated requests (`*_req`) are never raised |
| low power control | s3.7, T21-T22, s4.13 | modelled |
| error | s3.8, T23-T24, T46, s4.14 | `dfi_error` raised when training fails; `terror_resp` has no checkable rule |
| not used by a DDR4 UDIMM / RDIMM PHY of this model | | write DQ training and CA training (LPDDR / PHY-evaluation DDR4 features), DB training (LRDIMM only, s3.9), PHY master (s3.10), disconnect protocol (s3.12, s4.17), geardown (s3.13), data slice parameters (s3.11), LPDDR4 channels (s3.14), `dfi_phy_*_cs` request chip selects, `dfidata_bit_enable` |

## Timing parameters and the values of the model

`Defined by` is the column of the specification tables. Where the specification leaves the value to the MC, PHY or system, the model's value is
"defined here" and lives in `DfiCfg::new` (`crates/ddr4-dfi/src/dfi.rs`); `DfiCfg::validate` enforces the ranges the tables give.

| parameter | table | defined by | unit | model value |
|---|---|---|---|---|
| `tcmd_lat` | T6 | MC | DFI PHY clk | 0 (defined here) |
| `tctrl_delay` | T6 | PHY | DFI PHY clk | R (one DFI clock of PHY pipeline) |
| `tphy_wrlat` | T8 | PHY | DFI PHY clk | `WL + tctrl_delay - wr_path`, `wr_path = max(R,2)+1` (the PHY delays the write waveform of every lane by one clock, phy.rs) |
| `tphy_wrdata` | T8 | PHY | DFI PHY clk | 0 (min supportable value; data is in the enabled phase) |
| `tphy_wrcslat`, `tphy_wrcsgap` | T8 | PHY | DFI PHY clk | `= tphy_wrlat`, 0 (the model drives `dfi_wrdata_cs` only inside the enable; same for `tphy_rdcslat` = `trddata_en`, `tphy_rdcsgap` = 0) |
| `twrdata_delay` | T8 | System | DFI clk | 16 (defined here; covers `wr_path`, the burst and the write flight time) |
| `tphy_crcmin_lat`, `tphy_crcmax_lat` | T8 | System | DFI PHY clk | 0, 16 (defined here; used when CRC is enabled) |
| `trddata_en` | T11 | System | DFI PHY clk | `RL = CL + AL` |
| `tphy_rdlat` | T11 | PHY | DFI PHY clk | 3R: capture of 2 beats, which read training may move up to three quarter clocks later per lane, then two DFI-cycle alignment registers |
| `tctrlupd_min`, `tctrlupd_max` | T14 | MC | DFI clk | 4, 64 (defined here); `tctrlupd_interval` not used (the model MC never requests an update) |
| `tphyupd_resp`, `tphyupd_type0..3` | T14 | PHY | DFI clk | 16; 16, 32, 64, 128 (defined here) |
| `tinit_start`, `tinit_complete` | T16 | MC / PHY | DFI clk | 8, 8 (defined here); `tinit_start_min`, `tinit_complete_min` apply to CA training only: not used |
| `tdram_clk_disable`, `tdram_clk_enable` | T16 | PHY | DFI clk | not modelled (gap) |
| `tparin_lat`, `tphy_paritylat` | T16 | MC, PHY | DFI PHY clk | 0 (defined here), 4 (min supportable value) |
| `tlp_resp` | T22 | MC | DFI clk | 7 (the table's recommended value; range 1..=7); `tlp_wakeup` is the encoded `dfi_lp_wakeup` (16 .. unlimited), exceeding it is not an error (T22) |
| `terror_resp` | T24 | PHY | DFI clk | no checkable rule (needs the error's cause) |
| `trdlvl_en`, `trdlvl_rr`, `trdlvl_max`, `trdlvl_resp` | T19 | PHY, PHY, MC, MC | DFI clk | 1, 8, 2^20 (defined here); `trdlvl_resp` applies to PHY-initiated requests, never raised |
| `twrlvl_en`, `twrlvl_max`, `twrlvl_ww`, `twrlvl_resp` | T19 | PHY, MC, PHY, MC | DFI clk | 2, 2^20 (defined here); `twrlvl_ww`: the model MC holds the strobe, no spacing rule |
| `phycrc_mode`, `phydbi_mode` | T9, T12 | PHY | | `DfiCfg::crc` (off by default), DBI bit-level behaviour not modelled |
| `dfidata_bit_enable`, `phyfreq_range` | T17 | MC/PHY, PHY | | all bits; `DfiCfg::freq_range` (0 = no `dfi_frequency`) |

## Deviations of the model PHY from DFI 4.0, and gaps

1. **Read data word order (DFI-RD-7).** s4.9.4 returns read data in a rolling order of data words, independent of the phase the read started on.
   The model PHY returns data word `w` at the memory-clock phase `w` (`dfi_rddata_wN` = clock phase N). The two coincide when every READ starts on phase 0
   (the word pointer then returns to 0 after each BL8 burst); a controller issuing READs on other phases would need the pointer. The checker enforces the
   rolling order when `DfiCfg::rolling_read` is set (negative test in `tests/catalogue.rs`); the model controller of `ddr4-mig` consumes words in valid
   order and does not set it.
2. `dfi_dram_clk_disable` is carried and ignored (no `tdram_clk_*` behaviour); the old rule DFI-CMD-3 on it was not in the specification and is deleted.
3. `dfi_rdlvl_resp` is one bit per byte lane (response != 'b00); 'b01 (sequence done, more patterns) and 'b11 (complete) are not distinguished (T18 encodes 2 bits per slice).
4. No disconnect protocol (s3.12, s4.17): a controller that drops `dfi_ctrlupd_req`, `dfi_phyupd_ack` or a leveling enable early is reported (DFI-UPD-1, DFI-TRN-6).
5. CRC and DBI data movement is the DRAM model's; the checker covers the CRC enable length (DFI-WR-3, `DfiCfg::crc`), the alert window (DFI-ALERT-1) and CA parity (DFI-PAR-1). DBI has no timing parameter; its bit-level rule is the DRAM's (JESD79-4C) and is not checked at the DFI.
6. Not implemented: tctrlupd_interval, tdram_clk_disable / enable, PHY-initiated training requests, `dfi_phy_*_cs`, dfi_lp_wakeup timing of the PHY (acknowledge / release are immediate), 3DS addressing beyond carrying `dfi_cid`.

## Differences of DFI 5.x that touch the DDR4 rules

| item | DFI 4.0 (implemented) | DFI 5.1 / 5.2 |
|---|---|---|
| low power | `dfi_lp_ctrl_req`, `dfi_lp_data_req`, one `dfi_lp_ack`, one 4-bit `dfi_lp_wakeup`, `tlp_resp` 1..7 | independent control / data interfaces: `dfi_lp_ctrl_ack`, `dfi_lp_data_ack`, `dfi_lp_ctrl_wakeup`, `dfi_lp_data_wakeup` (up to 6 bits, `dfilp_version`), `tlp_resp` up to 16 (5.2 T27) |
| frequency change | s4.10 | s4.11 (5.0 numbering), optional `dfi_freq_fsp` (5.1) |
| messages / 2N / WCK | none | MC to PHY message interface, 2N mode, WCK control (5.0 and later) |

## Files

* `rules.md`: the rule table with stable IDs, side, section / table citations, and the Resolved list (every correction of the recall version with its old text).
* `crates/ddr4-dfi`: types and timing (`dfi.rs`), the PHY model (`phy.rs`, `status.rs`, `train.rs`), the DFI-level fast memory (`fastmem.rs`), the checker (`checker.rs`, registry `rules.rs`) and the test benches. `tests/catalogue.rs` keeps `rules.md` and the registry identical and requires one negative test per rule.
