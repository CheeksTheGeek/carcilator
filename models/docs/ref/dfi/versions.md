<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data summarised from the DFI specifications (DFI Group / Cadence) with short cited references only; the specification text is licensed and is not reproduced. -->

# DFI version applicability of every rule

The `versions` column of `rules.md` (DDR4, text of DFI 4.0) and `rules-dfi6.md` (DDR5 / LPDDR5 / LPDDR6, text of DFI 6.0.1) says in which revisions of the
specification the rule's text exists. The column is the registry field `RuleInfo::vers` (`crates/ddr4-dfi/src/rules.rs`, `crates/dfi/src/rules.rs`); the two
catalogue gates compare it with this document's tables. Notation: `a-b` = every revision from `a` to `b`; `*` = the rule exists but a clause is reworded or
changed in some of the revisions (the change is listed below); `model` = a rule of this model, not of the specification.

Revisions read (all in `/root/hw-specs/dfi/`, text extracts outside git in `/mnt/ssd/carc-models-specs/dfi/`): 2.0, 2.1.1, 3.0, 3.1, 4.0 (cover date April 27,
2018; its revision table dates "4.0" 04 Aug 2017), 5.0, 5.1, 5.2, 6.0.1 (June 10, 2026, 229 pages; the revision page footer says "of 263", the PDF has 229). DFI
1.0 (Arm DEN0039 rev 1.7) predates every signal used here and is not part of the matrix.

## Evidence

* `tools/dfi/probe.py <regex>...`: occurrences of a signal / parameter name in each revision (the interface evolution table below is its output).
* `tools/dfi/wdiff.py <a> <b> <start> <end>`: word-level diff of the table row that defines a signal in two revisions (used for the update, status, write and
  read data, low power rows; every `*` below comes from it).
* `tools/dfi/rx.py tools/dfi/rx.txt`: for each rule one anchor sentence of its defining text (normalised, hyphenation repaired) and the number of times it occurs
  in each revision. A `.` in a column means the sentence is not in that revision; the rule's `versions` entry was set from this and then checked against the diff.
* The revision history of each document (6.0.1: "Removed DDR/2/3/4 and LPDDR/2/3/4 support, Added LPDDR6 and HBM4 support, Added and modified low-power features,
  Reorganized WCK and memory error parameters, Removed Disconnect, Added support for 1:3/1:6 DFI ratios"; 5.2: "Support for different DFI ratios on the Command
  and Data Interfaces, renamed the PHY Master Interface to the PHY Managed Interface"; 4.0: DB training, per-slice read leveling, DFI read/write chip select
 , PHY master, frequency indicator, disconnect protocol, geardown, 3D stack).

## Interface evolution (first revision in which the name occurs, `probe.py`)

