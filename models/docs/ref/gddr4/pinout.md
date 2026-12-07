<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# GDDR4 SGRAM pins, addressing and package (3.11.5.8 R16.01 s2, s5.1, s11, s12.3)

Citations are `section (printed page)` of JEDEC Standard 21-C 3.11.5.8 Release 16.01. Only facts and short quotes; the standard is not reproduced.

## Organisation (s2, p.2; s5.1 Table 4, p.13)

x32 only (s1: "256 Mb through 1 Gb x32"). Burst length is fixed at 8 (s2.1, s4.1.1): an 8n prefetch, one access = 8 transfers = four clocks.

| Device | Banks | Row address | Column address | Auto precharge | Refresh | tREFI |
|---|---|---|---|---|---|---|
| 256 Mb, 8M x 32 | 4 (BA0-BA1) | A0-A11 | A0-A7, A9 | A8 | 4K / 32 ms | 7.8 us |
| 512 Mb, 16M x 32, option 1 (4 KB page) | 8 (BA0-BA2) | A0-A10 | A0-A7, A9, A10 | A8 | 4K / 32 ms | 7.8 us |
| 512 Mb, 16M x 32, option 2 (2 KB page) | 8 | A0-A11 | A0-A7, A9 | A8 | 8K / 32 ms | 3.9 us |
| 1 Gb, 32M x 32, option 1 (4 KB page) | 8 | A0-A11 | A0-A7, A9, A10 | A8 | 8K / 32 ms | 3.9 us |
| 1 Gb, 32M x 32, option 2 (2 KB page) | 8 | A0-A12 | A0-A7, A9 | A8 | 16K / 32 ms | 1.9 us |

(Table 4 prints five columns under the three device names; the pairing of the two 16M and two 32M columns with the 2 KB / 4 KB page options follows s5.1 "two addressing options are allowed (2 KB or 4 KB page size)" and the bit arithmetic: 4 banks x 2^12 x 2^9 x 32 = 256 Mb; 8 x 2^11 x 2^10 x 32 = 512 Mb; 8 x 2^12 x 2^9 x 32 = 512 Mb; 8 x 2^12 x 2^10 x 32 = 1 Gb; 8 x 2^13 x 2^9 x 32 = 1 Gb.)
Column bits A2-A0 are always 0: the start address is a multiple of 8 (s4.1.1); so a column address has 6 (2 KB) or 7 (4 KB) free bits above the burst.

## Address pins (s5.1 Table 3, p.13; s11.3 Table 26, p.69)

Command, bank and address are multiplexed over eight pins and two consecutive CK rising edges. Pin names are the ballout names (Table 26, MF low):

| Pin (ball) | cycle 1 | cycle 2 |
|---|---|---|
| A6/BA2 (K10) | BA2 | A6 |
| A5/BA1 (H9) | BA1 | A5 |
| A1/BA0 (H4) | BA0 | A1 |
| A2/A12 (K3) | A12 | A2 |
| A3/A11 (L4) | A11 | A3 |
| A0/A10 (K2) | A10 | A0 |
| A7/A9 (L9) | A9 | A7 |
| A4/A8 (K11) | A8 | A4 |

