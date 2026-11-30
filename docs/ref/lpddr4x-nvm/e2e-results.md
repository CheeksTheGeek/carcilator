<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# E2E-LP4NVM results (`tools/lpddr4x-nvm/run_all.sh`)

Reference controller + SPI master (`rtl/lpddr4x_nvm_ref_ctrl`) against the die `lpddr4x_nvm_die` (crate `lpddr4x-nvm-carc`) under Carcilator (native codegen,
`--no-self-profile`). Each run: power-up, SPI erase of four sectors and programming of four rows (one over the quad program), SPI read-back, BAR, mode
registers, ZQ calibration, command bus training, RD DQ calibration, array reads of the protocol through the scoreboard (every beat), power-down and re-read,
temperature sensing (MR4), the BAR-violation interrupt (INT_n low, ISR set, data unknown, ISR cleared).

| protocol | BL | density | rate (MT/s) | result |
|---|---|---|---|---|
| Modified | 16 | 256 Mb | 3200 | PASS, 8 array reads, 1837 SPI transactions, 265 checks, `LPDDR4X-NVM VIOLATIONS: 0` |
| Modified | 16 | 256 Mb | 533 | PASS, 0 violations |
| Modified | 16 | 256 Mb | 4266 | PASS, 0 violations |
| Legacy | 16 | 256 Mb | 1600 | PASS, 0 violations |
| Modified | 32 | 256 Mb | 3200 | PASS, 489 checks, 0 violations |
| Modified + PRE-ACTIVATE | 16 | 256 Mb | 2133 | PASS, 0 violations |
| NVR | 16 | 256 Mb | 3200 | PASS, 0 violations |
| NVR | 32 | 256 Mb | 1066 | PASS, 489 checks, 0 violations |

Negative runs (`neg_list.tsv`, Modified BL16 3200): 40 deliberate one-step violations (command spacing, mode register, ZQ, power-down, command bus training,
read preamble training, SPI timing and protocol, power-up), each reported by exactly its rule id and no other; the bogus id 99 is rejected by the controller
(`NEG-UNKNOWN`), reports no rule, and the gate counts that as a pass of the self-test.
The encoder of the controller is generated from the model's Table 96 rows; `selfcheck` compares five cycles of it against a hand-typed header.