| item | 2.0 | 2.1.1 | 3.0 | 3.1 | 4.0 | 5.0 | 5.1 | 5.2 | 6.0.1 |
|---|---|---|---|---|---|---|---|---|---|
| `dfi_init_complete` | x | x | x | x | x | x | x | x | x |
| `dfi_init_start`, `tinit_start`, `tinit_complete` | | x | x | x | x | x | x | x | x |
| `dfi_freq_ratio` (one ratio) | | x | x | x | x | x | x | (2 refs) | (2 refs) |
| `dfi_cmd_freq_ratio`, `dfi_data_freq_ratio` | | | | | | | | x | x |
| `dfi_frequency` | | | | | x | x | x | x | x |
| `dfi_freq_fsp` | | | | | | x | x | x | x |
| `dfi_lp_req` (one request) | | x | x | | | | | | |
| `dfi_lp_ctrl_req` / `dfi_lp_data_req` with one `dfi_lp_ack` and `dfi_lp_wakeup` | | | | x | x | | | | |
| `dfi_lp_ctrl_ack`, `dfi_lp_data_ack`, `dfi_lp_ctrl_wakeup`, `dfi_lp_data_wakeup`, `tlp_ctrl_wakeup`, `tlp_data_wakeup` | | | | | | x | x | x | x |
| `dfi_wrdata_cs`, `dfi_rddata_cs`, `dfirw_length`, `twrdata_delay` | | | x | x | x | x | x | x | x |
| `dfi_alert_n`, `dfi_error`, `dfi_error_info`, `tphy_crcmin_lat`, `tphy_paritylat` (2.1.1) | | | x | x | x | x | x | x | |
| `dfi_lvl_pattern` | | | x | x | x | | | | |
| `dfi_cid`, `dfi_disconnect`, `dfi_phymstr_*` / `tphymstr` | | | | | x | x | x | | |
| `dfi_wrlvl_en`, `dfi_rdlvl_en`, `dfi_rdlvl_gate_en`, `dfi_wrlvl_strobe`, `dfi_*lvl_resp`, `trdlvl_rr`, `dfi_lvl_pattern` (the DFI training interface) | x | x | x | x | x | removed | removed | removed | removed |
| `dfi_wck_*`, `dfi_2n_mode`, MC to PHY message interface (`dfi_ctrlmsg_*`) | | | | | | x | x | x | x |
| `dfi_phymngd_*` / `tphymngd_*` (the PHY master renamed) | | | | | | | | x | x |
| `dfi_cs_geardown`, unit "Data clock" of `tphy_wrlat` / `trddata_en` | | | | | | | | x | x |
| `dfi_cmdaddr`, `dfi_cmd_en`, `dfi_sleep`, `tsleep_*`, `dfi_phy_error*`, `dfi_alert` / `dfi_alert_pN`, `dfi_reset` | | | | | | | | | x |
| `dfi_ras_n`, `dfi_reset_n`, `dfi_odt`, `dfi_cke`, `dfi_parity_in` (DDR4 control signals) | x | x | x | x | x | x | x | x | removed (`dfi_reset`) |

Consequences recorded in the catalogues:

1. DFI 5.0 is **not** "the 4.0 text with corrections" for the interfaces: it already has the split low power handshake and `dfi_freq_fsp`, and it has **no
   DFI training interface** (the leveling signals have no occurrence; training is PHY-independent via the PHY master interface and the MC to PHY
   message interface). The DDR4 TRN-* rules therefore apply to 2.0-4.0 only. (README.md said 5.1 for the low power split and 5.0 as a corrected 4.0; corrected.)
2. DFI 5.2 and 6.0.1 are not interchangeable at the signal level: the two ratio signals start at 5.2, `dfi_cmdaddr` (one command-and-address bus
   with a phase index) exists only in 6.0.1 (5.x carries command and address on `dfi_address`, `dfi_ras_n` ... ), `dfi_cmd_en` and `dfi_sleep` only in 6.0.1.
   `crates/dfi` is a 6.0.1 checker; its `versions` column says which of its rules also hold in 5.0-5.2 (read from the same tables).
   WCK: Table 34 note b says the `dfi_wck_toggle` encoding of LPDDR5 with a 2:1 WCK:CK ratio **changed between DFI 5.x and 6.x**; an MC and PHY of different
   revisions must not be mixed. The checker never interprets the toggle code (DFI6-WCK-* use only `dfi_wck_en`).
   The PHY error interface is `dfi_error` / `dfi_error_info` / `terror_resp` up to 5.2 and `dfi_phy_error` / `dfi_phy_error_info` / `tphyerror_resp` in 6.0.1 (no checkable
   rule: the delay is measured from the transaction that caused the error). The MC to PHY message interface (`dfi_ctrlmsg_req`, `_ack`, `_data`, `tctrlmsg_resp`,
   `tctrlmsg_max`) is in 5.0 and later; the PHY managed interface (renamed from "PHY master", `dfi_phymstr_*` -> `dfi_phymngd_*`) in 5.2 and later.
3. DDR4-specific rules (CMD-1, CMD-2, PAR-1, ALERT-1, ERR-1, and every rule that uses `dfi_cid`, `dfi_parity_in`, `dfi_alert_n`) hold for the revisions that
   list DDR4: 3.0-5.2 (6.0.1 removed DDR4).

## Rules whose text differs between revisions (`*` rows and rows with a short range)

DDR4 catalogue (`rules.md`):

