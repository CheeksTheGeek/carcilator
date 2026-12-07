<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-4C for internal use; the specification itself is not reproduced. -->
# DDR4 mode registers MR0-MR6, MRS access rules, and MPR

Sources: JESD79-4C §3.4.1 (pp.15-18), §3.5 Tables 13-34 (pp.18-28), §4.10 (pp.43-54). Page convention: the "Page N" line in the pdftotext output is a page header; PDF page index = printed page + 8. Machine-readable form with every encoding: `mode_registers.toml`. Timing diagrams (Figures 9-11, 19-26) are not transcribed.

## MR selection and common fields

Every MRS drives BG1 = 0 (RFU), selects the register with {BG0, BA1, BA0}, and A17 = 0 (RFU). Opcode bits are on A13..A0 (A17 reserved, Table 35 note 12).

| BG0,BA1,BA0 | Register |
|---|---|
| 000 | MR0 |
| 001 | MR1 |
| 010 | MR2 |
| 011 | MR3 |
| 100 | MR4 |
| 101 | MR5 |
| 110 | MR6 |
| 111 | RCW: the DRAM ignores the MRS and does not respond (MR1 table labels it RCW3, others RCW1) |

MR7 accesses are ignored (p.28). Entering an RFU code leaves DRAM operation undefined. Every MR except where marked has the three common rows (BG1 RFU, MR select, A17 RFU); the field counts in the report include them.

## Access rules (§3.4.1)

- Seven MRs, written by MRS. Not all have defined defaults, so initialize all after power-up/reset; rewrite any time in normal operation.
- Each MRS rewrites the whole register: all address fields of the accessed MR must be respecified.
- MRS and DLL reset do not affect array contents.
- MRS only when idle: all banks precharged (tRP met), no bursts in progress, CKE high.
- tMRD: minimum MRS-to-MRS spacing. Not applied before the next MRS for: Gear Down, C/A Parity Latency, CS to Command/Address Latency, Per DRAM Addressability, VrefDQ training value/mode/range (each has its own procedure).
- tMOD: minimum MRS-to-non-MRS (DES excluded). Not applied for: DLL Enable and DLL Reset; VrefDQ training value, internal Vref monitor, VrefDQ training mode and range; Gear Down; Per DRAM Addressability; Maximum Power Saving mode; CA Parity mode.
- Settings that change command/address/control input behaviour: next MRS only after that function's update completes.
- ODT: if an MRS changes (or RTT_NOM is enabled and the MRS touches) any of DLL control for precharge power-down, AL/CL, DLL enable/disable, CWL, CA Parity mode, Gear Down, RTT_NOM, then ODT must be low at least DODTLoff+1 clocks before the MRS and stay low until tMOD expires. If none of those values change, ODT need not be low. If RTT_NOM is disabled before and after, ODT is a don't care. ODT may be high again after tMOD.
- (JESD79-4C §3.4.1 Figs 9-11 notes, pp.15-17.)

## MR0 (Table 13, p.18)

| Bits | Field | Encoding |
|---|---|---|
| A13, A11, A10, A9 | WR and RTP (cycles, Table 14) | A13 A11 A10 A9: 0000 WR10/RTP5; 0001 12/6; 0010 14/7; 0011 16/8; 0100 18/9; 0101 20/10; 0110 24/12; 0111 22/11; 1000 26/13; 1001-1111 Reserved |
| A8 | DLL Reset | 0 No, 1 Yes |
| A7 | TM | 0 Normal, 1 Test |
| A12, A6, A5, A4, A2 | CAS Latency (Table 15, p.19) | see below |
| A3 | Read burst type | 0 Sequential, 1 Interleave |
| A1:A0 | Burst length | 00 BL8 fixed; 01 BC4 or BL8 on the fly; 10 BC4 fixed; 11 Reserved |

Notes: the programmed WR must be >= WRmin (clocks, rounding per §13.5), and with tRP determines tDAL. A13 (WR/RTP) and A12 (CL) are optional for 4Gb. CL table only shows encodings; supported values come from the speed-bin tables.

CL code (A12 A6 A5 A4 A2): 00000 CL9; 00001 10; 00010 11; 00011 12; 00100 13; 00101 14; 00110 15; 00111 16; 01000 18; 01001 20; 01010 22; 01011 24; 01100 23; 01101 17; 01110 19; 01111 21; 10000 25; 10001 26; 10010 27 (3DS only); 10011 28; 10100 reserved for 29; 10101 30; 10110 reserved for 31; 10111 32; 11000 reserved. Codes 11001-11111 are not listed.

## MR1 (Table 16, p.20)

