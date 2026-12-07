<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data transcribed from JEDEC JESD235D / JESD235 for internal use; the specification itself is not reproduced. -->

# HBM channel pinout, organisation and addressing

Sources: JESD235D §3 (Tables 1-6), §11.1 Table 70 (signals), §13.2.1 Table 82 (test port); JESD235 §3 Tables 1-3. The micro-bump
ballout (§11.2-11.4, Tables 71-79) is mechanical and out of scope: the model works at the signal level.

## Signals of one channel (Table 1, Table 70)
| Signal (per channel a..h) | Dir (device) | Width | Notes |
|---|---|---|---|
| CK_t, CK_c | in | 1 | differential; command sampling on both edges, CKE on the rising edge only; all latencies from the rising edge |
| CKE | in | 1 | single data rate |
| R[6:0] | in | 7 (HBM1 6) | row command/address; R6 (with C8) only on configurations with RA14 or SID1, else ARFU2 |
| C[8:0] | in | 9 (HBM1 8) | column command/address; C8 only with R6, else ARFU0 |
| DQ[127:0] | io | 128 | 4 DWORDs of 32 DQ; in PC mode DWORD0/1 = PC0, DWORD2/3 = PC1 |
| DBI[15:0] | io | 16 | one per byte (DBIac) |
| DM[15:0] | io | 16 | one per byte; input only with DM, bidirectional ECC check bit with ECC (MR4) |
| PAR[3:0] | io | 4 | DQ parity, one per DWORD |
| DERR[3:0] | out | 4 | DQ parity error, one per DWORD |
| AERR | out | 1 | command/address parity error (row and column buses share it) |
| WDQS_t/c[3:0] | in | 4 pairs | write strobes, one pair per DWORD |
| RDQS_t/c[3:0] | out | 4 pairs | read strobes, one pair per DWORD; driven to LOW/HIGH static levels from tINIT6 on |
| RD[7:0] | io | 8 | redundant data lanes (lane repair mode 2): one per double byte |
| RR, RC | in | 1 + 1 | redundant row / column command lanes |

Global signals (Table 2, Table 70): RESET_n, TEMP[2:0] (out), CATTRIP (out, sticky, OR of the channels), WRCK, WRST_n, SelectWIR, ShiftWR,
CaptureWR, UpdateWR, WSI (in), WSO[a:h] (out, one per channel), DA[59:0] (vendor direct access, not modelled). The model's channel
instance takes the global inputs and its own channel index; the stack shell fans them out (docs/design/hbm2.md H2).

## Organisation (§3.2 Table 4, JESD235 Table 2)
Per channel; legacy mode: 256-bit prefetch per BL2 access over 128 DQ, page 2 KB, CA[5:0]. Pseudo channel (PC) mode: two PCs of 64 DQ, BL4,
256-bit prefetch per PC access, page 1 KB per PC, CA[5:1]; BA4 selects the PC (Tables 30/31 note 8). Refresh 8K / 32 ms, tREFI 3.9 us.

| Org (density per channel) | mode | rows | col | bank bits | banks per PC/channel | density code | die Gb |
|---|---|---|---|---|---|---|---|
| 1 Gb | legacy | RA[12:0] | CA[5:0] | BA[2:0] | 8 | 0001 | 1 |
| 2 Gb | legacy | RA[13:0] | CA[5:0] | BA[2:0] | 8 | 0010 | 2 |
| 4 Gb | legacy | RA[13:0] | CA[5:0] | BA[3:0] | 16 | 0011 | 4 |
| 2 Gb | PC | RA[13:0] | CA[5:1] | BA[2:0] | 8 | 0010 | 2 |
| 4 Gb | PC | RA[13:0] | CA[5:1] | BA[3:0] | 16 | 0011 | 4 |
| 6 Gb | PC | RA[14:0] (RA[14:13] = 11 invalid) | CA[5:1] | BA[3:0] | 16 | 0101 | 6 |
| 8 Gb | PC | RA[14:0] | CA[5:1] | BA[3:0] | 16 | 0110 | 8 |
| 8 Gb, 8-High | PC | RA[13:0] | CA[5:1] | SID, BA[3:0] | 32 | 0100 | 8 |
| 12 Gb (8 Gb die), 12-High | PC | RA[13:0] | CA[5:1] | SID[1:0], BA[3:0] (SID = 11 invalid) | 48 | 1001 | 8 |
| 12 Gb, 8-High | PC | RA[14:0] | CA[5:1] | SID, BA[3:0] | 32 | 1000 | 12 |
| 18 Gb (12 Gb die), 12-High | PC | RA[14:0] | CA[5:1] | SID[1:0], BA[3:0] | 48 | 1011 | 12 |
| 16 Gb, 8-High | PC | RA[14:0] | CA[5:1] | SID, BA[3:0] | 32 | 1010 | 16 |
| 24 Gb (16 Gb die), 12-High | PC | RA[14:0] | CA[5:1] | SID[1:0], BA[3:0] | 48 | 1100 | 16 |

JESD235 (HBM1) lists 1, 2, 4 Gb per channel, legacy mode only (its Table 2 additionally prints page size 2 KB; its text allows 2 or 4 KB). The `die Gb` column
selects the tRFCSB row (Table 68 note 34: 1/2/4/8 Gb die 160 ns, 12/16 Gb die 200 ns); where the specification names only the configuration
the die density is the part of the configuration name before the stack height.

## Bank groups (§3.2.1 Tables 5, 6)
Four groups for 8 and 16 banks, eight for 32 banks, twelve for 48; group = flat bank / banks-per-group with banks-per-group = 2 (8 banks) or 4
(16, 32, 48 banks) and flat bank = SID x 16 + BA for stacked configurations. Bank groups are configurable in MR3 OP6; tCCDL/tRRDL/tWTRL/tRTPL
apply within a group when enabled, tCCDS/tRRDS/tWTRS/tRTPS otherwise (Table 6). Bank groups may only be disabled up to fCKBG(max) = 500 MHz
(Table 67 note 4); legacy mode with bank groups enabled requires BL2 (Table 68 note 15).

## Pin/lane remapping (§6.8, Tables 39-40, 43)
AWORD row: physical order R6 R0 R1 R2 R3 R4 R5 RR; column: C8 C0 .. C7 RC; a repair code names the broken logical lane: all logical lanes
at or above it move one physical position towards the redundant pin (R6 / C8 codes shift everything). DWORD per byte (physical order DM0 DQ0..DQ7
DBI RD): code 0-9 = broken lane; mode 1 loses DBI for that byte; mode 2 (code 0xE in the intact byte of the pair) moves DBI to the RD pin.
