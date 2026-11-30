<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD270-4A for internal use; the specification itself is not reproduced. -->
# HBM4 mode registers (JESD270-4A §5, Tables 9-30, pp.20-33)

Twenty 8-bit registers MR0..MR19, common to both pseudo channels, written by MRS (`MA[4:0]` + `OP[7:0]`, Table 34) or by IEEE1500
`MODE_REGISTER_DUMP_SET` (Table 134, §13.5.13). No defaults are defined except where marked (D); RFU bits must be 0 (§5).
MRs must be loaded with all banks idle, tRDMRS after a READ, tWRMRS after a WRITE; tMRD between MRS, tMOD to the next non-MRS command (§6.3.3.4).
The machine-readable copy is `crates/hbm4/src/mr.rs` (the KAT `mr_kat` pins every field below).

| MR | Bits | Field | Encoding |
|---|---|---|---|
| MR0 | OP7 | TM | 0 normal (D), 1 vendor test |
| | OP6 | CAPAR | 0 off (D), 1 CA parity (§6.4.1) |
| | OP5 | WPAR | 1 write data parity (§6.4.2) |
| | OP4 | RPAR | 1 read data parity |
| | OP3 | DRFM | 0 off (D), 1 on |
| | OP2 | TCSR | 1 enabled (D) |
| | OP1 | WDBI | 1 write DBIac |
| | OP0 | RDBI | 1 read DBIac |
| MR1 | OP7:5 | PL | 000..100 = 0..4 nCK, others reserved |
| | OP4:0 | WL | 00100..10011 = 4..19 nCK, others reserved |
| MR2 | OP7:0 | RL | 00010001..01011010 = 17..90 nCK, others reserved |
| MR3 | OP7:0 | WR | 00000100..00111111 = 4..63 nCK; must be >= RU(tWR/tCK) |
| MR4 | OP7:0 | RAS | 4..63 nCK; must be >= RU(tRAS/tCK) |
| MR5 | OP7:4, OP3:0 | RFU, RTP | RTP 0010..1111 = 2..15 nCK; must be >= RU(tRTP/tCK) |
| MR6 | OP7, OP6 | DCM Flip, DCM | 0 off (D) |
| | OP5:3, OP2:0 | pull-up, pull-down driver | 000 25 ohm, 001 20, 010 16.7 (D), 011 14.3, others reserved |
| MR7 | OP7 | CATTRIP | 0 sensor (D), 1 static HIGH |
| | OP6 | RDQS postamble | 0 = 2 tWDQS (D), 1 = 4 tWDQS (optional) |
| | OP5:3 | DWORD MISR control | 000 preset, 001 LFSR (read), 010 register, 011 MISR (write), 100 LFSR compare (write) |
| | OP1, OP0 | read mux, loopback | OP0 = 1: loopback enabled (§6.8) |
| MR8 | OP7:6 | BRC | 00 BRC2, 01 BRC3, 10 BRC4, 11 RFU |
| | OP5:4 | RFML | 00 default, 01 A, 10 B, 11 C (ARFM) |
| | OP3 | WDQS2CK | WDQS-to-CK alignment training |
| | OP2 | ECSLOG | ECS error log auto reset |
| | OP1 | RxOffC | Rx offset calibration start/stop (optional) |
| | OP0 | DA lockout | channels 0 and 4 only; sticky until power-off |
| MR9 | OP7..OP0 | ECSRES, ECSCEM, ECSSRF, ECSREF, ECCVEC, ECCTM, SEVR, MD | §6.9 |
| MR10 | OP7:4, OP3:0 | RDQS DCA PC1, PC0 | 0000 = 0 steps (D), 0001..0111 = -1..-7, 1001..1111 = +1..+7, 1000 reserved (optional, READ_DCA) |
| MR11 | OP7:4, OP3:0 | WDQS DCA PC1, PC0 | same encoding |
| MR12, MR17 | | vendor specific | |
| MR13 | OP6:1 | VREFCA | 000000..111111 = 0.18..0.81 x VDDQL, 100000 = 0.50 (D) |
| MR14 | OP6:1 | VREFD PC0 (or both PCs) | same coding |
| MR15 | OP3:2, OP1:0 | DFE code PC1, PC0 | 00 off (D), 01..11 = step +1..+3 |
| MR16, MR19 | | reserved / RFU | optional (EXTENDED_MR) |
| MR18 | OP6:1 | VREFD PC1 | when PER_PC_VREFD |

MR13-MR15 and MR18 carry analog references and equalizer codes: stored and range-checked, not simulated electrically.
Mode-register legality rules the model checks (named rules `MR(reserved)`, `MR(WR)`, `MR(RAS)`, `MR(RTP)`, `MR(RL/WL)`, `MR(combination)`):
reserved codes, RL/WL inside the supported contiguous range, WR/RAS/RTP at least the rounded analog value, RFU bits zero.