| Bits | Field | Encoding |
|---|---|---|
| A13, A6, A5 | Rx CTLE control | 000 vendor optimized (default); 001-111 vendor defined |
| A12 | Qoff | 0 output buffer enabled, 1 disabled (DQs, DQS_t, DQS_c) |
| A11 | TDQS enable | 0 Disable, 1 Enable |
| A10, A9, A8 | RTT_NOM (Table 17) | 000 disabled; 001 RZQ/4; 010 RZQ/2; 011 RZQ/6; 100 RZQ/1; 101 RZQ/5; 110 RZQ/3; 111 RZQ/7 |
| A7 | Write leveling enable | 0 Disable, 1 Enable |
| A4, A3 | Additive latency | 00 0 (disabled); 01 CL-1; 10 CL-2; 11 Reserved |
| A2, A1 | Output driver impedance (Table 18) | 00 RZQ/7; 01 RZQ/5; 10, 11 Reserved |
| A0 | DLL enable | 0 Disable, 1 Enable (footnote: sense reversed relative to an earlier generation) |

## MR2 (Table 19, p.21)

| Bits | Field | Encoding |
|---|---|---|
| A13 | RFU | 0 |
| A12 | Write CRC | 0 Disable, 1 Enable |
| A11, A10, A9 | RTT_WR (Table 20) | 000 Dynamic ODT off; 001 RZQ/2; 010 RZQ/1; 011 Hi-Z; 100 RZQ/3; 101-111 Reserved |
| A8, A2 | RFU | 0 |
| A7:A6 | LP ASR | 00 manual normal temp range; 01 manual reduced range; 10 manual extended range; 11 ASR (auto self refresh) |
| A5:A3 | CWL (Table 21) | see below |
| A1:A0 | RFU | 0 |

CWL (A5 A4 A3 -> CWL; data rates MT/s; 1 tCK write preamble 1st set / 2nd set; 2 tCK preamble 1st set / 2nd set): 000 -> 9 (1600); 001 -> 10 (1866); 010 -> 11 (2133 / 1600); 011 -> 12 (2400 / 1866); 100 -> 14 (2666 / 2133; 2tCK: 2400 / -); 101 -> 16 (2933,3200 / 2400; 2tCK: 2666 / 2400); 110 -> 18 (- / 2666; 2tCK: 2933,3200 / 2666); 111 -> 20 (- / 2933,3200; 2tCK: - / 2933,3200). The 2 tCK write preamble is valid for DDR4-2400/2666/2933/3200 only; for its 2nd set no additional CWL is needed.

## MR3 (Table 22, p.22; §4.10.2 Table 44 p.43)

| Bits | Field | Encoding |
|---|---|---|
| A13 | RFU | 0 |
| A12:A11 | MPR read format | 00 Serial; 01 Parallel; 10 Staggered; 11 Reserved |
| A10:A9 | Write CMD latency when CRC and DM both enabled (Table 24) | 00 4nCK (1600); 01 5nCK (1866-2666); 10 6nCK (2933,3200); 11 RFU |
| A8:A6 | Fine granularity refresh (Table 23) | 000 Normal fixed 1x; 001 fixed 2x; 010 fixed 4x; 011 Reserved; 100 Reserved; 101 enable on the fly 2x; 110 enable on the fly 4x; 111 Reserved |
| A5 | Temperature sensor readout | 0 disabled, 1 enabled |
| A4 | Per DRAM addressability | 0 Disable, 1 Enable |
| A3 | Geardown mode | 0 1/2 rate, 1 1/4 rate |
| A2 | MPR operation | 0 Normal, 1 dataflow from/to MPR |
| A1:A0 | MPR page | 00 page0; 01 page1; 10 page2; 11 page3 |

Table 24 rule: data rate <=1600 -> 4nCK only; >1600 and <=2666 -> 5nCK only; >2666 and <=3200 -> 6nCK only. §4.10.2: MR3 is written with CS_n, RAS_n/A16, CAS_n/A15, WE_n/A14 low, ACT_n high, BG0/BG1 low, BA0/BA1 high.

## MR4 (Table 26, p.25)

| Bits | Field | Encoding |
|---|---|---|
| A13 | hPPR | 0 Disable, 1 Enable |
| A12 | Write preamble | 0 1 nCK, 1 2 nCK |
| A11 | Read preamble | 0 1 nCK, 1 2 nCK |
| A10 | Read preamble training mode | 0 Disable, 1 Enable |
| A9 | Self refresh abort | 0 Disable, 1 Enable |
| A8:A6 | CS to CMD/ADDR latency (CAL, Table 27) | 000 Disable; 001 3; 010 4; 011 5; 100 6; 101 8; 110, 111 Reserved (cycles) |
| A5 | sPPR | 0 Disable, 1 Enable |
| A4 | Internal Vref monitor | 0 Disable, 1 Enable |
| A3 | Temperature controlled refresh mode | 0 Disable, 1 Enable |
| A2 | Temperature controlled refresh range | 0 Normal, 1 Extended |
| A1 | Maximum power down mode | 0 Disable, 1 Enable |
| A0 | RFU | 0 |

