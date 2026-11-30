<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-4E for internal use; the specification itself is not reproduced. -->

# LPDDR4 pins, channels and addressing (JESD209-4E §2, §3.1)

Citation convention: `JESD209-4E §x Table n (p.N)`, N = printed page (PDF page = printed + 20).

## Die and channels (§2.1 Figures 1-3, §2.6 Tables 1-2 (p.26-27))
* A dual channel die has two independent channels (A and B). Each channel is x16 (or byte mode, x8 per channel with two byte devices sharing a package,
  Figure 3) with its own CK_t/CK_c, CKE, CS, CA[5:0], DQ[15:0], DQS[1:0]_t/_c, DMI[1:0], ODT_CA. RESET_n is common to all channels of the die (one pad
  per die) and ZQ is one pad per die (§2.6, §2.5).  A single channel die has the pins of one channel.
* Model: one die = two channel instances sharing RESET_n and the ZQ calibration engine (§4.38.2: the ZQCal sequences of the channels must not overlap;
  MR3 note 4: PU-CAL equal on both channels before ZQCal Start).
* Refresh, mode registers, banks, self refresh and power-down are per channel (Table 118 note 1, Table 52 note, Table 55 note 2).

## Pins per channel (Table 1 (p.26))
| pin | dir | meaning |
|---|---|---|
| CK_t, CK_c | in | differential clock; CA and CS are sampled on the CK_t rising edge |
| CKE | in | clock enable (power-down, self refresh, training entry) |
| CS | in | chip select; HIGH only in the first cycle of a command |
| CA[5:0] | in | command/address, single data rate (Table 175) |
| ODT_CA | in | CA ODT control (pad; with MR11 OP[6:4], MR22) |
| DQ[15:0] | io | data; byte lanes DQ[7:0] / DQ[15:8] |
| DQS[1:0]_t, DQS[1:0]_c | io | per-byte differential data strobe |
| DMI[1:0] | io | data mask / data bus inversion per byte lane (MR3, MR13) |
| RESET_n | in | die-wide reset |
| ZQ | ref | calibration reference, 240 ohm to VDDQ, one per die |

## Addressing (Tables 3-6 (p.29-35))
Per x16 channel: 8 banks (BA0-BA2), 2048 B page, column addresses C0-C9 with C0/C1 not transmitted (a read starts on a 64-bit boundary, a write on a
256-bit (BL16) or 512-bit (BL32) boundary: Tables 18/19), 64 fetch boundaries of 32 B. Rows per channel density: 1 Gb 8192 (R0-R12), 2 Gb 16384 (R0-R13), 3 Gb 24576,
4 Gb 32768 (R0-R14), 6 Gb 49152, 8 Gb 65536 (R0-R15), 12 Gb 98304, 16 Gb 131072 (R0-R16). For 3/6/12 Gb the MSB-1 row bit must be LOW when the MSB is HIGH
(note 3). R17/R18 are driven HIGH in ACT-2 when unused (note 5). Byte mode (Table 5/6): the page is 1 KB per byte channel, one more row bit.
Row bits on the CA bus: ACT-1 carries R12-R15 (cycle 1) and BA, R16, R10, R11 (cycle 2); ACT-2 carries R17, R18, R6-R9 and R0-R5.
Density code of MR8: Table 33.

## UNRESOLVED
* The byte mode ballouts (§2.3) and package pad order (§2.2) are not enumerated: only the logical pins are modelled.
* Row/column counts for byte mode are derived from Table 5/6 and not re-derived here.
