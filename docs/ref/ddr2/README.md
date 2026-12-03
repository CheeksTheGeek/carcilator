<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-2F for internal use; the specification itself is not reproduced. -->
# DDR2 (JESD79-2F) machine-readable references

Source: JEDEC JESD79-2F, November 2009 (licensed; neither the PDF nor its full text is in this repo, text extraction kept at /mnt/ssd/carc-models-specs/ddr2/). Extracted for a from-scratch DDR2 device model; the structure mirrors docs/ref/ddr3.

## Citation convention
`JESD79-2F <section> Table <n> (p.<N>)`. N is the printed page number (the "Page N" line); PDF page index = printed page + 10.

## Files
| File | Covers | Generator |
|---|---|---|
| timing.toml | §6 Tables 42/43 (every AC parameter per speed grade DDR2-400 .. 800), Table 40 (tRFC per density, tREFI), §3.3.1 initialization waits, the jitter table of specific note 35, §3.4.2.2 (tDLLK) | tools/ddr2/gen_ref.py |
| speed_bins.toml | §6 Table 41: 9 speed bins, the (bin, CL) tCK matrix (45 cells), tRCD / tRP / tRC / tRAS | tools/ddr2/gen_ref.py |
| commands.toml | §4.1 Table 13 (18 rows), §4.2 Table 14 (CKE truth table) | tools/ddr2/gen_ref.py |
| mode_registers.toml | §3.4 Figures 15-18: MR, EMR(1) .. EMR(3) fields and codes | tools/ddr2/gen_ref.py |
| features.md | §3-§4 rules: init, MR/EMR, OCD, ODT, bursts, precharge, refresh, self refresh, power down | hand |
| pinout.md | §2 pins and addressing (Tables 1-7) | hand |

The generated `crates/ddr2/src/generated.rs` is compiled from the TOML files by `tools/ddr2/gen_tables.py`; the crate test `generated_tables_match_toml` fails when a TOML changes without a regeneration.

## Resolved
* Rounding: `tnPARAM = RU{tPARAM / tCK}` (Table 43 notes 32/33, Figure 15 note 2): exact integer arithmetic on the tCK in ps supplied by the user.
* Which AC column applies when a fast bin runs slower: any clock between the bin's smallest specified tCK and the 8000 ps maximum is accepted with the column of the *bin* (Table 41 note 4: a slower clock is a lower functional frequency). *defined here.*
* tCK / tCH / tCL: DDR2-400/533 list absolute values, DDR2-667/800 the (avg) values plus tJIT(per); the per-edge checks bound the period to tCK + tJIT(per) and the pulses to the printed fractions of tCK. *defined here.*
* Setup / hold at the pins: tIS / tIH / tDS / tDH use the base value (reference slew rate); the derating tables 44-48 and tVAC are not modelled. *defined here.*
* Optional CL cells (2, 3, 6 where the table prints "Optional") are accepted at a tCK of at least the bin's smallest specified tCK. *defined here.*
* WL = RL - 1, RL = AL + CL (Tables 42/43 "WL"); read-to-write turnaround 4 clocks at BL4 and 6 at BL8 (§3.6.3); write-to-read CL - 1 + BL/2 + tWTR (§3.6.4).
* tRPA for an 8-bank device is tRP + 1 tCK (Table 41 note 1); a 4-bank device (256 / 512 Mb) has tRPA = tRP.

## UNRESOLVED (consolidated; full detail in each file's `unresolved` list)
timing.toml: rotated Table 42/43 pages cited by range; DDR2-667/800 tDS / tDH have one row for both strobe forms; tXARDS' "6 - AL" family; the two tCKE interpretations (CKE-low entry commands vs the 3-clock rule) follow Table 14 note 11; the output derating notes (40-45) are not modelled.
speed_bins.toml: Table 41 is column-shattered by the text extraction; values cross-checked against the printed bin names; Optional cells without a numeric tCK.
mode_registers.toml: no defined register power-up values; EMR(3) is entirely RFU; the A12 PD bit selects the active-power-down exit time for every following power down.
features (see features.md): Table 14 note 10 (no power down during a precharge) vs §3.11 (CKE may go low while a precharge is in progress): the model follows §3.11 and rejects only MRS / read / write bursts; the ODT mode switch around power down (§3.4.5 Figures 27, 28) is modelled by tANPD / tAXPD.
