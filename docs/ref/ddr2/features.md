<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Rules paraphrased from JEDEC JESD79-2F for internal use. -->
# DDR2 features and rules (JESD79-2F §3, §4)

Every rule below is a `Rule` of `crates/ddr2/src/rules.rs` (name = the label printed in a violation).

## Initialization (§3.3.1, pp.17-18)
After a stable clock (200 us) CKE rises with NOP / DES (`INIT(clock stable)`); 400 ns of NOP / DES, then PRECHARGE ALL (`INIT(400 ns)`); EMR(2), EMR(3), EMR(1) with the DLL enabled and A9:A7 = 000, MRS with the DLL reset (A8 = 1), PRECHARGE ALL, at least two REF
(`INIT(2 REF)`), MRS with A8 = 0, then at least 200 clocks after the DLL reset the OCD default (A9:A7 = 111) and the OCD exit (000) (`INIT(OCD)`); the registers in the wrong order are `INIT(order)`, a command before the end is `INIT(incomplete)`, CKE low is `INIT(CKE)`.

## Mode registers (§3.4, Figures 15-18)
MR: BL (A2:A0 = 010 BL4, 011 BL8), BT (A3), CL (A6:A4 = 2..6), TM (A7 = 0), DLL reset (A8), WR (A11:A9 = 1..5 -> 2..6 clocks, >= RU(tWR / tCK)), PD (A12). EMR(1): DLL (A0), drive strength (A1), Rtt (A6, A2: 0 / 75 / 150 / 50 ohm), AL (A5:A3 = 0..5), OCD (A9:A7), DQS# disable
(A10), RDQS (A11, x8 only), Qoff (A12). EMR(2): A7 SRF only; EMR(3): all RFU. Reserved codes are `MR(reserved)` / `MR(CL)` / `MR(WR)` / `MR(AL)` / `MR(combination)`.

## OCD (§3.4.3)
OCD calibration mode (EMR(1) A9:A7 != 000) admits only EMRS, NOP and DES with CKE high (`OCD(usage)`); drive(1) / drive(0) drive DQ, DQS and DQS# (the controller measures them); adjust mode needs BL = 4 (`OCD(adjust)`).

## ODT (§3.4.4, §3.4.5)
ODT sampled high turns the termination on tAOND = 2 clocks later, sampled low turns it off tAOFD = 2.5 clocks later (`tAOND`, `tAOFD`, windows tAON / tAOF produced at the nominal); in slow-exit power down and precharge power down the pin is asynchronous (tAONPD / tAOFPD). The pin may not change within tANPD = 3 clocks before a
power-down entry nor within tAXPD = 8 clocks after an exit; ODT is low tAOFD before a self-refresh entry and during tXSRD; an EMRS that changes Rtt needs ODT low tAOFD before it and until tMOD,max after it.

## Commands (§4.1 Table 13)
No burst terminate. MRS / REF / SRE / PRE / PREA / ACT / WR(A) / RD(A) / NOP / DES / PDE / PDX / SRX. The RAS#=H CAS#=H WE#=L encoding is reserved (`CMD(illegal)`).

## Reads and writes (§3.6)
RL = AL + CL, WL = RL - 1. ACT to RD / WR: tRCD - AL (posted CAS), at least one clock. RD to RD / WR to WR: tCCD = 2; a BL8 burst is interrupted by a same-direction command exactly two clocks later (never an auto-precharge burst, never BL4). RD to WR: BL/2 + 2 clocks. WR to RD: CL - 1 + BL/2 + tWTR.
Write data: first DQS rising edge at WL +- tDQSS, preamble tWPRE, postamble tWPST, tDQSH / tDQSL pulses, tDSS / tDSH to the clock, DQ / DM setup tDS and hold tDH to each DQS edge, pulse width tDIPW.

## Precharge and auto precharge (§3.7, §3.8)
PRE after ACT: tRAS (and at most 70 us); after RD: AL + BL/2 + max(tRTP, 2 clocks) - 2; after the end of write data: tWR. PRECHARGE ALL: tRP + 1 tCK on an 8-bank device. RDA starts the internal precharge at max(RD + AL + BL/2 + max(tRTP, 2) - 2, ACT + tRAS), WRA at
the end of the write data + WR; the next ACT is tRP later (tDAL = WR + tnRP for a write).

## Refresh, self refresh, power down (§3.9-§3.11)
At most eight REF are postponed: 9 x tREFI between REF (`tREFI(postpone)`, in power down `tPD(max)`). Self refresh needs all banks idle (`SR(banks idle)`), at least tCKE (3) clocks, exit with NOP / DES then tXSNR = tRFC + 10 ns (non-read) or tXSRD = 200 clocks (read), one extra REF before the next entry
(`SRX(extra REF)`). Power down: CKE not low during an MRS or a read / write burst (`PD(busy)`); exit tXP, a read after active power down tXARD (fast) or tXARDS = n - AL (slow, MR A12).