## MR5 (Table 28, p.26)

| Bits | Field | Encoding |
|---|---|---|
| A13 | RFU | 0 |
| A12 | Read DBI | 0 Disable, 1 Enable |
| A11 | Write DBI | 0 Disable, 1 Enable |
| A10 | Data mask | 0 Disable, 1 Enable |
| A9 | CA parity persistent error | 0 Disable, 1 Enable (source spacing garbled) |
| A8:A6 | RTT_PARK (Table 29) | 000 disabled; 001 RZQ/4; 010 RZQ/2; 011 RZQ/6; 100 RZQ/1; 101 RZQ/5; 110 RZQ/3; 111 RZQ/7 |
| A5 | ODT input buffer during power down | 0 activated, 1 deactivated (ignored if RTT_NOM disabled in MR1) |
| A4 | C/A parity error status | 0 Clear, 1 Error |
| A3 | CRC error clear | 0 Clear, 1 Error |
| A2:A0 | C/A parity latency (Table 30) | 000 Disable; 001 PL4 (1600,1866,2133); 010 PL5 (2400,2666); 011 PL6 (2933,3200); 100 PL8 (speed bin RFU); 101-111 Reserved |

## MR6 (Table 31, p.27)

| Bits | Field | Encoding |
|---|---|---|
| A13, A9, A8 | RFU | no value stated |
| A12:A10 | tCCD_L (Table 32) | 000 4 nCK, tDLLK 597 (<=1333); 001 5, 597 (1600/1866); 010 6, 768 (2133/2400); 011 7, 1024 (2666); 100 8, 1024 (2933/3200); 101-111 Reserved |
| A7 | VrefDQ training enable | 0 normal operation, 1 training mode |
| A6 | VrefDQ training range | 0 Range 1, 1 Range 2 |
| A5:A0 | VrefDQ training value (Table 34) | Range1 = 60.00% + 0.65% * n; Range2 = 45.00% + 0.65% * n, n = code 0..50 (000000-110010); 110011-111111 reserved |

tCCD_L/tDLLK must follow the AC parameter table for the operating frequency. Full 51-row table is in the TOML (`VrefDQ Training Value`). Formula verified against the printed rows (e.g. 011001 = 76.25/61.25, 110010 = 92.50/77.50).

## MPR (§4.10; Tables 25, 45-58)

Four 8-bit MPR locations per page, selected by BA1:BA0 on RD/WR. Enabled by MR3 A2=1; page by MR3 A1:A0; read format by MR3 A12:A11.

Rules while MPR is enabled:
- Allowed commands: MRS, RD, RDA, WR, WRA, DES, REF, RESET. RDA/WRA act as RD/WR (auto precharge ignored). No power-down or self refresh. After REF nothing within tRFC; only 1x refresh; complete MPR access before a REF.
- Reads: BL8 or BC4 fixed only (no BC4 OTF). If MR0 A1:A0=01 then A12/BC_n must be 1 (BL8 only). A1:A0=00; A2=0 normal, A2=1 only for BC4 (data 4..7). A10 and other pins (including BG) are don't care. Data after RL = AL+CL (+PL when C/A parity latency is enabled). DBI not allowed; MR5 A12 ignored.
- Back-to-back reads: page 0 may use tCCD_S or tCCD_L; pages 1-3 must use tCCD_L.
- Sequence: DLL locked; PREA; tRP; MRS MR3 A2=1; tMRD+tMOD; RD/WR...; tMPRR after last read; MRS MR3 A2=0; tMRD+tMOD.
- Writes: 8 bits on A7:A0 to a location (A7 -> bit [7] / UI0 ... A0 -> bit [0] / UI7); wait tWR_MPR. Only page 0 is writable; writes to pages 1-3 are ignored. Page 0 holds defaults until written and must never change itself.
- Read formats: page 0 supports serial, parallel, staggered; pages 1-3 serial only.

### Page 0 (training pattern, read/write, defaults) (Table 25 p.23, Table 56 p.53)

| Location | [7] [6] [5] [4] [3] [2] [1] [0] |
|---|---|
| MPR0 (00) | 0 1 0 1 0 1 0 1 |
| MPR1 (01) | 0 0 1 1 0 0 1 1 |
| MPR2 (10) | 0 0 0 0 1 1 1 1 |
| MPR3 (11) | 0 0 0 0 0 0 0 0 |

