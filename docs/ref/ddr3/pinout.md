<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Pin list and addressing from JEDEC JESD79-3F for internal use. -->
# DDR3 pins and addressing (JESD79-3F §2, pp.3-16)

## Pins (Table 1, pp.13-14; ballouts §2.1-§2.3 pp.3-5, MO-207)
| Pin | Dir | x4 | x8 | x16 | Function |
|---|---|---|---|---|---|
| CK, CK# | in | 1 | 1 | 1 | differential clock; address/control sampled at the crossing of CK rising and CK# falling |
| CKE | in | 1 | 1 | 1 | clock enable; asynchronous for self-refresh exit |
| CS# | in | 1 | 1 | 1 | chip select, part of the command code |
| RAS#, CAS#, WE# | in | 3 | 3 | 3 | command inputs |
| ODT | in | 1 | 1 | 1 | on-die termination enable (applies to DQ, DQS, DQS#, DM; TDQS on x8 when MR1 A11 = 1) |
| BA0-BA2 | in | 3 | 3 | 3 | bank address (also MR select on MRS) |
| A0-A15 | in | A0-A15 | A0-A15 | A0-A15 | address; A10/AP auto-precharge / precharge-all, A12/BC# burst chop; rows per density see below |
| RESET# | in | 1 | 1 | 1 | active-low asynchronous reset (CMOS: 20% / 80% of VDD) |
| DQ | io | DQ0-DQ3 | DQ0-DQ7 | DQL0-DQL7, DQU0-DQU7 | data |
| DQS, DQS# | io | 1 pair | 1 pair | DQSL/DQSL#, DQSU/DQSU# | differential strobe; DQSL for DQL, DQSU for DQU (differential only, single-ended not supported) |
| DM | in | DM (x4 ballout G8) | DM / TDQS | DML, DMU | write data mask (one per 8 DQ); x8: DM or TDQS by MR1 A11 |
| TDQS, TDQS# | out | - | NU/TDQS# (F8) with DM/TDQS | - | termination data strobe; x8 only, must be disabled (MR1 A11 = 0) on x4 and x16 (Table 5 p.29) |
| ZQ | supply | 1 | 1 | 1 | 240 ohm +-1 % to ground for ZQ calibration |
| VREFCA, VREFDQ, VDD, VDDQ, VSS, VSSQ, NC | supply | | | | power and references (not modelled) |

The x4 ballout (§2.1 p.3) prints a DM ball (G8) but Table 1 and Table 5 define TDQS only for x8; the model has a `dm` pin on x4 (no TDQS). Stacked / dual-die / quad-die variants (§2.4-§2.9) add CKE1, CS1#-CS3#, ODT1, ZQ1-ZQ3 and are not modelled (single rank).

## Addressing (§2.11 Tables, pp.15-16): 8 banks always
| Density | x4 rows / cols | x8 rows / cols | x16 rows / cols | page size |
|---|---|---|---|---|
| 512 Mb | A0-A12 / A0-A9,A11 | A0-A12 / A0-A9 | A0-A11 / A0-A9 | x4, x8 1 KB; x16 2 KB |
| 1 Gb | A0-A13 / A0-A9,A11 | A0-A13 / A0-A9 | A0-A12 / A0-A9 | x4, x8 1 KB; x16 2 KB |
| 2 Gb | A0-A14 / A0-A9,A11 | A0-A14 / A0-A9 | A0-A13 / A0-A9 | x4, x8 1 KB; x16 2 KB |
| 4 Gb | A0-A15 / A0-A9,A11 | A0-A15 / A0-A9 | A0-A14 / A0-A9 | x4, x8 1 KB; x16 2 KB |
| 8 Gb | A0-A15 / A0-A9,A11,A13 | A0-A15 / A0-A9,A11 | A0-A15 / A0-A9 | 2 KB for all widths |

Page size = 2^COLBITS x ORG / 8 (note p.16). The tRRD and tFAW rows are selected by the page size (1 KB or 2 KB). A10/AP and A12/BC# are not column address bits.
The row and column counts above are the printed ones; "x4 column A11" etc. are in the printed order (column A10 is the auto-precharge pin and A12 the burst-chop pin, so the column index is built from the listed bits only).
