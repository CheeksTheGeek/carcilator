<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Rules extracted from JEDEC JESD79-3F for internal use; the specification is not reproduced (short cited paraphrases only). -->
# DDR3 features and rules (JESD79-3F, July 2012)

Citation: `JESD79-3F §x.y Table/Figure n (p.N)`; N is the printed page (PDF index = N + 14). Everything here is a paraphrase of a stated rule; the crate `ddr3` names every
checked rule in `rules.rs` with the citation used here.

## Latencies and bursts
* RL = AL + CL and WL = AL + CWL (§3.4.2.2, §3.4.4.2; p.25, p.31). AL = 0, CL-1 or CL-2 (§3.4.3.4 Table 4 p.28). There is no PL and no read-DBI latency term in DDR3.
* CL codes 5..14 (MR0 Figure 9 p.24, codes above 14 reserved), CWL codes 5..12 (MR2 Figure 11 p.30); the legal (CL, CWL) pairs per speed bin and tCK(avg) are the cells of
  `speed_bins.toml` (Tables 62-67, notes 1-4 p.165): both the CL row and the CWL row must be satisfied by tCK(avg).
* Burst: BL8 fixed, BC4 or BL8 on the fly (MR0 A1:A0), BC4 fixed; the on-the-fly choice is A12/BC# of the RD/WR command (Table 6, p.33). Burst order Table 3 (p.25):
  sequential or interleaved by MR0 A3; a BC4 read outputs the first four beats of the BL8 order and tri-states the rest (`T` entries); a WRITE ignores A2:A0 for BL8 and uses A2 (0 = beats 0-3, 1 = beats 4-7) for BC4.
* tWR and tWTR are measured from the first rising clock edge after the last write data: WL + 4 for BL8 and BC4 on the fly, WL + 2 for BC4 fixed by MRS (Table 3 note 1, p.25;
  Table 68/69 note 18, p.181; Figures 49-53).
* READ to WRITE command spacing: RL + tCCD + 2 tCK - WL after a BL8 read, RL + tCCD/2 + 2 tCK - WL after a BC4 read (Figures 36, 37, 40, 41, pp.63-65).
* tRTP = max(4 nCK, 7.5 ns) from the internal READ to PRECHARGE, a PRE may be issued AL + tRTP after the READ (§4.13.3 p.66); ACT to the same bank needs tRP and tRC.
* Auto precharge: the internal precharge begins at max(read: RD + AL + tRTP, write: end of data + tWR), tRAS permitting; tDAL = WR + RU(tRP/tCK) (Table 68 p.169).
* A burst cannot be terminated or interrupted (Table 6 note 5, p.34).

## Initialization and reset (§3.3, pp.19-21)
* Power-up (Figure 5): RESET# low at least 200 us with stable power, CKE low at least 10 ns before RESET# goes high; 500 us after RESET# high until CKE may go high; clock stable at least
  max(10 ns, 5 tCK) before CKE high, with NOP/DES registered at CKE high; tXPR = max(5 nCK, tRFC + 10 ns) to the first MRS; CKE stays high until tDLLK and tZQinit expire.
* Order: MRS MR2, MRS MR3, MRS MR1 (DLL enable), MRS MR0 (with DLL reset), ZQCL, then wait tDLLK and tZQinit (steps 6-11). tMRD between MRS, tMOD from the last MRS (Figures 7, 8).
* Reset at stable power (§3.3.2, Figure 6): RESET# low at least 100 ns, CKE low at least 10 ns before the release, then steps 2-11 of the power-up sequence.
* ODT stays Hi-Z while RESET# is asserted and until CKE is registered high; ODT is held static through initialization (§3.3.1 step 4).
* Mode registers have no defined value after power-up/reset and are all written (§3.4.1 p.22). An MRS must find all banks precharged (tRP met), no bursts, CKE high (p.23).

## Mode-register timing (§3.4.1)
* tMRD between two MRS (4 nCK); tMOD (max(12 nCK, 15 ns)) from an MRS to any non-MRS command; with RTT_Nom enabled before and/or after the MRS, ODT must be low from ODTLoff + 1 before to tMOD after (Figures 7, 8).
* DLL reset (MR0 A8) is self-clearing; tDLLK (512 nCK) must elapse before READ or synchronous ODT (§3.4.2.4).
* MR2 A6 (ASR) = A7 (SRT) = 1 is illegal (Table 11, p.47).

