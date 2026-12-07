<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-4C for internal use; the specification itself is not reproduced. -->

# DDR4 pinout, pin functions and addressing

Source: JESD79-4C chapter 1 (scope) and chapter 2 (§2.1-§2.9), printed pp.1-10. Page citation convention: printed page N (PDF page = N + 8). Ball positions use row letter + column number from the 9-column grid (columns 4-6 are depopulated in the MO-207 x4/x8/x16 footprints).

## 1. Scope and package facts (§1, §2.1-§2.3, pp.1-2)

- Scope: DDR4 SDRAM 2 Gb through 16 Gb, x4, x8 and x16 (§1). Based on the DDR3 standards.
- x4/x8 component: 13 electrical ball rows; x16 component: 16 electrical rows; possible extra inactive rows for mechanical support (§2.1).
- Ball pitch 0.8 mm x 0.8 mm; number of depopulated columns is 3 (§2.2).
- Both x4/x8 and x16: 6 electrical columns in 2 sets of 3, with 3 unpopulated columns between (§2.3).
- Derived ball counts from Tables 1 and 2: x4/x8 = 13 rows x 6 = 78 balls; x16 = 16 rows x 6 = 96 balls.

## 2. Ballouts (summary; §2.4-§2.6, pp.2-4)

Package: JEDEC MO-207. x4/x8: variations DT-z (x4) and DW-z (x4, with support balls); x16: variations DU-z and DY-z (with support balls) (Figures 1, 2; support-ball maps not transcribed).

### 2.1 x4/x8 ballout, Table 1 (p.2), columns 1,2,3,7,8,9

Where a cell shows alternatives, "x8 / x4" meaning or the note number is given.

| Row | 1 | 2 | 3 | 7 | 8 | 9 |
|---|---|---|---|---|---|---|
| A | VDD | VSSQ | TDQS_c (n3) | DM_n/DBI_n/TDQS_t (x4: NC, n1,n2) | VSSQ | VSS |
| B | VPP | VDDQ | DQS_c | DQ1 | VDDQ | ZQ |
| C | VDDQ | DQ0 | DQS_t | VDD | VSS | VDDQ |
| D | VSSQ | DQ4 (x4: NC) | DQ2 | DQ3 | DQ5 (x4: NC) | VSSQ |
| E | VSS | VDDQ | DQ6 (x4: NC) | DQ7 (x4: NC) | VDDQ | VSS |
| F | VDD | C2 / ODT1 (n5, n6) | ODT | CK_t | CK_c | VDD |
| G | VSS | C0 / CKE1 (n5, n6) | CKE | CS_n | C1 / CS1_n (n5, n6) | TEN (NC if unsupported, n7) |
| H | VDD | WE_n/A14 | ACT_n | CAS_n/A15 | RAS_n/A16 | VSS |
| J | VREFCA | BG0 | A10/AP | A12/BC_n | BG1 | VDD |
| K | VSS | BA0 | A4 | A3 | BA1 | VSS |
| L | RESET_n | A6 | A0 | A1 | A5 | ALERT_n |
| M | VDD | A8 | A2 | A9 | A7 | VPP |
| N | VSS | A11 | PAR | A17 (NC except x4, n4) | A13 | VDD |

Reading of the cells at F2/G2/G8: the ball carries C2 / C0 / C1 (chip ID, for stacked 3DS components; NC in a mono package) and, as the other alternative, ODT1 / CKE1 / CS1_n (used together only for DDP). Which alternative applies is selected by package type (notes 5, 6).

Notes (p.2): (1) pins not connected for x4; (2) TDQS_t not valid for x4; (3) TDQS_c not valid for x4; (4) A17 defined only for x4; (5) these pins are for stacked components such as 3DS, NC for mono package; (6) ODT1/CKE1/CS1_n used together only for DDP; (7) TEN is optional for 8 Gb and above, and the pin is not connected if TEN is unsupported.

### 2.2 x16 ballout, Table 2 (p.3), columns 1,2,3,7,8,9

