<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-4C for internal use; the specification itself is not reproduced. -->

# DDR4 (JESD79-4C) machine-readable references

Source: JEDEC JESD79-4C (licensed; neither the PDF nor its full text is in this repo). Extracted for a from-scratch DDR4 device model.

## Citation convention
`JESD79-4C §x.y Table n (p.N)`. N is the printed page number. In the text extraction the "Page N" line is the header of the page that follows; PDF page index = printed page + 8. Values marked "derived" were computed from stated formulas (e.g. tREFI/2, row/column counts) and are labelled as such in the files. Timing waveforms are not transcribed; only the stated labels, formulas and notes.

## Files
| File | Covers |
|---|---|
| timing.toml | §13.4 Tables 169/170 (all speed grades 1600-3200): 1117 `[[param]]` rows (one per name/grade/width/page-size variant), 52 notes, tRFC1/2/4 per density, tREFI per mode/temperature, §13.5 rounding rules (correction 0.025, integer form), §13.3 clock definitions |
| speed_bins.toml | §10 Tables 144-150: 24 speed bins, 372 per-CL rows (tCK range, CWL set, DBI CL), 13 CWL rules, 17 notes |
| commands.md / commands.toml | §4.1 Table 35 (27 rows, 26 distinct commands, 12 notes), §4.2 CKE truth table (11 rows, 18 notes) |
| mode_registers.md / .toml | §3.4 access rules, §3.5 MR0-MR6 (78 fields incl. common BG/select rows), MR6 VrefDQ table (51 rows per range), 4 MPR pages and formats |
| state_diagram.md | §3.1 state diagram (23 states, 51 transitions), §3.3 initialization/reset sequences |
| burst.md | §4.3 Table 37 (19 rows) and §4.3.1 |
| features.md | §4.4-4.34 rules, plus summary of electrical chapters (not simulated) |
| odt.md | §5 ODT |
| pinout.md | §2 pins, addressing, DDP summary |
| function_matrix.md | §13.8 Tables 176/177 |

Electrical/analog chapters (6, 7, 8, 9, 11, 12, 13.1, 13.6, 13.7, IDD) are summarised only in features.md; the digital model does not simulate them.

## Resolved note
Write-DBI: the DRAM inverts a received byte when DBI_n is sampled low (§4.11 p.56); the zero-count threshold (>4 zeros => invert, DBI_n low) is stated for reads only, so the host side of writes is not specified there. features.md part-1 UNRESOLVED item 2 is therefore a spec silence, not an extraction gap.

## Resolved
- Staggered MPR read format (MR3 A12:A11 = 10, page 0 only): each DQ carries one whole MPR location serially over UI0-7, not one value repeated across UI0-7. A read of MPR j drives DQk with MPR((j+k) mod 4) (`JESD79-4C §4.10.5 Table 52 (p.51)`; x8/x16 repeat the 4-DQ pattern per Table 54 (p.52); back-to-back reads rotate the stream every 8 UI, Table 53 (p.51)). Bit order inside the 8 UIs follows the serial format (UI0 = bit [7] of the location). (confirmed by the DDR4 implementation, crates/ddr4)
- MPR page 2 MPR2 bit [3]: `JESD79-4C §3.5 Table 25 (p.24)` gives MR0 A12 (completing the 5-bit CL code A12 A6 A5 A4 A2); `§4.10.5 Table 56 (p.53)` prints RFU there. The model uses MR0 A12 (Table 25). (confirmed by the DDR4 implementation, crates/ddr4)
- MPR page 2 MPR3 bits [7:5] (RTT_NOM): MR1 A10:A8 (RTT_NOM field of MR1, §3.5). Both Table 25 (p.24) and Table 56 (p.53) print "A6" for the third bit, which is a misprint; the model uses MR1 A8. (confirmed by the DDR4 implementation, crates/ddr4)
- RTT_WR enable: dynamic ODT is enabled when MR2 A11:A9 != 000 (`JESD79-4C §3.5 Table 20 (p.21)`: 000 Dynamic ODT off; 001 RZQ/2; 010 RZQ/1; 011 Hi-Z; 100 RZQ/3). §5.3.1 (p.172) prints "bit A[9] or A[10] of MR2", a misprint: MR2 A11=1 with A10=A9=0 is RZQ/3 and enables RTT_WR. The model enables on MR2 A11:A9 != 000. (confirmed by the DDR4 implementation, crates/ddr4)

## UNRESOLVED (consolidated; full detail at the end of each file)
timing.toml: tCK(abs) unit prints "tCK(avg)"; tERR(16per) 1600 max 189 vs min -180 (typo?); tJIT(per)_tot note 23 vs 25; tRPST max cell "NOTE 45" (note 48 bounds it); tWLOE blank for 1600-2133; tGEAR_setup/hold blank at 2933; many blank unit cells in Table 169; tWTR_S note "e" with no matching note; notes 41/43 restrict 2tCK modes though 2933 has values; integer rounding example prints 220974 (20974 intended). tDS/tDH/tDIPW are not in §13.4.
speed_bins.toml: 1600L, 1866L, 2666V printed read-DBI CL lists disagree with rows; §10 intro table numbers (140-146) vs actual (144-150); 2933 CL=11/13 row prints only note 15; 3200 second CWL 16,20 band notes and CL 24/28 row; note 16 unreferenced; CWL=9 max printed 1.6 inclusive; the 1st/2nd CWL set labelling comes from §3.5 Table 21; no DLL-off CL/CWL rules in §10.
commands/mode_registers: MR1 select 111 labelled RCW3 vs RCW1 elsewhere; MR0 CL codes 11001-11111 unlisted; MR6 A13/A9/A8 RFU with no required value; no MR default values stated (except MR1 Rx CTLE=000); Table 44 graphic garbled; Table 36 notes 4-7 unreferenced.
state_diagram: Figure 6 transitions 43-51 (MPSM/PDA/IVREF/MRS-MPR cluster) low confidence; no Reset Procedure -> Initialization arrow; Reset->Connectivity Test arrow unlabelled; §3.3.3 text says only "steps 2 to 10".
odt: Table 113 garbled (pairing inferred); ODTH CRC adjustments not numeric; figure label conflicts (Fig 193 RODTLoff, Fig 195 DODTLoff CWL-2 vs WL-2).
pinout: no C2:C0-to-slice mapping; per-width C0-C2/TEN presence derived from ballouts; x32 ballout and support balls not enumerated; row/column counts derived.
features (part 1): MPR page 2 MPR0 bits [7],[6],[4:3] have no MR source; tWLMRD/tWLDQSEN/tWLO/tMPRR/tWR_MPR in AC tables (tWR_MPR IS in timing.toml: tMOD(min) + AL + PL, Table 170 p.241; verified by the lead); CA parity latency vs speed grade inconsistent (Table 75 vs 2933 usage); tCRC_ALERT min "-" (Table 74) vs 3 ns (AC table).
features (part 2): no 1.5 tCK postamble defined (only 0.5); CWL adjustment for 2 tCK write preamble differs between prose (+2 set 1) and figures (+1, CWL 9 disallowed); hPPR tPGM 200 ms (figs) vs 1000/2000 ms (Table 102); Fig 187 sPPR exit "A13=0" vs text "A5=0"; tWPRE2/tDQSH2PRE/tDQSS2 have no numbers; tXP_PAR only 1600-2400; minimum tCCD with write CRC, MR2 A6/A7 ASR order and RL counting with CAL need cross-checking.
