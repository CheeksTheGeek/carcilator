<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD212C.01 for internal use; the specification itself is not reproduced. -->

# GDDR5 functional rules the model implements (JESD212C.01)

Status: **modelled** = state and timing behaviour at the pins; **checked** = a named rule (crates/gddr5/src/rules.rs) reports violations;
**recorded** = the register is stored and decoded but has no digital effect; **not modelled** = analog / electrical / vendor behaviour.

| Feature | Clause | Behaviour in the model | Status |
|---|---|---|---|
| Clocking: CK commands SDR, address DDR; WCK = 2 x CK, data DDR on WCK; data rate 4 / tCK | 2.4 | UI = tCK / 4; every UI boundary is a WCK_t or WCK_c rising crossing | modelled |
| Power-up / reset sequence | 3.1 Fig 3-4, 3.2 Fig 5 | RESET_n low >= 200 us (power-up) / 100 ns; CKE_n and the EDC1/EDC2 strap latched at RESET_n rising with tATS / tATH; first command after tINIT2 must be PRECHARGE ALL | checked |
| Vendor ID | 3.3 Tables 2-5 | MR3 A7:A6 = 01 drives bits [3:0] code, [7:4] revision, [9:8] density, [11:10] FIFO depth, [13:12] density high on DQ0-7 / DQ16-23 (MF = 0) or DQ24-31 / DQ8-15 (MF = 1), replicated on the other two bytes in x32 | modelled |
| Addressing, 16 / 8 banks, density row / column bits | 4.1 Tables 6-7 | rows 12-14 bits, columns A0-A5 (A6, A7), bank BA0-BA3; out-of-range address is `addr(range)` | checked |
| Address bus inversion | 4.2 | MR1 A10 = 0 and ABI_n low at a CK edge inverts the nine address pins of that half | modelled |
| Bank groups | 4.3 Tables 8-9 | MR3 A11 enables; tCCDL 3 / 4 tCK (A10), tRRDL, tWTRL, tRTPL | checked |
| Address training | 5.2 Tables 10-11 | MR15 A10 enters; the special READ (RAS_n H, CAS_n L, WE_n H) returns the raw first half on the even and the raw second half on the odd DQ / DBI_n; only that READ, MRS and NOP allowed | checked |
| WCK2CK training | 5.3 Tables 12-13, Figures 12-17 | MR3 A4; per WCK pair a divide-by-2 circuit toggles at WCK_t rising; at every CK_t rising edge EDC0 (WCK01) / EDC2 (WCK23) carry the EDC hold pattern if the divided clock is high (early) and its inverse if low (late), X within the same eval as the crossing (aligned); MR3 A2 / A3 invert; WCK stop (WCK_t low, WCK_c high >= tWCK2MRS) resets the dividers; exit sets the data synchronizers (|offset| <= tWCK2CKSYNC), resets the FIFO pointers | modelled, checked |
| Alignment point at the pins (MR6 A0) | 5.3 | recorded; a change requires retraining | recorded |
| Read training LDFF / RDTR | 5.4 Table 14, Figures 18-21 | LDFF loads one burst position (A0-A7 DQ0-7, A9 DBI, BA3 EDC, BA2-BA0 position), replicated to all bytes; position 7 commits one stage of the FIFO (depth 4-6); RDTR reads it with CL latency, EDC data with CL + CRCRL | modelled, checked |
| Write training WRTR / RDTR | 5.5 Table 15, Figures 22-23 | WRTR captures a burst into the FIFO (CRC into the EDC FIFO when WRCRC) | modelled, checked |
| Mode registers MR0-MR8, MR11, MR15 | 6 | fields decoded, reserved codes `MR(reserved)`, unprogrammed use `MR(unset)`, MRE bits (MR15 A8 / A9) gate MR0-14 per device | modelled |
| Commands | 7.1 Table 17 | decode by RAS_n / CAS_n / WE_n, A11 / A10 / A8; NOP = DES | modelled |
| Activation, bank restrictions | 7.5-7.6 | tRCD*, tRC, tRAS, tRRD, tFAW, t32AW | checked |
| WRITE (WOM), WL = WLmrs (ideal alignment), burst 8, data capture at the WCK crossings, DBI decode | 7.7 | tDIVW window around each crossing, X on DQ inside a burst is `x_pin` | modelled, checked |
| Write data mask WDM / WSM | 7.8 Tables 18-24 | the mask is sent on the address pins in the cycle(s) after the command (DM = 1 inhibits); x32 / x16 non-mirrored / mirrored byte maps | modelled |
| READ, CL = CLmrs, burst 8, read DBI encode (more than 4 zeros -> inverted), post-burst drive 1 then ODT | 7.9 | | modelled |
| DQ read preamble | 7.10 Figure 67 | MR7 A5: 4 UI of 0101 / 1010 before a non-gapless burst | modelled |
| EDC CRC-8 | 7.12 Figures 71-72, Tables 25-27 | polynomial x^8+x^2+x+1, seed 0, 72 bits per byte lane (D[8 pin + UI], D[64 + UI] = DBI_n; DBI_n = 1 when DBI is off); EDC bit k is CRC[k]; latency CL + CRCRL (read), WL + CRCWL (write); `tools/gddr5/check_crc.py` proves the LFSR equals the printed equations | modelled |
| EDC hold pattern, EDC13 invert, EDC Hi-Z, RDQS mode | 6.5, 7.12 Table 27, 7.21 | hold pattern bit k at UI phase k of every CK cycle; EDC1/3 inverted with MR4 A11; MR8 A2 releases; RDQS: 1010 strobe with 4 UI preamble | modelled |
| Precharge, auto precharge | 7.13-7.14 | tRAS / tRTP / tWR before the internal precharge, then tRP (tDAL for WRITE with auto precharge) | checked |
| Refresh, per-bank refresh | 7.15 | tRFC, tRFCPB, tRREFD, at most 8 postponed (9 x tREFI maximum), tABREF, the REFPB cycle over all banks | checked |
| Self refresh | 7.16 | SRE with all banks idle; tCKSRE, tCKSRX, tXS; WCK2CK training required after exit | checked |
| PASR | 7.17 | MR11: masked 2-bank groups / row segments lose their data in self refresh (cells read as never written) | modelled |
| Power-down | 7.18 | PDE / PDX, tCPDED, tPD, tPD(max), tXPN; LP2 stops the EDC hold pattern in power-down | checked |
| Low frequency modes, DVS, DCC, PLL standby / fast lock | 7.20, 7.23, 7.25, 6.8 | MR bits recorded; fast lock shortens tLK | recorded |
| Temperature sensor | 7.24 Table 38 | MR3 A7:A6 = 10 drives (T + 40) / 2 on DQ[7:0] (MF = 0) or DQ[31:24] (MF = 1) | modelled |
| Boundary scan, I/O drivers, POD levels, ZQ calibration | 8, 10 | not modelled (termination values are reported in `PinsOut::rtt_dq`) | not modelled |
