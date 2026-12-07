<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-2F for internal use; the specification itself is not reproduced. -->

# LPDDR2 mode registers (JESD209-2F 3.5)

Cites: 3.5.1 Tables 17-20 (printed p.34-35) and the per-register definitions (p.35-45). Machine-readable twin: `mode_registers.toml`.
Access: R read-only, W write-only, R/W. Reads of RFU and write-only registers return undefined data with DQS toggling; writes to
read-only registers have no effect; RFU bits are written 0 and read 0 (notes 1-6 of Tables 17-20). MRR addresses `{CA1f-CA0f, CA9r-CA4r}`.

| MR | name | acc | fields (default after MRW Reset / Device Auto-Init) |
|---|---|---|---|
| 0 | Device Info | R | OP0 DAI (0 complete, 1 in progress), OP1 DI (0 SDRAM, 1 NVM), OP2 DNVI (DNV supported), OP4:3 RZQI (00 no self test, 01 ZQ to VDDCA/float, 10 shorted to GND, 11 self test passed; set by ZQ init) |
| 1 | Device Feature 1 | W | OP2:0 BL (010 = 4, 011 = 8, 100 = 16; default BL4), OP3 BT (0 sequential, 1 interleaved: SDRAM only), OP4 WC (0 wrap, 1 no wrap: SDRAM BL4 only), OP7:5 nWR (001 = 3 default, 010 = 4, 011 = 5, 100 = 6, 101 = 7, 110 = 8; reserved for NVM) |
| 2 | Device Feature 2 | W | OP3:0 RL & WL: 0001 = RL3/WL1 (default), 0010 = 4/2, 0011 = 5/2, 0100 = 6/3, 0101 = 7/4, 0110 = 8/4 |
| 3 | I/O Config-1 | W | OP3:0 DS: 0001 = 34.3 ohm, 0010 = 40 ohm (default), 0011 = 48, 0100 = 60, 0110 = 80, 0111 = 120 (optional) |
| 4 | Device Temperature | R | OP2:0 SDRAM refresh rate (000 low limit exceeded, 001 = 4x tREFI, 010 = 2x, 011 = 1x (<= 85 C), 101 = 0.25x no AC de-rating, 110 = 0.25x with AC de-rating, 111 high limit exceeded); NVM: temperature alert code; OP7 TUF (set when OP2:0 changed since the last read; a read of MR4 clears it; 0 at power-up) |
| 5 | Basic Config-1 | R | manufacturer ID (vendor) |
| 6 | Basic Config-2 | R | revision ID1 (vendor) |
| 7 | Basic Config-3 | R | revision ID2 (vendor) |
| 8 | Basic Config-4 | R | OP1:0 type (00 S4, 01 S2, 10 NVM), OP5:2 density (0000 64Mb, 0001 128Mb, 0010 256Mb, 0011 512Mb, 0100 1Gb, 0101 2Gb, 0110 4Gb, 1110 6Gb, 0111 8Gb, 1000 16Gb, 1001 32Gb), OP7:6 width (00 x32, 01 x16, 10 x8) |
| 9 | Test mode | W | vendor specific |
| 10 | Calibration | W | 0xFF ZQ init (tZQINIT), 0xAB ZQ long (tZQCL), 0x56 ZQ short (tZQCS), 0xC3 ZQ reset (tZQRESET); other values ignored |
| 11-15 | reserved | | RFU |
| 16 | PASR bank mask | W | S4: OP7:0 mask bit n = 1 blocks refresh of bank n in self refresh (4-bank devices use OP3:0); S2: OP1:0 PASR (00 full, 01 1/2, 10 1/4, 11 1/8 array) |
| 17 | PASR segment mask | W | S4 1 Gb and larger only: OP7:0 mask bit n = 1 blocks refresh of segment n (row address R12:10 for 1 Gb, R13:11 for 2/4/6 Gb, R14:12 for 8 Gb) |
| 18-19 | reserved | | |
| 20 | NVM geometry | R | OP2:0 RDB size (000 32 B .. 111 4096 B), OP3 RB number (0 four, 1 eight), OP5:4 tNVMDERATING (00 0 ns, 01 1.875, 10 3.75, 11 7.5) |
| 21 | NVM tRCD | R | OP3:0 first order (1 ns steps) + OP7:4 second order (16 ns steps) |
| 24 | Overlay window enable | R/W | OP0 OWE (write 1 = enable; read = status), OP1 OWD (write 1 = disable, OWE cleared; reads 0); only one bit per MRW; reset to 0 by Device Auto-Init |
| 25-27 | OW base address | R/W | MR25 = {a19..a13, 0}, MR26 = a27..a20, MR27 = {0000, a31..a28}; bits above the device range read 0 and accept only 0; changed only while OWE = 0 |
| 29 | NVM tDNV | R | OP3:0 + 16 x OP7:4 microseconds |
| 32 | DQ calibration pattern A | R | pattern 1 0 1 0 (Table 58) |
| 40 | DQ calibration pattern B | R | pattern 0 0 1 1 |
| 63 | Reset | W | any write: MRW Reset (3.4.1 step 3, 5.13.3): all MRs to defaults, DAI in progress for tINIT5, NVM overlay registers to defaults and all blocks locked, SDRAM array undefined |
| other | reserved / vendor / do-not-use | | |

Timing and state: MRW tMRW = 5 nCK, MRR tMRR = 2 nCK with BL4 on DQ[7:0] beat 0 (5.12); SDRAM MRW/Reset only with all banks idle, NVM from idle or active.
MR4 de-rating (note 7): SDRAM tRCD, tRC, tRAS, tRP, tRRD + 1.875 ns when OP2:0 = 110; NVM + tNVMDERATING.

## Defined here (not in the specification)
* MR4 temperature thresholds: the specification gives the code meanings but no thresholds. The model maps the case temperature T: T < -25 -> 000, -25 <= T < 0 -> 001, 0 <= T < 45 -> 010, 45 <= T <= 85 -> 011, 85 < T <= 95 -> 101, 95 < T <= 105 -> 110, T > 105 -> 111.
* DAI duration (`Options::dai_ps`): SDRAM completes inside tINIT5 (10 us); NVM is vendor specific.
* Vendor registers: MR5 manufacturer ID, MR6/MR7 revisions, MR9 test mode are configuration values.