Cycle 1 carries the command (CS#, RAS#, CAS#, WE#), BA2:BA0 and A12:A8; cycle 2 carries A7:A0. Only a NOP may be registered in cycle 2 (s5.1).

## Signals (s11.2 Table 25, pp.68-69)

| Symbol | Dir | Function |
|---|---|---|
| CK, CK# (J11, J10) | in | differential clock; commands registered at the crossing of CK rising and CK# falling |
| CKE# (H3) | in | active low clock enable; high = power-down / self refresh; asynchronous for self-refresh exit |
| CS#, RAS#, CAS#, WE# (G9, H2, G4, H10) | in | command |
| BA0-BA2, A0-A12 | in | multiplexed address (above) |
| DM0-DM3 (E3, E10, N10, N3) | in/out | write data mask (input); read DBI flag (output) |
| DQ0-DQ31 | i/o | data, one byte per DM/WDQS/RDQS lane |
| RDQS0-3 (D3, D10, P10, P3) | out in reads | read strobe, edge aligned with read data; used as the WRITE DBI flag (input) |
| WDQS0-3 (D2, D11, P11, P2) | in | write strobe, centre aligned with write data |
| RESET (V9) | in | VDDQ CMOS reset |
| MF (A9) | in | mirror function (below); a DC level, changes only under RESET or SEN |
| ZQ (A4) | ref | external RQ for auto-calibration (RQ = 6 x driver impedance, 210-270 ohm) |
| PERR# (J3) | out | parity error (optional parity feature) |
| SEN (V4) | in | scan enable; tie low when unused |
| RFM (H11), RFU (J2) | - | RFM: RAS# of the mirrored layout (receiver disabled with MF low); RFU |
| VREF (J4, J9), VDD, VDDQ, VSS, VSSQ | supply | power; VREF = 0.7 x VDDQ |

DQ byte lanes: lane n = DQ[8n+7:8n] with DMn, WDQSn, RDQSn (s7.1 p.40; Table 25 note 26).

## Mirror function (s11.3 Table 26, p.69)

MF affects RAS#, CAS#, WE#, CS#, CKE#, A0-A12, BA0-BA2: with MF high the function of a ball is the one printed in the "High" column. Mapping (MF low ball -> MF high ball): RAS# H2 -> H11 (the RFM ball), CAS# G4 -> G9, WE# H10 -> H3, CS# G9 -> G4, CKE# H3 -> H10; A0/A10 K2 <-> K11 (A4/A8), A1/BA0 H4 <-> H9 (A5/BA1), A2/A12 K3 <-> K10 (A6/BA2), A3/A11 L4 <-> L9 (A7/A9). The model's pin ports are named by the MF-low function; with MF high the device reads the swapped ball.
"MF can only transition when either the RESET or SEN pins are asserted" (p.69).

## Ballout (Figure 50, p.66: x33 MO-207 DR-2, 136 ball, top view, MF low)

Row letters A-V (no I, O, Q, S, U), columns 1-12 (columns 5-8 empty). Data balls: DQ0-3 B2 B3 C2 C3 (DQ0 B2, DQ1 B3, DQ2 C2, DQ3 C3), DQ4 E2, DQ5 F3, DQ6 F2, DQ7 G3, DQ8 B11, DQ9 B10, DQ10 C11, DQ11 C10, DQ12 E11, DQ13 F10, DQ14 F11, DQ15 G10, DQ16 M11, DQ17 L10, DQ18 N11, DQ19 M10, DQ20 R11, DQ21 R10, DQ22 T11, DQ23 T10, DQ24 M2, DQ25 L3, DQ26 N2, DQ27 M3, DQ28 R2, DQ29 R3, DQ30 T2, DQ31 T3; strobes WDQS0 D2, RDQS0 D3, RDQS1 D10, WDQS1 D11, WDQS2 P11, RDQS2 P10, RDQS3 P3, WDQS3 P2; DM0 E3, DM1 E10, DM2 N10, DM3 N3.

## Boundary scan (s12.3, pp.74-78; optional)

Not IEEE 1149.1. With SEN high the pins are remapped: RESET = SSH (scan shift: low captures, high shifts), CS# = SCK (scan clock, rising edge), WDQS0 = SOUT, MF = SOE# (low enables SOUT), SEN = scan enable. No command is executed while SEN is high (Table 34 note 1). 61 scan bits, exit order of Table 33 (p.76): ball per bit
1 D3 (RDQS0), 2 C2, 3 C3, 4 B2, 5 B3, 6 A4 (ZQ), 7 B10, 8 B11, 9 C10, 10 C11, 11 D10, 12 D11, 13 E10, 14 F10, 15 E11, 16 G10, 17 F11, 18 H9, 19 H10, 20 H11, 21 J11, 22 J10, 23 L9, 24 K11, 25 K10, 26 M11, 27 L10, 28 N11, 29 M10, 30 N10, 31 P11, 32 P10, 33 R11, 34 R10, 35 T11, 36 T10, 37 T3, 38 T2, 39 R3, 40 R2, 41 P3, 42 P2, 43 N3, 44 M3, 45 N2, 46 L3, 47 M2, 48 K3, 49 K2, 50 L4, 51 J3 (PERR#, reads 0), 52 J2 (RFU, reads 0), 53 H2, 54 H3, 55 H4, 56 G4, 57 F2, 58 G3, 59 E2, 60 F3, 61 E3 (DM0). After bit 61 the output is 0 (Table 33 note 2). Mirror is disabled in scan mode and no pin is remapped (note 1).
The scan chain list names the signals as DQ[3:0], DQ[31:6], RDQS[3:1], WDQS[3:1], DM[3:1], CAS#, WE#, CKE#, BA[2:0], A[12:8], CK, CK#, ZQ and DM0, DQ5, DQ4, RDQS0; A[7:0] are not on the chain (multiplexed). The ball-to-signal assignment above resolves each Table 33 ball through Figure 50 (ballout) and agrees with that list.
Timing (Table 36, p.78): tSCK >= 40 ns, tSES >= 20, tSEH >= 20, tSCS >= 14, tSCH >= 14, tSDS >= 10, tSDH >= 10, tSAC <= 6, tSOH >= 1.5 ns (note: scan enable should be issued earlier than other scan commands by 6 ns).
Table 35: scan input levels VIH(DC) = VREF + 0.15 V, VIL(DC) = VREF - 0.15 V (electrical, not simulated).

## Electrical (s8, s9, s10: not simulated, recorded for completeness)

VDD = VDDQ = 1.5 V +-0.045 V (POD15), or 1.8 V +-0.09 V (POD18, optional) (Table 17); VREF = 0.7 x VDDQ (s7.1; notes 8, 12); input levels VIH(AC) = VREF + 0.200 (POD15) / 0.250 (POD18), VIL(AC) mirrored (Table 18); CK/CK# VID(AC) >= 0.400 / 0.5 V, slew > 3 V/ns (1.5 V) or 4 V/ns (1.8 V) (Table 19). POD I/O: 40 ohm driver, 60 / 120 / 240 ohm terminators (s10, Tables 22-24); driver and termination are calibrated against RQ at AUTO REFRESH (s8.1). IDD conditions (Table 20), capacitances (Table 15), thermal (Table 16) and the 1.5 / 1.8 V I-V tables (Tables 22, 23) carry no values the digital model needs.
