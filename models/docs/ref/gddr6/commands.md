<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# GDDR6 command truth table (JESD250D §7.1 Table 30, p.76-77)

One command is the CA[10:0] values at the rising (R) and falling (F) edge of one CK cycle (multi-cycle commands: further cycles). CKE_n (previous, current). V = valid level, any. Generated from `commands.toml`.

| Symbol | CKE_n | Cycle | Edge | CA10 | CA9 | CA8 | CA7 | CA6 | CA5 | CA4 | CA3 | CA2 | CA1 | CA0 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| NOP | LL | 1 | R | V | H | H | V | V | V | V | V | V | V | V |
|  | L | 1 | F | V | H | H | V | V | V | V | V | V | V | V |
| NOP2 | LL | 1 | R | V | H | H | V | V | V | V | V | V | V | V |
|  | L | 1 | F | V | H | L | V | V | V | V | V | V | V | V |
| NOP3 | LL | 1 | R | V | H | L | V | V | V | V | V | V | V | V |
|  | L | 1 | F | V | H | H | V | V | V | V | V | V | V | V |
| MRS | LL | 1 | R | V | H | H | M3 | M2 | M1 | M0 | OP3 | OP2 | OP1 | OP0 |
|  | L | 1 | F | V | H | L | OP11 | OP10 | OP9 | OP8 | OP7 | OP6 | OP5 | OP4 |
| ACT | LL | 1 | R | R15 | L | R14 | BA3 | BA2 | BA1 | BA0 | R3 | R2 | R1 | R0 |
|  | L | 1 | F | V | R13 | R12 | R11 | R10 | R9 | R8 | R7 | R6 | R5 | R4 |
| RD | LL | 1 | R | V | H | H | BA3 | BA2 | BA1 | BA0 | C3 | C2 | C1 | C0 |
|  | L | 1 | F | V | L | H | L | L | V | L | CE | C6 | C5 | C4 |
| RDA | LL | 1 | R | V | H | H | BA3 | BA2 | BA1 | BA0 | C3 | C2 | C1 | C0 |
|  | L | 1 | F | V | L | H | L | L | V | H | CE | C6 | C5 | C4 |
| LDFF | LL | 1 | R | V | H | H | B3 | B2 | B1 | B0 | D3 | D2 | D1 | D0 |
|  | L | 1 | F | V | L | H | H | L | D9 | D8 | D7 | D6 | D5 | D4 |
| RDTR | LL | 1 | R | V | H | H | V | V | V | V | V | V | V | V |
|  | L | 1 | F | V | L | H | H | H | V | L | CE | V | V | V |
| WOM | LL | 1 | R | V | H | H | BA3 | BA2 | BA1 | BA0 | C3 | C2 | C1 | C0 |
|  | L | 1 | F | V | L | L | L | L | V | L | CE | C6 | C5 | C4 |
| WOMA | LL | 1 | R | V | H | H | BA3 | BA2 | BA1 | BA0 | C3 | C2 | C1 | C0 |
|  | L | 1 | F | V | L | L | L | L | V | H | CE | C6 | C5 | C4 |
| WDM | LL | 1 | R | V | H | H | BA3 | BA2 | BA1 | BA0 | C3 | C2 | C1 | C0 |
|  | L | 1 | F | V | L | L | H | L | V | L | CE | C6 | C5 | C4 |
|  | L | 2 | R | V | H | H | BST7 | BST6 | BST5 | BST4 | BST3 | BST2 | BST1 | BST0 |
|  | L | 2 | F | V | H | H | BST15 | BST14 | BST13 | BST12 | BST11 | BST10 | BST9 | BST8 |
| WDMA | LL | 1 | R | V | H | H | BA3 | BA2 | BA1 | BA0 | C3 | C2 | C1 | C0 |
|  | L | 1 | F | V | L | L | H | L | V | H | CE | C6 | C5 | C4 |
|  | L | 2 | R | V | H | H | BST7 | BST6 | BST5 | BST4 | BST3 | BST2 | BST1 | BST0 |
|  | L | 2 | F | V | H | H | BST15 | BST14 | BST13 | BST12 | BST11 | BST10 | BST9 | BST8 |
| WSM | LL | 1 | R | V | H | H | BA3 | BA2 | BA1 | BA0 | C3 | C2 | C1 | C0 |
|  | L | 1 | F | V | L | L | L | H | V | L | CE | C6 | C5 | C4 |
|  | L | 2 | R | V | H | H | BST7 | BST6 | BST5 | BST4 | BST3 | BST2 | BST1 | BST0 |
|  | L | 2 | F | V | H | H | BST15 | BST14 | BST13 | BST12 | BST11 | BST10 | BST9 | BST8 |
|  | L | 3 | R | V | H | H | BST7 | BST6 | BST5 | BST4 | BST3 | BST2 | BST1 | BST0 |
|  | L | 3 | F | V | H | H | BST15 | BST14 | BST13 | BST12 | BST11 | BST10 | BST9 | BST8 |
| WSMA | LL | 1 | R | V | H | H | BA3 | BA2 | BA1 | BA0 | C3 | C2 | C1 | C0 |
|  | L | 1 | F | V | L | L | L | H | V | H | CE | C6 | C5 | C4 |
|  | L | 2 | R | V | H | H | BST7 | BST6 | BST5 | BST4 | BST3 | BST2 | BST1 | BST0 |
|  | L | 2 | F | V | H | H | BST15 | BST14 | BST13 | BST12 | BST11 | BST10 | BST9 | BST8 |
|  | L | 3 | R | V | H | H | BST7 | BST6 | BST5 | BST4 | BST3 | BST2 | BST1 | BST0 |
|  | L | 3 | F | V | H | H | BST15 | BST14 | BST13 | BST12 | BST11 | BST10 | BST9 | BST8 |
| WRTR | LL | 1 | R | V | H | H | V | V | V | V | V | V | V | V |
|  | L | 1 | F | V | L | L | H | H | V | L | CE | V | V | V |
| PREpb | LL | 1 | R | V | H | L | BA3 | BA2 | BA1 | BA0 | V | V | V | V |
|  | L | 1 | F | V | L | L | V | V | V | L | V | V | V | V |
| PREab | LL | 1 | R | V | H | L | V | V | V | V | V | V | V | V |
|  | L | 1 | F | V | L | L | V | V | V | H | V | V | V | V |
| REFpb | LL | 1 | R | V | H | L | BA3 | BA2 | BA1 | BA0 | V | V | V | V |
|  | L | 1 | F | V | L | H | V | V | V | L | V | V | V | V |
| REFab | LL | 1 | R | V | H | L | V | V | V | V | V | V | V | V |
|  | L | 1 | F | V | L | H | V | V | V | H | V | V | V | V |
| RFMpb | LL | 1 | R | V | H | L | BA3 | BA2 | BA1 | BA0 | V | V | V | V |
|  | L | 1 | F | V | L | H | V | V | L | L | V | V | V | V |
| RFMab | LL | 1 | R | V | H | L | V | V | V | V | V | V | V | V |
|  | L | 1 | F | V | L | H | V | V | L | H | V | V | V | V |
| PDE | LH | 1 | R | V | H | H | V | V | V | V | V | V | V | V |
|  | L | 1 | F | V | H | H | V | V | V | V | V | V | V | V |
| PDX | HL | 1 | R | V | H | H | V | V | V | V | V | V | V | V |
|  | H | 1 | F | V | H | H | V | V | V | V | V | V | V | V |
| SRE | LH | 1 | R | V | H | L | V | V | V | V | V | V | V | V |
|  | L | 1 | F | V | L | H | V | V | V | V | V | V | V | V |
| SRX | HL | 1 | R | V | H | H | V | V | V | V | V | V | V | V |
|  | H | 1 | F | V | H | H | V | V | V | V | V | V | V | V |
| CAT | LH | 1 | R | V | V | V | V | V | V | V | V | V | V | V |
|  | L | 1 | F | V | V | V | V | V | V | V | V | V | V | V |

