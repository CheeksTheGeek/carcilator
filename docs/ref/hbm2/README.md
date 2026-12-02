<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data transcribed from JEDEC JESD235D / JESD235 for internal use; the specification itself is not reproduced. -->

# HBM2 / HBM2E / HBM1 machine-readable references

Sources (licensed, kept outside git, never committed): JEDEC **JESD235D** (Feb 2021, "High Bandwidth Memory DRAM (HBM1, HBM2)"; primary: pseudo channel
mode, HBM2 and the HBM2E speed bins up to 3.6 Gbps/pin) and **JESD235** (Oct 2013; HBM1, legacy mode only) for the HBM1 differences. Text extracted
with `pdftotext -layout` into `/mnt/ssd/carc-models-specs/hbm2/` (outside the repo); numeric tables checked against page images. Only short cited facts
(numbers, formulas, names, encodings) are transcribed; no specification text is reproduced.

## Citation convention
`JESD235D §x.y Table n (p.N)`; N is the printed page number (PDF page = printed page + 8). `JESD235 ...` marks the HBM1 document.

## Files
| File | Content |
|---|---|
| `timing.toml` | generated (tools/hbm2/gen_ref.py): 110 timing parameters x 7 speed bins, each with min/max, `provenance` (`cited` / `defined-here`), source and the nCK at the bin's tCK(min) |
| `speed_bins.toml` | generated: the seven Table 67 bins (1.0, 1.6, 2.0, 2.4, 2.8, 3.2, 3.6 Gbps/pin = HBM2E from 2.8) and the defined-here RL/WL/WR/RAS/imPRE-tRP defaults |
| `rules.toml` | generated: the rule registry (id, name, group, provenance, citation, reference-controller NEG id) driving crates/hbm2, the CHK tests, the SV negative runs and the mutation targets |
| `commands.toml` | row / column / CKE truth tables, HBM2 and the HBM1 differences, pin by pin and edge by edge |
| `mode_registers.toml` | MR0-MR8, MR15 fields with encodings (HBM2 and HBM1 variants) |
| `features.md` | behavioural rules with citations, spec contradictions and every defined-here choice |
| `pinout.md` | channel signals, organisation/addressing per density, bank groups, lane-remap tables |
| `mutation-report.md` | (phase 4) mutation testing of the timing checker |

## What the specification does NOT give (important)
JESD235D Table 68 prints **no MIN value** for the row and most column timings (tRC, tRAS, tRP, tRCDRD/WR, tRRDL/S, tFAW, tRTPL/S, tWR, tWTRL/S, tXP,
tMOD, tMRD, tPARAC, tPARDQ, tCCDR value; note 2 calls the speed bins "examples") and no RL/WL/WR/RAS per bin. Only the speed-bin dependent pin timings
of Table 67, the density tables (tRFC, tRFCSB, tREFI, tRREFD), the formulas (tCCDL, tXS, tCKE, power-down entry delays, ...), Table 58 (IDD loop:
tRC 48, tRAS 33, tRP 15 ns, not AC limits) and Table 7 / Table 105 are printed. Every other value in `timing.toml` carries `provenance = "defined-here"`;
all are overridable through `Config::overrides` in crates/hbm2. A catalogue gate fails the build when a value has neither provenance.

## Rounding
Plain round-up of integer picoseconds: `nCK = ceil(t / tCK)` (§6.3.2.2.1 tFAW, Table 33 "RU", Table 68 notes 17 and 25). The DDR4 §13.5 rule (+0.974) does not
apply. Limits given as a fraction of tCK (tDQSS, tDSS, tDSH, tDQSH, tQSH, ...) become whole picoseconds: minimums round up, maximums round down, so a
positive test exactly at the limit is exact.

## HBM2E
JESD235D has no separate "HBM2E" section; the Table 67 bins above 2.4 Gbps/pin (2.8, 3.2, 3.6) are what the industry calls HBM2E. The model calls the
variant HBM2 with `Grade` 1.0G..3.6G.

## Known gaps / open points
- The 1.0 Gbps tDQSCK cell is blank in Table 67; the other bins' 0.6-3.5 ns is used.
- The Table 5 bank-group assignment text extraction is ambiguous for 8 banks (groups of two) and 16/32/48 (groups of four); pinout.md records the reading.
- Table 36 / 37 (parity) print the polarity as "even number of H + PAR L = no error"; PAR is the XOR of the covered inputs.
- The loopback (MISR) bit order tables 94/95 and the boundary-scan chain order (Table 86) are implemented (features.md, "Loopback"); the boundary-scan chain order (Table 86) as far as the model implements it.
