<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Pins paraphrased from JEDEC JESD79F for internal use. -->
# DDR SDRAM pins and addressing (JESD79F pin descriptions, address assignment Table 1b)

| Pins | x4 | x8 | x16 |
|---|---|---|---|
| CK, CK#, CKE, CS#, RAS#, CAS#, WE# | yes | yes | yes |
| BA0, BA1 | 4 banks | 4 banks | 4 banks |
| A0-A13 | A10/AP; A12 on 256 Mb and up, A13 on 1 Gb | same | same |
| DQ | DQ3-0 | DQ7-0 | DQ15-0 |
| DQS | DQS | DQS | LDQS (DQ7-0), UDQS (DQ15-8) |
| DM | DM | DM | LDM, UDM |

No ODT, no DQS#, no RDQS. QFC# is an optional output not modelled.

| Density | rows | columns (x4 / x8 / x16) |
|---|---|---|
| 128 Mb | A0-A11 | 11 / 10 / 9 |
| 256 Mb | A0-A12 | 11 / 10 / 9 |
| 512 Mb | A0-A12 | 12 / 11 / 10 |
| 1 Gb | A0-A13 | 12 / 11 / 10 |
