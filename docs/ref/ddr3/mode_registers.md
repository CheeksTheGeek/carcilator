<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-3F for internal use. -->
# DDR3 mode registers (JESD79-3F §3.4 Figures 9-12 pp.24, 27, 30, 32)

Machine-readable form: `mode_registers.toml`. Selected by BA1:BA0 on an MRS (BA2 and unused address bits RFU = 0).

| Reg | Field (bits) | Values |
|---|---|---|
| MR0 | BL (A1:A0) | 00 BL8 fixed, 01 BC4/BL8 on the fly, 10 BC4 fixed, 11 reserved |
| | RBT (A3) | 0 nibble sequential, 1 interleave |
| | CL (A6 A5 A4 A2) | 0010 = 5, 0100 = 6, 0110 = 7, 1000 = 8, 1010 = 9, 1100 = 10, 1110 = 11 (optional for 1600), 0001 = 12, 0011 = 13, 0101 = 14, others reserved |
| | TM (A7) | 0 normal, 1 manufacturer test |
| | DLL reset (A8) | 1 = reset, self-clearing |
| | WR (A11 A10 A9) | 000 = 16, 001 = 5, 010 = 6, 011 = 7, 100 = 8, 101 = 10, 110 = 12, 111 = 14 (must be >= RU(tWR / tCK)) |
| | PPD (A12) | 0 slow exit (DLL off in precharge power-down), 1 fast exit |
| MR1 | DLL enable (A0) | 0 enable, 1 disable |
| | DIC (A5 A1) | 00 RZQ/6, 01 RZQ/7, 1x reserved |
| | Rtt_Nom (A9 A6 A2) | 000 off, 001 RZQ/4, 010 RZQ/2, 011 RZQ/6, 100 RZQ/12, 101 RZQ/8, 11x reserved |
| | AL (A4 A3) | 00 off, 01 CL-1, 10 CL-2, 11 reserved |
| | Write leveling (A7) | 1 enable |
| | TDQS (A11) | 1 enable (x8 only) |
| | Qoff (A12) | 1 outputs disabled |
| MR2 | PASR (A2:A0) | 000 full, 001 half low, 010 quarter low, 011 1/8 low, 100 3/4 high, 101 half high, 110 quarter high, 111 1/8 high |
| | CWL (A5 A4 A3) | 000..111 = 5..12 |
| | ASR (A6) / SRT (A7) | A6 = A7 = 1 is illegal (Table 11) |
| | Rtt_WR (A10 A9) | 00 dynamic ODT off, 01 RZQ/4, 10 RZQ/2, 11 reserved |
| MR3 | MPR (A2), MPR location (A1:A0) | A2 = 1 reads the MPR; A1:A0 = 00 predefined pattern 0,1,0,1,0,1,0,1; others RFU |

Rules tied to the fields (all cited in `features.md`): CL and CWL must be a legal cell of the speed-bin matrix for the clock in use; WR >= RU(tWR/tCK); AL = CL-1 / CL-2 follows the programmed CL; Rtt_Nom RZQ/12 and RZQ/8 only if
RTT_Nom is unused during writes; dynamic ODT and RTT_Nom not supported with the DLL off; TDQS must be 0 on x4/x16; MR0 A7 = 1 (test mode) has no specified function; BA2 and RFU address bits must be 0.