| rule | difference |
|---|---|
| DFI-INIT-2 | the sentence "the MC must assert `dfi_init_start` until `dfi_init_complete` is asserted at least one DFI clock" exists in 3.1 and 4.0 only. 3.0 and 2.1.1: "once asserted, `dfi_init_start` may be held or released". 5.0 / 5.1: "the MC can either hold or de-assert". 5.2 / 6.0.1: the **opposite**: "once both are asserted for at least one DFI clock the MC de-asserts `dfi_init_start` before sending DFI transactions" (generic rule DFI6-INIT-8). |
| DFI-INIT-3 | 2.0 says "all DFI signals" must be held at their defaults until `dfi_init_complete` asserts; 2.1.1 and later say "all DFI signals that communicate commands or status". |
| DFI-INIT-4, -5, -8 | the frequency change protocol is 2.1 and later (revision history "Added frequency change protocol", 24 Nov 2008). 6.0.1 (s4.9.1) has no "frequency change not acknowledged" branch: the PHY "must respond by deasserting `dfi_init_complete` within `tinit_start` cycles" and 6.0.1 adds sleep (`dfi_sleep`, `tsleep_start`, `tsleep_complete`), the `dfifreq_change_state` parameter and "WCK off / CK sync off" actions. INIT-5's "at least one cycle before `tinit_start` expires" is in 2.1.1-5.2. |
| DFI-INIT-9 | the "initialization is complete when both are asserted simultaneously for at least one DFI clock" sentence is in 3.0-4.0; 5.x / 6.0.1 describe it as the MC de-asserting `dfi_init_start` (see INIT-2). |
| DFI-FRQ-1, -2 | one `dfi_freq_ratio` signal until 5.1; 5.2 replaces it by `dfi_cmd_freq_ratio` and `dfi_data_freq_ratio` (generic DFI6-INIT-2, DFI6-INIT-7). |
| DFI-WR-1, DFI-RD-1, DFI-RD-4 | the unit of `tphy_wrlat`, `trddata_en`, `tphy_rdlat` is "DFI PHY clock cycles" (2.0-4.0), "DFI data clock cycles" (5.0, 5.1), "Data clock" (5.2, 6.0.1) and the command bus is called the "DFI control interface" (<= 4.0) or "DFI command interface" (>= 5.0). With one ratio the two units coincide. |
| DFI-UPD-4 | the exception "unless `dfi_ctrlupd_req` is asserted along with `dfi_phyupd_req`" is the text of 3.0-4.0 ("the `tphyupd_resp` requirement is allowed to not be met since `dfi_phyupd_ack` and `dfi_ctrlupd_req` cannot be asserted simultaneously"); 2.1.1 has "`tphyupd_resp`" without the note; 5.0-5.2 replace it by "exceptions are granted when `dfi_phymstr_req` / `dfi_phymngd_req` is also asserted" and "`tphyupd_resp` should be sufficiently large to allow for a Controller Update before the PHY Update is acknowledged"; 6.0.1 adds `dfi_init_start`. The checker is the 4.0 reading; DFI6-UPD-5 is the 5.x / 6.0.1 reading. |
| DFI-UPD-8, -15 | 2.0-3.0: "`dfi_ctrlupd_req` ... will de-assert before `tctrlupd_max`", "`dfi_phyupd_ack` de-asserts on the cycle following the detection of the request de-assertion"; 3.1-6.0.1: "`dfi_ctrlupd_ack` must de-assert before `tctrlupd_max` expires", "upon the detection". |
| DFI-UPD-10 | the statement that `dfi_phyupd_ack` and `dfi_ctrlupd_req` cannot be asserted simultaneously is in 3.0-4.0 only. |
| DFI-UPD-11 | 2.0-4.0 "must remain asserted until `dfi_phyupd_ack`"; 5.x / 6.0.1 "must generally remain asserted" (exceptions with the PHY managed interface). |
| DFI-LP-* | the single `dfi_lp_ack` with `dfi_lp_ctrl_req` / `dfi_lp_data_req` is 3.1-4.0; 2.1.1 and 3.0 have one `dfi_lp_req` (LP-2, LP-6, LP-7 in that form); 5.0 and later have independent control and data handshakes (DFI6-LPC-*, DFI6-LPD-*). `tlp_resp` range 1..7 in 2.1.1-4.0, up to 16 in 5.x. |
| DFI-ERR-1 | `dfi_error_info` codes: 3.0-5.2; 6.0.1 renames the interface `dfi_phy_error`, `dfi_phy_error_info`, `tphyerror_resp` (no checkable rule: needs the cause). |
| DFI-TRN-* | the DFI training interface exists in 2.0-4.0 and is gone from 5.0 (TRN-13 `dfi_lvl_pattern`: 3.0-4.0). |

