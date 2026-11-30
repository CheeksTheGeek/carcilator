<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# GDDR4 command truth table (3.11.5.8 R16.01 s5.2 Table 5 p.14; s6.14 Tables 7-10 pp.30-32)

Machine-readable form: commands.toml. CKE# is active low. Inputs sampled at CK rising edges.

| Command | CKE# prev | CKE# cur | CS# | RAS# | CAS# | WE# | Address | Notes |
|---|---|---|---|---|---|---|---|---|
| DESELECT | L | X | H | X | X | X | X | 1, 7, 9 |
| NOP | L | X | L | H | H | H | X | 1, 7 |
| ACTIVE | L | L | L | L | H | H | bank / row | 3, 10 |
| READ | L | L | L | H | L | H | bank / col, A8 = AP | 4, 10 |
| WRITE | L | L | L | H | L | L | bank / col, A8 = AP | 4, 10 |
| PRECHARGE | L | L | L | L | H | L | A8 = all, else BA | 4, 5, 10 |
| AUTO REFRESH | L | L | L | L | L | H | X | 6 |
| SELF REFRESH ENTRY | L | H | L | L | L | H | X | 6 |
| SELF REFRESH EXIT | H | L | H or L | X / H | X / H | X / H | X | 6 |
| POWER DOWN ENTRY | L | H | H or L | X / H | X / H | X / H | X | |
| POWER DOWN EXIT | H | L | H or L | X / H | X / H | X / H | X | |
| MODE REGISTER SET | L | L | L | L | L | L | op-code | 2, 10 |
| DATA TERMINATOR DISABLE | L | L | H | H | L | H | X | 8 |

Decode used by the model with CKE# low in both cycles: CS# high -> DES, except RAS# high, CAS# low, WE# high = DTD (note 9); CS# low: RAS#/CAS#/WE# = HHH NOP, LHH ACT, HLH RD, HLL WR, LHL PRE, LLH AREF, LLL MRS; **HHL is not in Table 5** (reserved, rule `CMD(reserved)`). Other CKE# transitions follow Table 7 (see commands.toml `cke_row`). Truth tables 8 and 9 (state x command) are the `state_row` list; Table 10 delays are `table10`.

Mode register select (MRS, cycle 1 BA2 BA1 BA0): 000 MR, 001 EMR, 010 EMR2, 011 EMR3; others reserved (rule `MR(select)`).
