<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-2F for internal use; the specification itself is not reproduced. -->

# LPDDR2 (JESD209-2F) machine-readable references

Source: JEDEC JESD209-2F, "Low Power Double Data Rate 2 (LPDDR2)", June 2013 (revision of JESD209-2E, April 2011). Licensed, owner-supplied, kept outside git
(`/root/hw-specs/jedec/lpddr/JESD209-2F.pdf`; text layer extracted to `/mnt/ssd/carc-models-specs/lpddr2/`). Neither is in this repo. Written from the
specification; no vendor model is used.

## Citation convention
`JESD209-2F <clause> (Table n) (p.N)`, N = the printed page number (PDF page index = printed page + 6). The text layer loses the micro glyph (200 us
prints "200 s") and flattens merged table cells, so every table of Table 15 / 101 / 102 / 103 was re-read from the rendered page, not from the text layer.

## Files
| File | Covers |
|---|---|
| `timing.toml` | GENERATED (`tools/lpddr2/gen_timing.py`) from Table 15 (init), Tables 101/102 (refresh per density), Table 103 (AC timing: clock, read, write, CKE/CA, boot, MR, ZQ, SDRAM core, NVM core, temperature de-rating): one `[[param]]` per (name, speed bin), plus 18 `[[refresh]]` rows. Cells: `ps`, `nck` + `ps` (= max(nCK, ps)), `nck`, `tck_ppm`, `expr` |
| `commands.md` / `.toml` | Table 60 command encoding (10-bit DDR CA bus), NOP, CKE entry / exit, per-command rules |
| `mode_registers.md` / `.toml` | MR0..MR63 as defined (3.5), defaults, MR4 temperature / TUF, MR10 ZQ codes, PASR MR16/17, NVM MR20/21/24-29, DQ calibration |
| `features.md` | the rules of the model (init, bank sequencing, bursts, MRR/MRW, refresh, self refresh, power down, DPD, ZQ, clock, NVM overlay window) with citations; S2 / S4 / NVM deltas |
| `pinout.md` | pins and addressing (SDRAM Table 3, NVM Tables 4-14) |
| `mutation-report.md` | result of the timing-checker mutation run (Phase 4) |

## Rounding (12.2.1)
`tnPARAM = RU{tPARAM / tCK(avg)}`: `nCK = max(printed min nCK, ceil(ps / tCK))`. JESD209-2 has no 1 % tolerance rule (unlike JESD79-4 13.5).
Core timings are NOT jitter-de-rated by the model (12.2.1 gives equations for an operating point outside the allowed jitter; inside it the
characterised value is the RU form above).

## Speed bins
Table 103 columns LPDDR2-1066, 933, 800, 667, 533, 466, 400, 333, 266, 200; tCK(avg)min 1.875 2.15 2.5 3 3.75 4.3 5 6 7.5 10 ns. SDRAM: 1066 933 800 667 533 400 333;
466 / 266 / 200 are NVM only (note 5). SDRAM core timings have Fast / Typ / Slow columns (tRCD, tRP): `Config::speed`.
RL/WL: SDRAM 8/4 7/4 6/3 5/2 4/2 3/1 3/1 (1066..333); NVM 8/4 7/4 6/3 5/2 4/2 4/2 3/1 3/1 3/1 3/1.

## UNRESOLVED / spec silence (all handled as stated)
* Table 103 SDRAM tWTR: 7.5 ns for 1066-533, 10 ns for 400/333; NVM tWTR: 7.5 ns for 1066-533, 10 ns for 466-200 (merged cells; read from the rendered page).
* Table 103 SDRAM tFAW: 50 ns for 1066-400, 60 ns for 333.
* Table 103 NVM tRC / tRAS print "5 nCK, tRCDMIN" (a minimum equal to the tRCD range): used as printed; tRRD(NVM) is "<= tRCD" (note 7): the model uses tRCD (defined here).
* NVM vendor-specific: tRCD value (MR21), tINIT5, tDNV, overlay revision / size, program buffer offset / size, block size, embedded operation durations, program semantics on non-erased cells: configuration (`Options`), all marked "defined here" in `features.md`.
* MR4 temperature thresholds are not specified (codes only): defined here (`mode_registers.md`).
* The spec says the min-tCK column "applies only when tCK is greater than 6 ns" (note 12): the clock floor can only bind at large tCK, so `max(nCK, ns)` is the same statement.
* Read postamble / preamble and tDQSCK are output side quantities (Table 103 notes 15-17): produced by the model, never checked.
