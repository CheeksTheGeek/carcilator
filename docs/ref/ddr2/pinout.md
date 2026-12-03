<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Pins paraphrased from JEDEC JESD79-2F for internal use. -->
# DDR2 pins and addressing (JESD79-2F §2.3 Table 1, §2.4 Tables 2-7)

| Pins | x4 | x8 | x16 |
|---|---|---|---|
| CK, CK#, CKE, CS#, RAS#, CAS#, WE#, ODT | yes | yes | yes |
| BA0-BA2 | BA0-BA1 below 1 Gb | same | same |
| A0-A15 | row up to A15, A10/AP | same | same |
| DQ | DQ3-0 | DQ7-0 | DQ15-0 |
| DQS / DQS# | DQS, DQS# | DQS, DQS# | LDQS, LDQS#, UDQS, UDQS# |
| DM | DM | DM / RDQS (one ball), RDQS# | LDM, UDM |

DQS# is disabled by EMR(1) A10; RDQS / RDQS# replace DM on an x8 with EMR(1) A11. The model's `ODT_STATE` extra reports the termination per byte lane (not a JEDEC pin).

| Density | banks | rows (x4 / x8 / x16) | columns (x4 / x8 / x16) | page |
|---|---|---|---|---|
| 256 Mb | 4 | 13 / 13 / 13 | 11 / 10 / 9 | 1 KB |
| 512 Mb | 4 | 14 / 14 / 13 | 11 / 10 / 10 | 1 KB (x16 2 KB) |
| 1 Gb | 8 | 14 / 14 / 13 | 11 / 10 / 10 | 1 KB (x16 2 KB) |
| 2 Gb | 8 | 15 / 15 / 14 | 11 / 10 / 10 | 1 KB (x16 2 KB) |
| 4 Gb | 8 | 16 / 16 / 15 | 11 / 10 / 10 | 1 KB (x16 2 KB) |
