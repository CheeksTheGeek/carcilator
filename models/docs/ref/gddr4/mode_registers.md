<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# GDDR4 mode registers (3.11.5.8 R16.01 s4, Figures 3-6; machine-readable form: mode_registers.toml)

Programmed by MRS (BA2:BA0 selects the register; A12:A0 is the op-code, two address cycles: cycle 1 A12:A8, cycle 2 A7:A0).

| Register | BA2:BA0 | Fields |
|---|---|---|
| MR | 000 | A2:A0 WR (000 16, 001 18, 010 20, 011 6, 100 8, 101 10, 110 12, 111 14); A6:A3 CL (0000 16 .. 0110 22, 0111 7, 1000 8 .. 1111 15); A7 test mode; A8 DLL reset (self-clearing); A11:A9 WL (001 1 .. 111 7, 000 RFU); A12 RFU |
| EMR | 001 | A1:A0 driver (00 auto calibration, 10 nominal); A3:A2 DQ termination (00 all off, 01 DQ off, 10 1/4 ZQ, 11 1/2 ZQ); A6:A4 preamble (000 1 .. 100 5 tCK, others RFU); A7 DLL (0 enable, 1 disable); A8 read DBI; A9 write DBI; A10 DBI mode (0 DC, 1 AC); A11 vendor ID; A12 RFU |
| EMR2 | 010 | A5:A3 OCD termination/pull-up offset, A2:A0 OCD pull-down driver offset (000 0, 001 +1, 010 +2, 011 +3, 100 -4, 101 -3, 110 -2, 111 -1); A11:A6 RAS (tRAS in clocks, 1-63); A12 RFU |
| EMR3 | 011 | A5 LPTERM; A7:A6 DRAM info (00 vendor ID, 01 PERR_Info, 1x vendor specific); A8 parity reset (self-clearing); A9 parity enable; A11:A10 parity mask (00 DQ[7:0], 01 DQ[15:8], 10 DQ[23:16], 11 DQ[31:24]); A4:A0, A12 RFU |

No register has a defined reset value except EMR[A3:A2] (01, 10 or 11) and EMR3[A5] = 0 (s3). The DLL is off at power-up (s6.8).
Sources and printed-spec anomalies are in mode_registers.toml (`select_note`, PMASK note, OCD group order).
