<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-4E for internal use; the specification itself is not reproduced. -->

# LPDDR4 features and rules the model implements (JESD209-4E)

Each item: rule, citation, and whether a number is "defined here" (the specification is silent). Timing values: timing.toml / latency.toml.

## Initialization and reset (§3.3, Tables 7-10 (p.39-42))
* RESET_n LOW >= tINIT1 (200 us) after the supplies are stable; CKE LOW >= tINIT2 (10 ns) before RESET_n rises; CKE stays LOW >= tINIT3 (2 ms) after RESET_n
  rises; the clock runs >= tINIT4 (5 tCK) before CKE rises; first MRW/MRR >= tINIT5 (2 us) after CKE rises; boot clock period tCKb >= 18 ns guaranteed.
  A reset with stable power needs RESET_n LOW >= tPW_RESET (100 ns) and CKE LOW 10 ns before RESET_n rises (§3.3.2).
* Table 7 defaults: FSP-OP = FSP-WR = 0, WLS = 0, WL = 4, RL = 6, nRTP = 8, nWR = 6, DBI off, ODTs off, VREF(CA) = VREF(DQ) = range[1] 001101.
* Order after init (Figure 8): MRW (pull-up/down, ODT) -> ZQCal Start -> tZQCAL -> ZQCal Latch -> tZQLAT -> CBT -> write leveling -> DQ training.
  The model does not enforce the optional training order; it enforces each step's own rules.

## Clocking
The clock may change frequency with CKE LOW (§4.45, §4.28: CBT; §4.20: self refresh); every `nCK`/`ns` limit is resolved against the clock period
measured on the last two rising CK_t edges (defined here: limits are re-resolved per edge, the rolling tFAW window sums time, §4.2).
RL/WL/nWR/nRTP must belong to the band of the running CK frequency (Table 100/101 note 1): rule `MR(frequency)`.

## Mode registers and set points (§3.4, §4.29, Table 139 (p.207))
MRW = MRW-1 + MRW-2 (tMRW), MRR = MRR-1 + CAS-2 (tMRR). Registers with two physical copies are selected for access by MR13 OP6 (FSP-WR) and used
by MR13 OP7 (FSP-OP). Switching FSP-OP takes tFC (tFC_Short for one VREF(CA) step in one range, tFC_Middle for two or more steps, tFC_Long when the
range changes: Tables 141-143 (p.209)). CKE LOW in CBT switches to the alternate set, CKE HIGH back (§4.28.1).
MRR returns OP[7:0] on DQ[7:0] in UI0-3 (Table 122 (p.160)); the remaining UIs are defined here as a repetition of UI0-3 ("valid but undefined").

## Banks, ACT, PRE, READ, WRITE
ACT: tRCD, tRC, tRAS, tRRD, tFAW (4 ACT/REFpb in a rolling window, §4.2); PRE single bank tRPpb, all banks tRPab; tPPD between PRE (not auto-precharge).
READ BL16/BL32, on-the-fly through the command BL bit when MR1 OP[1:0] = 10; WRITE and MASK WRITE (BL16 only), auto-precharge. Burst order Tables 18/19.
Constraints between commands: Tables 105-108, 112-113 (p.127-145). Data: read DQS preamble (static/toggle) + 0.5/1.5 tCK postamble, write 2 tCK
preamble; tDQSS 0.75-1.25 tCK, tDQS2DQ; DQS_c is the complement of DQS_t at every write strobe edge (rule `DQS(differential)`, §2.6 Table 1: a differential pair; judged at the
end of the instant of the DQS_t edge, because the pins of one instant are applied one at a time); DBI (read: DMI = 1 and the byte inverted when more than four bits are 1; write: DMI = 1 inverts the received
byte) and data mask (Table 109 (p.130)): the mask is only valid in a MASK WRITE with MR13 OP5 = 0.

## Refresh (§4.19, Tables 114-119 (p.146-153))
REFab (all banks idle) tRFCab; REFpb tRFCpb to the same bank, tpbR2pbR to another bank; the per-bank order is free but each bank once per cycle of eight
(`REFpb order`); REFab resets the bank counter; at most 8 refresh commands postponed or pulled in (9 x tREFI maximum interval; the multipliers depend on MR4,
Tables 116/117); 16 REF within 2 x tREFI.

