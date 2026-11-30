<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-2F for internal use; the specification itself is not reproduced. -->

# LPDDR2 pins and addressing (JESD209-2F 2.12-2.14)

Pad table: 2.12.1 Table 2 (printed p.14-15). Addressing: 2.13 Table 3 (SDRAM, p.15), 2.14 Tables 4-14 (NVM, p.16-21).

## Pins used by the model
| pin | dir | width | note |
|---|---|---|---|
| CK_t, CK_c | in | 1 | positive edge = CK_t rising / CK_c falling cross point |
| CKE | in | 1 | sampled at the CK rising edge |
| CS_n | in | 1 | sampled at the CK rising edge |
| CA0..CA9 | in | 10 | DDR: sampled at both CK edges |
| DQ | inout | 8 / 16 / 32 | |
| DQS_t, DQS_c | inout | 1 / 2 / 4 | per byte lane (DQS0..DQS3), edge aligned to read data, centred on write data |
| DM | in | 1 / 2 / 4 | per byte lane; masks write data when high (Table 67) |
| DM/DNV | inout | per lane | only on devices that implement Data Not Valid (MR0.DNVI) |
| VDD1, VDD2, VDDCA, VDDQ, VACC, VREF(CA), VREF(DQ), VSS*, ZQ | | | supplies / references / ZQ: not modelled as pins (ZQ connection is a config option, MR0.RZQI) |

## SDRAM addressing (Table 3)
Columns of the printed table: 64Mb, 128Mb, 256Mb, 512Mb (S2 and S4 alike), 1Gb S2, 1Gb S4, 2Gb S2, 2Gb S4, 4Gb, 6Gb, 8Gb (S2 and S4 alike).

| density / kind | banks | row bits | column bits x8 / x16 / x32 (C0 implied, counted) | tREFI (<= 85 C) |
|---|---|---|---|---|
| 64 Mb | 4 | 12 (R0-R11) | 9 / 8 / 7 | 15.6 us |
| 128 Mb | 4 | 12 | 10 / 9 / 8 | 15.6 us |
| 256 Mb | 4 | 13 | 10 / 9 / 8 | 7.8 us |
| 512 Mb | 4 | 13 | 11 / 10 / 9 | 7.8 us |
| 1 Gb S2 | 4 | 14 | 11 / 10 / 9 | 7.8 us |
| 1 Gb S4 | 8 | 13 | 11 / 10 / 9 | 7.8 us |
| 2 Gb S2 | 4 | 15 | 11 / 10 / 9 | 3.9 us |
| 2 Gb S4 | 8 | 14 | 11 / 10 / 9 | 3.9 us |
| 4 Gb | 8 | 14 | 12 / 11 / 10 | 3.9 us |
| 6 Gb | 8 | 15 (R0-R14; addresses with R13 = R14 = 1 hold no memory, note 4) | 12 / 11 / 10 | 3.9 us |
| 8 Gb | 8 | 15 | 12 / 11 / 10 | 3.9 us |

Column bits count C0..Cn (the printed range "C0-C8" is 9 bits). C0 is not transmitted on the CA bus and is implied zero (Table 3 note 1); row and column bits above the device size are don't care (note 3). Banks use BA0-BA1 (4) or BA0-BA2 (8). `Geometry::new` carries exactly these numbers (test `kat_geometry`).

## NVM addressing (Tables 4-14)
Row Buffers: 4 or 8 (MR20.OP3). The row address is split: PREACT carries a[20+] into a RAB (selected by BA; 4-RB devices ignore BA2, Table 47/49), ACT carries a[5+...] (the RDB-size dependent lower row address a19..a5 for 32 B), READ/WRITE carry the column (C1..) inside the RDB (Table 14: 32 B RDB x16 -> a4..a2). RDB sizes 32 B .. 4 KiB (MR20). All RABs reset to 0x0000 (3.4.1 step 3).
Byte lanes of the overlay window registers: Table 34.
