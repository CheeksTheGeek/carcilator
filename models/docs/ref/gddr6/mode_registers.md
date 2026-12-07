<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# GDDR6 mode registers (JESD250D §6)

MRS: CA[7:4] (R) = M[3:0], OP[3:0] = CA[3:0] (R), OP[11:4] = CA[7:0]... see `commands.md`. MR13/MR14 are vendor specific (reserved). Only MR0-MR12 and MR15 are defined. Values are decoded exactly as printed (Figures 30-50); RL/WR/CRCWL are spread over several registers (MR0 + MR8 + MR12). Generated from `mode_registers.toml`.

## MR0 (JESD250D §6 Figure 30, p.45)

| Bits | Field | Meaning | Encodings |
|---|---|---|---|
| OP[2:0] | WLmrs | write latency | 000 = 8; 001 = 9; 010 = 10; 011 = 11; 100 = 12; 101 = 5; 110 = 6; 111 = 7 |
| OP[6:3] | RL[3:0] | read latency low bits (RL = {MR12 OP3, MR8 OP8, MR0 OP[6:3]} + 5, codes 4..49 valid -> 9..54) |  |
| OP7 | TM | test mode (vendor; must be 0) |  |
| OP[11:8] | WR[3:0] | write recovery low bits (WR = {MR12 OP5, MR8 OP9, MR0 OP[11:8]} + 4, codes 0..47 valid -> 4..51) |  |

## MR1 (JESD250D §6 Figure 31, p.47)

| Bits | Field | Meaning | Encodings |
|---|---|---|---|
| OP[1:0] | DRV | driver strength | 00 = auto 60/40; 01 = auto 48/40; 10 = vendor; 11 = vendor |
| OP[3:2] | DTERM | data termination | 00 = disabled; 01 = 60 ohm; 10 = 120 ohm; 11 = 48 ohm |
| OP[5:4] | PLLRANGE | PLL/DLL range (vendor) |  |
| OP6 | CALUPD | calibration update | 0 = on; 1 = off |
| OP7 | PLLDLL | PLL/DLL enable | 0 = off; 1 = on |
| OP8 | RDBI | read DBI | 0 = on; 1 = off |
| OP9 | WDBI | write DBI | 0 = on; 1 = off |
| OP10 | CABI | command address bus inversion | 0 = on (default after reset); 1 = off |
| OP11 | PLLRST | PLL/DLL reset (self clearing) | 0 = no; 1 = yes |

## MR2 (JESD250D §6 Figure 32, p.49)

| Bits | Field | Meaning | Encodings |
|---|---|---|---|
| OP[2:0] | OCDPD | OCD pulldown driver offset | 000 = 0; 001 = 1; 010 = 2; 011 = 3; 100 = -4; 101 = -3; 110 = -2; 111 = -1 |
| OP[5:3] | OCDPU | OCD pullup driver offset | 000 = 0; 001 = 1; 010 = 2; 011 = 3; 100 = -4; 101 = -3; 110 = -2; 111 = -1 |
| OP[7:6] | SELFREF | self refresh rate | 00 = 32 ms; 01 = vendor; 10 = vendor; 11 = temperature controlled |
| OP8 | EDCMODE | EDC rate | 0 = full data rate; 1 = half data rate |
| OP9 | RDQS | RDQS mode (EDC pins act as read strobe; no CRC) | 0 = off; 1 = on |
| OP10 | CADTSRF | CA training with self refresh | 0 = off; 1 = on |
| OP11 | EDCHR | EDC hold rate | 0 = full data rate; 1 = half data rate |

## MR3 (JESD250D §6 Figure 34, p.52)

| Bits | Field | Meaning | Encodings |
|---|---|---|---|
| OP[2:0] | DQTERMOFF | data and WCK termination offset | 000 = 0; 001 = 1; 010 = 2; 011 = 3; 100 = -4; 101 = -3; 110 = -2; 111 = -1 |
| OP[5:3] | CATERMOFF | CA termination offset | 000 = 0; 001 = 1; 010 = 2; 011 = 3; 100 = -4; 101 = -3; 110 = -2; 111 = -1 |
| OP[7:6] | INFO | DRAM info readout | 00 = off; 01 = Vendor ID1; 10 = temperature readout; 11 = Vendor ID2 |
| OP[9:8] | WRSCALE | WR scaling | 00 = 1x; 01 = 2x; 10 = 3x; 11 = RFU |
| OP[11:10] | BG | bank groups | 00 = off (tCCDL = tCCDS = 2 tCK); 01 = off; 10 = on, tCCDL = 4 tCK; 11 = on, tCCDL = 3 tCK |

