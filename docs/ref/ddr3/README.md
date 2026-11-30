<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-3F for internal use; the specification itself is not reproduced. -->
# DDR3 (JESD79-3F) machine-readable references

Source: JEDEC JESD79-3F, July 2012 (the PDF metadata title still reads "JESD79-3D front matter"; the cover and every page header say JESD79-3F, "Revision of JESD79-3E, July 2010"). Licensed; neither the PDF nor its
full text is in this repo (text extraction kept at /mnt/ssd/carc-models-specs/ddr3/). Extracted for a from-scratch DDR3 device model; the structure mirrors docs/ref/ddr4.

## Citation convention
`JESD79-3F §x.y Table n (p.N)`. N is the printed page number (the "Page N" line at the top of the page); PDF page index = printed page + 14. Tables 68/69 are rotated pages, cited by page range.
Values marked "derived" were computed from stated formulas. Timing waveforms are not transcribed; only stated labels, formulas and notes.

## Files
| File | Covers | Generator |
|---|---|---|
| timing.toml | §13 Tables 68/69 (every AC parameter per speed bin DDR3-800 .. 2133), §12.2 Table 61 (tRFC per density, tREFI), §3.3 initialization waits, §5 ODT parameters, §13.5/13.6 base values (tIS/tIH/tDS/tDH per threshold) | tools/ddr3/gen_timing.py |
| speed_bins.toml | §12.3 Tables 62-67: 21 speed bins, 628 (bin, CL, CWL) tCK(avg) cells, notes | tools/ddr3/gen_speedbins.py |
| derating.toml | §13.5/13.6 Tables 71-74, 77-80 (slew-rate derating of tIS/tIH/tDS/tDH), Tables 75/81 (tVAC) | tools/ddr3/gen_derating.py |
| commands.md / commands.toml | §4.1 Table 6 (27 rows), §4.2 Table 7 (CKE truth table) | hand |
| mode_registers.md / .toml | §3.4 MR0-MR3 fields and codes, MPR pattern | hand |
| features.md | §3-§5 rules: latencies, bursts, init, DLL on/off, write leveling, MPR, refresh, self refresh, power-down, ODT incl. dynamic and asynchronous, ZQ | hand |
| pinout.md | §2 pins x4 / x8 / x16 and addressing | hand |

Electrical chapters (6-11), IDD (§12) and capacitance are not extracted; tVAC is recorded only. The generated `crates/ddr3/src/generated.rs` is compiled from the TOML files by `tools/ddr3/gen_tables.py`.

## Resolved
- Rounding (§13.3 Specific Note e, p.179): `tnPARAM = RU{tPARAM / tCK(avg)}`, a plain round-up. DDR4's correction factor does not exist in DDR3; the model uses exact integer arithmetic on the tCK(avg) in ps supplied by the user.
- Which AC column applies when a fast bin runs slower: speed-bin notes 6-10 (p.165) say any bin supports functional operation at lower frequencies, and note 12 says DDR3-800 AC timing applies below 800 MT/s. The model therefore keeps the column of the *bin* given
  at configuration (`DDR3-1600K` -> the DDR3-1600 column) and accepts any tCK(avg) band the bin's CL/CWL cells allow; running a bin below its own rate is expressed by choosing the slower bin. 13.6.1 (p.190) shows the same rule for
  tDS/tDH (a 2133 device at 1600 MT/s meets the 1600 data setup/hold). *defined here for the model's column choice.*
- Setup/hold at the pins: tIS(base)/tIH(base) and tDS(base)/tDH(base) are the values at the reference slew rate (1 V/ns, or 2 V/ns for 1866/2133 data); an ideal digital step has no slew, so the checker uses the base value of the grade's primary AC threshold
  (AC175 / AC135 for tIS and AC175 for tDS up to 1066, AC150 up to 1600, AC135 for 1866/2133) and, for the data eye, a DQ/DQS slew pair with the Table 77-80 derating (`crates/ddr3/src/eye.rs`, *defined here*).
- tCK(avg) 1.07 ns and 0.938 ns print rounded; the model accepts a tCK in ps inside the printed band (1070 / 938 ps are in the bands of the 1866 / 2133 CL rows).
- ODT/PD latencies: tANPD = WL - 1 (§5.4.2 p.100), ODTLon/ODTLoff = WL - 2 (§5.2, Table 16), ODTLcnw = WL - 2, ODTLcwn4 = 4 + ODTLoff, ODTLcwn8 = 6 + ODTLoff.
- MPR page layout: DDR3 has a single predefined pattern (location 0); locations 1-3 are RFU and read X (Table 13).

## UNRESOLVED (consolidated; full detail in each file's `unresolved` list)
timing.toml: rotated Table 68/69 pages cited by range; tCK(abs) as expression; tDH(base) 1866/2133 `-` in Table 69 vs 70/55 in Table 76; tIS AC135 only in Table 70; Table 73 title says AC135 but banner AC125; tWRPDEN printed twice; tRFC has no per-grade variation; output-timing derating "t.b.d." (note 12).
speed_bins.toml: the 1866L 'Supported CL Settings' list prints (7),(9),(11) as both plain and parenthesised; 1333H and 1600K lists as printed; CL codes 15/16 'Reserved for' with no speed bin; 2133 tAA multiples of 0.935 vs printed tCK min 0.938; no DLL-off CL/CWL table.
derating.toml: Table 79 row/column labels (DQS vs DQ) misprint; tVAC recorded, not checkable.
commands/mode_registers: MR2 note *1 lists A5 as RFU although A5:A3 is CWL; no defined MR power-up values; Table 7 layout wraps.
features (see features.md): x4 ballout prints a DM ball while Table 1 lists TDQS for x8 only; the first-ZQCL-after-reset rule is stated as "all other ZQCL ... tZQoper" (p.107); the extent of a "tCKE-intensive" Case 2 is a single REF (Figure 74); Figure 86 vs Table 19 on the end of the ODT transition after a REF.