| Row | 1 | 2 | 3 | 7 | 8 | 9 |
|---|---|---|---|---|---|---|
| A | VDDQ | VSSQ | DQU0 | DQSU_c | VSSQ | VDDQ |
| B | VPP | VSS | VDD | DQSU_t | DQU1 | VDD |
| C | VDDQ | DQU4 | DQU2 | DQU3 | DQU5 | VSSQ |
| D | VDD | VSSQ | DQU6 | DQU7 | VSSQ | VDDQ |
| E | VSS | DMU_n/DBIU_n | VSSQ | DML_n/DBIL_n | VSSQ | VSS |
| F | VSSQ | VDDQ | DQSL_c | DQL1 | VDDQ | ZQ |
| G | VDDQ | DQL0 | DQSL_t | VDD | VSS | VDDQ |
| H | VSSQ | DQL4 | DQL2 | DQL3 | DQL5 | VSSQ |
| J | VDD | VDDQ | DQL6 | DQL7 | VDDQ | VDD |
| K | VSS | CKE | ODT | CK_t | CK_c | VSS |
| L | VDD | WE_n/A14 | ACT_n | CS_n | RAS_n/A16 | VDD |
| M | VREFCA | BG0 | A10/AP | A12/BC_n | CAS_n/A15 | VSS |
| N | VSS | BA0 | A4 | A3 | BA1 | TEN |
| P | RESET_n | A6 | A0 | A1 | A5 | ALERT_n |
| R | VDD | A8 | A2 | A9 | A7 | VPP |
| T | VSS | A11 | PAR | NC | A13 | VDD |

x16 has no BG1, no A17, no TDQS, no chip-ID/second-rank pins; TEN has a ball at N9 (required on x16).

### 2.3 x32 ballout, Figure 3 (p.4) - summary only

A x32 component ballout is defined (MO-XXX, 11 columns x 17 rows) with DQ0-DQ31, DQS0-3 t/c, DM0-3_n/DBI0-3_n (NC option), ODT/ODT1, CKE/CKE1, CS_n/CS1_n, ZQ and ZQ1, TEN, two RFU balls. Pins ODT1, CKE1, CS1_n and ZQ1 are for packages containing two x32 die stacked and are NC otherwise. Table 3 and the rest of the spec describe only x4, x8, x16 devices; the x32 ballout is carried as a figure and is not detailed here.

## 3. Pin descriptions, Table 3 (§2.7, pp.5-6)

"Width" columns show pin presence per organization derived from the ballouts above and the Table 3 text; Y = present, n = absent.