## DLL off and on (§4.5-§4.6, pp.37-39)
* DLL off = MR1 A0 = 1; entered only through self refresh with a frequency change (the switch procedures); read data tDQSCK(DLL_off) is vendor specific, RL = AL + (CL - 1)
  (Figure 13); only CL = 6 / CWL = 6 are required; tCK(DLL_OFF) >= 8 ns. ODT (RTT_Nom) and dynamic ODT (RTT_WR) are not supported in DLL-off mode.
* Frequency change only in self refresh or precharge power-down with CKE low and ODT low (§4.7, p.40); stable new clock tCKSRX before exit; DLL reset after the exit (power-down case).

## Write leveling (§4.8, pp.42-45)
* MR1 A7 = 1 enters, ODT may be asserted after tMOD, only DQS/DQS# terminate (Table 9); the controller drives DQS low then pulses DQS after tWLDQSEN (25 nCK); the first pulse no earlier than tWLMRD (40 nCK)
  after the MRS; the DRAM samples CK at the DQS rising edge and returns it on DQ (all DQs; x16 per byte lane) after tWLO (0..7.5/9 ns), error tWLOE 0..2 ns; tWLS / tWLH around the DQS crossing.
* Only NOP/DES, an MRS changing Qoff and the exit MRS are legal during write leveling; the exit MRS may also change A12-A11, A9, A6-A5, A2-A1; ODT low (tIS) before the exit MRS; DQ undefined until tMOD after the exit.
* With the output buffer enabled (A12 = 0) only RTT_Nom RZQ/2, RZQ/4, RZQ/6 are allowed (Table 9 note, p.43). Dynamic ODT is not available in write leveling (Figure 11 note *2).

## MPR (§4.10, pp.48-53)
* MR3 A2 = 1 enters (all banks precharged, tRP met); RD/RDA only (RDA = RD, auto precharge ignored); every DQ drives the pattern (x4: DQ0, DQ1-3 same or 0; x8: DQ0, DQ7:1 same or 0; x16: DQL0/DQU0), MR3 A1:A0 = 00:
  pattern 0,1,0,1,0,1,0,1 (burst order bit 0 first); BL8 A2:0 = 000 (order fixed), BC4 A2 = 0 -> 0,1,0,1 and A2 = 1 -> 0,1,0,1; A1:A0 must be 00; BA, A10 and A3-A9 ignored; A12/BC# selects BC4 on the fly.
  Regular read latencies and AC timing apply, the DLL must be locked. tMPRR (1 nCK) from the last MPR read to the MRS that reloads or disables it. No writes, PD or SR during MPR (§3.4.5.1).
* MR3 A1:A0 != 00 are RFU (Table 13); the model returns X for them.

## Refresh (§4.15, pp.76-78)
* REF needs all banks precharged (tRP) and takes tRFC (Table 61: 90/110/160/260/350 ns for 512Mb..8Gb); only NOP/DES until tRFC.
* Average interval tREFI 7.8 us (0-85 C), 3.9 us above 85 C (Table 61); up to 8 REF may be postponed (9 x tREFI between two REF), up to 8 pulled in, at most 16 REF in 2 x tREFI. Self refresh may be entered with
  8 postponed; the count carries over (p.77).
* Self refresh (§4.16, pp.79-80): entered from all-banks-idle with ODT off; CKE held low >= tCKESR (tCKE + 1 nCK); clock may be changed/stopped tCKSRE after entry and must be stable tCKSRX before exit;
  exit: tXS to commands not needing a locked DLL (NOP/DES on every edge), tXSDLL to commands that do; at least one REF after exit before re-entering self refresh (after tXS).
  The DLL is disabled on entry and re-enabled with a DLL reset on exit (DLL on mode). ZQ calibration may be issued in parallel with DLL lock. First write or write leveling no earlier than 512 nCK after exit (Table 6 note 9).
* MR2 SRT/ASR select the self-refresh temperature behavior (§4.9, Tables 10-11 pp.46-47); PASR (MR2 A2:A0) loses data outside the selected array on self-refresh entry (§3.4.4.1).

