<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-3F for internal use. -->
# DDR3 command truth table (JESD79-3F §4.1 Table 6 pp.33-34, §4.2 Table 7 pp.35-36)

Machine-readable form: `commands.toml` (`[[command]]` 27 rows incl. the two-form SRX/PDE/PDX, 12 `[[cke_row]]`). CS#, RAS#, CAS#, WE# at the rising CK edge with CKE(N-1), CKE(N):

| Command | CS# RAS# CAS# WE# | BA | A12 | A10 | CKE prev -> cur |
|---|---|---|---|---|---|
| MRS | L L L L | MR select | op | op | H H |
| REF | L L L H | - | - | - | H H |
| SRE | L L L H | - | - | - | H L |
| SRX | L H H H, or H | - | - | - | L H |
| PRE / PREA | L L H L | BA / - | - | L / H | H H |
| ACT | L L H H | BA | row | row | H H |
| WR / WRS4 / WRS8 | L H L L | BA | V / L / H | L | H H |
| WRA / WRAS4 / WRAS8 | L H L L | BA | V / L / H | H | H H |
| RD / RDS4 / RDS8 | L H L H | BA | V / L / H | L | H H |
| RDA / RDAS4 / RDAS8 | L H L H | BA | V / L / H | H | H H |
| NOP | L H H H | - | - | - | H H |
| DES | H X X X | - | - | - | H H |
| PDE / PDX | L H H H, or H | - | - | - | H L / L H |
| ZQCL / ZQCS | L H H L | X | X | H / L | H H |

Notes carried into the model: reads and writes cannot be terminated or interrupted (note 5); the CKE pin is the only difference between NOP/DES, PDE, PDX, SRE, SRX (notes 6-9, 12); NOP and DES are equivalent (notes 10, 11);
only NOP/DES are valid for power-down entry/exit and self-refresh exit (Table 7 notes 11, 12); a CKE transition needs CKE held until 1 nCK before tCKE is met (Table 7 note 6); self refresh is entered from all-banks-idle only (note 9).
Burst selection: WR/RD (fixed length MR0 A1:A0 = 00 or 10, A12 ignored); WRS4/RDS4 and WRS8/RDS8 are the on-the-fly forms (MR0 A1:A0 = 01), selected by A12 (L = BC4, H = BL8).
