<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD232A.01 for internal use; the specification itself is not reproduced. -->

# GDDR5X pins per width (JESD232A.01 clause 9, Tables 58-61, Figures 115-117)

190-ball BGA (Table 61: MF = 0 ball-out; Table 62: MF = 1). The model works at the pin-name level.

## Signals (Table 58)

| Signal | Dir | x32 | x16 MF=0 | x16 MF=1 | Notes |
|---|---|---|---|---|---|
| CK_t, CK_c | in | yes | yes | yes | commands at CK_t rising, address at CK_t and CK_c rising; CK has its own ODT (MR8 A11:A10) |
| WCK01_t/c, WCK23_t/c | in | yes | yes | yes | QDR: four data words per WCK cycle (PLL/DLL mandatory); DDR: two |
| CKE_n | in | yes | yes | yes | latched with RESET_n rising: ADD/CMD and CK termination (Table 11, 59) |
| RAS_n, CAS_n, WE_n | in | yes | yes | yes | command pins; **there is no CS_n pin** (the first difference to GDDR5); NOP = H H H |
| BA0-BA3, A0-A15 | in | yes | yes | yes | ten multiplexed address pins (Table 2): A10/A0, A9/A1, BA0/A2, BA3/A3, BA2/A4, BA1/A5, A11/A6, A12/A13, A14/A15, A8/A7 |
| ABI_n | in | yes | yes | yes | address bus inversion (enabled by default) |
| DQ0-DQ7, DBI0_n, EDC0 | I/O, O | yes | yes | disabled | byte 0 |
| DQ8-DQ15, DBI1_n, EDC1 | I/O, O | yes | disabled | yes | byte 1 |
| DQ16-DQ23, DBI2_n, EDC2 | I/O, O | yes | yes | disabled | byte 2 |
| DQ24-DQ31, DBI3_n, EDC3 | I/O, O | yes | disabled | yes | byte 3 |
| RESET_n | in | yes | yes | yes | |
| MF | in | yes | yes | yes | mirror strap |
| TDI, TDO, TMS, TCK | JTAG | yes | yes | yes | IEEE 1149.1 boundary scan (not modelled); there is no SEN pin |
| ZQ, VREFC, VPP, VDD, VDDQ, VSS, VSSQ | ref / supply | yes | yes | yes | there is no VREFD pin: the data reference is generated internally (MR6, MR9) |

The x16 bytes are 0 and 2 for MF = 0 and 1 and 3 for MF = 1 (clause 6.2 text after Table 17; clause 9.2). `PinsIn` additionally carries `wck01_q` / `wck23_q`:
simulation pins (DEFINED HERE) with the WCK pair delayed by a quarter of the WCK period, which the controller (testbench) drives, so that every QDR unit-interval boundary has an input edge (see
docs/design/gddr5x.md GX2).

## x32 / x16 / MF strap (Table 59)

| Mode | MF | EDC1 (MF=0) / EDC2 (MF=1) at RESET_n rising | Default ADD/CMD ODT |
|---|---|---|---|
| x16 non-mirrored | VSSQ | VSSQ | 120 ohm (ZQ) |
| x32 non-mirrored | VSSQ | VDDQ | 60 ohm (ZQ/2) |
| x16 mirrored | VDDQ | VSSQ | 120 ohm |
| x32 mirrored | VDDQ | VDDQ | 60 ohm |

Step 5 of the power-up sequence (5.1) drives EDC1/EDC2 high for x32 and low for x16; clamshell uses two x16 devices (one MF = 0, one MF = 1) on one command / address / CK bus and
the MR15 MRE bits (4.14) to program them individually.

## Termination

ADD/CMD (MR1 A5:A4), CK (MR8 A11:A10), data (MR1 A3:A2: 60 / 120 / 80 ohm), WCK (MR3 A9:A8: 120 / 80 ohm).