| Symbol | Type | x4 | x8 | x16 | Function |
|---|---|---|---|---|---|
| CK_t, CK_c | Input | Y | Y | Y | Differential clock; all address and control inputs are sampled at the crossing of the positive edge of CK_t and negative edge of CK_c. |
| CKE (CKE1) | Input | Y | Y | Y | Clock enable. High activates, Low deactivates internal clocks, input buffers and output drivers. Low gives precharge power-down and self-refresh (all banks idle) or active power-down (row active in any bank). Synchronous for self-refresh exit. After VREFCA and internal DQ Vref are stable during power-on and initialization they must be maintained during all operation including self-refresh. CKE must be held High throughout reads and writes. Input buffers except CK_t, CK_c, ODT and CKE are disabled during power-down; input buffers except CKE are disabled during self-refresh. CKE1 only for DDP (x4/x8 ball F/G2). |
| CS_n (CS1_n) | Input | Y | Y | Y | Chip select. All commands masked when CS_n is registered High. Provides external rank selection; part of the command code. CS1_n only for DDP. |
| C0, C1, C2 | Input | Y (3DS) | Y (3DS) | n | Chip ID, used only for 3DS stacks of 2, 4 or 8 high, via TSV, to select each slice of the stacked component; considered part of the command code. In x4/x8 mono packages these balls are NC. |
| ODT (ODT1) | Input | Y | Y | Y | On-die termination. Registered High enables RTT_NOM termination; applied to each DQ, DQS_t, DQS_c and DM_n/DBI_n/TDQS_t, NU/TDQS_c (when TDQS enabled by MR1 A11 = 1) on x8; for x16 applied to each DQ, DQSU_t/c, DQSL_t/c, DMU_n, DML_n. Ignored if MR1 disables RTT_NOM. ODT1 only for DDP. |
| ACT_n | Input | Y | Y | Y | Activation command input. With CS_n defines the ACTIVATE command; while ACT_n is Low the RAS_n/A16, CAS_n/A15, WE_n/A14 inputs are row address bits A16, A15, A14. |
| RAS_n/A16, CAS_n/A15, WE_n/A14 | Input | Y | Y | Y | Command inputs (with CS_n). Multi-function: with ACT_n Low they are row address A16, A15, A14; with ACT_n High they are the RAS_n, CAS_n, WE_n command pins used by Read, Write and other commands in the command truth table. |
| DM_n/DBI_n/TDQS_t, (DMU_n/DBIU_n), (DML_n/DBIL_n) | Input/Output | n (NC at ball A7) | Y | Y (DMU/DBIU, DML/DBIL) | Input data mask and data bus inversion. DM_n masks write data when sampled Low coincident with the data; sampled on both DQS edges. DM is multiplexed with DBI by MR5 A10, A11, A12 settings. On x8, DM or TDQS function is chosen by MR1 A11. DBI_n is input/output indicating whether data is stored or output true or inverted: DBI_n Low means data is stored/output after inversion, High means not inverted. TDQS only supported on x8. |
| BG0 - BG1 | Input | Y | Y | BG0 only | Bank group inputs. Select the bank group to which an Active, Read, Write or Precharge applies. BG0 also determines which mode register is accessed during MRS. x4/x8 have BG0 and BG1; x16 has only BG0. |
| BA0 - BA1 | Input | Y | Y | Y | Bank address inputs. Select the bank within the group for Active, Read, Write or Precharge; also determine which mode register is accessed during MRS. |
| A0 - A17 | Input | A0-A17 | A0-A16 (A17 not defined) | A0-A16 (A17 not defined) | Address inputs. Row address for ACTIVATE, column address for Read/Write, opcode during MRS. A10/AP, A12/BC_n, RAS_n/A16, CAS_n/A15, WE_n/A14 have additional functions. A17 only defined for x4. |
| A10 / AP | Input | Y | Y | Y | Auto-precharge. Sampled during Read/Write: High = auto-precharge, Low = none. Sampled during Precharge: Low = single bank (selected by bank address), High = all banks. |
| A12 / BC_n | Input | Y | Y | Y | Burst chop. Sampled during Read and Write to determine on-the-fly burst chop: High = no burst chop (BL8), Low = burst chopped (BC4). See command truth table. |
| RESET_n | Input | Y | Y | Y | Active-low asynchronous reset. Active when Low, inactive when High; must be High in normal operation. CMOS rail to rail with DC high and low at 80 % and 20 % of VDD. |
| DQ | Input/Output | DQ0-DQ3 | DQ0-DQ7 | DQL0-7, DQU0-7 (16 bits) | Bi-directional data bus. If write CRC is enabled by mode register, CRC code is appended at the end of the burst. Any DQ among DQ0-DQ3 may output the internal Vref level during test when MR4 A4 = High; during this mode RTT should be Hi-Z. Which DQ is used is vendor specific. |
| DQS_t, DQS_c, DQSU_t/c, DQSL_t/c | Input/Output | Y (DQS) | Y (DQS) | DQSL, DQSU | Data strobe: output with read data, input with write data; edge-aligned with read data, centred in write data. x16: DQSL covers DQL0-DQL7, DQSU covers DQU0-DQU7. Differential only (no single-ended strobe support in DDR4). |
| TDQS_t, TDQS_c | Output | n | Y | n | Termination data strobe, x8 only. When MR1 A11 = 1 the DRAM applies to TDQS_t/c the same termination function as to DQS_t/c. When MR1 A11 = 0, DM/DBI/TDQS pin provides data mask or DBI (per MR5 A11, A12, A10) and TDQS_c is unused. x4 and x16 must disable TDQS via MR1 A11 = 0. |
| PAR | Input | Y | Y | Y | Command and address parity input; even parity checked in the DRAM when enabled via MR5. Parity is calculated over ACT_n, RAS_n/A16, CAS_n/A15, WE_n/A14, BG0-BG1, BA0-BA1, A17-A0 and C0-C2 (3DS). Checked when commands are latched on the rising edge of CK_t and CS_n is Low. |
| ALERT_n | Input/Output | Y | Y | Y | Alert. Multi-function output: CRC error flag (goes Low for a time interval then back High) and command/address parity error flag (goes Low for a relatively long period until the internal recovery completes). Works as an input during connectivity test mode. Use depends on the system; if not connected it must be tied to VDD on the board. |
| TEN | Input | optional (8 Gb and above) | optional (8 Gb and above) | required | Connectivity test mode enable. High enables connectivity test along with other pins. CMOS rail to rail, AC high and low at 80 % and 20 % of VDD. Use is system dependent; may be internally weakly pulled to VSS. |
| NC | | - | - | - | No connect; no internal electrical connection. |
| VDDQ | Supply | Y | Y | Y | DQ power, 1.2 V +/- 0.06 V. |
| VSSQ | Supply | Y | Y | Y | DQ ground. |
| VDD | Supply | Y | Y | Y | Power supply, 1.2 V +/- 0.06 V. |
| VSS | Supply | Y | Y | Y | Ground. |
| VPP | Supply | Y | Y | Y | DRAM activating (wordline) supply, 2.5 V (2.375 V min, 2.75 V max). |
| VREFCA | Supply | Y | Y | Y | Reference voltage for command/address. |
| ZQ | Supply | Y | Y | Y | Reference pin for ZQ calibration. |

