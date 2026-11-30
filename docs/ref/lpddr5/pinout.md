<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-5C for internal use; the specification itself is not reproduced. -->

# LPDDR5 / LPDDR5X pins and addressing (one channel)

Source: `JESD209-5C §2.2.1 Table 1 (p.3)`, `§2.2.2 Tables 2-3 (p.4)`, `§2.2.3 Tables 4-5 (p.8)`, `§2.2.4 Tables 6-9 (p.14-17)`.

## Pins (Table 1)
| Pin | Dir | Function |
|---|---|---|
| CK_t, CK_c | in | command clock; CA sampled at both crossings; CS sampled at the CK_t rising edge |
| CS | in | chip select, part of the command code; asynchronous in power-down / deep sleep |
| CA[6:0] | in | command/address |
| DQ[15:0] | io | data (x8 byte mode: DQ[7:0] only) |
| WCK0_t/c, WCK1_t/c | in | data clocks (one pair per byte), 2x or 4x CK; DQ is sampled at both WCK_t edges (write) and driven aligned to WCK (read) |
| RDQS0_t/c, RDQS1_t/c | io | read strobe; RDQS_t is the parity input for write link ECC |
| DMI[1:0] | io | per byte: data mask (DM), data bus inversion (DBI), link-ECC parity, read data copy flag |
| ZQ | ref | 240 ohm to VDDQ |
| RESET_n | in | asynchronous reset |

Per-byte pin functions by DBI / link-protection / RDQS mode: `§2.2.2 Tables 2-3 (p.4)` (MR20 OP[1:0] selects SE RDQS_t / SE RDQS_c / differential).

## Bank architectures (Table 4, Table 5, `§2.2.3.2`)
| Mode (MR3 OP[4:3]) | CA0 | CA1 | CA2 | CA3 | Banks | Native BL | LPDDR5X |
|---|---|---|---|---|---|---|---|
| BG (00B) | BA0 | BA1 | BG0 | BG1 | 4 x 4 | 16 (BL32 as two) | yes |
| 8B (01B) | BA0 | BA1 | BA2 | B4 (RD) / V | 8 | 32 | no |
| 16B (10B, default) | BA0 | BA1 | BA2 | BA3 | 16 | 16 | yes |

Operating range (`§2.2.3`): BG mode > 3200 Mbps; 8B any rate; 16B <= 3200 Mbps. BG <-> 16B switch by FSP while idle; to/from 8B a reset is needed
(different page size, `§2.2.3.3`).

## Addressing (Tables 6-9; row = density / (page x banks))
| | x16 BG/16B | x8 BG/16B | x16 8B | x8 8B |
|---|---|---|---|---|
| page size | 2048 B | 1024 B | 4096 B | 2048 B |
| column addresses (fetch boundaries) | C0-C5 (64) | C0-C5 | C0-C5 | C0-C5 |
| burst address bits | B0-B3 (B0-B2 = 0, not sent) | B0-B3 | B0-B4 | B0-B4 |
| rows, 2 Gb .. 32 Gb | 8192 x (density / 2 Gb) | 16384 x ... | 8192 x ... | 16384 x ... |

Densities 2, 3, 4, 6, 8, 12, 16, 24, 32 Gb (MR8 OP[5:2]); rows for the non-binary densities (3, 6, 12, 24 Gb) leave the quarter with the two top row bits
set invalid (Table 6 note 3: derived row counts 12288, 24576, 49152, 98304 for x16). The row address is R0..R16 (R17 for x8 and 8B x8), carried as
R14-R17 + R11-R13 in ACT-1 and R0-R10 in ACT-2 (Table 201).