Refresh management (§4.47, Tables 24, 70/71, 82/83, 176; `Options::rfm`, MR24 OP[0] = 1): a rolling accumulated ACT counter per bank (RAA), RAAIMT and the RAAMMT
multiplier from MR24, RAADEC (x1, x1.5, x2) from MR36 OP[1:0]. An ACT to a bank whose counter reached RAAMMT is illegal (`RFM(RAAMMT)`). A REF decrements the
counter of the banks it refreshes by RAAIMT, an RFM by RAAIMT x RAADEC, both down to 0 (§4.47.1 p.270-271). The RFM command is the REF with the RFM bit (CA3 of the
second cycle) set, only when MR24 OP[0] = 1 (otherwise CA3 is ignored): CA5 = H is an RFMab, CA5 = L an RFMpb to BA[2:0]. Timing, `tRFMab` / `tRFMpb` (Table 176):
the cycle time after an RFMab / RFMpb to its bank replaces tRFCab / tRFCpb for the next ACT (the REF separations between commands are unchanged: "same minimum
separation requirements as those for the REF command"; the cycle time of a following REF or RFM is the RFM's). Defined here: an RFM does not count as a
refresh in the postpone / burst accounting and does not satisfy the REF required after a self refresh exit ("an RFM does not replace the periodic REF",
§4.47.1 p.271); an RFMpb does not count in the per bank order of eight but follows tpbR2pbR / tRRD / tFAW like a REFpb. Table 176 is TBD for densities other than
8, 12 and 16 Gb: no limit is invented, the REF cycle time applies there.

## Self refresh and power-down (§4.20, §4.44)
SRE (idle device, burst complete), CKE LOW after tESCKE, minimum time tSR, exit: CKE HIGH then SRX; commands after tXSR (tRFCab + 7.5 ns); one REF is required after
exit before the next SRE (§4.20.1). MRR/MRW (not PASR/SR-abort), MPC and DES are allowed during self refresh (and during tXSR). Power-down: CKE LOW after tCMDCKE of the last command,
CS LOW tCSCKE before and tCKELCS after, clock valid tCKELCK after; CKE pulse width tCKE; exit tXP (tCKEHCS CS requirement). CKE must not go LOW during VREF
or CBT or VRCG MRW (§4.44.1).

## Training
* CA VREF / command bus training (§4.28 Mode 1, x16): MR13 OP0 = 1 then CKE LOW: DQ[6:0] captured on DQS_t[0] edges (after tCAENT) set VREF(CA) (MR12 form), CS HIGH
  latches CA[5:0] to DQ[13:8] after tADR; CKE HIGH exits.
* CBT of a byte mode (x8) die (§4.28.2, Tables 134-138; `docs/ref/lpddr4/timing.toml` rows `_m2`, tAD2DQ7, tADSPW, tDQ7SH, tADVW, tODToffCBT, tODTonCBT):
  MR12 OP7 selects the mode, read from the set point in use during training (the alternate one after CKE LOW; defined here: the text says "to set MR12 OP[7] = 1" before
  entry). MR12 OP7 = 1 on a die without byte mode is `MR(reserved)` (MR12 note 7). **Mode 1** returns CA[5:0] on DQ[5:0] at once and has no DQS
  VREF(CA) input ("VrefCA input procedure removes", §4.28.2). **Mode 2** (Figures 113-117): DQS_t[0] pulses capture DQ[6:0] as VREF(CA); a run is two or more pulses
  `tDQSICYC` (5-100 ns) apart (defined here: a lone pulse is never captured and is reported as `tDQSICYC`, from note 1 of Figure 114 "at least 2 consecutive pulses"; a
  pulse more than 100 ns after the previous one starts a new run); the level settles tVREFCA(Short 100 ns one step / Middle 200 ns two or more steps / Long 250 ns
  range change, Table 138 notes 2-4) after the last pulse and not before an earlier pulse of the update has settled. CS HIGH samples CA: the die drives DQ[5:0] = CA,
  DQ6 meaningless (unknown), DQ7 a strobe. The read window is defined here at the worst case of Table 138 (every value is allowed to be faster): data valid tADR(max) = 20 ns
  after the CS sample, DQ7 high tAD2DQ7(min) = 3 ns later for tADSPW(min) = 3 ns, data held tDQ7SH(min) = 10 ns after DQ7 falls, so tADVW = 16 ns and the window ends 36 ns
  after the sample (DQ Hi-Z); each output change appears at the first evaluation at or after its instant and the stepping shows every phase (a 3 ns DQ7 pulse is never
  skipped by a slow clock). Controller rules: CS HIGH to CS HIGH `tCACD` = max(110 ns, 4 nCK); a DQS_t pulse at least `tHZ2VREF` = max(10 ns, 5 nCK) after the end of the read
  data (defined here as the Hi-Z instant; the specification gives no reference event for tHZ2VREF); CKE HIGH at least `tCBTRTW` = 2 ns after the end of the read data
  (Figure 116 note 3: "CKE must be held low from when CS transitions high to when tCBTRTW is satisfied"; the end of the data is taken as the reference as in Figure 116).
  tCS_VREF does not apply to mode 2 (Table 138 has no such row). tCAENT, tDStrain/tDHtrain, tDQSCKE, tCKPRECS/tCKPSTCS, tXCBT apply as in mode 1.
* Write leveling (§4.30): MR2 OP7 = 1; DQS_t/DQS_c captured CK level on DQ[7:0]/DQ[15:8] after tWLO; tWLDQSEN, tWLMRD; tWLS/tWLH vs CK.
* RD DQ calibration (§4.31, MPC 1000011 + CAS-2): MR32 then MR40 (bit 0 first) on all DQ with invert masks MR15/MR20, DMI carries the pattern un-inverted (and no DBI).
* MPC WR/RD FIFO (§4.32, Table 151, 157): five-deep 16-bit FIFO; DQS-DQ training.
* DQS interval oscillator (§4.33): MPC start/stop, MR23 run time, count in MR18/MR19, tOSCO after stop. The oscillator period is defined here (default 1000 ps).
* Read preamble training (§4.34): MR13 OP1, DQS_t LOW / DQS_c HIGH within tSDO, only RD DQ calibration allowed.
* ZQ (§4.38, Table 159): ZQCal Start, tZQCAL >= 1 us, ZQCal Latch, tZQLAT; MR10 ZQ reset, tZQRESET; PU-CAL equal on both channels (MR3 note 4).
* VRCG (MR13 OP3, Table 127): tVRCG_ENABLE/DISABLE; VREF(CA)/VREF(DQ) steps (MR12/MR14 writes) require tVREFCA_*/the VREF settling time before dependent operations.

## ODT (§4.40-4.42, Tables 163-168)
CA ODT: MR11 OP[6:4] with ODT_CA pad / MR22 (recorded). DQ ODT: MR11 OP[2:0]; the DQ and DQS termination of the die is Hi-Z until a WRITE / MASK WRITE
(§4.41.2: "DRAM ODT is always Hi-Z", turned on by the Write-1 command) and is published at the pins as an `OdtState` (`ChanOut::odt_dq` / `odt_dqs`, `rtt_dq` in ohms
while not Hi-Z): Hi-Z before CAS-2 + ODTLon + tODTon(min), turning on until + tODTon(max), on until CAS-2 + ODTLoff + tODToff(min) (BL32: + 8 tCK, Table 167 note 2),
turning off until + tODToff(max), then Hi-Z (Table 168 1.5 / 3.5 ns, Figure 147; a boundary instant belongs to the later state, defined here); overlapping writes keep it on.
No ODT latency exists below 533 MHz / for WL set A below 800 MHz (Table 167): the termination stays Hi-Z there. Write leveling: DQS on, DQ off (Table 169). Not in
power-down and self refresh. CBT mode 2 (Table 138, every transition at its maximum): both terminations turn on tCKELODTon (20 ns) after CKE LOW, the DQ[6:0] one turns off
tODToffCBT (20 ns) after a CS sample and back on tODTonCBT = max(10 ns, 5 nCK) after the end of the read data, both turn off tCKEHODToff (20 ns) after CKE HIGH. The
value of the resistance is MR11 of the set point in use. Resistances are not simulated electrically.

## Post package repair (§4.48, Table 178)
MR4 OP4 enters/exits PPR; guard-key sequence (§4.48.1), tPGM, tPGM_Exit, tPGMPST; MR3 OP2 protection is sticky.

## LPDDR4X
JESD209-4E contains no digital difference for LPDDR4X: the only 4X text is the unterminated CK mid-level definition in the clock input tables (Table 188 note 5)
and the 4X ballout titles of §2.3. The LPDDR4X variant (VDDQ 0.6 V, JESD209-4-1) is therefore the same state machine; `Config::variant` records it and
the electrical differences are not modelled. The addendum is not available: gap.
