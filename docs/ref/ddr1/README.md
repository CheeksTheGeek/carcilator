<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79F for internal use; the specification itself is not reproduced. -->
# DDR SDRAM (JESD79F) machine-readable references

Source: JEDEC JESD79F (DDR SDRAM specification, 2008; licensed; neither the PDF nor its full text is in this repo, text extraction kept at /mnt/ssd/carc-models-specs/ddr1/). Extracted for a from-scratch DDR1 device model; the structure mirrors docs/ref/ddr3.

## Citation convention
`JESD79F <table or figure> (p.<N>)`. N is the printed page number (the "Page N" line). JESD79F has no numbered clauses: functional rules cite the heading ("Functional Description, Initialization", "Reads", "Writes", "Power-Down") or the table.

## Files
| File | Covers | Generator |
|---|---|---|
| timing.toml | Table 11 Parts A / B (AC timing per grade DDR200 .. DDR400), Table 12 variations, tRFC / tXSNR / tREFI per density, the initialization wait, tDLLK, tXP | tools/ddr1/gen_ref.py |
| speed_bins.toml | Tables 11 / 12: 8 speed sorts (DDR200, 200B, 266A, 266B, 333B, 400A, 400B, 400C), tRCD / tRP / tRC / tRAS / tRAS max / tRRD / tWR, the tCK matrix per CL (29 cells) | tools/ddr1/gen_ref.py |
| commands.toml | Table 1 (19 rows incl. BURST TERMINATE), Table 2 (CKE truth table) | tools/ddr1/gen_ref.py |
| mode_registers.toml | Figures 4 / 6: MR and EMR fields and codes | tools/ddr1/gen_ref.py |
| features.md | Functional Description rules | hand |
| pinout.md | pins and addressing (Table 1b) | hand |

The generated `crates/ddr1/src/generated.rs` is compiled from the TOML files by `tools/ddr1/gen_tables.py`; the crate test `generated_tables_match_toml` fails when a TOML changes without a regeneration.

## Resolved
* Rounding: `tnPARAM = RU{tPARAM / tCK}` with exact integer arithmetic on the tCK in ps supplied by the user. tDAL = (tWR / tCK) + (tRP / tCK) each rounded up (note 27; the table prints '----').
* tDQSS is measured from the WRITE command edge (0.75 .. 1.25 tCK; DDR400 0.72 .. 1.25): WL = 1 clock. tWPRES = 0: DQS low at the command edge.
* A command truncating a read burst X clocks after the READ (a READ, a BURST TERMINATE, a PRECHARGE to the bank) leaves X data pairs; the same for a WRITE X clocks after a WRITE.
* Which AC column applies when a sort runs slower: any clock between the sort's smallest specified tCK and its largest maximum is accepted with the column of the sort. *defined here.*
* Optional CL = 3 (DDR200 - DDR333) is accepted in the band of the sort's CL = 2.5 cell. CL = 1.5 (optional) is not catalogued. *defined here.*
* Setup / hold at the pins: tIS / tIH use the fast-slew base value, tDS / tDH the base value; the derating Tables 13-19 are not modelled. *defined here.*

## UNRESOLVED (consolidated; full detail in each file's `unresolved` list)
timing.toml: tREFI prints 'ms' for microseconds; tRAP "tRCD or tRASmin" resolved as tRCD for the column command with the internal precharge not before tRAS; tWPRE max(0.25 tCK, 1.5 ns) at DDR400; tXP / tCKE are not Table 11 rows (tXP = 1 clock from the Power-Down text, no tCKE rule).
speed_bins.toml: the DDR266A / B and DDR200B sorts are defined by Table 12 only; DDR200 CL = 2 and 2.5 both 10 ns.
mode_registers.toml: no defined register power-up values; A8 A7 = 01 (vendor specific) is rejected as reserved.
features: a write burst truncated by a PRECHARGE or READ (the remainder DM-masked, Figures 25-30) is reported as a tWR / tWTR violation; QFC# and the weak driver option are recorded only.