## Power down (§4.17, pp.81-87)
* Entered by CKE low with NOP/DES; not allowed while MRS, MPR, ZQ calibration, DLL locking, read or write is in progress. Precharge power down (all banks closed): slow exit (MR0 A12 = 0, DLL frozen,
  tXPDLL for DLL commands, tXP otherwise) or fast exit (A12 = 1, tXP); active power down always fast (DLL kept). tCKE minimum pulse, tPD (min tCKE, max 9 x tREFI), tCPDED command pass disable delay.
* Entry timing: ACT/PRE/REF to PDE tACTPDEN/tPRPDEN/tREFPDEN, RD/RDA RL + 4 + 1, WR WL + 4 + RU(tWR/tCK) (BC4 fixed WL + 2 + ...), WRA WL + 4 + WR + 1 (WL + 2 + WR + 1), MRS tMOD (Tables 68/69).
* Case 1 (§4.17.2): tPD(min) = tCKE(min) between PDE and PDX. Case 2 (§4.17.3): REF between a slow-exit PDX and the next PDE needs tXP before the REF and tXPDLL (from the PDX) before the next PDE.
* RESET# low during power down leaves power down and resets the device. In MPR mode PD and SR are not allowed.

## ODT (§5, pp.88-107)
* ODT enabled when any of MR1 {A9,A6,A2} or MR2 {A10,A9} is non-zero (§5.1); synchronous ODT while the DLL is on and locked: RTT on ODTLon = WL - 2 clocks after ODT is sampled high, off ODTLoff = WL - 2 after low.
  ODT must stay high ODTH4 (4) clocks, and ODTH8 (6) after a BL8 write registered with ODT high, 4 after a BC4 write (Figure 77).
* Dynamic ODT (§5.3): when MR2 A10:A9 != 00 and a write is registered, ODTLcnw = WL - 2 after the write RTT_WR replaces RTT_Nom; ODTLcwn4 = 4 + ODTLoff (BC4) / ODTLcwn8 = 6 + ODTLoff (BL8) after the write RTT_Nom returns (Table 16 p.94).
  Not supported with the DLL off. RTT must be off from half a clock before the read preamble to the end of the postamble (§5.2.3).
* Asynchronous ODT (precharge power-down with DLL frozen, §5.4): tAONPD/tAOFPD 2..8.5 ns; transition periods around PD entry (tANPD = WL - 1 before CKE low to tCPDED after, or tRFC after a REF) and PD exit
  (tANPD before CKE high to tXPDLL after) where the response may be synchronous or asynchronous (Table 19).
* Write leveling: ODT terminates DQS only (Table 9). In self refresh ODT is not supported and must be low (§4.16). TDQS (x8, MR1 A11 = 1) terminates like DQS; DM is then not available (Table 5 p.29).

## ZQ (§5.5, pp.107-108)
* ZQCL (tZQinit = max(512 nCK, 640 ns) after reset, tZQoper = max(256 nCK, 320 ns) otherwise), ZQCS (max(64 nCK, 80 ns)); all banks precharged (tRP) before, CKE high, ODT off and no other activity on the channel during the
  calibration (Figure 89 notes); the first ZQCL after reset is the tZQinit one; ZQ may overlap the DLL lock after self-refresh exit.

## Write timing (§4.14)
* Strobe and data requirements per beat: tDQSS (DQS rising to CK rising, +-0.25/0.27 tCK) for each rising CK edge that starts a beat pair, tDSS / tDSH (DQS falling edge setup / hold to CK rising), tDQSL / tDQSH,
  tWPRE (0.9 tCK) / tWPST (0.3 tCK), tDS / tDH (data to DQS), tDIPW. A violation can corrupt the written location but "the DRAM will work properly afterwards" (§4.14.2): data of the offending write is undefined.
* DM is sampled at both DQS edges, one DM per 8 DQ; DM high masks that beat (§4.14.3). On x8 with TDQS enabled DM does not exist.

## Not simulated electrically
Chapters 6-11 (absolute maximum, DC/AC input levels, output driver, ODT resistance, slew), IDD (§12) and capacitance (Tables 59-60) are not modelled; tVAC (Tables 75/81) cannot be checked on a digital pin.
