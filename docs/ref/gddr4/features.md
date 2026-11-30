<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# GDDR4 features and behavioural rules (3.11.5.8 R16.01)

Citations: `section (printed page)`. "Rule <id>" names the model's checker rule (crates/gddr4/src/rules.rs). Every rule whose limit the standard does not give is marked **defined here**.
The model is a digital pin-level model (docs/design/gddr4.md): clocking, commands, data path, registers, termination state; the electrical clauses (s8 impedance, s9, s10) are recorded in pinout.md and not simulated.

## 1. Initialization (s3, Figure 1 p.4, Figure 2 p.5, Table 1 p.5)

Steps: power VDD, then VDDQ (same time or after), then VREF; stable clock; hold RESET low (>= 200 us, step 6); set CKE# and A0 to the desired command/address termination, release RESET (tATS before and tATH after the rising edge: they latch CKE# and A0, Table 1); bring CKE# low after tATH; wait >= 200 us referenced from the start of tATS (step 9); >= 2 NOP; PRECHARGE ALL, NOPs until tRP; MRS to the mode register and the three extended mode registers "in any order", tMRD between them; two AUTO REFRESH commands; after tRFC from the second AUTO REFRESH and tDL the device is ready.

| Table 1 CKE# | A0 | command/address termination |
|---|---|---|
| L | H | 60 ohm |
| H | H | 120 ohm |
| H | L | 240 ohm |
| L | L | RFU |