Note (p.6): input-only pins (BG0-BG1, BA0-BA1, A0-A17, ACT_n, RAS_n/A16, CAS_n/A15, WE_n/A14, CS_n, CKE, ODT, RESET_n) do not supply termination.

Table 3 symbol rows: 30 as transcribed above (the DM/DBI x16 variants are folded into the DM row). Signal count of an actual pinout is not stated in Table 3 (no "MIR" or similar pin exists in this standard).

The "Width" cells for the A0-A17 row follow the row-address widths in Tables 4-7 (largest row address A0-A17 only for 16 Gb x4); the A17 ball exists in the x4/x8 ballout (N7) but is NC unless x4 (note 4), and x16 has no A17 ball.

## 4. DDR4 SDRAM addressing, §2.8 Tables 4-7 (p.7)

All configurations: column address A0-A9 (10 bits, 1024 columns; the "# of columns" is derived as 2^10), bank address in a bank group BA0-BA1 (4 banks per group). Bank groups: x4/x8 = 4 (BG0-BG1), x16 = 2 (BG0). Row counts below are derived as 2^(row address bits).

| Density | Configuration | # bank groups | BG address | Bank in BG | Row address | Rows (derived) | Column address | Columns (derived) | Page size | Table |
|---|---|---|---|---|---|---|---|---|---|---|
| 2 Gb | 512 Mb x4 | 4 | BG0~BG1 | BA0~BA1 | A0~A14 | 32768 | A0~A9 | 1024 | 512 B | 4 |
| 2 Gb | 256 Mb x8 | 4 | BG0~BG1 | BA0~BA1 | A0~A13 | 16384 | A0~A9 | 1024 | 1 KB | 4 |
| 2 Gb | 128 Mb x16 | 2 | BG0 | BA0~BA1 | A0~A13 | 16384 | A0~A9 | 1024 | 2 KB | 4 |
| 4 Gb | 1 Gb x4 | 4 | BG0~BG1 | BA0~BA1 | A0~A15 | 65536 | A0~A9 | 1024 | 512 B | 5 |
| 4 Gb | 512 Mb x8 | 4 | BG0~BG1 | BA0~BA1 | A0~A14 | 32768 | A0~A9 | 1024 | 1 KB | 5 |
| 4 Gb | 256 Mb x16 | 2 | BG0 | BA0~BA1 | A0~A14 | 32768 | A0~A9 | 1024 | 2 KB | 5 |
| 8 Gb | 2 Gb x4 | 4 | BG0~BG1 | BA0~BA1 | A0~A16 | 131072 | A0~A9 | 1024 | 512 B | 6 |
| 8 Gb | 1 Gb x8 | 4 | BG0~BG1 | BA0~BA1 | A0~A15 | 65536 | A0~A9 | 1024 | 1 KB | 6 |
| 8 Gb | 512 Mb x16 | 2 | BG0 | BA0~BA1 | A0~A15 | 65536 | A0~A9 | 1024 | 2 KB | 6 |
| 16 Gb | 4 Gb x4 | 4 | BG0~BG1 | BA0~BA1 | A0~A17 | 262144 | A0~A9 | 1024 | 512 B | 7 |
| 16 Gb | 2 Gb x8 | 4 | BG0~BG1 | BA0~BA1 | A0~A16 | 131072 | A0~A9 | 1024 | 1 KB | 7 |
| 16 Gb | 1 Gb x16 | 2 | BG0 | BA0~BA1 | A0~A16 | 131072 | A0~A9 | 1024 | 2 KB | 7 |