## MR4 (JESD250D §6 Figure 35, p.54)

| Bits | Field | Meaning | Encodings |
|---|---|---|---|
| OP[3:0] | EDCHOLD | EDC hold pattern (reset 1111); OP0 is burst position 0 |  |
| OP[8:7] | CRCRL | CRC read latency | 00 = 4; 01 = 1; 10 = 2; 11 = 3 |
| OP9 | RDCRC | read CRC | 0 = on; 1 = off |
| OP10 | WRCRC | write CRC | 0 = on; 1 = off |
| OP[6:4] | CRCWL[2:0] | CRC write latency low bits, code {MR12 OP4, OP6, OP5, OP4}: x000 15, x001 16, 0010 RFU, 0011 10, 0100 11, 0101 12, 0110 13, 0111 14, 1010 17, 1011 18, 1100 19, 1101 20, 1110 21, 1111 RFU |  |
| OP11 | EDCINV | EDC hold pattern invert for EDC1 | 0 = not inverted; 1 = inverted |

## MR5 (JESD250D §6 Figure 36, p.56)

| Bits | Field | Meaning | Encodings |
|---|---|---|---|
| OP0 | LP1 | low power mode 1 (relaxed core timing, optional) | 0 = off; 1 = on |
| OP1 | LP2 | WCK receivers off in power-down (WCK2CK training needed on exit) | 0 = off; 1 = on |
| OP2 | LP3 | no RDTR/WRTR/LDFF/temperature readout during REFab | 0 = off; 1 = on |
| OP[5:3] | PLLBW | PLL/DLL bandwidth (vendor) |  |
| OP[11:6] | RAS | tRAS in clocks (0 = RFU, 1..63) |  |

## MR6 (JESD250D §6 Figure 37, p.58)

| Bits | Field | Meaning | Encodings |
|---|---|---|---|
| OP[6:0] | VREFD | VREFD level, 0..95 = 0.490 + 0.005 x n VDDQ; 96..127 not valid |  |
| OP[11:7] | PINSUB | pin sub-address: 0..7 DQ0..7, 8 DBI0_n, 0x10..0x17 DQ8..15, 0x18 DBI1_n, byte-wide codes 0x0F (byte 0) / 0x1F (byte 1), TX EQ 0x0A / 0x1A |  |

## MR7 (JESD250D §6 Figure 42, p.63)

| Bits | Field | Meaning | Encodings |
|---|---|---|---|
| OP0 | WCKAP | WCK2CK alignment point | 0 = at the phase detector; 1 = at the balls |
| OP1 | HIBERNATE | hibernate self refresh with the next SRE (self clearing) | 0 = off; 1 = on |
| OP2 | PLLDELC | PLL delay compensation | 0 = off; 1 = on |
| OP3 | LFMODE | low frequency mode | 0 = off; 1 = on |
| OP4 | AUTOSYNC | WCK2CK auto synchronization | 0 = off; 1 = on |
| OP5 | DQPRE | DQ preamble | 0 = off; 1 = on |
| OP6 | HALFVREFC | half VREFC | 0 = 0.7 x VDDQ / programmed; 1 = 0.5 x VDDQ |
| OP7 | HALFVREFD | half VREFD | 0 = programmed VREFD and DFE; 1 = 0.5 x VDDQ |
| OP[9:8] | VDDRANGE | VDD range | 00 = default |
| OP[11:10] | DCC | duty cycle corrector | 00 = off; 01 = start; 11 = hold |

## MR8 (JESD250D §6 Figure 43, p.65)

| Bits | Field | Meaning | Encodings |
|---|---|---|---|
| OP[1:0] | CATERM_L | CAL termination | 00 = disabled; 01 = 60 ohm; 10 = 120 ohm |
| OP[3:2] | CATERM_H | CAH termination | 00 = disabled; 01 = 60 ohm; 10 = 120 ohm; 11 = 240 ohm |
| OP4 | CATO | CA termination override | 0 = off; 1 = on |
| OP5 | EDCHIZ | EDC Hi-Z | 0 = off; 1 = on |
| OP6 | CKAC | CK auto calibration during REFab | 0 = disabled; 1 = enabled |
| OP7 | REFP2B | per-bank (0) or per-2-bank (1) refresh | 0 = REFpb; 1 = REFp2b |
| OP8 | RLEHF | read latency extra high frequency (RL bit 4) |  |
| OP9 | WREHF | write recovery extra high frequency (WR bit 4) |  |
| OP[11:10] | CKTERM | CK termination | 00 = value at RESET; 01 = 60 ohm; 10 = 120 ohm; 11 = disabled |

