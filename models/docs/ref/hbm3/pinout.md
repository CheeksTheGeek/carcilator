<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD238B.01 for internal use; the specification itself is not reproduced. -->

# HBM3 channel and pseudo-channel pinout (JESD238B.01 §3.1, §11.1 Table 94, §3.2 Tables 4-6)

Per channel (a..p, up to 16 per stack; Table 1, p.4: 120 microbumps): independent of every other channel.

| Pins | Dir | Pseudo channel mapping | Source |
|---|---|---|---|
| CK_t, CK_c | in | shared by PC0/PC1; commands latched on rising AND falling edges | Table 94 |
| R[9:0] | in | row command/address bus, shared; the PC bit selects the pseudo channel | Table 30 |
| C[7:0] | in | column command/address bus, shared; the PC bit selects | Table 31 |
| ARFU | in | reserved for future use, driven valid, in the parity | §6.3, §6.4.1 |
| APAR | in | CA parity over R[9:0], C[7:0], ARFU, APAR (per CK edge) | §6.4.1 Table 42 |
| AERR | out | CA parity error, 1 tCK pulse after tPARAC | §6.4.1 |
| DQ[63:0] | io | DQ[31:0] = PC0 (DWORD0), DQ[63:32] = PC1 (DWORD1) | Table 94 |
| DBI[7:0] | io | DBI0..3 = PC0 bytes, DBI4..7 = PC1 bytes | Table 94 |
| ECC[3:0] | io | ECC0/1 with DQ[31:0], ECC2/3 with DQ[63:32]; 16 meta data bits per PC (2 pins x BL8) | Table 94, §6.9.2 |
| SEV[3:0] | io | SEV0/1 PC0, SEV2/3 PC1; driven by the device on reads (error severity) | Table 94, §6.9.5 |
| DPAR[1:0] | io | one data parity per DWORD, PL cycles after the data | §6.4.2 |
| DERR[1:0] | out | data parity error per DWORD (also the WDQS-to-CK phase detector) | §6.4.2, §6.1.1 |
| WDQS0_t/_c, WDQS1_t/_c | in | write strobe per DWORD, twice the CK frequency; also clocks READ data (RDQS is generated from WDQS) | §6.1, §6.3.3.2 |
| RDQS0_t/_c, RDQS1_t/_c | out | read strobe per DWORD | Table 94 |
| RD[3:0] | io | redundant DWORD lanes (lane repair; not modelled) | §6.7 |
| RA | in | redundant AWORD lane (not modelled) | §6.7 |

Global (Table 2, p.4): RESET_n (async full reset), TEMP[1:0] (refresh-rate report, Gray code, Table 44), CATTRIP (sticky catastrophic temperature), the IEEE 1500 port
(WRCK, WRST_n, SelectWIR, ShiftWR, CaptureWR, UpdateWR, WSI, per-channel WSO[a:p]; see ieee1500.md), DA[39:0] (vendor direct access test port), MRFU[1:0].

## Per-channel addressing (Table 4, p.7)
BL = 8 fixed (256 bit prefetch per PC = 32 DQ x 8 UI). Column CA[4:0] (32 x 32 B = 1 KB page per PC); bank BA[3:0] plus SID[1:0] (stack ID) acting as bank bits; row RA[12:0]
(2 Gb channel / 8 Gb die 8-12-16 high), RA[13:0] (4 Gb, 16 Gb die) or RA[14:0] (6 Gb and up; RA[14:13] = 11 invalid). 16/32/48/64 banks per PC; bank groups of four banks (Table 5:
banks 0-3 group A, 4-7 B, ...). Array timings are counted per pseudo channel (Table 3): tRC tRAS tRCDRD tRCDWR tRRDL tRRDS tFAW tRTP tRP tWR tCCDL tCCDS tCCDR tWTRL tWTRS tRTW tRFC tRREFD tREFI.
MRS, PDE, PDX, SRE, SRX act on both pseudo channels and need both PCs' conditions met. Density code (DEVICE_ID[27:24], Table 120): 0000 2 Gb .. 1111 32 Gb.
