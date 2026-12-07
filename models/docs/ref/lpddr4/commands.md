<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->

# LPDDR4 commands (JESD209-4E §4.46 Table 175 (p.268-269); machine-readable: commands.toml)

All commands are 2 cycles long (CS HIGH in cycle 1, LOW in cycle 2) except DES (1 cycle, CS LOW). Four commands form pairs that must follow
each other directly: ACT-1 + ACT-2, MRW-1 + MRW-2, and RD-1/WR-1/MWR-1/MRR-1/MPC(RD FIFO, RD DQ cal, WR FIFO) + CAS-2 (notes 9-12).

Decode of cycle 1 (CA0..CA5; first edge, CS HIGH):

| CA[5:0] cycle 1 | command | cycle 2 carries |
|---|---|---|
| H L R12 R13 R14 R15 | ACT-1 | BA0-2, R16, R10, R11 |
| R17 R18 R6 R7 R8 R9 (R17 = R18 = H) | ACT-2 | R0-R5 |
| L L L L L OP6 | MPC | OP0-OP5 |
| L L L L H AB | PRE | BA0-2 |
| L L L H L AB | REF | BA0-2, RFM (CA3) |
| L L L H H V | SRE | V |
| L L H L L BL | WR-1 | BA, C9, AP |
| L L H L H V | SRX | V |
| L L H H L L | MWR-1 (CA5 = L, BL16 only) | BA, C9, AP |
| L H L L L BL | RD-1 | BA, C9, AP |
| L H L L H C8 | CAS-2 | C2-C7 |
| L H H L L OP7 | MRW-1 | MA0-MA5 |
| L H H L H OP6 | MRW-2 | OP0-OP5 |
| L H H H L V | MRR-1 | MA0-MA5 |
| L L H H H V, L H L H L V, L H L H H V, L H H H H V | RFU | |

ACT-1 and ACT-2 share CA0 = H; CA1 distinguishes them (L = ACT-1, H = ACT-2), which is why R18 must be driven HIGH in ACT-2.

## Timing reference edge (defined here)
The specification counts RL and WL from the last rising edge of the command (the 2nd edge of CAS-2, §4.6, §4.10) and tCCD = BL/2 between column commands.
The model therefore stamps every command with the CK edge of its LAST cycle (ACT: ACT-2's 2nd edge; RD/WR/MWR/MRR/MPC with CAS-2: CAS-2's 2nd edge; MRW:
MRW-2's 2nd edge; PRE/REF/SRE/SRX/MPC-NOP: the 2nd edge) and measures every command-to-command limit between two such stamps. For same-length commands this is
identical to first-edge to first-edge (tCCD, tRRD); for a 2-cycle command after a 4-cycle one it is the reading consistent with RL/WL
(Fig 27 `WL + 1 + BL/2 + RU(tWR/tCK)` from the write command to PRECHARGE).

## MPC operand codes (Table 156 (p.238))
OP[6:0]: 0xxxxxx NOP, 1000001 RD FIFO, 1000011 RD DQ Calibration, 1000111 WR FIFO, 1001011 Start DQS Osc, 1001101 Stop DQS Osc, 1001111 ZQCal Start,
1010001 ZQCal Latch; others reserved. FIFO commands operate as BL16 only (note 3).

## Command legality (state)
Per bank: idle / active; per channel: idle, power-down, self refresh, mode register states (CBT, write leveling, RPT, VRCG). Illegal combinations are
reported as `STATE`; the stated restrictions are listed in features.md.
