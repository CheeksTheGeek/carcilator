<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data summarised from the public DFI specification family for internal use; the specification itself is not reproduced. -->

# DFI (DDR PHY Interface) reference for the `ddr4-dfi` model

## Source status (read this first)

The DFI specification (versions 1.0 to 6.0, DFI Group, ddr-phy.org) is free but gated behind a site login ("Download DFI
Specs" on ddr-phy.org requires a registered account and acceptance of the group's terms). **The PDF could not be downloaded
by the agent that wrote this file** (no account was created on the owner's behalf), so `/mnt/ssd/carc-models-specs/dfi/` is
empty. What is here was written from public knowledge of DFI 3.1 / 4.0 / 5.x (the interface families are stable across
them for DDR4) plus the public vendor and DFI Group summaries (Synopsys DFI blog, Cadence DFI 6.0 notes, Microchip DFI
integration notes). Consequences, stated once:

* Signal names, directions and the structure of each interface are what the public DFI 4.0 / 5.x documents use.
* **Section numbers are not cited**, because they could not be checked. Every rule in `rules.md` names the interface chapter
  (`DFI <interface>`) and carries the marker `[verify]` where the exact wording, a timing value or a phase convention must be
  re-checked against the PDF. `rules.md` is the single place to fix when the owner supplies the PDF (drop it in
  `/mnt/ssd/carc-models-specs/dfi/` and re-verify the `[verify]` rows).
* Unofficial third-party mirrors of older versions exist (DFI 2.1, 3.0, 3.1, and the 4.0 preliminary addendum, on file-sharing sites such as
  pdfcoffee.com, chinaaet.com and eetop mirrors); they were NOT downloaded (the DFI Group distributes the specification to registered
  users, and a mirror is an unauthorised copy). The owner decides whether to register at ddr-phy.org (free) or to allow a mirror copy.
* DFI 6.0 removed DDR4 (it keeps DFI 5.2 for DDR/LPDDR up to DDR5/LPDDR5); DDR4 is therefore a DFI 4.0 to 5.2 target, which is
  what is modelled.

## Scope of the model

DDR4 (single rank per DFI cs bit, up to the width the shell needs), frequency ratios 1:1, 1:2 and 1:4, the interfaces
listed below. Not modelled: DDR5/LPDDR specifics (WCK, CA bus, message interface), 3DS CID beyond carrying the bits, the
DFI 5.x PHY-independent boot FSM beyond `dfi_init_start/complete`, data byte disable, DBI/CRC/parity bit-level movement
(carried through the data bus as plain bits; the DRAM model owns those features).

## The interfaces (DFI 4.0 names)

All DFI signals are synchronous to the DFI clock. With frequency ratio `R` (1:1, 1:2, 1:4) the memory clock runs `R` times
the DFI clock and every controller-to-PHY / PHY-to-controller bus is replicated per **phase** (`_p0` .. `_p{R-1}`): phase `p`
of DFI cycle `n` corresponds to memory clock `R*n + p`.

### Control interface (controller to PHY), per phase

| signal | width | note |
|---|---|---|
| `dfi_address_pN` | 18 (DDR4: A17..A0; bits 16/15/14 are RAS_n/CAS_n/WE_n when `dfi_act_n` is high) | |
| `dfi_bank_pN` | 2 | BA |
| `dfi_bg_pN` | 2 | bank group |
| `dfi_act_n_pN` | 1 | DDR4 activate (low = ACT) |
| `dfi_cs_n_pN` | ranks | low selects the rank for this phase's command |
| `dfi_cke_pN` | ranks | |
| `dfi_odt_pN` | ranks | |
| `dfi_reset_n_pN` | 1 | DRAM RESET_n |
| `dfi_cid_pN` | 3 | 3DS chip id (carried) |
| `dfi_parity_in_pN` | 1 | CA parity (carried) |
| `dfi_alert_n_aN` | 1 | PHY to controller, ALERT_n, per phase |

### Write data interface (controller to PHY)

| signal | width | note |
|---|---|---|
| `dfi_wrdata_en_pN` | 1 | marks the memory clock whose two beats are driven (DDR: 2 beats per memory clock) |
| `dfi_wrdata_pN` | 2 x DQ bits | beat 0 then beat 1 of that memory clock |
| `dfi_wrdata_cs_n_pN` | ranks | target rank |
| `dfi_wrdata_mask_pN` | 2 x DQ bytes | 1 = byte masked (DM_n low) |

### Read data interface

| signal | dir | width | note |
|---|---|---|---|
| `dfi_rddata_en_pN` | c to p | 1 | marks the memory clock whose two beats the PHY must capture |
| `dfi_rddata_cs_n_pN` | c to p | ranks | |
| `dfi_rddata_pN` | p to c | 2 x DQ bits | |
| `dfi_rddata_valid_pN` | p to c | 1 | |
| `dfi_rddata_dnv_pN` | p to c | 2 x DQ bytes | DFI 5.x data-not-valid per byte (carried, not used) |

### Update interface

| signal | dir | note |
|---|---|---|
| `dfi_ctrlupd_req` / `dfi_ctrlupd_ack` | c to p / p to c | controller-initiated update window: req held until ack, min `tctrlupd_min`, max `tctrlupd_max` |
| `dfi_phyupd_req` / `dfi_phyupd_type` / `dfi_phyupd_ack` | p to c / p to c / c to p | PHY-initiated; ack within `tphyupd_resp`; `type` selects the max window (`tphyupd_type0..3`) |

### Status interface

`dfi_init_start` (c to p), `dfi_init_complete` (p to c), `dfi_freq_ratio` (c to p, 2 bits: 01 = 1:1, 10 = 1:2, 11 = 1:4),
`dfi_frequency` (c to p, 5 bits), `dfi_dram_clk_disable` (c to p, per phase), `dfi_data_byte_disable`.

### Low power control interface

`dfi_lp_ctrl_req` / `dfi_lp_data_req` (c to p), `dfi_lp_wakeup` (c to p, 4 bits), `dfi_lp_ack` (p to c): request, ack within
`tlp_resp`, the interface may be gated while ack is high, wake-up time classes `tlp_wakeup`.

### Training interface (DFI 3.1/4.0 controller-driven form, minimal subset modelled)

Write leveling: `dfi_wrlvl_req` (p to c), `dfi_wrlvl_en` (c to p), `dfi_wrlvl_strobe` (c to p), `dfi_wrlvl_resp` (p to c, per
byte), `dfi_wrlvl_cs_n`. Read data eye: `dfi_rdlvl_req`, `dfi_rdlvl_en`, `dfi_rdlvl_resp`. Read gate: `dfi_rdlvl_gate_req`,
`dfi_rdlvl_gate_en`. DFI 5.x moved to PHY-independent training (the PHY trains by itself, the controller only waits for
`dfi_init_complete`, and for PHY-initiated re-training exchanges `dfi_phylvl_req_cs_n` / `dfi_phylvl_ack_cs_n`); the model
supports the 4.0 controller-driven handshakes as instant-success exchanges (the PHY answers every enabled request with all
responses set after `tphy_lvl_resp` cycles).

### Error interface (DFI 4.0+)

`dfi_err` / `dfi_err_info` (p to c): carried, never raised by the model.

## Timing parameters

All DFI timing parameters are in DFI clocks in the specification. For ratios above 1:1 the position of a data enable inside a
DFI cycle is set by the memory-clock phase, so the model resolves every parameter to **memory clocks (phases)**
internally (`ddr4_dfi::DfiTiming`, `*_ph` fields) and states the DFI-clock value as `ceil(ph / R)`; `[verify]`: the precise
convention of the specification for the phase of `dfi_wrdata_en` relative to the command in ratio systems.

| parameter | meaning | model value (4:1, CL/CWL of the part) |
|---|---|---|
| `tctrl_delay` | command: DFI control bus to DRAM pins (PHY command latency) | `R` phases (one DFI clock), `TCTRL_PH` |
| `tphy_wrlat` | write command to `dfi_wrdata_en` | `WL + tctrl_delay - tphy_wrdata_path` phases, `WL = CWL + AL`; the model's PHY delays the write waveform of every lane by one memory clock (leveling moves each lane's DQS and data from there), so `tphy_wrdata_path = max(R, 2) + 1` and `tphy_wrlat = WL - 1` for R >= 2 |
| `tphy_wrdata` | `dfi_wrdata_en` to `dfi_wrdata` valid | 0 (data valid in the enabled phase) |
| `trddata_en` | read command to `dfi_rddata_en` | `RL + tctrl_delay - PIN_AHEAD` phases, `RL = CL + AL` |
| `tphy_rdlat` | `dfi_rddata_en` to `dfi_rddata_valid` (max) | `3R` phases: the capture of the 2 beats, which read training may move up to three quarter clocks later per lane, then two DFI-cycle alignment registers |
| `tphy_paritylat` | extra command latency with CA parity | 0 (parity carried, not retimed) |
| `tctrlupd_min/max`, `tphyupd_resp`, `tphyupd_type0..3`, `tlp_resp`, `tlp_wakeup`, `tinit_start`, `tinit_complete` | update/status/low power windows | configurable (`DfiTiming`) |

## Files

* `rules.md`: every rule with a stable ID, the interface chapter citation, a `[verify]` flag where the source could not be
  checked, and the `ddr4_dfi::checker` implementation reference. A catalogue gate (`cargo test -p ddr4-dfi`) keeps this table
  and the checker's rule registry identical.
* The model: `crates/ddr4-dfi` (types, PHY, pin driver, DFI-level memory, checker).