Generic catalogue (`rules-dfi6.md`): the `5.0-6.0.1*` entries (LPC, LPD, UPD) are rules whose signal names are the same in 5.0, 5.1, 5.2 and 6.0.1 and whose
sentences were compared with `wdiff.py` for the 4.0 / 5.0 / 5.2 / 6.0.1 rows; the `*` marks the places where 6.0.1 adds an exception (PHY update: "or
`dfi_init_start` is also asserted") or where the wakeup option tables changed. DFI6-CA-*, DFI6-WCK-2, -3 carry only `6.0.1`: they cite sections (s3.1.2, T54,
s4.6) whose 5.x counterparts were not read for these rules; `6.0.1` there means "verified against 6.0.1 only", not "absent earlier".

## WCK toggle encoding, 5.x versus 6.0.1 (T34 note b)

`dfi_wck_toggle` is the same 2-bit signal in 5.0 to 6.0.1 with a different meaning of 'b10 / 'b11 (tables read with `wdiff.py` on the row, figures read from the
5.2 and 6.0.1 text extracts):

| revision | 'b00 | 'b01 | 'b10 | 'b11 | LPDDR5 4:1 WCK:CK (1:4 data, 5.2 F126, 6.0.1 F86) | LPDDR5 2:1 WCK:CK (1:2 data, 5.2 F127, 6.0.1 F87) |
|---|---|---|---|---|---|---|
| 5.0 to 5.2 | static low | static high | toggle | fast-toggle | STATIC LOW, TOGGLE, FAST TOGGLE | STATIC LOW, TOGGLE |
| 6.0.1 | static low | static high | half-rate toggle | full-rate toggle | STATIC_LOW, HALF_TOGGLE, FULL_TOGGLE | STATIC_LOW, FULL_TOGGLE |

So at 4:1 the sequence keeps its codes ('b10 then 'b11) and only the names change; at 2:1 the running WCK is 'b10 in 5.x and 'b11 in 6.0.1. An MC written for 5.x
that drives 'b10 at 2:1 into a 6.0.1 PHY makes the PHY drive a half-rate WCK. No DFI rule is broken by that (both values are legal), which is why the note says
"care must be taken when using an MC and PHY implementing different DFI versions": `crates/dfi-phy/tests/lpddr5_e2e.rs` (`Toggle5x`) shows the device side of it
(the LPDDR5 model reports WCK_toggle on every write burst and every read returns wrong data). The PHYs of `crates/dfi-phy` implement the 6.0.1 encoding.

## LPDDR4 (`MemType::Lpddr4`, `dfi_phy::lpddr4::Lpddr4Phy`)

DFI 6.0.1 removed LPDDR4 (its revision history), so the LPDDR4 link follows DFI 4.0 and 5.2, and the checker's rules (written against 6.0.1 numbering) apply to it as follows. Read from
the text extracts: CA mapping 4.0 / 5.2 s3.1.1 ("For LPDDR4, the CA bus is a SDR ... CA bus and is only 6 bits wide"; carried in `dfi_cmdaddr[5:0]`, one memory clock per command phase);
`dfi_reset_n` / `dfi_cke` 4.0 / 5.2 s3.1 (carried as `McCycle::reset_n` / `cke`, unchecked); timing reference 4.0 s4.5.1 / s4.7.1 and 5.2 s4.7.6.2 / Table 48 ("referenced from the second tick of the second
command"; a column command is {CMD-1, CMD-1, CAS-2, CAS-2}, so `cmd_phases` is 2 (one two-clock group, CS high in the first) and `cmd_ref_offset` 3 from the start of the WRITE-1 / READ-1 group).
Frequency ratios 1:1 and 1:2 (4.0 Figures 45 / 51, 5.2 Figures 28 / 84). Not modelled: CA training, DFI training interface (4.0 only), dfi_lvl_pattern, DBI, channel combining (4.0 s4.19).
