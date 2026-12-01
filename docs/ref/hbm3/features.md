<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD238B.01 for internal use; the specification itself is not reproduced. -->

# HBM3 behaviour rules used by the model (JESD238B.01)

Citation: `§clause Table/Figure (p.N)` with N the printed page. Waveforms are not transcribed.

## Clocking and data path (§6.1, §6.3.3)
* CK_t/CK_c: R and C buses latched on both edges (DDR). WDQS runs at twice the CK frequency (one WDQS pair per DWORD), the data bus is DDR on WDQS: BL = 8 = four WDQS cycles = two tCK. (§6.1, §2, p.2, p.27)
* Write: first valid data WL x tCK + tDQSS after the CK rising edge of the WRITE; the first WDQS edge (WL - 1) x tCK + tDQSS after it; fixed 2-pulse preamble (tWPRE1), 2-pulse postamble (tWPST1); unmatched WDQS-DQ path trained so DQ is centred on WDQS with tDIVW. (§6.3.3.3, p.67)
* Read: the controller drives WDQS (fixed 4-pulse preamble tWPRE2, 2-pulse postamble tWPST2) before the read data strobe; RDQS (2-pulse preamble/postamble) and DQ/DBI/ECC/SEV/DPAR are generated from WDQS: first WDQS edge (RL - 2) x tCK + tDQSS, first RDQS edge (RL - 1) x tCK + tDQSS + tWDQS2DQ_O, first data bit on the third rising RDQS edge, i.e. RL x tCK + tDQSS + tWDQS2DQ_O after the READ. (§6.3.3.2, p.57-58)
* During inactivity WDQS/RDQS_t are LOW and _c HIGH; preamble + postamble is even so the internal WDQS/2 divider phase is kept (no sync needed). (§6.1, p.26)
* Burst order is fixed; column address CA[4:0] selects a 256-bit word; no truncation or interruption of a burst. (§3.2 Table 4 note 2; §6.3.3.2)
* Row-bus `ACT` occupies R, F, R beats; all its timing references the second rising edge except tXP/tXS (first). Only RNOP, PREpb to a different bank or PREab to the other PC may follow on the falling edge of the second cycle. (§6.3.2.2, p.38-40, Table 30 note 9)
* PRECHARGE/PRECHARGE ALL on rising or falling edges (Table 32). Row timings tRAS/tRTP/tWR/tRP use N = 0.5 x RU(2 t / tCK); if a tRP result lands on a falling edge add 0.5 nCK (activates only on rising edges). (§6.3.2.4, p.45)
* Auto precharge: read begins RTP clocks after the READ (or after RAS clocks from the ACT, whichever later), write (WL + 2 + WR) clocks after the WRITE (or after RAS). Table 33 gives every command-to-command delay. (§6.3.2.3.1, p.43-44)

## Data bus inversion (§6.2)
* WDBI (MR0 OP1) / RDBI (MR0 OP0) per byte. Write: byte inverted if DBI sampled HIGH. Read: the DRAM counts DQ transitions against the previous state; inverts and sets DBI HIGH when more than 4 bits transition, or exactly 4 and the previous DBI was HIGH (Table 29, p.31).
* The internal DBI state resets LOW on RESET_n deassertion, an MRS, a write-to-read turnaround and self refresh exit; the first read after a reset preconditions the bus LOW regardless of RDBI; DPAR is not in the calculation. (§6.2.1.1, p.31)

## Parity (§6.4)
* CA parity (MR0 OP6): even parity over R[9:0], C[7:0], ARFU, APAR on every CK edge; AERR HIGH for 1 tCK, tPARAC later; commands execute regardless; consecutive errors keep AERR high. Not evaluated at PDX/SRX and suspended (AERR LOW) in power-down/self refresh. (Table 42, p.87-89)
* Data parity (MR0 OP5 WPAR / OP4 RPAR): one DPAR per DWORD, PL (MR1) clocks after the data; covers DQ, ECC (if MD), DBI (if enabled) and DPAR, per UI; for a write DERR is HIGH 1 tCK, tPARDQ later per erring clock half; the write still completes. (Table 43, p.90-91)

## Refresh (§6.3.2.5-§6.3.2.8, §6.6)
* REFab: all banks precharged with tRP met; tRFCab to the next command; REFab count: at most 8 postponed, maximum interval 9 x tREFI; at most 9 REFab in tREFI. (p.46-47)
* REFpb: bank order free, but every bank of an SID once per set of 16 (SID bank counter reset by REFab, SRE, reset); tRREFD between REFpb to different banks and to a different-bank ACT; tRFCpb to the same bank; tRRD/tFAW apply to REFpb as to ACT; none within tRFCpb after the last REFpb of a set. (p.48-51, Table 35)
* RFM: RAA counter per bank (+1 per ACT; RFM subtracts RAAIMT, REF subtracts RAAIMT x RAADEC); ACT to a bank at RAAMMT is illegal; an RFM on a part with RFM = 0 (and ARFM level default) is an RNOP; ARFM levels A-C via MR8 OP[5:4] (Tables 36, 37, p.53-55).
* TEMP[1:0] refresh-rate report: 00 1 x tREFI, 01 0.5 x, 11 0.25 x, 10 reserved; CATTRIP sticky, forced by MR7 OP7. (§6.6 Table 44, p.94)

