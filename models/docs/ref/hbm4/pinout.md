<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD270-4A for internal use; the specification itself is not reproduced. -->
# HBM4 channel interface organization (JESD270-4A §3, §11.1)

## Per channel (§3.1.1 Table 1, p.4; §11.1 Table 109, pp.200-201)
Each of up to 32 channels has an independent command and data interface; both pseudo channels (PC0, PC1) share the channel's row bus, column bus and CK.

| Function | Pins | Dir (device) | Notes |
|---|---|---|---|
| CK_t, CK_c | 2 | in | shared by PC0 and PC1 |
| R[9:0] | 10 | in | row command / address, DDR |
| C[7:0] | 8 | in | column command / address, DDR |
| APAR | 1 | in | CA parity, one per AWORD (covers R[9:0], C[7:0], ARFU) |
| ARFU | 1 | in | reserved, must be driven valid |
| AERR | 1 | out | CA parity error, one per AWORD |
| DQ[63:0] | 64 | in/out | DQ[31:0] = DWORD0 = PC0, DQ[63:32] = DWORD1 = PC1 |
| DBI[7:0] | 8 | in/out | DBI(k) belongs to DQ[8k+7:8k] |
| ECC[3:0] | 4 | in/out | ECC[1:0] with PC0, ECC[3:2] with PC1 (metadata, MR9 OP0) |
| SEV[3:0] | 4 | in/out (driven on reads) | SEV[1:0] PC0, SEV[3:2] PC1 (MR9 OP1) |
| DPAR[1:0] | 2 | in/out | data parity per DWORD |
| DERR[1:0] | 2 | out | data parity error per DWORD (also DCM and phase-detector result) |
| WDQS_t/c [1:0] | 4 | in | one pair per DWORD (write strobe; also the source of read data timing) |
| RDQS_t/c [1:0] | 4 | out | one pair per DWORD |
| RD[3:0], redundant address | 5 | | redundant lanes (§6.7), not modeled |
| RFU | 1 | | |
| Total per channel | 120 | | Table 1 |

Global (Table 2): RESET_n, CATTRIP (sticky, power-off clears), IEEE1500 port (WRCK, WRST_n, WSI, SelectWIR, CaptureWR, ShiftWR, UpdateWR, WSO[31:0]), DA[39:0], MRFU.
The channel shell models RESET_n and CATTRIP per channel instance as inputs / outputs; the IEEE1500 port is a backdoor API (docs/design/hbm4.md HD6).

## Addressing (§3.2 Table 4, p.7; §3.2.1 Tables 5-6)
Row RA[13:0] (RA[13:12] = 11 invalid), column CA[4:0] (BL8 fixed: 5 column bits address 32 bursts of 32 bytes = 1 KB page per PC), bank BA[3:0], stack ID SID[1:0] (acts as bank address; SID = 11 invalid; SID[0] = 1 invalid in 4-High).

| Config | Density / channel | Banks / PC | SID bits | Bank groups |
|---|---|---|---|---|
| 24 Gb die 4H/8H/12H/16H | 3 / 6 / 9 / 12 Gb | 16 / 32 / 48 / 64 | 0 / 1 / 2 / 2 | 2 / 4 / 6 / 8 |
| 32 Gb die 4H/8H/12H/16H | 4 / 8 / 12 / 16 Gb | 16 / 32 / 48 / 64 | 0 / 1 / 2 / 2 | 2 / 4 / 6 / 8 |

Bank group of bank b = b / 8 over {SID, BA[3:0]} (Table 5). Density codes (DEVICE_ID[43:40]): 24 Gb die 0000 / 0010 / 0100 / 0110, 32 Gb die 0001 / 0011 / 0101 / 0111 (4H, 8H, 12H, 16H).
Prefetch 256 bits per PC access (32 DQ x BL8) plus 16 bits of metadata over 2 ECC pins x BL8; page size 1 KB per PC (2 KB with the RA MSB selecting a half, note 3).
Timing groups per bank group: tRRDS/tRRDL, tCCDS/tCCDL, tWTRS/tWTRL (Table 6); tCCDR replaces tCCDS between reads to different SIDs.
Row, column and refresh timings are counted individually per pseudo channel (Table 3).

## Burst data mapping
One RD/WR moves BL8: UI k (k = 0..7) of DQ[31:0] / DBI[3:0] / ECC[1:0] / SEV[1:0] / DPAR for PC0, the same on the upper pins for PC1. Four UIs per tCK (the strobe runs at twice the CK frequency, DDR on the strobe), so a burst lasts BL/4 = 2 tCK.
WL/RL are counted from the rising CK edge of the command; first write data at WL x tCK + tDQSS; first valid read data at RL x tCK + tDQSS + tWDQS2DQ_O (§6.3.3.2, §6.3.3.3).
