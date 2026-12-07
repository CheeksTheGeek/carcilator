<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD270-4A for internal use; the specification itself is not reproduced. -->
# HBM4 features and behavioural rules (JESD270-4A §3-§6): what the model implements

Citation: `§x.y Table n (p.N)` with N the printed page. "Model" says where the behaviour lives in `crates/hbm4`.

## 1. Initialization and reset (§4, pp.10-19)
* Power-up (§4.1, Fig 5, Table 7): RESET_n low >= tINIT1 (200 us) with stable power; CK_t/CK_c static LOW/HIGH >= tINIT2 (10 ns) before RESET_n high; R[3:0] = PDE state and C[2:0] = CNOP >= tINIT7 (2 nCK) before CK toggles; the device resets into precharged power-down; tINIT3 (4 ms) internal fuse/calibration; CK stable >= tINIT4 (10 nCK) before R[3:0] go HIGH (PDX), then tINIT5 (200 ns) before the first MRS. Rules INIT(*).
* Reset with stable power (§4.2, Fig 6): RESET_n low >= tPW_RESET (1 us). CATTRIP is sticky and survives a functional reset. RDQS_t/c are driven static LOW/HIGH and AERR/DERR LOW from tINIT6 (100 ns) after RESET_n assertion.
* RESET_n low asynchronously resets all channel state (mode registers undefined, memory array contents are not guaranteed but the model keeps them), refresh bank counter, DBI state, RAA counters, DRFM address registers, ECS counters/logs (§6.9.4).
* IEEE1500 lane repair (§4.4, §6.7): through the serial port (SOFT_LANE_REPAIR 12h, HARD_LANE_REPAIR 13h, docs/ref/hbm4/ieee1500.md) and backdoor; channel disable: backdoor only.

## 2. Channel organization (§3)
Two pseudo channels, shared MRs/CK/row and column bus, per-PC banks (16/32/48/64 by density, §3.2 Table 4), bank groups (Table 5), SID as bank bits. Commands carry PC; the other PC executes RNOP/CNOP (Table 33 note 5).

## 3. Commands (§6.3)
Row: RNOP, ACT (1.5 cycle), PREpb, PREab, REFab, REFpb, RFMab, RFMpb, PDE, SRE, PDX/SRX. Column: CNOP, RD, RDA, WR, WRA, MRS (§6.3.1 Tables 33-35). Second-cycle falling edge legality after ACT, REF and PRE pairing per Table 35. Reserved encodings are rule `CMD(reserved)`.
* tRAS/tRP/tRTP/tWR rounding to half clocks: nXX = 0.5 x RU(2 x tXX / tCK) with the +0.5 nCK rule for tRP (§6.3.2.4).
* Auto-precharge starts at max(RTP after RD, tRAS) / (WL + 2 + WR after WR, tRAS) (§6.3.2.3.1, Table 36); a command to a bank in auto-precharge is illegal until tRP.
* Table 36 delays between every pair of commands (RD->PRE, WR->PRE, RDA->ACT = RTP + RU(tRP/tCK), WRA->ACT = WL + 2 + WR + RU(tRP/tCK), PRE->PRE tPPD, ...).

## 4. Refresh (§6.3.2.5)
REFab (tRFCab by density; all banks of the PC precharged with tRP), REFpb with the rolling bank counter per SID (Table 37; a REFpb to a bank is illegal until all banks of the SID were refreshed; the counter is reset by reset, REFab or SRE), tRREFD between REFpb/RFMpb and to ACT of another bank, tRFCpb to the same bank, tFAW counts ACT and REFpb. Postponing: at most 8 REFab postponed, <= 9 x tREFI between REFab, <= 9 REFab per tREFI; per-bank the same (Figs 24-28). Table 38 scheduling matrix.
* RFM (§6.3.2.5.3): RAA counter per bank, +1 per ACT, RAAIMT / RAAMMT / RAADEC from DEVICE_ID (Table 132), RFMab/RFMpb decrement by RAAIMT, REF decrements by RAADEC, ACT illegal at RAAMMT, counters reset when in self refresh >= tRAASRF; a device with RFM = 0 executes RFM as RNOP (Table 40). ARFM levels A..C via MR8 OP[5:4] (Table 39); changing level needs RAA = 0.
* DRFM (§6.3.2.5.5): ACT with the DRFM bit captures the row address in a per-bank register (MR0 OP3), the next RFMpb to the bank becomes a DRFMpb of tDRFM = 2 x tRRF x BRC (Table 42), repeated ACT of the open row with DRFM = 1 after tRRDL, tDRFM2PRE, tDRFMI. Table 41 timings.