## Power modes (§6.3.4)
* PDE (R[3:0] = H L H L both edges) + CNOP held tCPDED; the clock stable tCKPDE; R0 low keeps the device in power-down; PDX when R0 registered HIGH, valid command tXP later; tPD min. No new ACT-to-PDE below tACTPDE etc. (Table 93, Table 40, p.77-82)
* SRE (R[3:0] = L H L L) + PDE/CNOP for tCPDED; at least one internal refresh per tCKSR; clock may stop or change frequency (§6.5) and must be stable tCKSRX before exit; tXS to any command (tXSMRS to an MRS; tXSMRSF after a frequency change). (p.83-86, Table 41)

## ECC and error severity (§6.9)
* 272-bit data word per PC (256 DQ + 16 meta data on ECC pins); symbol-based ECC, symbol size and H-matrix implementation specific (the model's symbol boundary is *defined here*: 16 bits). Reads correct up to one symbol and never write back; severity on SEV[1:0] in UI 4-7 of the burst (Table 59: NE 00, CEs SEV0, CEm SEV0+SEV1, UE SEV1) when MR9 OP1; CEs reported only when ERRCNT > ERRTH (Table 60). ECS (MR9 OP7:4, auto during REFab/self refresh) scrubs, logs per Table 57 priority. ECC engine test mode MR9 OP3:2 (Table 61/62). (p.115-124)

## Training and test (§6.1.1, §6.8, §6.10, §6.11)
* WDQS-to-CK alignment training: MR8 OP3; the phase detector shows the sampled internal WDQS/2 (0 degrees) on DERR0/DERR1 after tWDQS2PD (Table 28). Only REFab, REFpb, RFMab, RFMpb, RNOP, CNOP and MRS allowed while enabled.
* WOSC (WOSC_RUN / WOSC_COUNT), lane repair, self repair, hard / soft repair, boundary scan: IEEE 1500 instructions of ieee1500.md (modelled). The loopback test modes (§6.8: MR7 DWORD preset / register / MISR / LFSR / LFSR compare / sticky read, the AWORD modes, DWORD_MISR, AWORD_MISR, AWORD_MISR_CONFIG, READ_LFSR_COMPARE_STICKY) are modelled (`loopback.rs`, ieee1500.md). DCA / DCM: see §6.11 below.

## Initialization (§4.1, Table 7, p.9-11)
RESET_n low with power stable tINIT1; CK static LOW/HIGH tINIT2 before RESET_n high; R[3:0] = PDE and C[2:0] = CNOP tINIT7 before CK toggles; the device resets into precharged power-down; tINIT3 (4 ms) internal configuration; CK stable tINIT4 before R[3:0] go HIGH; tINIT5 before the first MRS; all MR written before use. Stable-power reset: RESET_n low tPW_RESET (§4.3).

## DCA and DCM (§6.11, `crates/hbm3/src/dcm.rs`)
* DCA: MR11 OP[3:0] (WDQS0) / OP[7:4] (WDQS1): 0000 = 0, 0001 - 0111 = -1 .. -7 steps, 1001 - 1111 = +1 .. +7, 1000 reserved (Table 23). A step is 0.5 % of the duty cycle (**defined here**: Table 64 gives 2 - 5 ps per step).
* DCM: MR8 OP1 measures the WDQS duty cycle of each DWORD; DERR0 / DERR1 show the result (< 50 % LOW, >= 50 % HIGH, Table 65) from tDCMM (1 us, Table 134 note 37) after the enabling MRS until the monitor is disabled; the monitor sees the controller's
  WDQS pulses (also outside bursts, which are otherwise a violation) plus the DCA step. Rules: `DCM(mode)` (only REFab, REFpb, RFMab, RFMpb, RNOP, CNOP, MRS while on), `fCKDCA` (a DCA code or the DCM needs tCK <= 833 ps, i.e. fCK >= 1200 MHz), `tDCMM`
  (disabling before tDCMM has elapsed is a violation: **defined here**, §6.11.2 says the measurement cycle lasts until tDCMM is met).

Mutation note (fCKDCA, lit:fCKDCA_tck_ps +-1): the two survivors are equivalent mutants. tCK is built on a half-cycle lattice and the closest valid values either side of the 833 ps limit are 832 ps and 836 ps (833 - 835 do not construct a configuration at rate 52); a limit of 832 or 834 ps classifies both alike.