* Rules: `INIT(reset)` (RESET low >= 200 us, step 6), `INIT(wait)` (>= 200 us from the start of tATS, step 9; MODEL: counted from RESET rising minus tATS), `tATS`, `tATH` (defined here), `INIT(order)` (steps 10-14: command before the previous step finished, PRECHARGE ALL before the MRS, all four registers before the two AUTO REFRESH, the AUTO REFRESH pair before any other command), `INIT(termination)` (CKE# = L with A0 = L latches the RFU code 00: reported).
* Power-up register state: only EMR[A3:A2] (default 01, 10 or 11 "during the 200 us window") and EMR3[A5] = 0 have defaults (s3 p.4, s4.2.2); the DLL is off at power-up (s6.8). Commands before initialisation completes are reported (`INIT(incomplete)`).
* ZQ: 350 clocks after a stable clock calibrate the impedance (s8.1); fewer clocks are allowed ("optimal output impedance is not guaranteed"): recorded, not a rule.

## 2. Commands (s5.1, s5.2 Table 5 p.14, s6.1-6.14)

* Two-cycle commands: ACT, RD, WR, PRE, MRS, AREF, SRE take two consecutive CK rising edges; cycle 2 carries the rest of the address (Table 3). Only NOP can be registered at cycle 2 (rule `CMD(cycle 2)`). A command is timed from the first edge (s5.1: "The clock reference for the AC timing is defined as the first rising edge").
* DES (CS# high) and NOP (CS# low, RAS# CAS# WE# high) are interchangeable (Table 5 note 7). The DATA TERMINATOR DISABLE decode (CS# high, RAS# high, CAS# low, WE# high) is excluded from DESELECT (note 9).
* X on CS#/RAS#/CAS#/WE#/CKE# or address pins that matter at a sampled edge is reported (`X(command)`); the one CS#-low encoding that Table 5 does not list (RAS# high, CAS# high, WE# low) is reserved: rule `CMD(reserved)` (decode in commands.md).
* ADDR: READ/WRITE column bits A2:A0 must be 0 (s4.1.1 "A2-A0 ... must be set to zero"): rule `ADDR(A2:A0)`.
* Bank/row limits per configuration: row and column ranges of Table 4; BA2 is don't care on 4-bank devices; addresses beyond the device are reported (`ADDR(range)`).

## 3. Activation, read, write, precharge (s6.4-s6.11)

* ACTIVE selects bank and row; READ/WRITE to the open row after tRCD (tRCDRD / tRCDWR, separate parameters, Table 21); a second ACTIVE to the same bank needs tRC and an intervening PRECHARGE; to another bank tRRD (s6.4, Figure 9); tFAW (s6.6): "No more than 4 banks may be activated in a rolling tFAW window"; applies to eight-bank devices; tFAW(ns) / tCK rounded up.
* READ: data CL clocks after the READ edge ("nominally coincident with clock edge n + m", s4.1.2); burst of 8, start address multiple of 8, order sequential 0-7 (Table 2). The device drives RDQS with the data, edge aligned (s6.7): a read preamble of RPRE clocks (EMR A6:A4), then data on every RDQS edge: D0 with the rising edge at the CL edge, 8 beats over four clocks, a postamble (half clock low coincident with the last data, then half clock high), then Hi-Z. READ data "cannot be truncated"; the next READ at least 4 cycles later (`tCCD`); a PRECHARGE at least 4 cycles after the READ (`tRTP`); WRITE after READ once the bus has turned around: `tRTW` = CL + BL/2 + 1 - WL (Table 10).
* WRITE: the first data is registered on the first WDQS rising edge after the write latency (s6.9, s4.1.3: "registered nominally coincident with clock edge n + m"), then on every WDQS edge; WDQS first edge within +-0.25 CK of the nominal (`tDQSS`); preamble of WPRE clocks (EMR A6:A4: the same field as the read preamble) (`tWPRE`); the postamble must be driven high by the controller (`tWPST`); a burst is never truncated (the next WRITE at least 4 cycles after, `tCCD`; a PRECHARGE only after the data plus `tWR`); WRITE to READ: WL + BL/2 + tWTR (Table 10; tWTR counted from the first CK edge after the last data, Figure 18 note 3; "5-clock", note 7).
* Data mask: DM sampled high with a write beat inhibits that byte lane's beat (Table 6). Write DBI flag on RDQS (below).
* PRECHARGE: A8 low = bank BA2:BA0, A8 high = all banks; a PRECHARGE of an idle bank (or one already precharging) is a NOP (s6.10); tRP before the next command to the bank. tRAS between ACTIVE and PRECHARGE (also the value programmed in EMR2 RAS, s4.3.1).
* Auto precharge (A8 high at the READ/WRITE, non persistent, s6.11, Table 9 note 3a): precharge "at the earliest valid stage within a burst": for READ as if a PRECHARGE were issued 4 clocks after the READ (tRTP), held off until tRAS (or EMR2 RAS clocks) has been satisfied (note 34); for WRITE the precharge period begins when tWR (the programmed WR) after the last data ends; the bank is ready after tRP (rule `tDAL` = programmed WR + RU(tRP/tCK), counted from the last write data).
* Concurrent auto precharge to other banks is allowed with the minimum delays of Table 10.

## 4. Mode register set (s4.1-4.4, s6.3)

MRS only with all banks idle and no burst in progress (rule `STATE`); next command after tMRD (`tMRD`); "Reprogramming the mode register will not alter the contents of the memory" (s4.1). Reserved codes / RFU bits non-zero: rule `MR(reserved)`; CL outside 7..22 or below the bin's CL(min) rule `MR(CL)`; WL 000 (RFU) rule `MR(WL)`, WL violating Table 21 note 41 (`tWL`); WR below RU{tWR/tCK} `MR(WR)`; RAS below RU{tRAS/tCK} `MR(RAS)`. Fields in mode_registers.toml.
DLL: reset by MR A8 = 1 (self-clearing, s4.1.6); enable/disable by EMR A7 (s4.2.4); tDL "must be met before a READ" after any DLL enable (rule `tDL`). Vendor ID (EMR A11 with EMR3 INFO = 00, s12.1) drives DQ[7:0]; parity (EMR3, s12.2).

## 5. Refresh (s6.12, s5.1 Table 4)

AUTO REFRESH needs all banks idle and then tRFC (`tRFC`); "at an average periodic interval of tREFI" (Table 4: 7.8 / 3.9 / 1.9 us by configuration); the maximum interval between two AUTO REFRESH commands is `tREFC` = 9 x tREFI (**defined here**: the standard prints the parameter name only). The whole array is refreshed within 32 ms (Table 4). The impedance update happens at every AUTO REFRESH (s8.1).

## 6. Self refresh (s6.13, Figure 21-22)

Entered with the AUTO REFRESH encoding while CKE# goes high (Table 5, Table 7) from all-banks-idle. The DLL is automatically disabled on entry and enabled and reset on exit ("If the GDDR4 device enters SELF REFRESH with the DLL disabled the GDDR4 device will exit SELF REFRESH with the DLL disabled"); on-die termination is disabled except CKE# during self refresh. Exit: CKE# low with a NOP/DES (asynchronous exit: s11.2 CKE#); CK stable before CKE# goes low; NOP for tXSNR before any non-READ command (`tXSNR`), and tXSRD before a READ-like command (READ, READ with auto precharge, DATA TERMINATOR DISABLE) (`tXSRD`). Entry needs "all banks idle" (`SRE(state)`); CKE# pulse min tCKE; "two more NOPs" after the entry command (`tSRE_NOP`, s6.13 Figure 22 note 3: **defined here** as: the first command after CKE# is registered high is not allowed before 2 clocks).

## 7. Power down (s6.14, Figure 23, Tables 7-9)

CKE# must be low (active) "at all times that an access is in progress: from the issuing of a READ or WRITE until completion of the burst"; for READ the burst completion is the read postamble, for WRITE the write postamble (`CKE(access)`). Power-down is entered when CKE# is registered high (with NOP/DES); precharge power-down if all banks are idle, active power-down otherwise. Inputs other than CK, CK#, RESET, CKE# are don't care; RESET and CKE# must stay high; a stable clock is maintained. Exit: CKE# registered low with NOP/DES; a valid command tPDEX/tPDIX later (`tPDIX`). Minimum CKE# pulse tCKE (`tCKE`). Power-down duration is limited by refresh (tREFC).

## 8. DBI (s6.15, Tables 11-12, Figures 24-31)

Data bus inversion per byte lane. READ: the device drives the flag on DM (Table 11) and inverts the byte when the flag is 1; WRITE: the controller drives the flag on RDQS (Table 12), a flag of 1 means the byte was inverted (the device stores the true data). Enables: EMR A8 (read) and A9 (write); mode EMR A10: AC (A10 = 1) or DC (A10 = 0).
* DC mode ("DBIdc"): invert when more than 4 of the 8 data bits are 0 (the difference count against all-high is > 4 -> flag 1, data inverted).
* AC mode ("DBIac"): compare each beat with the previous beat on the bus; invert when more than 4 of the 8 bits differ. "Set previous data and DM to High" at the start of a burst, i.e. the first beat compares against all ones; across back-to-back bursts the comparison continues (the flowcharts' "Back to Back Read?").
* With DBI disabled DM is not driven by the device during reads.

## 9. Clocking and data capture (s7.1, s9.2)

WDQS is centre aligned with write data, RDQS edge aligned with read data; one strobe per byte lane (s7.1). Write data/DM are sampled at both WDQS edges (setup tDS, hold tDH). Read data and RDQS are edge aligned to CK within tAC / tDQSCK (the model: zero skew at the evaluation edge; the shell adds delays). tCK range: DLL on tCK(min of the bin) .. 2.0 ns, DLL off 6.0 .. 20.0 ns (rule `tCK`, +-90 ps jitter allowed, note 32). Clock high/low widths tCH/tCL (**defined here**).
Read in DLL-off mode (s6.8, Figure 15): "CAS latency minus one plus tAC (DLL Off)": data and RDQS appear tAC(DLL off) after the clock edge preceding the programmed CL (tAC(DLL off) **defined here** = 5 ns, rounded up to the next half clock edge).

## 10. Training (s7.2, Figures 33-36) and frequency change (s7.3, Figures 37-40)

Training uses "normal WRITE and READ operations" (no special device mode): write a pattern at the slow clock tCKL (>= 2 x tCK(min)), change the clock to the target, reset the DLL and read within 10 ms (no refresh = data may be lost; modelled as no check), scan delay steps per DQ/byte. WRITE training: write then read back per delay step. The device behaviour that training exercises is the normal data path above plus the DLL reset / tDL rules.
Frequency change: all banks idle; only NOP/DES (or AREF) during the sequence; if the new period is in the DLL-off range turn the DLL off by EMRS first; change the clock and wait for stability; if the period is below tCK(max, DLL on) turn the DLL on; reset the DLL by MRS and wait tDL before any command (rule `FREQ`: a clock period change beyond the jitter allowance while a bank is open or a burst is in progress, or a READ before the DLL reset + tDL after a change with the DLL on).

## 11. Termination, DATA TERMINATOR DISABLE, LPTERM (s4.2.1-4.2.2, s8, s8.3, s8.4, Tables 13-14, s10)

State only (resistances are recorded, not simulated). Command/address termination (60 / 120 / 240 ohm) is latched at power-up (Table 1) and stays on, except with EMR DQTERM = 00 (everything off) and with LPTERM (Table 14: address, RAS#, CAS#, WE#, CS#, CKE# disabled when LPTERM = 1). DQ termination: EMR A3:A2 = 10 -> RQ/4, 11 -> RQ/2, 01 -> DQ/DM/WDQS off, 00 -> all off; the DQ, DM and WDQS terminators apply "in combination with the driver strength setting", RDQS terminates with the same value (Table 14: LPTERM disabled -> EMRS[Termination]); LPTERM enabled: only WDQS keeps its termination; LPTERM "can only be enabled when DQ termination is enabled in the ZQ/2 or ZQ/4 mode" (rule `MR(LPTERM)`). The termination of a driven output is disabled (Figure 46-47). Offsets: EMR2 OCD fields (s4.3.2, s8.2): recorded.
Bus snooping (s8.3.1): when DQ termination is ZQ/2 (dual load) the device disables DQ and RDQS termination "x clocks after the READ command where x equals CL - 1 and stays off for a duration of BL + 2" (Figure 42 note 5: `BL + 2` = 10 half clocks = five clocks from CL - 1) for a READ **to either device**: the snoop recognises the encoding RAS# high, CAS# low, WE# high at any CS#; the second device receives it as DATA TERMINATOR DISABLE (CS# high). Not allowed in power-down or self refresh (Table 5 note 8; rule `DTD(state)`).

## 12. Vendor ID, parity (s12.1-12.2, Tables 28-32, Figures 53-54)

* Vendor ID: MRS to EMR with A11 = 1 (EMR3 INFO = 00): DQ[3:0] = vendor code (Table 28), DQ[7:4] = revision, driven until an MRS to EMR with A11 = 0; sampled after tWRIDON max (30 ns) and before tWRIDOFF min; Hi-Z after tWRIDOFF max (30 ns). During the ID no READ/WRITE (`VID(access)`, **defined here**: the bus is occupied).
* Parity (optional): EMR3 PEN = 1: the device checks EVEN parity of the byte selected by PMASK on every write beat (XOR of the 8 DQ of the byte over each beat) and drives PERR# low `tPD` later when the XOR is 1 (odd); on the first failure it stores DQ[31:0] in PERR_INFO; PRST = 1 clears the first-error latch (self-clearing). INFO = 01 selects PERR_INFO as the data of the ID path (DQ[31:0]).

## 13. Boundary scan (s12.3): see pinout.md.

## Modelling decisions and gaps (see README.md for the resolved/unresolved list)

* The standard has no timing numbers for most AC parameters: every such value is **defined here** and listed with `kind = "defined"` in timing.toml.
* Only the 8 burst beats are modelled; READ/WRITE to a bank during its own tRCD, etc. are reported.
* Data of a write whose WDQS/DQ timing was violated is stored as X; a read of a cell never written (or corrupted) returns X on DQ (configurable to 0 / pattern).
