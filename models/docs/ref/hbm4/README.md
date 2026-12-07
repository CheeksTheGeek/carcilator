<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD270-4A / JESD330-4 for internal use; the specifications themselves are not reproduced. -->
# HBM4 (JESD270-4A) and SPHBM4 (JESD330-4) machine-readable references

Source: JEDEC JESD270-4A "High Bandwidth Memory (HBM4) DRAM", November 2025 (revision of JESD270-4, April 2025), 286 pages; the owner's second copy
`JEDECJESD270-4A-2025.pdf` is the same standard (different PDF bytes, same text). SPHBM4: JESD330-4 and Addendum No. 1 (bump map, xlsx; physical bump positions only).
Neither the PDFs nor their full text are in this repo (extracted outside git to /mnt/ssd/carc-models-specs/hbm4/).

## Citation convention
`JESD270-4A §x.y Table n (p.N)`. N is the printed page number (the "Page N" line in the text extraction is the header of the page that follows).

## Files
| File | Covers |
|---|---|
| timing.toml | GENERATED (tools/hbm4/gen_timing.py): §10 Table 107 per data rate (4.8, 5.2, 5.6, 6.0, 6.4, 6.8, 7.2, 7.6, 8.0 Gbps) and Table 108 (single-valued rows, formulas, vendor "-" rows), Table 7 initialization times; `[[profile]]` rows = values DEFINED HERE for the vendor-specific rows |
| commands.toml | §6.3.1 Tables 33-35: row and column truth tables, PRE pairing |
| mode_registers.md | §5 Tables 9-30: MR0..MR19 |
| features.md | §3-§6: every mechanism and its rule family |
| pinout.md | §3, §11.1: channel and pseudo-channel interface organization, addressing, bank groups |
| sphbm4.md | JESD330-4 differences |
| mutation-report.md | mutation testing of the checker: 234 mutants, 180 killed, 54 equivalent (each explained), 0 unexplained; raw rows in mutation-results/ |
| e2e-results.txt | the E2E-HBM4 gate (`tools/hbm4/run_all.sh`): 9 data rates, 16-high / 4-high stacks, parity + DBIac + metadata, SPHBM4, 26 one-step negative runs, bogus NEG id |

## What the standard leaves to the vendor
Table 108 prints `-` (vendor datasheet) for tRC, tRCDRD, tRCDWR, tRRDL, tRRDS, tFAW, tRTP, tRP, tWR, tWTRL, tWTRS, tCCDR, tMOD, tMRD, tXSMRSF,
tRAASRF, tDRFM2PRE (min), tWDQS2PD, tVREFD, tFVREFD, tPARAC, tPARDQ and RAA. Unlike DDR4 there is no JEDEC speed-bin table giving them. The model needs numbers,
so each is a **defined-here** value of the profile `ref` (timing.toml `[[profile]]`, docs/design/hbm4.md HD5): a user may select the profile or override every one
(`Options::vendor`), and every rule that uses one reports `vendor` in its citation. The values are conservative mid-range numbers and are not spec text.

## Resolved
- PDE / PDX encodings: Table 33 lists R0..R3 = L,H,L,H for PDE; §4.1 step 4 writes the same state MSB first as R[3:0] = H,L,H,L. Not a conflict.
- CA parity enable: §6.3.3.3 prints "CA parity is enabled in MR0 OP5" while Table 10 gives CAPAR = OP6 and WPAR = OP5. The model uses Table 10 (OP6 = CAPAR).
- The WDQS strobe is the timing source for reads (§6.3.3.2): the model requires the controller to drive WDQS around a read as well as a write (rules tWPRE2/tWPST2).
- Row-address width: Table 4 gives RA[13:0] with RA[13:12] = 11 invalid; the ACT truth table carries a fifteenth row-address pin label RA14 on R8 of the falling phase. The model treats RA14 as a driven-valid, ignored bit.