Rows: 12 monolithic configurations.

## 5. DDP single-rank x16 from two x8, §2.9 (pp.8-9)

- A single-rank x16 DDP (dual die package) is two x8 devices connected in parallel, intended to fit two x8 die in the footprint of one x16. Unless noted otherwise, functionality, operation and timings equal those of the mono x8 device (§2.9 p.8).
- Figure 4: functional block diagram: Byte 0 (lower) and Byte 1 (upper) x8 dice share CS_n, RAS_n/A16, CAS_n/A15, WE_n/A14, ACT_n, PAR, VrefCA, BG[1:0], BA[1:0], A[13:0] (as drawn), CK_t/CK_c, CKE, ODT, TEN, RESET_n, ALERT_n; each die has its own DQ[7:0], DQS_t/c, DM_n/DBI_n and ZQ (UZQ, LZQ).
- Figure 5 ballout: the x16 MO-207 ballout of Table 2 with these changes: E8 = UZQ, F8 = LZQ (two ZQ balls), M8 = BG1 (the DDP has four bank groups), T4 = VSS (instead of NC).
- Tables 8-10 (p.9), SR x16 DDP:

| Density | Configuration | # bank groups | BG address | Bank in BG | Row address | Rows (derived) | Column address | Page size per array | Page size per package |
|---|---|---|---|---|---|---|---|---|---|
| 8 Gb (Table 8) | 512 Mb x16 | 4 | BG0~BG1 | BA0~BA1 | A0~A14 | 32768 | A0~A9 | 1 KB | 2 KB |
| 16 Gb (Table 9) | 1 Gb x16 | 4 | BG0~BG1 | BA0~BA1 | A0~A15 | 65536 | A0~A9 | 1 KB | 2 KB |
| 32 Gb (Table 10) | 2 Gb x16 | 4 | BG0~BG1 | BA0~BA1 | A0~A16 | 131072 | A0~A9 | 1 KB | 2 KB |

Rows: 3 DDP configurations. Total addressing rows (mono + DDP): 15.

## 6. 3DS / stacked packages (summary)

- Chip ID inputs C0, C1, C2 exist on the x4/x8 ballout (balls F2, G2, G8) for stacked components such as 3DS; they are NC in mono packages (Table 1 note 5). They select a slice of a 2-, 4- or 8-high TSV stack and are part of the command code (Table 3).
- C[2:0] are included in command parity (Table 3 PAR row) and appear as a column in the command truth table (§4.1, "C2-C0").
- 3DS is supported on x4 and x8 only (Table 176 §13.8). No C2:C0-to-slice mapping table is given in the sections covered here.
- The dual-die forms (DDP, x4/x8 ODT1/CKE1/CS1_n balls; x32 two-die ZQ1) use second control balls rather than chip ID.

## UNRESOLVED

- C2:C0 slice-select encoding for 3DS: not present in the sections read (chapter 2 and Table 3); no mapping found anywhere by keyword search for "chip id"/"C2" in the text beyond command-truth-table columns.
- Per-width presence of C0-C2 and TEN: Table 3 is not organized per width; derived from Tables 1-2 and the Function Matrix. TEN "required on x16, optional on x4/x8 at 8 Gb and above" is from the Table 3 TEN text.
- Figure 4 text-extraction is partial (A[13:0] as drawn), the DDP address range per Table 8-10 (A0~A14 etc.) is used instead.
- x32 ballout (Figure 3) not transcribed beyond summary; the two RFU balls are not enumerated.
- Support-ball variations (DW-z, DY-z) not transcribed.