## 5. Read and write data (§6.3.3)
BL8 only, no interruption. WL x tCK + tDQSS first write data; RL x tCK + tDQSS + tWDQS2DQ_O first read data; PL parity latency. Strobes: WDQS preamble/postamble (tWPRE1, tWPST1), read-time WDQS (tWPRE2, tWPST2), RDQS (tRPRE, tRPST with MR7 OP6). Write data is captured by the unmatched WDQS->DQ path: sampled tWDQS2DQ_I after each WDQS edge, DQ must be stable for tDIVW around that point (rule tDIVW) and pulses >= tDIPW. Per-PC bus turnaround: tWTRS/tWTRL (internal write to read: WL + 2 + tWTR after the write command), tRTW.
* DBIac (§6.2): byte granular; write: invert when DBI sampled HIGH; read: invert when the number of toggling bits > 4 or == 4 with DBI previously HIGH; internal DBI state reset on RESET_n, MRS, write-to-read turnaround, self-refresh exit; first read after a reset preconditions the bus LOW.
* Data parity (§6.4.2, Table 48): DPAR per DWORD, PL cycles after the data, sum of data (+ECC when MD, + DBI when WDBI/RDBI) and DPAR; odd -> DERR HIGH for 1 tCK, tPARDQ after the cycle of error inputs; the write is NOT blocked.
* CA parity (§6.4.1, Table 47): over R[9:0], C[7:0], ARFU, APAR every edge, even parity expected; AERR high 1 tCK, tPARAC after the erroneous cycle; commands still execute; checking suspended in power-down / self refresh (resumes tXP / tXS).

## 6. Power modes (§6.3.4)
PDE/PDX (tCPDED, tCKPDE, tCKPDX, tXP, tPD, tACTPDE, tPRPDER/F, tREFPDE, tREFPBPDE, tMRSPDE, tRDPDE, tWRPDE, tWRAPDE; R0 LOW holds; pin states Table 45), SRE/SRX (tCKSR, tCKSRE, tCKSRX, tRDSRE, tWRSRE, tWRASRE, tXS, tXSMRS, tXSMRSF; all banks of both PCs precharged with tRP; pin states Table 46; the clock may stop or change frequency, §6.5). Max duration in power-down 9 x tREFI.

## 7. ECC and metadata (§6.9)
272-bit user word per PC access: 256 data + 16 metadata (ECC pins) per BL8; on-die symbol ECC with SEC at symbol granularity (symbol size and H-matrix are implementation specific: **defined here**, 16-bit symbols, HD7). SEV pins report NE/CEs/CEm/UE (Table 68) when MR9 OP1; CEs reported only after ERRCNT > ERRTH (Table 69). Auto-ECS in REFab (MR9 OP4) and SRE (MR9 OP5) with the ECS flag (R4, Table 66), CEm correction MR9 OP6, error log priority NE < CEs < CEm < UE (Table 65), log reset by RESET_n, MR9 OP7 (self clearing within tMOD) or MR8 OP2 on read-out; ECC engine test mode MR9 OP[3:2] (WR = error injection, RD = outcome, no ACT needed, Tables 70-71). Fault injection backdoor for tests.

## 8. Training and monitoring
WDQS-to-CK alignment training (MR8 OP3, §6.1.1, Table 31): phase detector result on DERR0/1 (early -> HIGH, late -> LOW); only REFab/REFpb/RFMab/RFMpb/RNOP/CNOP/MRS allowed. DCM (MR6 OP7:6, §6.11.3, Table 75): DERR carries duty >= 50% after tDCMM, requires fCK >= fCKDCA. Rx offset calibration (MR8 OP1, tOSCAL <= 6 us, optional, §6.12). DCA codes (MR10, MR11) stored; fCKDCA. The loopback modes (§6.8) are modelled (`loopback.rs`, ieee1500.md). WDQS interval oscillator (WOSC, IEEE1500), lane/self repair (§6.7, §6.13), boundary scan: IEEE1500 only (ieee1500.md).

## 9. CATTRIP (§6.6)
CATTRIP output is sticky HIGH when the junction temperature exceeds the trip point, forced by MR7 OP7 = 1 (a test), not cleared by RESET_n (only by power-off; MR7 OP7 = 0 sets it back LOW, §6.6 text).

## 10. Not electrically simulated
Chapters 7-9 (operating conditions, Rx/Tx electrical, IDD) and 11-12 (bump map, assembly) are out of scope (digital model).

## DCA and DCM refinements (§6.11, rules fCKDCA / tDCMM)
* The DCM measures only the WDQS pulses since the enabling MRS (MR6 OP6); DERR carries the result tDCMM after it (Table 75). The monitor has a hysteresis (**defined here**: 0.8 %, with the 0.5 % DCA step and a 50 % duty cycle it reproduces Table 76 exactly): the no flip
  measurement (MR6 OP7 = 0) switches 0.8 % early, the flipped one (OP7 = 1) 0.8 % late (Table 78), so the average of the two results points at the DCA code that centres the duty cycle.
* Rule `fCKDCA` (new): a DCA code other than 0000 in MR10 / MR11 or the DCM start needs tCK <= 833.333 ps (fCK >= 1200 MHz, Table 108 note 36). tDCMM: Table 77 says 2 us and Table 108 says 1 us for the same parameter; the model uses the Table 108 value (1 us).
