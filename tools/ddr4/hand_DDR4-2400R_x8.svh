// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
// Timing values of the reference controller typed in BY HAND from JESD79-4C for ONE grade: DDR4-2400R (CL-nRCD-nRP 16-16-16), x8 (1 KB page),
// 8 Gb, tCK(avg) = 833 ps (0.8333 ns, rounded to 1 ps by 13.5). They replace the values of the generated ddr4_params.svh (which come from the
// same ddr4 tables the device model checks with) so that a table error shared by the model and the controller shows up as a violation.
// Every nCK value is the spec's own ns/nCK expression converted with the preferred integer algorithm of 13.5 (p.247):
//     nCK = truncate(((parameter_ps * 1000) / tCK_ps + 974) / 1000)     (and max(nCK, ns) rows take the larger).
// Citations are `Table (page)` of JESD79-4C (printed page numbers). Used by tools/ddr4/build.sh -H (apply_hand.py).
localparam int P_TRCD    = 16;    // Table 147 (p.206): DDR4-2400R tRCD(min) 13.32 ns -> 16 nCK
localparam int P_TRP     = 16;    // Table 147 (p.206): tRP(min) 13.32 ns -> 16
localparam int P_TRAS    = 39;    // Table 147 (p.206): tRAS(min) 32 ns -> 39
localparam int P_TRC     = 55;    // Table 147 (p.206): tRC(min) 45.32 ns -> 55
localparam int P_TRRD_S  = 4;     // Table 170 (p.241): tRRD_S(1K) max(4 nCK, 3.3 ns) -> max(4, 4) = 4
localparam int P_TRRD_L  = 6;     // Table 170 (p.241): tRRD_L(1K) max(4 nCK, 4.9 ns) -> max(4, 6) = 6
localparam int P_TFAW    = 26;    // Table 170 (p.241): tFAW_1K max(20 nCK, 21 ns) -> max(20, 26) = 26
localparam int P_TCCD_S  = 4;     // Table 170 (p.241): tCCD_S 4 nCK
localparam int P_TCCD_L  = 6;     // Table 170 (p.241): tCCD_L max(5 nCK, 5 ns) -> max(5, 6) = 6
localparam int P_TWTR_S  = 3;     // Table 170 (p.241): tWTR_S max(2 nCK, 2.5 ns) -> max(2, 3) = 3
localparam int P_TWTR_L  = 9;     // Table 170 (p.241): tWTR_L max(4 nCK, 7.5 ns) -> max(4, 9) = 9
localparam int P_TWR     = 18;    // Table 170 (p.241): tWR 15 ns -> 18
localparam int P_TRTP    = 9;     // Table 170 (p.241): tRTP max(4 nCK, 7.5 ns) -> max(4, 9) = 9
localparam int P_TRFC    = 421;   // Table 43 (p.41): tRFC1(min) 350 ns for 8 Gb -> 421
localparam int P_TMRD    = 8;     // Table 170 (p.241): tMRD 8 nCK
localparam int P_TMOD    = 24;    // Table 170 (p.241): tMOD max(24 nCK, 15 ns) -> 24
localparam int P_TXPR    = 433;   // Table 170 (p.243): tXPR max(5 nCK, tRFC(min) + 10 ns) = 360 ns -> 433
localparam int P_TZQINIT = 1024;  // Table 170 (p.243): tZQinit 1024 nCK
localparam int P_TZQOPER = 512;   // Table 170 (p.243): tZQoper 512 nCK
localparam int P_TZQCS   = 128;   // Table 170 (p.243): tZQCS 128 nCK
localparam int P_TXS     = 433;   // Table 170 (p.242): tXS tRFC(min) + 10 ns = 360 ns -> 433
localparam int P_TXSDLL  = 768;   // Table 170 (p.242): tXSDLL = tDLLK(min) = 768 nCK
localparam int P_TDLLK   = 768;   // Table 170 (p.241): tDLLK(min) 768 nCK at DDR4-2400
localparam int P_TXP     = 8;     // Table 170 (p.243): tXP max(4 nCK, 6 ns) -> 8
localparam int P_TCKE    = 6;     // Table 170 (p.243): tCKE max(3 nCK, 5 ns) -> 6
localparam int P_TCKESR  = 7;     // Table 170 (p.243): tCKESR tCKE(min) + 1 nCK -> 7
localparam int P_TCKSRE  = 12;    // Table 170 (p.243): tCKSRE max(5 nCK, 10 ns) -> 12
localparam int P_TCKSRX  = 12;    // Table 170 (p.243): tCKSRX max(5 nCK, 10 ns) -> 12
localparam int P_TPD     = 6;     // Table 170 (p.243): tPD tCKE(min) -> 6
localparam int P_TCPDED  = 4;     // Table 170 (p.242): tCPDED 4 nCK
localparam int P_TREFI   = 9363;  // Table 43 (p.41): tREFI(base) 7.8 us -> 7 800 000 / 833, rounded down (the interval between REFs must not exceed it)
