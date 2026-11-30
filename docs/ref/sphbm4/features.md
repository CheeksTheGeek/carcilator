<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD330-4 for internal use; the specification itself is not reproduced. -->

# SPHBM4 (JESD330-4 v1.0, June 2026): behaviour reference

Citation form: `§x.y Table n (p.N)`; N is the printed page. Every item is tiered as in docs/design/sphbm4.md SD6:
**[F]** functional (behaviour modelled and checked), **[S]** state-only (registers, WDRs and status are modelled, no analog or
long-running behaviour), **[X]** out of scope for a digital pin model. `defined here` marks a choice the standard leaves open;
all such choices are collected in section 0 and live in one Rust module each.

## 0. Choices made here (the standard is silent or ambiguous)

| id | choice | reason |
|---|---|---|
| M1 | **Frame sync.** The device counts WCK edges (both polarities, 1 UI each) from the first WCK rising edge after RESET_n goes HIGH; edge 0 starts frame 0. A frame is 8 UI = half an internal CK period; even frames are CK rising-edge frames, odd frames falling-edge frames. | §6.1.1 and Fig 9 show CK as WCK/8 but not how its phase is fixed. |
| M2 | **FEC symbols.** The 88-bit codeword is 11 lanes x 8 UI. Lane j is codeword byte j (UI 0 = bit 0). Bytes 0-8 carry the 72 data bits (`CA[71:0]`, byte j = bits 8j+7..8j), bytes 9-10 the parity. Each byte is two 4-bit GF(16) symbols (UI 0-3 = low nibble, UI 4-7 = high nibble), giving two independent RS(11,9) codes over GF(16), p(x) = x^4+x+1, one on the low nibbles and one on the high nibbles. | §6.4 says "11 bytes" and "4-bit symbols" at once (9 x 4 != 72 bits); two nibble codes over the 8-UI lane bytes is the only reading where a single failing lane is one correctable symbol per code. |
| M3 | **CA word.** `CA[71:0] = {CH3,CH2,CH1,CH0}` each `{C[7:0], R[9:0]}` (Table 91 order, §6.1.1 concatenation). Frame e carries the bits registered at internal CK edge e. | §6.1.1, §11.1 Table 91 (p.196). |
| M4 | **DQ lanes.** For channel k lane l (0..17) and beat b (0..7) the 4 UI of beat b carry word bits `18*u + l` (u = 0..3 = UI within the beat) of the 72-bit word `{DQ[63:0], ECC[3:0], SEV[3:0]}` (bit 71 = DQ63 .. bit 8 = DQ0, bits 7:4 = ECC3..0, bits 3:0 = SEV3..0). PC0 owns DQ[31:0], ECC[1:0], SEV[1:0]; PC1 the rest. | §11.1 Table 91 gives the word order and the 4:1 serialisation; the bit-to-UI order inside a beat is not printed. |
| M5 | **Sampling instant.** A lane's value for UI n is the level at `E_n - UI/4` (E_n = time of WCK edge n; the trained default code 0x7F; one lane-timing step = tWLT_T_STEP). Lane transitions inside `E_n - UI/4 +- (1-EW)/2 UI` (EW = 0.65 UI) violate `EW`. A host that centres its data places the transition `0.75 UI` before E_n. | The standard gives the eye (Table 77) and the training ranges but no sampling instant. |
| M6 | **Output timing.** Read data, RCK and ER change at the WCK edge that starts their UI; tWCK2DQ_O = 1 UI (Table 89) is applied by the shell (`out_delay_fs = UI`). | Event-driven model: outputs are computed at input events. |
| M7 | **Internal CK edge time.** Internal CK edge e is `AW_L x tCK` after the start of frame e (AW_L defaults to 2; Table 7 allows 1-2); RL, WL, tRCD ... count from it exactly as in HBM4. External data latencies are AW_L + RL + DR_L (read) and AW_L + WL - DW_L (write), DR_L = DW_L = 1 (Fig 11, 39, 47). | Table 7, Fig 9-11, 39, 47. |
| M8 | **On-die ECC.** Implementation specific in the standard (§6.9.2). The model treats an access's 304-bit codeword as 19 symbols of 16 bits: faults injected by the backdoor into one symbol are CEs (one bit) or CEm (more bits) and corrected; faults in two or more symbols are UE and the data is returned X. | §6.9.1-§6.9.3 (symbol size and H matrix are vendor choices). |
| M9 | **Quad channels.** One model instance is one quad channel `a..h` = HBM channels `{n, n+4, n+16, n+20}` (a = 0,4,16,20; b = 8,12,24,28; c = 1,5,17,21; d = 9,13,25,29; e = 2,6,18,22; f = 10,14,26,30; g = 3,7,19,23; h = 11,15,27,31), local index 0..3 in that order. RESET_n, CATTRIP and the IEEE 1500 pins are shared. | Bump-map legend (addendum, footprints A and B). |
| M10 | **Vendor-defined values.** Table 90 prints `-` for tRCDRD, tRCDWR, tRRDL/S, tFAW, tRTP, tWR, tWTRL/S, tMRD, tMOD ...: defined here (timing.toml `kind = "defined"`), tRC/tRAS/tRP/tRFC from Table 81, latencies per speed bin. All overridable in the model. | §10 Table 90 notes. |
| M11 | **Scaled initialisation.** tINIT1/tINIT3/tINIT11/tINIT12/tPW_RESET are 0.2 ms .. 4 ms; the model takes a scale factor (`Options::init_scale`, default 1 = the standard's numbers). Simulation runs set a documented smaller value; unit tests prove the full-length limits. | Simulation cost (Carcilator evaluates every WCK edge). |

## 1. Interface and organisation

* **[F]** A quad channel = 4 independent HBM4 channels (each 2 pseudo channels, 16 DQ + ECC/SEV lanes per channel, 18 lanes) behind one
  CA bus (11 lanes, FEC), one WCK pair, one RCK pair and ER[2:0] (§3.1.1 Tables 1-2 (p.4-5), §6.1.1). 90 pins per quad
  channel (CA 11, DQ 72, WCK 2, RCK 2, ER 3 where Table 1 counts 64 data + 4 ECC + 4 SEV + 11 CA + WCK/RCK/ER).
* **[F]** Channels are independent; PCs of a channel share R/C buses and CK, decode individually; PDE/PDX/SRE/SRX/MRS apply to both PCs
  (§3.1.2 Table 3 (p.5)).
* **[F]** Addressing: Table 4 (p.7): RA[13:0] (RA[13:12] = 11 invalid), CA[4:0], BA[3:0], SID (SID[0] = 1 invalid in 4-high;
  SID[1:0] = 11 invalid), 1 KB page per PC; density codes 0000/0010/0100/0110 (24 Gb 4/8/12/16-high) and 0001/0011/0101/0111 (32 Gb).
* **[F]** Bank groups (Table 5, p.8): 8 banks per group, group = bank index / 8 with bank index = SID x 16 + BA.
  Table 6: ACT-ACT tRRDS/L, WR-WR tCCDS/L, RD-RD tCCDS/R/L, WR-RD tWTRS/L, RD-PRE tRTP (same bank).
* **[F]** No DBI, no CA/data parity (§2, §6.2, §6.4): MR0 OP[6:4], OP[1:0] and MR8 OP3 are HBM4 text; setting them is `MR(reserved)`.
* **[X]** Lane remapping §6.7 is intentionally blank in SPHBM4.

## 2. Serialised CA interface (§6.1.1, §6.3, §6.4)

* **[F]** CA[10:0] is sampled on both WCK edges (UI). Each 8 UI frame is one RS(11,9) x 2 codeword (M2) carrying the 72 bits of M3 for
  the internal CK edge it belongs to. Row commands use R[9:0], column commands C[7:0] (Tables 37, 38). The reserved input ARFU is not part of the 88 bits.
* **[F]** The decoder corrects one symbol error per code (a failing lane). ER[0] reports per frame (Table 51 (p.118)): NE `00000000`,
  CE `00001111`, UE `11111111` (one bit per UI of the *following* frame slot, delayed tFECAC). An uncorrectable frame is dropped (RNOP/CNOP for all four channels, defined here) and counted as rule `FEC(UE)`.
* **[F]** ER[2:1] carry DERR (data parity errors) in HBM4; SPHBM4 has no data parity, so they are driven LOW (erratum E4).
* **[F]** Frame latency: AW_L (M7).

## 3. Commands (§6.3)

* **[F]** Row commands (Table 37 (p.58)), column commands (Table 38 (p.59)), PRE pairing on the falling edge (Table 39 (p.60)); reserved encodings are `CMD(RFU)`.
  ACT is 1.5 cycles R-F-R and activates on the second rising edge; the falling edge between carries RA8..RA14 + DRFM and is not a command. The R-edge/F-edge
  pairing of PREpb/PREab is per Table 39.
* **[F]** ACT: row opens after the second rising edge; tRC, tRAS, tRCDRD/WR, tRRDL/S, tFAW (rolling, ACT and REFpb count, Fig 23, note 10), tPPD for PRE/PRE.
  The rounding of row timings is half-cycle: `nXX = 0.5 x RU(2 x tXX/tCK)` for tRAS, tRTP, tWR, tRP; a following row command after tRP lands on a rising edge only (§6.3.2.4 (p.68)).
* **[F]** PREpb/PREab: per bank / per PC; PREpb to an idle bank allowed; the precharge period follows the most recent PRE. Auto-precharge: RDA begins at max(RTP, RAS) clocks, WRA at max(WL + 2 + WR, RAS) (§6.3.2.3.1 (p.66-67), Table 40 (p.67)).
* **[F]** RD/RDA/WR/WRA: BL = 8 fixed, no interruption (§6.3.3.2/3). Read: data at RL (+tDQSS, nominal 0) from the rising CK edge of the command, two PC fields per word (M4); write: WL. The window Table 40 and Fig 41-51 shows (RD->WR tRTW, WR->RD WL+2+tWTR, same-bank illegal combinations) is rule-checked.
* **[F]** MRS (column bus, row bus must be RNOP, §6.3.3.4 (p.105)): all banks idle, tRDMRS after RD, tWRMRS after WR, tMRD between MRS, tMOD to the next non-MRS.
* **[F]** Command-to-command state rules: ACT to an open bank, RD/WR to a closed bank, REF with open banks, etc. (rule `STATE`).

## 4. Refresh (§6.3.2.5)

* **[F]** REFab: all banks of the PC precharged with tRP, tRFCab (Table 90 / 81 by configuration) before any command; REFpb: one bank, tRFCpb same bank, tRREFD different bank/ACT, bank counter rolls through the 16 banks per SID, REFpb to the next set needs tRFCpb after the last of a set; Table 42 (p.74) pairwise delays; tFAW counts ACT and REFpb.
* **[F]** Postpone/pull-in: at most eight REFab postponed (<= 9 x tREFI between REFab, 9 REFab per tREFI); per-bank interval 9 x tREFI (§6.3.2.5.1, Fig 27-28 (p.70)); rate by temperature (tREFI/2, /4, MR0 TCSR/§6.3.2.5).
* **[F]** RFM (§6.3.2.5.3-4, Tables 43-44 (p.77-78)): RAA counter per bank (ACT +1; RFM/REF decrement), RAAIMT/RAAMMT/RAADEC from DEVICE_ID and the MR8 RFM level; ACT to a bank at RAAMMT is `RAA(max)`; RFM on a device not requiring it is RNOP.
* **[F]** DRFM (§6.3.2.5.5, Tables 45-46 (p.82-83)): MR0 DRFM, ACT with DRFM = 1 captures the row address (a second ACT to the same open bank/row only captures, not counted in tFAW, no tRCD needed for RD/WR), tDRFM2PRE, DRFMpb = RFMpb after a capture, tDRFM = 2 x tRRF x BRC.
* **[S]** Per-row refresh/row-hammer disturbance is not simulated.

## 5. Power modes (§6.3.4)

* **[F]** PDE: both PCs idle of data (no RD/WR in progress: tRDPDE, tWRPDE, tWRAPDE), tACTPDE, tPRPDER/F, tREFPDE, tREFPBPDE, tMRSPDE; PDE + CNOP held tCPDED; CK may stop after tCKPDE; R0 LOW keeps power-down; exit PDX when R0 HIGH with CK stable tCKPDX, command after tXP; minimum tPD, maximum 9 x tREFI; 2nd and 3rd PDE are RNOP; pin states Table 49 (p.110): AERR/DERR LOW.
* **[F]** SRE: all banks precharged (tRP, tRDSRE, tWRSRE, tWRASRE, tMOD), PDE + CNOP tCPDED, CK stoppable/changeable after tCKSRE, minimum tCKSR, exit with CK stable tCKSRX, commands after tXS, MRS after tXSMRS (tXSMRSF after a frequency change); the device performs at least one internal refresh per tCKSR; RAA reset after tRAASRF; REFpb bank counter reset on SRE/REFab/reset; Table 50 (p.116).
* **[F]** Clock frequency change only in self refresh (§6.5 (p.119)).
* WCK stays running in power-down and self refresh (§6.1.1: "WCK runs continuously after power-up").

## 6. Initialisation and reset (§4)

* **[F]** Power-up (§4.1, Fig 4-5, Table 7 (p.14)): RESET_n LOW for tINIT1 (200 us), WCK static (t HIGH/c LOW... t LOW, c HIGH) tINIT2 = 10 ns before RESET_n HIGH, WCK toggling tINIT10 (100 ns) before CA training, trainings tINIT11/12 (0.1-1 ms each) and tINIT13, then R[3:0]=PDE (HLHL) and C[2:0]=CNOP for tINIT7 (2 nCK) before CK, CK stable tINIT4 (10 nCK) before R[3:0] HIGH, first MRS tINIT5 (200 ns) after, WRST_n may go HIGH tINIT3 (4 ms) after RESET_n. Stable-power reset (§4.2): RESET_n LOW tPW_RESET (1 us); CATTRIP is sticky and survives it. HBM_RESET (1500) is the same reset without the pin.
* **[F]** The device resets into precharged power-down; outputs after reset: RDQS static, AERR/DERR/CATTRIP LOW (tINIT6); mode registers have no defaults except noted (§5.1): the model treats an access before MRS programmed WL/RL as `INIT(incomplete)`.
* **[F]** Training (§6.1.3-6.1.6, §5.2) is run through the SPHBM_TRAINING_CONTROL WDR (section 9): write group alignment, write lane sampling time/offset, read group alignment, read lane time/offset; status on ER[2:0], RCK_t, RCK_c (write: Fig 14: CH0 = ER[0], CH1 = ER[1], CA = ER[2], CH2 = RCK_t, CH3 = RCK_c).
* **[S]** Lane timing/offset codes (WDR 664 bits); a lane's training status is the model's eye test around the sampling point of M5.
* **[X]** Power sequencing and ramp (tINIT0, §4.3 Table 8), VSP.

## 7. Data path, ECC and severity (§6.9, §6.3.3)

* **[F]** Per-PC sparse memory, 256-bit data + 16-bit meta data per access; never written locations read X (configurable). Write data of a burst whose lanes violate the eye is stored X.
* **[F]** MR9 MD: ECC lanes carry meta data; SEVR: the SEV lanes carry severity on reads (Table 59 (p.143): NE 00 / CEs 0000 1111 on SEV0 / CEm both / UE SEV1 1111), otherwise Hi-Z. Input on SEV during writes is ignored (Table 20 note 4).
* **[F]** CE threshold ERRTH/ERRCNT for CEs (Table 60): CEs reported as NE until ERRCNT > ERRTH (ERRTH defined here = 0).
* **[F]** ECS (§6.9.4, Tables 54-57 (p.138-142)): auto ECS in REFab (ECSREF) and self refresh (ECSSRF), ECS flag on REFab/SRE R4, error log per PC and SID with the overwrite priority of Table 56, ECSRES, ECSLOG, ERRCNT; ECS_ERROR_LOG WDR.
* **[F]** ECC engine test mode (§6.9.6, Table 61): MR9 OP2/OP3; WR injects the error vector, RD returns the outcome.
* **[S]** On-die ECC syndrome arithmetic (M8).

## 8. Loopback and test (§6.8) and other features

* **[S]** DWORD/AWORD MISR and LFSR loopback modes (MR7, §6.8, Tables 17-18, 52-53): mode state, preset values and sticky bits modelled for the DWORD register/preset/LFSR-read modes; MISR polynomial accumulation is state-only.
* **[S]** WOSC (§6.10), DCA/DCM (§6.11, MR6/10/11), Rx offset calibration (§6.12, MR8 OP1), self repair (§6.13), HS_REP_CAP, SOFT/HARD repair: registers and WDRs with the documented acknowledge behaviour; no analog result.
* **[F]** Catastrophic temperature (§6.6): CATTRIP sticky HIGH when the (settable) junction temperature exceeds the trip point or MR7 OP7 = 1; only power-off clears it.
* **[X]** DA test port (§13.1; DA pins are vendor specific), electrical chapters 7-9, bit error rates, ESD, IDD (the IDD loop patterns, Tables 82-87, are exercised as a command sequence in tests only).

## 9. IEEE 1500 (§13.2-13.7, Tables 96-130)

See ieee1500.md. **[F]** WIR (14 bits: [13:8] channel, [7:0] instruction), Select/Capture/Shift/Update, BYPASS, HBM_RESET, DEVICE_ID, TEMPERATURE, MODE_REGISTER_DUMP_SET, CHANNEL_DISABLE, SPHBM_TRAINING_CONTROL / LANE_TIMING / LANE_OFFSET dump/set, ECS_ERROR_LOG, DWORD_MISR/READ_LFSR_COMPARE_STICKY basics; unsupported codes fall back to BYPASS (Table 102 note 1). **[S]** the rest (EXTEST, MBIST, repair, WOSC, self repair).

## 10. Pin list (§11.1 Table 91 (p.196), addendum bump map)

See pinout.md: per quad channel CA[10:0], DQ[3:0][17:0], WCK_t/c, RCK_t/c, ER[2:0]; global RESET_n, WRCK, WRST_n, WSI, SelectWIR, CaptureWR, ShiftWR, UpdateWR, WSO[31:0], CATTRIP, MRFU[3:0], DA[39:0]; supplies VDDC, VDDQ, VPP, VSS.
