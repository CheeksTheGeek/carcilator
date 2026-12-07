<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209B and JESD209A-1 for internal use; the specifications themselves are not reproduced. -->

# LPDDR1 mode registers (JESD209B §3.2, JESD209A-1 §2)

Machine-readable: `mode_registers.toml`. Citations use the printed page.

## Access rules (§3.2.1, §3.2.2, §5.3)
* MODE REGISTER SET (CS# RAS# CAS# WE# = L L L L) with BA1:BA0 = 00 writes the mode register, 10 the extended mode register, 01 is the status register read (SRR, §3.2.3). The op-code is the address bus.
* Both registers have NO default values and no power-up state (§3.1: "may lead to unspecified operation" when not programmed). Both are lost in deep power-down (§3.2.1, §3.2.2, §5.13).
* A load needs all banks idle and no burst in progress; tMRD (2 tCK) must elapse before any later executable command (§3.2.1, §5.3, Table 14). The order of MR and EMR programming is not important (§3.1 step 9).
* Unused address bits "should" be 0 (Figure 6 note 2, Figure 7 note 2); reserved codes "should not be used" (§3.2.1, §3.2.2).

## Mode register (BA1:BA0 = 00), Figure 6 (p.14)
| bits | field | codes |
|---|---|---|
| A2:A0 | burst length | 001 = 2, 010 = 4, 011 = 8, 100 = 16 (optional); 000, 101, 110, 111 reserved |
| A3 | burst type | 0 sequential, 1 interleave (order: Table 4, `burst.md`) |
| A6:A4 | CAS latency | 010 = 2 (optional), 011 = 3, 100 = 4 (optional); 000, 001, 101, 110, 111 reserved |
| A7..An | RFU | 0 (MSB depends on the density) |

CAS latency (§3.2.1.3, Table 14 note 9): with a READ registered at clock edge n and CL = 3 the first data element is valid at n + 2 tCK + tAC (CL = 2: n + tCK + tAC, CL = 4: n + 3 tCK + tAC). The latency "should be set to 3".
The tCK minimum depends on CL (Table 14); CL = 4 has a clock window only for LPDDR370 and LPDDR400.

## Extended mode register (BA1:BA0 = 10), Figure 7 (p.17); 1.2 V I/O version: JESD209A-1 Figure 1
| bits | field | codes |
|---|---|---|
| A2:A0 | PASR | 000 all banks, 001 half array (BA1 = 0), 010 quarter array (BA1 = BA0 = 0), 101 1/8 array (BA1 = BA0 = row MSB = 0, optional), 110 1/16 array (BA1 = BA0 = row 2 MSB = 0, optional); 011, 100, 111 reserved |
| A4:A3 | TCSR (max case temperature) | 00 = 70 degC, 01 = 45 degC, 10 = 15 degC (printed 00, see unresolved), 11 = 85 degC |
| A7:A5 | drive strength | 000 full, 001 half, 010 quarter (optional), 011 octant (optional), 100 three-quarters (optional for LPDDR333 and below); 101-111 reserved |
| A8..An | RFU | 0 |

PASR and TCSR are optional and act only in self refresh (§3.2.2); data outside the PASR area is lost (§3.2.2.1). Devices with internal TCSR ignore A4:A3 (§3.2.2.2).
JESD209A-1 (1.2 V I/O, replaces the EMR of JESD209A): A7:A5 = 000 reserved for full strength, 001 optional half, 010 reserved for quarter, 011 reserved, 100 three-quarter; PASR and TCSR unchanged.
All electrical consequences (VDDQ 1.14-1.30 V, input levels VIH/VIL, the I-V curves of Table 2/Figures 2-3 of the addendum) are recorded in `features.md` and not simulated.

## Status register read (§3.2.3, Figures 8-9)
Sequence: all reads/writes complete, all banks closed, MRS with BA1:BA0 = 01 (A = 0 selects register 0), wait tSRR (2 tCK), READ to any bank/page (no ACTIVE needed),
CL cycles later the register is returned as a normal read with BL fixed at 2, the next command may follow tSRC = CL + 1 after the READ. No command other than NOP and DESELECT between the MRS
and the READ. Register 0 on the rising-edge beat: DQ3:0 manufacturer (0 reserved, 1 Samsung, 2 Infineon, 3 Elpida, 4 Etron, 5 Nanya, 6 Hynix, 7 Mosel, 8 Winbond, 9 ESMT, 10 NVM, 15 Micron),
DQ7:4 revision, DQ10:8 refresh rate (111 0.25 high temperature out of range, 110 0.25, 101 0.5, 100 1, 011 2, 010 4, 00x 4 low temperature out of range; the required average refresh
interval is tREFI x multiplier, note 5), DQ11 DW (0 16 bits, 1 32 bits), DQ12 device type (0 LPDDR), DQ15:13 density (000 128 Mb, 001 256, 010 512, 011 1024, 100 2048, 111 64 Mb; 101, 110 reserved).
Temperature output TQ (§3.2.4): asynchronous output, high at 85 degC or above, valid tTQ (2 ms) after the first MRS; while TQ is high tREF is 16 ms (tREFI / 4), AC parameters are derated to 20 % and DC is not guaranteed.
