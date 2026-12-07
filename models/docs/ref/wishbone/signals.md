<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# Wishbone signals

Names are the master / slave pair of [B4 chapter 2]. `ADR` is the address of a data-port-wide word in the models (a 32-bit port has
no `ADR[1:0]`); the byte address of a word is `ADR * data_bytes`.

| Signal | Dir (master) | Width | Required | Meaning | Source |
|--------|--------------|-------|----------|---------|--------|
| `CLK_I` | in | 1 | yes | clock; all signals are sampled at its rising edge | B4 2.x, RULE 3.40 |
| `RST_I` | in | 1 | yes | synchronous reset, active HIGH, at least one cycle | RULE 3.00, 3.05 |
| `CYC_O` / `CYC_I` | out | 1 | yes | a bus cycle is in progress (all other master signals invalid when LOW) | 3.1.2, RULE 3.25 |
| `STB_O` / `STB_I` | out | 1 | yes | a data phase (request) is presented | RULE 3.25, 3.60 |
| `ACK_I` / `ACK_O` | in | 1 | yes | normal termination | RULE 3.40 |
| `ERR_I` / `ERR_O` | in | 1 | no | error termination | PERMISSION 3.20 |
| `RTY_I` / `RTY_O` | in | 1 | no | retry termination | PERMISSION 3.25 |
| `STALL_I` / `STALL_O` | in | 1 | pipelined mode | the slave cannot accept a request in this cycle | 3.1.3.2 |
| `WE_O` / `WE_I` | out | 1 | no | write enable (HIGH write, LOW read), qualified by `STB` | RULE 3.60 |
| `ADR_O` / `ADR_I` | out | 1..64 | no | address | RULE 3.60 |
| `DAT_O` / `DAT_I` | out | 8, 16, 32, 64 | no | write data (master to slave), qualified by `STB` and `WE` | RULE 3.60 |
| `DAT_I` / `DAT_O` | in | 8, 16, 32, 64 | no | read data (slave to master), qualified by `ACK` / `ERR` / `RTY` | RULE 3.65 |
| `SEL_O` / `SEL_I` | out | data bytes | no | byte lane select (byte granularity) | RULE 3.60, 3.90 |
| `CTI_O` / `CTI_I` | out | 3 | no | cycle type identifier (registered feedback) | Table 4-2 |
| `BTE_O` / `BTE_I` | out | 2 | no | burst type extension: linear / wrap 4 / 8 / 16 | Table 4-3, RULE 4.20 |
| `TGA`, `TGD`, `TGC` | out / both | user | no | address, data, cycle tags; each follows its tag type | Table 3-1, RULE 3.70 |
| `LOCK_O` | out | 1 | no | uninterruptible bus cycle (not modelled) | 2.x |

Minimum interface: master `ACK_I CLK_I CYC_O RST_I STB_O`, slave `ACK_O CLK_I CYC_I STB_I RST_I` (RULE 3.40). Data widths 8 / 16 / 32 / 64
(RULE 3.90, 3.95, 3.100, 3.105, 3.1010).
