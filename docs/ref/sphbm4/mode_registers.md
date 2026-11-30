<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD330-4 for internal use; the specification itself is not reproduced. -->

# Mode registers (JESD330-4 §5.1 Tables 9-30, p.23-35; §5.2 Tables 31-36, p.35-37)

Machine-readable form: `mode_registers.toml`. Twenty 8-bit registers MR0-MR19, common to both pseudo channels of a channel, loaded by the column-bus
MRS command (`MA[4:0]`, `OP[7:0]`, Table 38) or the 1500 MODE_REGISTER_DUMP_SET instruction. No defaults except where printed; RFU bits must be 0;
reprogramming does not alter the array. MRS needs all banks idle, tRDMRS after a read, tWRMRS after a write (§5.1, §6.3.3.4).

| MR | fields (OP[7] .. OP[0]) |
|---|---|
| 0 | TM, CAPAR*, WPAR*, RPAR*, DRFM, TCSR (default 1), WDBI*, RDBI* |
| 1 | PL[7:5] (0-4 nCK), WL[4:0] (4-19 nCK) |
| 2 | RL[7:0] (17-90 nCK) |
| 3 | WR[7:0] (4-63 nCK, >= RU(tWR/tCK)) |
| 4 | RAS[7:0] (4-63 nCK, >= RU(tRAS/tCK)) |
| 5 | RFU[7:4], RTP[3:0] (2-15 nCK, >= RU(tRTP/tCK)) |
| 6 | DCM_FLIP, DCM, PULLUP[5:3], PULLDOWN[2:0] (000 25 ohm, 001 20, 010 16.7 default, 011 14.3) |
| 7 | CATTRIP, RDQS_PST, MISR_CTRL[5:3], RFU, MISR_RDMUX, LOOPBACK |
| 8 | BRC[7:6], RFML[5:4], WDQS2CK*, ECSLOG, RXOFFC, DA_LOCK |
| 9 | ECSRES, ECSCEM, ECSSRF, ECSREF, ECCVEC, ECCTM, SEVR, MD |
| 10 | RDQS1 DCA[7:4], RDQS0 DCA[3:0] (optional) |
| 11 | WDQS1 DCA[7:4], WDQS0 DCA[3:0] |
| 12 | vendor |
| 13 | RFU, VREFCA[6:1], RFU |
| 14 | RFU, VREFD[6:1], RFU |
| 15 | RFU[7:4], DFE PC1[3:2], DFE PC0[1:0] |
| 16-19 | optional (DEVICE_ID[179]); 16 DFE (TBD), 17 vendor, 18 VREFD PC1 (PER_PC_VREFD), 19 RFU |

`*` = HBM4 field that SPHBM4 does not support (§2, §6.1.7, §6.2, §6.4): writing 1 is the rule `MR(reserved)`; see README errata E1-E3.

Training registers (via 1500 only): SPHBM_TRAINING_CNTRL_0 (OP7 write group, OP6 write lane time, OP5 write lane offset, OP4 read group,
OP3 read lane time, OP2 read lane offset, OP[1:0] pattern select: fixed / LFSR 2^7-1 / 2^15-1 / 2^31-1), SPHBM_TRAINING_CNTRL_1 (fixed pattern, default F0h),
SPHBM_LANE_TIMING / OFFSET (default 7Fh per lane).
