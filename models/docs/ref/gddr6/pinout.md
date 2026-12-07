<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# GDDR6 pins (JESD250D §9)

```
# GDDR6 pins as modelled (JESD250D §9.5 Table 78 area, p.177; §9.7 x8 mode; §9.8 pseudo-channel mode)
common: CK_t CK_c RESET_n (and ZQ, VREFC, TEST pins: electrical / test, not modelled)
per channel (A, B): CKE_n CABI_n CA[10:0] (CA10 only for 24 Gb and 32 Gb; CA[9:0] otherwise) WCK0_t/c WCK1_t/c DQ[15:0] DBI0_n DBI1_n EDC0 EDC1
channel A byte 0 = DQ[7:0] DBI0_n EDC0 WCK0; byte 1 = DQ[15:8] DBI1_n EDC1 WCK1; same for channel B
x16 mode: both bytes of both channels active; x8 mode (clamshell, byte 0 of channel A and byte 1 of channel B active): selected by EDC1_A and EDC0_B at the rising edge of RESET_n (HIGH = x16, LOW = x8)
2-channel / pseudo-channel mode: CA6 of both channels at the rising edge of RESET_n (HIGH = 2 channel, LOW = PC)
CK termination: CA[5:4] at RESET_n rising; CA termination: CA[1:0]_A and CA[3:2]_B at RESET_n rising (Tables 3, 4)
```
