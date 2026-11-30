<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD326-4A for internal use; the specification itself is not reproduced. -->
# LPDDR4X-NVM pins (JESD326-4A §2, Table 1, pp.2-7)

Single channel x16 die; SPI port and device-level pins in addition to the LPDDR4X interface.

| Pin | Dir | Function (cited) |
|---|---|---|
| CK_t, CK_c | in | LPDDR4X clock; CA sampled at the CK_t rising / CK_c falling crossing (Table 1) |
| CKE[1:0] | in | clock enable, part of the command code; CKE[0] is CKE in a single-die package |
| CS[1:0] | in | chip select, part of the command code; CS[0] in a single-die package |
| CA[5:0] | in | command/address (Table 96) |
| DQ[15:0] | I/O | read data; inputs during CBT (DQ[6:0] = VREFCA, DQ[13:8] output the captured CA) |
| DQS[1:0]_t/_c | out | read strobes (inputs on byte 0 during CBT) |
| ECCO[1:0] | out | ECC syndrome output per byte lane (re-purposed DMI), Hi-Z when MR3 OP6 = 0 |
| ZQ[1:0] | ref | 240 ohm +-1% to VDDQ per die |
| VDDQ VDD1 VDD2 VDDQ_SPI VSS VSSQ | supply | VDD1 3.0 or 1.8 V; VDDQ_SPI 1.8 / 1.2 / 1.1 V; not simulated |
| LP4RST_n | in | resets the LPDDR4X interface, no weak pull-up |
| DEVRST_n | in | device reset (re-initiates POR), weak pull-up |
| INT_n | out | open drain interrupt, weak internal pull-up |
| SPI_CS_n, SPI_CK | in | SPI chip select (low enabled) and clock (the table prints "SPI_CK_n"; the figure and §10 say SPI_CK) |
| SPI_DQ[3:0] | I/O | SPI data: DQ[0] = SI and command/address in x1, DQ[1] = SO; DQ[3:0] in 1S-1S-4S data |
| DIE_NUM | in | die select of a two-die package (VSS = rank 0, VDDQ_SPI = rank 1); the model is single die |

Packages: 123-ball 1CHx16 (MO-216, 0.80 mm), Table 1 note 1 (stacked die: consult the manufacturer). Balls ZQ0/ZQ1, CS0/CS1, CKE0/CKE1 as printed.
Models: the shell `lpddr4x_nvm_<density>Gb_<proto>` exposes exactly these pins (single die: CS, CKE, ZQ not duplicated), plus the simulation-control `TEMP_C` input.
Density 128 Mb .. 32 Gb: 8 banks, row size 32 B (BL16) or 64 B (BL32), MR8; addressing Table 2 (docs/ref/lpddr4x-nvm/features.md).