### Page 1 (CA parity error log, read-only)

| Location | [7] [6] [5] [4] [3] [2] [1] [0] |
|---|---|
| MPR0 | A7 A6 A5 A4 A3 A2 A1 A0 |
| MPR1 | CAS_n/A15, WE_n/A14, A13, A12, A11, A10, A9, A8 |
| MPR2 | PAR, ACT_n, BG1, BG0, BA1, BA0, A17, RAS_n/A16 |
| MPR3 | CRC error status, CA parity error status, MR5.A2, MR5.A1, MR5.A0 (CA parity latency as programmed), C2, C1, C0 |

MPR2[1] (A17) is don't care where A17 is unused; MPR3[2:0] (C2:C0) are don't care for monolithic parts; MPR3 [5:3] track the latest programmed MR5 A[2:0].

### Page 2 (MRS readout, read-only)

| Location | [7] [6] [5] [4] [3] [2] [1] [0] |
|---|---|
| MPR0 | hPPR, sPPR, MR2.A11 (RTT_WR), temp sensor status [1] , temp sensor status [0], MR2.A12 (CRC write enable), MR2.A10, MR2.A9 (RTT_WR) |
| MPR1 | MR6.A6 (VrefDQ range), MR6.A5, A4, A3, A2, A1, A0 (VrefDQ value), MR3.A3 (geardown) |
| MPR2 (Table 56, p.53) | MR0.A6, A5, A4, A2 (CL), RFU, MR2.A5, A4, A3 (CWL) |
| MPR2 (Table 25, p.24), used by the model | MR0.A6, A5, A4, A2, A12 (CL), MR2.A5, A4, A3 (CWL) |
| MPR3 | MR1.A10, A9, A8 (RTT_NOM; Tables 25 and 56 print A6, a misprint; model uses A8), MR5.A8, A7, A6 (RTT_PARK), MR1.A2, A1 (driver impedance) |

Temperature sensor status (MPR0 bits [4:3], valid when MR3 A5=1, data no older than 32 ms): 00 sub-1X refresh (> tREFI); 01 1X (= tREFI); 10 2X (1/2 tREFI); 11 reserved. hPPR/sPPR/temperature bits show "-" (no MR source) in the table.

### Page 3 (vendor use, read-only)

MPR0-MPR2 all don't care (vendor specific). MPR3 [3:0] = MAC value, [7:4] don't care. MAC decode (A2 A1 A0, with A3=0): 111, 110 reserved; 101 MAC>300K; 100 >400K; 011 >500K; 010 >600K; 001 >700K; 000 unknown (untested). Unlimited MAC: A3=1 with A2:A0 = 0 (no limit on activates per refresh period provided DDR4 limits such as tRCmin and refresh are met). (Tables 57-58, p.54.)

### Read data formats (§4.10.5)

- Serial: the 8-bit pattern (bit [7] first, UI0) on every DQ lane; example pattern 0111_1111 gives 0 then seven 1s on each lane. Pages 0-3.
- Parallel: pattern bit [7..0] on DQ0..DQ7, repeated in every UI (x4: only bits [7:4] on DQ0-3; x16: same byte on DQ8-15). Example 0111_1111: DQ0=0, others 1. Page 0 only.
- Staggered: read of MPR j drives DQ k with MPR((j+k) mod 4) for UI0-7; x8/x16 repeat the 4-lane pattern across each nibble. Back-to-back reads MPR0..3 produce a gap-free rotated stream. Page 0 only.

## Resolved

- MPR page 2 MPR2 bit [3]: Table 25 (p.24) gives MR0 A12; Table 56 (p.53) prints RFU there. The model uses MR0 A12 (Table 25). (confirmed by the DDR4 implementation, crates/ddr4)
- MPR page 2 MPR3 bits [7:5] (RTT_NOM): MR1 A10:A8. Tables 25 (p.24) and 56 (p.53) print A6 for the third bit, a misprint. The model uses MR1 A8. (confirmed by the DDR4 implementation, crates/ddr4)

## UNRESOLVED

- MR1 labels select code 111 as RCW3 vs RCW1 elsewhere.
- CL codes 11001-11111 not listed in Table 15; MR6 A13/A9/A8 have no stated value; no default values for MR0-MR6 stated except MR1 CTLE 000 and MPR page 0.
- Table 44 (§4.10.2): the "x4/x8 only" footnote attachment is illegible in the text layer; Table 22 used as the MR3 layout.
- Timing diagrams not transcribed.
