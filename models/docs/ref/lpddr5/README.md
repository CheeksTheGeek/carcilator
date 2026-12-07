<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-5C for internal use; the specification itself is not reproduced. -->

# LPDDR5 / LPDDR5X (JESD209-5C) machine-readable references

Source: JEDEC JESD209-5C "Low Power Double Data Rate (LPDDR) 5/5X" (licensed; neither the PDF nor its text is in this repo; the extraction lives
outside git at /mnt/ssd/carc-models-specs/lpddr5/). JESD406-5D (SPD contents) is not used: SPD is a module property, not a device-pin behaviour.

## Citation convention
`JESD209-5C §x.y Table n (p.N)`. N is the printed page number; PDF page index = printed page + 38 (verified on rendered pages 112, 138, 189).

## Files
| File | Covers | Generator |
|---|---|---|
| timing.toml | core AC timing per configuration (kind L5/L5X x bank org BG/16B/8B x x16/x8 x base/wecc/dvfsc/edvfsc, Tables 381-405), refresh (Tables 239-241, tRFC/tRFM per density), self refresh / power down / deep sleep / MRW / FSP / init / ZQ / CBT / WCK2CK leveling / PPR timing, CK and WCK clock limits per frequency (Tables 453-461), tWCK2DQ (Table 462), the WCK2CK sync tables (204-209), the MR1/MR2 latency code tables (63, 65, 66), the legal speed-grade matrix (Tables 12/13) | tools/lpddr5/gen_timing.py |
| commands.toml | Table 201 command truth table (R1 / F1 pin values per organization), Table 202 CAS operand combinations | tools/lpddr5/gen_ref.py |
| mode_registers.toml | Tables 58/59 register map (MR0-MR60), the encodings of the fields the model uses, power-up defaults (Table 18) | tools/lpddr5/gen_ref.py |
| features.md | behaviour rules the model implements (WCK sync, bank architectures, refresh/RFM, FSP/DVFS, training, DBI/DMI, ZQ, power states) with citations | hand |
| pinout.md | pins, per-byte pin functions, addressing | hand |

The timing.toml row set is the rule catalogue input: every `[[param]].name` is classified by `crates/lpddr5/src/rules.rs` (a checked rule, a device
output, a clock statistic, an electrical item that is not simulated). The gate `crates/lpddr5/tests/catalogue.rs` fails on an unclassified name.

## Resolved
- Command/address sampling: CS and CA[6:0] sampled at CK_t rising (R1) and falling (F1); a command is the pair (R1, F1) (`§7.1.1 Table 201 note 1`).
  The command code is in R1 (plus F1 for the CS-low-at-R2 PDE and the REF/RFM/DRFM family: F1 CA3 = L is REF, F1 CA3 = H with F1 CA5 = L is RFM,
  F1 CA5 = H is DRFMpb).
- Page index offset (+38), see above.
- tRCD: LPDDR5 prints one value (Table 381 note 2: used for ACT-2 to any column command); LPDDR5X prints two (Table 396 note 1: ACT-2 to WR is the
  shorter value). The model applies the ACT-2 to WR value to WR/WR32 and the other to RD/RD32/MWR (Table 396 note 2: "and also to other instances in
  which tRCD is used"), so tRCD gates tMRRI too.
- Data mask / DBI polarity: write DBI-DC inverts a byte when DMI is sampled high; the byte on the wire carries at most four ones (`§7.4.10`).
  Read DBI-DC: the device drives at most four ones per byte, DMI high = inverted (the read-side count is not printed separately: defined here, same rule).
- RDC pattern (`§4.2.9.2 Tables 39/40`): bit stream per DQ is MR33[0..7] then MR34[0..7] (16 UI, bit 0 first), inverted per DQ by MR31/MR32 when
  MR20 OP[7]=0, low-fixed when OP[7]=1; DMI carries the same stream (never inverted; low-fixed when MR20 OP[6]=1). No DBI during RDC.
- FIFO (`§4.2.10`): up to eight BL16 WFF entries per pin; RFF reads FIFO[ptr] and wraps; the read pointer and write pointer are reset at training
  entry; unwritten entries read undefined (the model returns X).
- WCK2CK leveling (`§4.2.5.2`): MR18 OP[6] mode requires CKR 2:1; WCK toggles exactly 7.5 cycles; the device drives every DQ of the byte with the phase
  of the last captured WCK rising edge against CK rising: low if WCK is earlier than CK, high if later.

## UNRESOLVED (consolidated; each file also lists its own)
timing.toml: see its `unresolved` array (14 items). The main ones: 16B mode with write link ECC has no printed core table; tRPRE/tRPST/tLZ/tHZ/tDQSQ and
tWCK2CK absolute bounds are printed TBD; VRCG/VREF update times (Tables 298-300) not transcribed; no tolerance in RU(); ODT timing (Tables 259-297) not transcribed
(the model records programmed termination, no electrical behaviour).
commands.toml: PDE CS pattern; merged-cell columns of the PRE/REF/RFM/DRFM rows (checked on the rendered page).
mode_registers.toml: encodings of MR9, MR17, MR23, MR25, MR26, MR29, MR30, MR35-MR45, MR57 not extracted; the model keeps them as opaque bytes.
features: the tRTW notes for enhanced NT-ODT (Tables 350-352) and the rank-to-rank constraints (Tables 376-380) are not modelled (single rank). Modelled since the memory-gap work: CBT mode 2 (Table 31), the clock stop windows
(`Options::clock_stop`), the data bus / CS termination at the pins (`odt.rs`), write data copy / write X / read data copy, and CAS(WCKSUS) with the Table 369 / 370 cells that exist in a single rank (the MRR / RFF / RDC / WFF / MPC / PDE cells
other than the illegal ones are the generic command gates).

## Device model and gates
The device model is `crates/lpddr5` (design: docs/design/lpddr5.md; 88 rules, CHK gate in `tests/chk.rs`), its Carcilator module `crates/lpddr5-carc`, the E2E gate `tools/lpddr5/run_all.sh` with the controller `rtl/lpddr5_ref_ctrl/tb_lpddr5.sv`, and the mutation run `tools/lpddr5/mutate.sh` (mutation-report.md, mutation-results/).