## MR9 (JESD250D §6 Figure 38, p.59)

| Bits | Field | Meaning | Encodings |
|---|---|---|---|
| OP[3:0] | DFE | decision feedback equalization, +- 0.5% VDDQ per step (0 = off, 15 = +-7.5%) |  |
| OP[11:7] | PINSUB | pin sub-address (as MR6) |  |

## MR10 (JESD250D §6 Figure 44, p.67)

| Bits | Field | Meaning | Encodings |
|---|---|---|---|
| OP[3:0] | VREFCOFF | VREFC offset | 0000 = 0; 0001 = 1; 0010 = 2; 0011 = 3; 0100 = 4; 0101 = 5; 0110 = 6; 0111 = 7; 1000 = 0; 1001 = -7; 1010 = -6; 1011 = -5; 1100 = -4; 1101 = -3; 1110 = -2; 1111 = -1 |
| OP[5:4] | WCKINV0 | WCK inversion / quad shift byte 0 | 00 = 0 deg; 01 = 90 deg; 10 = 180 deg; 11 = 270 deg |
| OP[7:6] | WCKINV1 | WCK inversion / quad shift byte 1 | 00 = 0 deg; 01 = 90 deg; 10 = 180 deg; 11 = 270 deg |
| OP8 | WCK2CK | WCK2CK training | 0 = off; 1 = on |
| OP9 | WCKRATIO | WCK ratio | 0 = half data rate (WCK DDR); 1 = quarter data rate (WCK QDR) |
| OP[11:10] | WCKTERM | WCK termination | 00 = disabled; 01 = 60 ohm; 10 = 120 ohm; 11 = reserved |

## MR11 (JESD250D §6 Figure 46, p.69)

| Bits | Field | Meaning | Encodings |
|---|---|---|---|
| OP[7:0] | PASRBANK | PASR 2-bank mask (bit n masks banks 2n, 2n+1 from refresh in self refresh) |  |
| OP[11:8] | PASRSEG | PASR row segment mask (R[MSB:MSB-1]) |  |

## MR12 (JESD250D §6 Figure 47, p.71)

| Bits | Field | Meaning | Encodings |
|---|---|---|---|
| OP0 | VDDQOFF | hibernate self refresh with VDDQ off (optional) | 0 = disabled; 1 = enabled |
| OP1 | P2BR | REFp2b don't-care bank address bit | 0 = BA0; 1 = BA3 |
| OP2 | PRBS | pseudo random EDC pattern (optional, vendor) | 0 = disabled; 1 = enabled |
| OP3 | RLEHF2 | read latency extra high frequency 2 (RL bit 5) |  |
| OP4 | CRCWLEHF | CRC write latency extra high frequency |  |
| OP5 | WREHF2 | write recovery extra high frequency 2 (WR bit 5) |  |

## MR15 (JESD250D §6 Figure 50, p.74)

| Bits | Field | Meaning | Encodings |
|---|---|---|---|
| OP0 | MREA | MRS to MR0-MR14 blocked for channel A (evaluated by channel A only) | 0 = not blocked; 1 = blocked |
| OP1 | MREB | MRS to MR0-MR14 blocked for channel B (evaluated by channel B only) | 0 = not blocked; 1 = blocked |
| OP[3:2] | CADT | command address training | 00 = off; 01 = CA[9:0] rising edge; 10 = CA[9:0] falling edge; 11 = CABI_n and CA10 |

## Initial values

No mode register has a defined default except: CABI (MR1 OP10 = 0 = on), CA termination, CK termination at RESET (§6.2, §6.9), the EDC hold pattern (MR4 OP[3:0] = 1111, §6.5), MR1 OP[3:0], OP6 and OP10 = 0, MR2 OP10 = 0, MR7 OP6 = 0, MR8 OP4 = 0, MR10 OP[11:10], OP[3:0] = 0. The model treats every other bit as never written (reads of its meaning before the first MRS are X in the sense of README Resolved #5).