- tWDQS(min): the printed value is the half period of the bin's tCK(min) rounded up to 3 decimals (0.385 ns at 5.2 Gbps, the half of 0.7692 ns; 0.295 ns at 6.8 Gbps, half of 0.5882 ns), so the bin's own nominal clock would violate it. The model uses `min(printed, nominal tCK / 2)` (`tests/kat.rs` pins the difference at <= 1 ps).
- tRAS(max) is reported at the PRECHARGE as well as by the lazy scan (a PRE on the falling edge right after the limit is otherwise never seen).
- tXSMRSF (MRS after a self-refresh exit with a frequency change, vendor) is always below tXS, which also gates that MRS: it cannot be the binding limit (`tests/kat.rs`).

## UNRESOLVED (spec silence or internal conflicts; the model's choice stated)
1. **Strobe pulse counts.** Table 108 prints tWPRE1 = 4, tWPRE2 = 16, tWPST1 = 2, tWPST2 = 4, tRPRE = 2, tRPST = 2/4 tWDQS. §6.3.3.2/§6.3.3.3 text says "fixed two-pulse preamble and postamble" for write and read data strobes and "four-pulse preamble" for the read WDQS, and places the first WDQS edge (WL - 1) / (RL - 2) tCK before the data. The model takes the Table 108 numbers as MINIMA of continuous WDQS toggling before the first and after the last data UI (rules tWPRE1, tWPRE2, tWPST1, tWPST2) and leaves the start time free.
2. **tCCDR** range: Table 108 note 17 says tCCDR(min) is vendor specific "in a range of tCCDS + 1 to 2 nCK" which is an empty range for tCCDS = 2 at the printed minimum; profile value 3 nCK (defined here).
3. **RA14**: see Resolved; the density tables define 14 row bits.
4. **tREFIpb** is printed for 8-, 12- and 16-High only (/32, /48, /64); the 4-High 16-bank value tREFI/16 follows the formula tREFIpb = tREFI / N (§6.3.2.5.2).
5. **Table 38** has a duplicated REFab row ("REFab to REFab" appears twice) and a typo "RFMFab"; the model implements each pair once (REFab/RFMab -> anything: tRFCab; REFpb/RFMpb -> REFab/RFMab/REFpb(any)/RFMpb(any): tRFCpb after the last of a set, tRREFD between different banks).
6. **tPD / tCKSR minima**: tCPDED + 6 x tCK; no maximum for self refresh.
7. **ECC**: symbol size, H-matrix, number of codewords, ERRTH are implementation specific (§6.9.2); defined here (HD7).
8. **WDQS2DQ_I sampling point**: Table 107 gives tWDQS2DQ_I 100..650 ps ("PVT included") and tDIVW 0.30 UI but no nominal; the sampling point inside the range is chosen per device (`Options::wdqs2dq_i_ps`, default 375 ps = middle, defined here).
9. **tRTW** is "not a DRAM device limit but determined by the system bus turnaround" (note 18); the model checks the note 18 expression as the rule `tRTW` (a bus-contention rule), and a violation is reported as a system rule.
10. **Optional features**: MR7 OP6 (programmable tRPST), MR8 OP1 (RxOffC), MR8 OP5:4 (ARFM levels), MR10 (RDQS DCA), MR14/MR18 (per-PC VREFD), MR16-19: advertised through DEVICE_ID bits; the model enables each by `Options` and treats an MRS that selects an unadvertised option as `MR(reserved)`.
11. **Loopback** (§6.8): the DWORD modes (MR7), the AWORD modes and the IEEE 1500 instructions DWORD_MISR / AWORD_MISR / AWORD_MISR_CONFIG / READ_LFSR_COMPARE_STICKY are modelled (ieee1500.md; MISR_MASK has no definition in the standard). The port itself, lane repair, boundary scan (§13.8), WOSC, self repair, hard / soft repair, CHANNEL_ID / _DISABLE / _TEMPERATURE, ECS_ERROR_LOG and HS_REP_CAP are modelled (ieee1500.md). Electrical chapters are out of model too.
12. **SPHBM4**: this crate models the HBI channel only; the external quad-channel interface (WCK/RCK, RS(11,9) FEC CA bus, 18 lanes per channel) is modelled by `crates/sphbm4` (docs/ref/sphbm4/, docs/design/sphbm4.md); see sphbm4.md here for the HBI variant.
13. Table 107 note numbering skips 44 and Table 108 notes 30 and 31 are not printed.