Notes:
- CKE_n(n) for the CKE_n truth table (Table 50, p.132): CKE_n is an SDR pin sampled at the rising edge of CK; H H = maintain power-down / self refresh, H L with NOP = exit, L H with NOP = power-down entry (all banks idle: precharge PD, else active PD), L H with REFab encoding = self refresh entry.
- CE (channel enable) is meaningful in PC mode; in two channel mode CE shall be driven HIGH (Table 30 note 6).
- With CABI enabled and CABI_n = L the physical CA values are inverted (Table 30 note 2, §4.2).

Per-command notes:
- NOP: all three NOP encodings are the same NOP; (2) and (3) are allowed only during CA training
- NOP2: CA training only
- NOP3: CA training only
- MRS: M[3:0] = register address, OP[11:0] = opcode
- ACT: R15 is CA10 and R14 is CA8 at the rising edge (V for densities without them); CA9 = L
- RD: CE = channel enable (H in two-channel mode)
- LDFF: B[3:0] = burst position, D[9:0] = DQ[7:0], DBI0_n, EDC0 data
- WDM: cycle 2 carries BST[15:0] (burst-position mask, 1 = write inhibit, Table 31)
- WSM: cycle 2 = byte 0 mask BST[15:0], cycle 3 = byte 1 mask
- REFpb: REFp2b when MR8 OP7 = 1; CA5(F) = V (REF) for devices without refresh management
- RFMpb: only for devices that require refresh management (Vendor ID2); CA5(F) = L
- RFMab: as above
- CAT: CKE_n = H; only decoded in CA training mode
