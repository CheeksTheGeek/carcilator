<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD330-4 for internal use; the specification itself is not reproduced. -->

# Command truth tables (JESD330-4 §6.3.1 Tables 37-39, p.58-60)

Machine-readable form: `commands.toml`. Commands travel as internal `R[9:0]` / `C[7:0]` of one HBM channel; the quad channel packs
`{C[7:0],R[9:0]}` of the four channels of one CK edge into the 72 data bits of one FEC frame (features.md M2, M3).

## Row (R[9:0]); R = rising CK edge, F = falling

| command | edges | R0 R1 R2 R3 | R4 R5 R6 R7 R8 R9 |
|---|---|---|---|
| RNOP | R or F | H H H H | V V V V V V |
| ACT | R, F, R | R: L H H PC; F: H H RA8 RA9; R: H H RA0 RA1 | R: SID0 SID1 BA0..BA3; F: RA10 RA11 RA12 RA13 RA14 DRFM; R: RA2..RA7 |
| PREpb | R or F | H L L PC | SID0 SID1 BA0 BA1 BA2 BA3 |
| PREab | R or F | H L H PC | V V V V V V |
| REFpb | R | L L L PC | SID0 SID1 BA0 BA1 BA2 BA3 |
| REFab | R | H H L PC | ECS V V V L V |
| RFMpb (DRFMpb) | R | L L H PC | SID0 SID1 BA0 BA1 BA2 BA3 |
| RFMab | R | H H L PC | V V V V H V |
| PDE | R+F | L H L H | V V V V V V |
| SRE | R+F | L H L L | ECS V V V V V |
| PDX / SRX | R | H H H H | V V V V V V |

Notes (Table 37): V = H or L, never floating; PC selects the pseudo channel, the other PC performs RNOP; SID bits are bank address bits; an RFM command on a device not requiring RFM is RNOP; ACT's falling edge slot of its second cycle carries only RNOP, a PREpb to a different bank or a PREab to the other PC; PDX/SRX are exits only when R0 is registered HIGH while in power-down/self refresh, and need RNOP/CNOP during tXP/tXS.

## Column (C[7:0]); one cycle = rising edge + falling edge

| command | C0 C1 C2 C3 C4 C5 C6 C7 (R) | C0..C7 (F) |
|---|---|---|
| CNOP | H H H V V V V V | V V V V V V V V |
| RD | H L H L PC SID0 SID1 BA0 | BA1 BA2 BA3 CA0 CA1 CA2 CA3 CA4 |
| RDA | H L H H PC SID0 SID1 BA0 | BA1 BA2 BA3 CA0..CA4 |
| WR | H L L L PC SID0 SID1 BA0 | BA1 BA2 BA3 CA0..CA4 |
| WRA | H L L H PC SID0 SID1 BA0 | BA1 BA2 BA3 CA0..CA4 |
| MRS | L L L MA4 OP5 OP6 OP7 MA0 | MA1 MA2 MA3 OP0 OP1 OP2 OP3 OP4 |

All other encodings are reserved (`CMD(RFU)`). Table 38 note 2: C[7:0] don't care in power-down and self refresh; Table 39 gives the PRE command allowed on the falling edge of a cycle by the rising-edge command (commands.toml `pre_pairing`).

## Errata of this table (see README)

* ACT carries RA14 on R8 of its falling edge while Table 4 addresses RA[13:0] (E7).
* Table 37 notes 2, 3, 8 and Table 38 notes 2, 3 speak of parity (HBM4 text): SPHBM4 has FEC and no parity (E1).
