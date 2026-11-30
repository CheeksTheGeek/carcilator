<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD212C.01 for internal use; the specification itself is not reproduced. -->

# GDDR5 pins per width (JESD212C.01 clause 9, Table 67, Table 70, Figures 103-110)

The device is a 170-ball BGA (Figures 103 / 104: MF = 0 / MF = 1 ball-outs). The model works at the pin-name level; ball coordinates are
not modelled except where the standard ties behaviour to a ball (the x16 detect pin, C-13 = EDC1 for MF = 0).

## Signals (Table 67)

| Signal | Dir | x32 | x16 MF=0 | x16 MF=1 | Notes |
|---|---|---|---|---|---|
| CK_t, CK_c | in | yes | yes | yes | commands at CK_t rising, address at CK_t and CK_c rising; externally terminated |
| WCK01_t, WCK01_c | in | yes | yes | yes | with DQ0-15, DBI0/1_n, EDC0/1 |
| WCK23_t, WCK23_c | in | yes | yes | yes | with DQ16-31, DBI2/3_n, EDC2/3 |
| CKE_n | in | yes | yes | yes | at RESET_n rising selects the ADD/CMD termination (low 60 ohm, high 120 ohm, Table 1) |
| CS_n, RAS_n, CAS_n, WE_n | in | yes | yes | yes | command pins (Table 17); GDDR5X has no CS_n |
| BA0-BA3, A0-A11 (A12, A13) | in | yes | yes | yes | nine multiplexed address pins (Table 6): A10/A0, A9/A1, BA0/A2, BA3/A3, BA2/A4, BA1/A5, A11/A6, A8/A7, A12/A13 |
| ABI_n | in | yes | yes | yes | address bus inversion, DDR signal (clause 4.2) |
| DQ0-DQ7, DBI0_n, EDC0 | I/O, O | yes | yes | disabled | byte 0 |
| DQ8-DQ15, DBI1_n, EDC1 | I/O, O | yes | disabled | yes | byte 1; EDC1 is also the x16 strap input with MF = 0 |
| DQ16-DQ23, DBI2_n, EDC2 | I/O, O | yes | yes | disabled | byte 2; EDC2 is also the x16 strap input with MF = 1 |
| DQ24-DQ31, DBI3_n, EDC3 | I/O, O | yes | disabled | yes | byte 3 |
| RESET_n | in | yes | yes | yes | asynchronous full chip reset; low disables all ODT and drivers |
| MF | in | yes | yes | yes | tie to VSSQ (0) or VDDQ (1); swaps ball locations |
| SEN | in | yes | yes | yes | scan enable (boundary scan not modelled) |
| ZQ | ref | yes | yes | yes | 120 ohm external reference |
| VREFC, VREFD | supply | yes | yes | yes | reference voltages (not modelled electrically) |
| VPP, VDD, VDDQ, VSS, VSSQ | supply | yes | yes | yes | |

Disabled bytes of an x16 device are Hi-Z, non-terminating (clause 9.5). The bytes enabled in x16 mode are 0 and 2 for MF = 0 and 1 and 3 for
MF = 1 (clause 5.2 text after Table 11, WDM mapping Tables 20 / 21).

## x32 / x16 / MF strap (clause 9.5 Table 70)

| Mode | MF | EDC1 (MF=0) or EDC2 (MF=1) at RESET_n rising |
|---|---|---|
| x16 non-mirrored | VSSQ | VSSQ |
| x32 non-mirrored | VSSQ | VDDQ (terminated by the system or controller) |
| x16 mirrored | VDDQ | VSSQ |
| x32 mirrored | VDDQ | VDDQ |

The width is latched with RESET_n rising and cannot change in normal operation (clause 3.2 step 3). In the model the strap is the input
`edc_strap` of `PinsIn` (the EDC pin as an input while RESET_n rises) and `mf`; a mismatch with the configuration is the rule `cfg(strap)`.

Clamshell (two x16 devices, one MF = 0 and one MF = 1, sharing CK, the command pins and the address bus) is steered by CS_n and by the MR15
mode register enable bits (MRE, clause 6.11): `crates/gddr5/tests/clamshell.rs`.

## Ball-name pairing of the address pins (MF = 0)

First half (CK_t rising) / second half (CK_c rising): A10/A0, A9/A1, BA0/A2, BA3/A3, BA2/A4, BA1/A5, A11/A6, A8/A7, A12/A13 (Table 6, Figure 103).
Table 60-like mirroring: with MF = 1 the command and address balls are exchanged (the pin NAMES keep their function; only the location moves), so a
board-level netlist, not the model, carries the mirror.

## Termination (clause 9.3 Table 68)

| Control | Register | Pins |
|---|---|---|
| ADD/CMD termination | MR1 A5:A4 | CS_n, RAS_n, CAS_n, WE_n, CKE_n, BA, A, ABI_n |
| Data termination | MR1 A3:A2 | DQ, DBI_n (byte 1 / 3 disabled in x16) |
| WCK termination | MR3 A9:A8 | WCK01_t/c, WCK23_t/c |
