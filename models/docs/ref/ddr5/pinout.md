<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-5 for internal use; the specification itself is not reproduced. -->

# DDR5 pinout and addressing (JESD79-5 2020 Jul, 2.x Tables 1-8, pp.2-9)

Citation: `JESD79-5 (2020 Jul) 2.5 Table 3 (p.5)` for pin functions, Tables 4-8 for addressing.

## Pins (one DDR5 channel; a DIMM has two such channels)

| Pin | x4 | x8 | x16 | Notes |
|---|---|---|---|---|
| CK_t, CK_c | 1 | 1 | 1 | CA/CS_n sampled at the CK_t rising / CK_c falling crossing; commands are SDR on CA (2-cycle commands use two consecutive CK edges) |
| CS_n | 1 | 1 | 1 | part of the command code; HIGH = DES; also used for power-down / SRX |
| CA[13:0] | 14 | 14 | 14 | CA13 only used for some densities (note 20: decoded L otherwise); MIR swaps CA2/3, 4/5...; CAI inverts all CA |
| RESET_n | 1 | 1 | 1 | CMOS, active low, asynchronous |
| DQ | 4 | 8 | 16 (DQL0-7, DQU0-7) | DDR on DQS |
| DQS_t/DQS_c | 1 pair | 1 pair | 2 pairs (DQSL, DQSU) | differential only (no single ended) |
| DM_n | no | DM_n (MR5 OP[5]=1) | DML_n, DMU_n | shares the ball with TDQS_t on x8 |
| TDQS_t/TDQS_c | no | x8 only (MR5 OP[4]) | no | termination only |
| ALERT_n | 1 | 1 | 1 | CRC error (low pulse 12..20 nCK, tCRC_ALERT 3..13 ns); input in connectivity test |
| TEN | 1 | 1 | 1 | connectivity test enable |
| MIR, CAI, CA_ODT | 1 | 1 | 1 | straps: mirror, CA invert, CA ODT group A (VSS) / B (VDDQ) |
| LBDQ, LBDQS | 1 | 1 | 1 | loopback (MR53); not modelled beyond pin presence |
| ZQ | 1 | 1 | 1 | 240 ohm to VSSQ |

JEDEC pin names for the SV shell: `CK_t CK_c CS_n CA[13:0] RESET_n DQ[w-1:0] DQS_t DQS_c DM_n ALERT_n TEN MIR CAI CA_ODT` with x16 using
`DQSL_t DQSL_c DQSU_t DQSU_c DML_n DMU_n`.

## Addressing (Tables 4-8)

| Density | Config | BG | banks/BG | banks | Rows | Columns | Page |
|---|---|---|---|---|---|---|---|
| 8 Gb | 2 Gb x4 / 1 Gb x8 | 8 | 2 | 16 | R0-R15 | C0-C10 (x4) / C0-C9 (x8) | 1 KB |
| 8 Gb | 512 Mb x16 | 4 | 2 | 8 | R0-R15 | C0-C9 | 2 KB |
| 16 Gb | 4 Gb x4 / 2 Gb x8 | 8 | 4 | 32 | R0-R15 | C0-C10 / C0-C9 | 1 KB |
| 16 Gb | 1 Gb x16 | 4 | 4 | 16 | R0-R15 | C0-C9 | 2 KB |
| 24 Gb | 6 Gb x4 / 3 Gb x8 | 8 | 4 | 32 | R0-R16 | C0-C10 / C0-C9 | 1 KB |
| 24 Gb | 1.5 Gb x16 | 4 | 4 | 16 | R0-R16 | C0-C9 | 2 KB |
| 32 Gb | 8 Gb x4 / 4 Gb x8 | 8 | 4 | 32 | R0-R16 | C0-C10 / C0-C9 | 1 KB |
| 32 Gb | 2 Gb x16 | 4 | 4 | 16 | R0-R16 | C0-C9 | 2 KB |
| 64 Gb | 16 Gb x4 / 8 Gb x8 | 8 | 4 | 32 | R0-R17 | C0-C10 / C0-C9 | 1 KB |
| 64 Gb | 4 Gb x16 | 4 | 4 | 16 | R0-R17 | C0-C9 | 2 KB |

(the column is the per-device-width figure in the density's own table; "Gb" in the Config column is the per-component capacity as printed.)
Row bits R0-R3 are on CA2-CA5 of the ACT first cycle, R4-R17 on CA0-CA13 of the second; BA0/1 on CA6/7, BG0-2 on CA8-CA10. Columns are
C3..C10 on CA1..CA8 of the WR/WRA/WRP second cycle and C2..C10 on CA0..CA8 of the RD/RDA second cycle (C0, C1 are not on the bus).
Page size selects the AC rows: 1 KB (x4/x8) uses tFAW_1K / tRRD_S(1K) / tRRD_L(1K), 2 KB (x16) uses the `_2K` rows.

## Derived / UNRESOLVED
- The derivation "page size -> AC row" follows the row labels of Tables 520-523 plus the Page size line of Tables 4-8.
- 3DS CID/DDPID pins are decoded as L (monolithic); stacking is not modelled.
- Ballout (Tables 1-2) is not transcribed: the model has no package.
