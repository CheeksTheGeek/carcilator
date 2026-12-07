<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# GDDR6 functional rules implemented by `crates/gddr6` (JESD250D)

Citations are to section / table / figure of JESD250D; wording is paraphrased. `README.md` lists what is defined here and what is not modelled.

| Feature | Rules | Source |
|---|---|---|
| Power-up / reset | RESET_n low >= tINIT1 (power-up) or tRES (stable power); CA[6:0] and EDC straps stable tATS before and tATH after RESET_n rising; CKE_n low after tATH; CK after tINIT2 and stable tINIT3 cycles before the first command; MRS and two REFab before use | §3.1 steps 4-16 (p.11-13), Table 2 (p.12), §3.2 |
| Config straps | x16/x8 from EDC1_A and EDC0_B, 2-channel/PC from CA6, CK/CA termination codes from CA[5:4], CA[1:0]_A, CA[3:2]_B | §3.1 step 5, Tables 3-4 |
| Channels | two independent channels, each with its own banks, mode registers and CKE_n; CK and RESET_n common | §2.1, §2.2 |
| Banks | 16 banks, four bank groups (BA[3:2]); tRRD/tCCD/tWTR/tRTP by bank group when MR3 OP11 = 1; tFAW; rows/columns per density | §4.1 Table 19, §4.3 Tables 20-21, §7.5-7.6 |
| Commands | Table 30 decode; NOP encodings (2)/(3) only in CA training; CE; row address R15..R0 | §7.1 |
| Truth tables | ACT on idle bank, RD/WR on active bank, PRE, REFab/MRS need all banks idle, REFpb needs its bank idle | §7.23 Tables 50-52 |
| Burst | BL16, one column address per burst, no interruption | §7.7, §7.10 |
| Auto precharge | internal precharge after tRAS; reads tRTP, writes WL + BL/8 + tWR | §7.16, Table 53 |
| Write | latency WL (MR0 OP[2:0]); data sampled at the WCK sample point; DBI_n inversion (MR1 OP9); WOM/WDM/WSM masks | §7.7-7.9, §7.13 |
| Read | latency RL (9..54); DBI_n (MR1 OP8: more than 4 zeros -> invert); DQ/DBI_n drive 1 after the burst | §7.10, §7.13 |
| CABI | inverted CA when CABI_n low (MR1 OP10 = 0) | §4.2 |
| EDC / CRC | CRC8 x^8+x^2+x+1, EDC latency RL + CRCRL / WL + CRCWL, full/half rate, hold pattern (MR4 OP[3:0], EDC1 invert), EDC Hi-Z | §7.14, Tables 42-43 |
| Refresh | REFab needs all banks idle, tRFCab; REFpb/REFp2b sets of 16/8 and bank counter; at most 8 postponed REFab; tRREFD/tRFCpb; tKO; REFab every tABREF | §7.17 |
| Self refresh | SRE with all banks idle, tCKSRE, tCKESR, exit tCKSRX + tXS, WCK2CK training after exit; PASR; hibernate tXHP/tXSH | §7.19-7.20 |
| Power-down | PDE/PDX, tCPDED, tXP, tPD, LP2, tACTPDE/tPREPDE/tREFPDE/tMRSPDE | §7.22 |
| CA training | MR15 OP[3:2]; CAT reflects CA on DQ/DBI_n/EDC (Table 23); exit by two cycles of CKE_n = H with OP[3:2] = 00 | §5.2 |
| WCK2CK training | MR10 OP8; phase detector on EDC (early = H, late = L); exit sync check tWCK2CKSYNC; drift tWCK2CK; WCK stop reset; auto-sync; pin mode limits | §5.3 |
| Read training | LDFF (B, D[9:0]) with pointer increment on burst 15, FIFO depth 6, RDTR reads it | §5.4 |
| Write training | WRTR writes the FIFO from DQ/DBI_n, RDTR reads it back | §5.5 |
| VREF | MR6/MR9 per-pin VREFD and DFE, MR10 VREFC offset, half VREFC/VREFD with fCK limits, settling tVREF* | §6.7, §6.10 |
