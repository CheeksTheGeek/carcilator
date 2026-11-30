<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD232A.01 for internal use; the specification itself is not reproduced. -->

# GDDR5X functional rules the model implements (JESD232A.01)

GDDR5X is written as a delta on GDDR5: the pin-level core, CRC step 2, ABI / DBI, the READ FIFO, the memory store and the checking engine are shared with `crates/gddr5` (the crate
re-uses them); every rule, citation and table below is GDDR5X's own. Status words as in docs/ref/gddr5/features.md.

| Feature | Clause | Behaviour in the model | Status |
|---|---|---|---|
| QDR and DDR operating modes (MR8 A9) | 2, 3.3 Table 1 | QDR: UI = tCK / 8, BL16, 16n prefetch; DDR: UI = tCK / 4, BL8; both bursts last 2 tCK; the EDC always runs at DDR (8 UI per burst) | modelled |
| Clocking and the QDR phases | 3.3 Figures 1-2 | in QDR the UI boundaries are WCK_t rising, quarter phase, WCK_c rising, three-quarter phase; the model samples / drives at the four phases using the `wck_q` simulation pins | modelled |
| Addressing: 16 banks, A0-A15, ten multiplexed pins, row bits per density, no CS_n | 3.4 Tables 2-3 | 4 Gb 13 / 14 row bits (x32 / x16) ... 16 Gb 15 / 16; 6 Gb and 12 Gb have 3/4 of the row range (`addr(range)`) | checked |
| Two column addresses CAL (DQ[15:0]) and CAU (DQ[31:16]) per READ / WRITE, address compatibility mode (MR8 A8) | 3.4, 3.4.1 Figures 3-5 | the array is addressed per 16-bit half; DDR mode adds A6 (first or second half of a BL16 granule), ignored in QDR; data written in QDR can be read in DDR and vice versa (tests/qdr.rs); compatibility mode uses A[5:0] as CAL and CAU and ignores A[15:12, 9, 7] (they may float) | modelled, checked |
| Bank groups: banks 0-3 / 4-7 / 8-11 / 12-15, tCCDL 3 / 4 tCK | 3.5 Tables 4-5, MR3 | | checked |
| ABI (on by default), DBI | 3.6, 3.7 | as GDDR5; the DBI_n pin special function (3.7.1) | modelled |
| EDC CRC-8: step 1 spatial + temporal decorrelation of the 144 bits (QDR), step 2 CRC-8 | 3.8 Figures 12-13 | step 1 XORs pin p UI k with pin q(p) UI 8 + (k + 6) mod 8 (q: DQ0 -> DBI, DQ1 -> DQ4, DQ2 -> DQ5, DQ3 -> DQ6, DQ4 -> DQ0, DQ5 -> DQ1, DQ6 -> DQ2, DQ7 -> DQ3, DBI -> DQ7); DDR forces the second eight bits to 0 | modelled |
| EDC pin behaviour, EDC hold pattern, EDC Hi-Z, VREFD monitor | 3.8.1 Table 7 | | modelled / recorded |
| VREFC / VREFD (internal, 0.55-0.85 VDDQ, 1/210 step), half VREF, VREF C2D | 3.9 | recorded (MR6, MR7, MR8, MR9) | recorded |
| Temperature sensor (always on), DCC | 3.10, 3.11 | readout (T + 40) / 2 on DQ[7:0] (MF = 0) / DQ[31:24] (MF = 1); DCC recorded | modelled |
| Mode registers MR0-MR9, MR11, MR15 | 4 | RL 5-36 and WR 4-50 with the MSB in MR8; MR8 adds the operating mode, address compatibility, hibernate, CK termination, EDC Hi-Z | modelled |
| Power-up (Table 12: tINIT1 200 us, tINIT2 500 us, tINIT3 100 tCK, tATS / tATH 10 ns, tRES 100 ns), vendor ID | 5 | the first command after tINIT2 must be PRECHARGE ALL; vendor ID (Tables 13-15): vendor code [3:0], revision [7:4], density [10:8], FIFO depth fixed at 6 | checked |
| Address training | 6.2 Tables 16-17 | the special READ returns CK_t-half pins on even and CK_c-half pins on odd DQ / DBI_n / EDC (ten pins per half including A14 / A15) | modelled |
| WCK2CK training (WCK01 on EDC0, WCK23 on EDC2), alignment at pins, auto sync, stop method | 6.3 | as GDDR5; in QDR mode the inversion bit is a 4 UI shift | modelled, checked |
| Read training: LDFF (16 positions in QDR: A12 + BA2-BA0), RDTR, FIFO depth 6 x 144 bits | 6.4 Tables 20, Figures 46-50 | LDFF15 (DDR: LDFF7) must be the last of all positions (`ldff_incomplete`); LDFF15 / WRTR count = RDTR count modulo 6 (`ldff_rdtr_count`, `wrtr_rdtr_count`, observed at the first READ / WRITE, defined here) | modelled, checked |
| Write training WRTR | 6.5 Table 21 | | modelled, checked |
| Commands | 7.1 Table 22 | adds WOML / WOMU (write lower / upper two bytes) with RAS_n H, CAS_n H, WE_n L; the other encodings as GDDR5 | modelled |
| DQ write preamble | 7.6.1 | ignored data cycles (pattern not specified) | recorded |
| WDM (two cycles) / WSM (three cycles) with LDM / UDM lane masks (QDR), DDR mapping Table 27 | 7.8 Tables 23-27 | | modelled |
| DQ read preamble (QDR only, 1 tCK = 8 UI), RDQS mode (DDR only) | 7.9.1, 7.9.2 | the preamble precedes every read that does not abut the previous burst; enabled in DDR mode = `preamble_ddr`; RDQS in QDR mode = `qdr_rdqs`; QDR with the PLL/DLL off = `qdr_pll` | modelled, checked |
| Refresh (REFAB), per-bank refresh, tRFCPB, refresh counter synchronisation | 7.11 Tables 29-30 | | checked |
| Self refresh, hibernate self refresh (MR8 A3, tXHP 10 ns, tXSH 500 us), PASR | 7.12 | | checked |
| Power-down (tXP), low frequency modes, clock frequency change | 7.13-7.15 | | checked |
| Boundary scan, DC / AC levels, ZQ calibration | 8, 11 | | not modelled |
