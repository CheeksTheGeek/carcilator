<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-4C for internal use; the specification itself is not reproduced. -->

# DDR4 features, part 1 (JESD79-4C sections 4.4 - 4.19)

Conventions: citations are `JESD79-4C §x.y (p.N)` with N the printed page footer. Numeric speed-grade values (tXS, tMOD, tDLLK, tRFC*, tCCD_*, etc.) live in `timing.toml`; only relations and symbolic names are given here. Timing diagrams are not transcribed.

## 4.4 DLL-off Mode & DLL on/off Switching Procedure

### 4.4.1 General
- DLL-off mode is entered by MR1 A0 = 0; DLL stays disabled until MR1 A0 is set to 1. (§4.4.1, p.32)

### 4.4.2 DLL on -> DLL off procedure (frequency changes during Self Refresh) (§4.4.2, p.32; Fig 12 p.33)
1. Start from Idle: all banks precharged, all timings met, RTT_NOM must be high-Z (disabled) before the MRS that disables the DLL.
2. MRS MR1 with A0 = 0 (DLL disable).
3. Wait tMOD.
4. Enter Self Refresh (SRE); wait until tCKSRE satisfied.
5. Change clock frequency per section 4.6.
6. Wait for a stable clock for at least tCKSRX at the DRAM inputs.
7. Issue SRX. From SRX on, CKE must be registered HIGH continuously until all tMOD timings of any MRS are met. If any ODT feature was enabled in the MRs at SR entry, ODT must be registered LOW continuously until all tMOD from any MRS are met; if RTT_NOM was disabled at SR entry, ODT is don't care.
8. Wait tXS_Fast, tXS_Abort or tXS, then program MRs (CL, CWL and WR usually need updating; a ZQCL may also be issued after tXS_Fast). Command classes:
   - tXS gates: ACT, PRE, PREA, REF, SRE, PDE, WR/WRS4/WRS8/WRA/WRAS4/WRAS8, RD/RDS4/RDS8/RDA/RDAS4/RDAS8.
   - tXS_Fast gates: ZQCL, ZQCS, MRS. For MRS at tXS_Fast only these are allowed: CL and WR/RTP in MR0, CWL in MR2, gear-down in MR3, and only if the DRAM is not in per-DRAM-addressability mode. Any other MR access must wait tXS.
   - tXS_Abort applies when MR4 A9 is set: DRAM aborts any ongoing refresh and does not increment its refresh counter; a valid command may follow after tXS_Abort. After SR exit at least one extra REF command is required before re-entering Self Refresh, independent of the abort bit setting.
9. Wait tMOD; DRAM is then ready for the next command.
(Figure 12 diagram not transcribed.)

### 4.4.3 DLL off -> DLL on procedure (with frequency change in Self Refresh) (§4.4.3, p.33; Fig 13 p.34)
1. Start from Idle, all banks precharged, timings met, RTT_NOM high-Z before SR entry.
2. Enter Self Refresh; wait tCKSRE.
3. Change frequency per section 4.6.
4. Wait for stable clock of at least tCKSRX.
5. From SRX on, CKE must stay HIGH until tDLLK after the subsequent DLL Reset command is met. ODT: if any ODT feature was enabled at SR entry, ODT must be LOW continuously until tDLLK from the subsequent DLL Reset is met; if RTT_NOM was disabled at SR entry, ODT is don't care.
6. Wait tXS (or tXS_ABORT depending on MR4 A9), then MRS MR1 A0 = 1 (DLL enable).
7. Wait tMRD, then MRS MR0 A8 = 1 (DLL Reset).
8. Wait tMRD, then set remaining MRs (CL, CWL, WR may need updating). After tMOD from any preceding MRS, a ZQCL may be issued during or after tDLLK.
9. Wait tMOD; DRAM is ready (but commands needing a locked DLL must wait tDLLK after DLL Reset). If ZQCL was issued, also wait tZQoper.
(Figure 13 not transcribed; its notes say MR updates and readiness after tDLLK are not drawn.)

## 4.5 DLL-off Mode (§4.5, p.34; Fig 14 p.35)
- Optional DRAM feature. MR1 A0 may be switched at init or later (see 4.6).
- Max clock frequency in DLL-off mode: tCKDLL_OFF (value in timing.toml / AC tables). No min frequency except the need to meet tREFI.
- Only one CL (MR0) and one CWL (MR2) combination is supported: CL = 10 and CWL = 9. DLL-off mode only has to support these.
- CA Parity mode is NOT allowed while DLL-off mode is enabled.
- DLL-off affects tDQSCK (clock-to-strobe) but not tDQSQ / tQH (strobe-to-data).
- Read latency in DLL-off: tDQSCK begins (AL + CL - 1) cycles after the read command, versus (AL + CL) in DLL-on. So RL(DLL off) = AL + CL - 1 (= 9 for CL = 10, AL = 0).
- tDQSCK(DLL_off) may exceed tCK and its min-to-max spread is much larger than in DLL-on; values are vendor specific. (Figure 14 not transcribed.)

## 4.6 Input Clock Frequency Change (§4.6, p.35)
- Once initialized, the clock must stay stable (only allowed jitter/SSC deviation). Frequency may be changed only in Self-Refresh; changing outside SR is illegal.
- After SR entry and tCKSRE satisfied, the clock is don't care; it may change provided the new frequency is stable before tCKSRX. SR entry/exit specs of section 4.27 still apply even if entered purely to change frequency.
- Case 1 (new frequency needs new MR values): MRS to MR0, MR2, MR3, MR4, MR5, MR6 may be needed for CL, CWL, gear-down, read/write preamble, CAL mode, CA parity mode, tCCD_L / tDLLK values.
- CA parity latency (PL) must be DISABLED while the clock rate changes (i.e. while in SR). Required order if parity is enabled: (1) disable PL via MR5[2:0], (2) enter SR, (3) change clock, (4) exit SR, (5) re-enable CA parity with the new PL via MR5[2:0]. (Example in spec: DDR4-2133 PL=4 to DDR4-2933 PL=6.)
- If MR settings needing extra clocks are updated after the rate was raised (i.e. after SR exit), they must be updated before the DRAM leaves IDLE, unless the DRAM is RESET. If the DRAM leaves idle only to enter SR or ZQ Calibration, the update may be deferred to after the next time it re-enters IDLE.
- MR6 (tDLLK value): if MR6 is issued before SR entry, the DLL relocks automatically at SR exit; if MR6 is issued after SR entry, MR0 must be issued to reset the DLL.
- New frequency must lie within min/max operating frequency of the speed grade. Going below the minimum frequency requires the DLL-on -> DLL-off sequence of 4.4.

## 4.7 Write Leveling

### Concept (§4.7, p.36)
- Compensates fly-by clock/strobe skew so tDQSS / tDSS / tDSH can be met; optional if the host can already meet them.
- DRAM samples CK_t/CK_c with the rising edge of DQS_t/DQS_c and returns the sampled value asynchronously on DQ. Controller delays DQS until a 0 -> 1 transition is seen; that delay is locked.
- DQS driven by the controller in leveling mode must be terminated by the DRAM (rank dependent); DQ driven by the DRAM must be terminated at the controller.
- All DQ bits carry feedback for x4, x8, x16. On x16 each byte lane is leveled independently: lower DQ bits report the DQS_L to CK relationship (LDQS), upper DQ bits report the UDQS to CK relationship.
- tDQSL/tDQSH may need to be better than the absolute limits so tDSS/tDSH are met given the application's tDQSS.

### 4.7.1 MR settings and termination (§4.7.1, Tables 38-39, p.37)
| Function | MR1 bit | Enable | Disable |
|---|---|---|---|
| Write leveling enable | A7 | 1 | 0 |
| Output buffer mode (Qoff) | A12 | 0 | 1 |

- In write leveling mode only DQS_t/DQS_c termination is controlled via the ODT pin: ODT high with RTT_NOM set -> DQS termination On, DQ termination Off; ODT low with RTT_PARK set -> DQS termination On, DQ termination Off. (Table 39)
- All RTT_NOM and RTT_PARK settings are allowed in WL mode whether the output buffer is disabled (A7=1, A12=1) or enabled (A7=1, A12=0). (Table 39 note 1)
- Dynamic ODT not available in WL mode; MR2 A[11:9] must be 000 before entering WL mode. (Table 39 note 2)

### 4.7.2 Procedure (§4.7.2, Table 40, p.38)
1. Controller sets MR1 A7 = 1 for the rank being leveled. On entry the DQ pins are in undefined driving mode. Other ranks must have outputs disabled (MR1 A12 = 1) because one rank is leveled at a time.
2. During WL mode only DES commands are allowed, plus (a) an MRS changing Qoff (MR1 A12) and (b) the MRS exiting WL (MR1 A7 = 0). The exit MRS may also change MR1 bits A12-A8 and A2-A1.
3. ODT may be asserted after tMOD (DRAM then accepts ODT).
4. Controller may drive DQS_t low / DQS_c high after tWLDQSEN (DRAM has applied termination by then). tWLDQSEN must satisfy: tWLDQSEN > tMOD(min) + ODTLon + tADC with DLL enabled; tWLDQSEN > tMOD(min) + tAONAS with DLL disabled (Fig 16 note 8). Reference case: tMOD(min) = max(24nCK, 15ns), WL = 9 (CWL 9, AL 0, PL 0), DODTLon = WL - 2 = 7.
5. After tDQSL and tWLMRD the controller issues a single DQS_t/DQS_c edge, which the DRAM uses to sample CK. tWLMRD(max) is controller dependent. DQS pulse widths must meet tDQSH(min)/tDQSL(min) like normal writes; max pulse width is system dependent.
6. DRAM feeds the sampled value back on all DQs asynchronously after tWLO. DQ output uncertainty tWLOE (earliest DQ bit transition to latest DQ bit transition): min 0, max 2 ns for all DDR4 speed grades 1600-3200. (Table 40, p.38). tWLO, tWLMRD, tWLDQSEN numeric values: see timing.toml (not stated in text of this section; diagram parameters).
7. No read strobe is driven for these DQs. Controller adjusts DQS delay and sends the next pulse (timing controller dependent); on a 0 -> 1 transition it locks the delay.

### 4.7.3 Exit (§4.7.3, p.39)
1. After the last rising strobe edge, stop driving strobes. From then DQs are undefined until tMOD after the exit MRS.
2. Drive ODT low (tIS must be met) and keep registering it low.
3. After RTT is switched off, issue the MRS disabling WL mode (MR1 A7 = 0).
4. MRS commands may follow after tMRD; any valid command after tMOD from that MRS. (Fig 17 not transcribed; it shows ODTLoff, tADCmin/max.)

## 4.8 Temperature Controlled Refresh (TCR) Modes (§4.8, pp.39-40)
- TCR enable: MR4 A3 = 1. Mode select: MR4 A2. Same behavior for commercial (CT) and industrial (IT) devices.
- Normal temperature mode (A3=1, A2=0): TCASE <= 85 C (CT 0..85 C; IT -40..85 C). Controller issues REF at tREFI of the normal range: 7.8 us for 2Gb/4Gb/8Gb/16Gb. System guarantees DRAM does not exceed 85 C. Below 45 C the DRAM may internally stretch the interval by skipping external REFs; at most 3/4 of external REFs skipped at any temperature in this mode. Skipping is automatic, no controller action.
- Extended temperature mode (A3=1, A2=1): TCASE <= 95 C (CT 0..95; IT -40..95). Controller issues REF at tREFI of the extended range: 3.9 us for 2/4/8/16 Gb. DRAM internally adjusts to the normal-range interval by skipping external REFs; below 45 C it may adjust further; at most 7/8 of external REFs skipped. Automatic.

## 4.9 Fine Granularity Refresh Mode

### 4.9.1 MR3 definition and command truth (§4.9.1, Tables 41-42, p.40)
MR3 A8:A7:A6 selects FGR mode:
| A8:A7:A6 | Mode |
|---|---|
| 000 | Normal (fixed 1x) |
| 001 | Fixed 2x |
| 010 | Fixed 4x |
| 011 | Reserved |
| 100 | Reserved |
| 101 | Enable on-the-fly 2x (1x/2x) |
| 110 | Enable on-the-fly 4x (1x/4x) |
| 111 | Reserved |
- On-the-fly mode must be enabled by MRS before any on-the-fly REF can be used. With A8 = 1 the DRAM evaluates BG0 at the REF command: BG0 = L selects REF1x; BG0 = H selects REF2x (if A8:A7:A6 = 101) or REF4x (if 110). With A8 = 0 (fixed), BG0 is V (don't care). REF command encoding: CS_n = L, ACT_n = H, RAS_n/A16 = L, CAS_n/A15 = L, WE_n/A14 = H; BG1, BA0-1, A10/AP, A0-9, A11-12, A16-20 = V. (Table 42)

### 4.9.2 tREFI / tRFC (§4.9.2, Table 43, p.41)
- Default = fixed 1x: tREFI1 = tREFI(base) = 7.8 us for TCASE <= 85 C; tREFI(base)/2 for 85 < TCASE <= 95 C.
- 2x modes: tREFI2 = tREFI(base)/2 (<= 85 C) and /4 (85-95 C). 4x modes: tREFI4 = tREFI(base)/4 (<= 85 C) and /8 (85-95 C).
- tRFC(min) per density (ns): 
  | Mode | 2Gb | 4Gb | 8Gb | 16Gb |
  |---|---|---|---|---|
  | tRFC1 | 160 | 260 | 350 | 550 default (450 optional-1, 350 optional-2) |
  | tRFC2 | 110 | 160 | 260 | 350 default / 350 optional-1 / 260 optional-2 |
  | tRFC4 | 90 | 110 | 160 | 260 default / 260 optional-1 / 160 optional-2 |
  (16Gb 1x column: 550 default / 450 optional-1 / 350 optional-2; verified against PDF. Full tables belong in timing.toml.) Optional settings are not mandatory; tRFC2/tRFC4 must be set to match the setting chosen; consult supplier data sheet / DIMM SPD.
- Command naming: REF1x / REF2x / REF4x. Fixed 1x permits only REF1x; fixed 2x only REF2x; fixed 4x only REF4x; on-the-fly 1x/2x permits REF1x and REF2x; on-the-fly 1x/4x permits REF1x and REF4x.

### 4.9.3 Changing refresh rate (§4.9.3, pp.41-42)
- On a rate change (MRS or on-the-fly) the new tREFI/tRFC apply from the moment of change; each REF applies its own tRFCn from issue and its tREFIn spacing (Fig 18 not transcribed).
- Conditions before a rate change (else retention not guaranteed):
  1. Fixed 2x or on-the-fly 1x/2x: an EVEN number of REF2x must have been issued since the last MRS that changed the refresh mode, before another MRS changes the rate.
  2. On-the-fly 1x/2x: an EVEN number of REF2x between any two REF1x.
  3. Fixed 4x or on-the-fly 1x/4x: a MULTIPLE-OF-FOUR number of REF4x since the last MRS rate change before the next MRS rate change.
  4. On-the-fly 1x/4x: a multiple-of-four number of REF4x between any two REF1x.
- No restriction in fixed 1x mode. Switching between fixed and on-the-fly at the same rate is not a rate change.

### 4.9.4 With TCR (§4.9.4, p.42)
- If TCR is enabled only normal mode (fixed 1x, A8:A7:A6 = 000) is allowed. Selecting any other refresh mode requires TCR to be disabled.

### 4.9.5 Self Refresh entry/exit (§4.9.5, p.43)
- SR may be entered any time in 1x/2x/4x with no restriction on number of REFs issued beforehand. On SR exit extra REFs may be required:
  1. Fixed 1x: none.
  2. Fixed 2x or on-the-fly 1x/2x: recommended an even number of REF2x before SR entry (counted since last SR exit, REF1x, or the MRS setting the mode). If met, no extra REF on exit. Otherwise one extra REF1x or two extra REF2x are required on exit.
  3. Fixed 4x or on-the-fly 1x/4x: recommended a multiple-of-four number of REF4x before SR entry (since last SR exit, REF1x, or MRS). If met, none. Otherwise one extra REF1x or four extra REF4x on exit.
  - Extra REFs are not counted in the tREFI average computation.

## 4.10 Multi Purpose Register (MPR)

### 4.10.1 General (§4.10.1, p.43)
- Four 8-bit MPR registers used for DQ training patterns; activated with MR3 A2 = 1 and read with normal RD commands.
- Commands allowed while MPR enabled: MRS, RD, RDA, WR, WRA, DES, REF, Reset. RDA/WRA behave as RD/WR (auto-precharge ignored). Power-Down and Self-Refresh entry are NOT allowed in MPR mode. No other command within tRFC after a REF; only 1x refresh is allowed while MPR is enabled. An MPR read or write sequence must complete before a REF.

### 4.10.2 MR3 definition (Table 44, p.43; checked against PDF)
- MR3 written with CS_n, RAS_n/A16, CAS_n/A15, WE_n/A14 low, ACT_n high, BA0 = BA1 = 1, BG0 = BG1 = 0 (x4/x8 only note on BG1). 
- A12:A11 = MPR read format: 00 serial, 01 parallel, 10 staggered, 11 RFU.
- A2 = MPR operation: 0 normal, 1 dataflow from/to MPR.
- A1:A0 = MPR page: 00 page 0, 01 page 1, 10 page 2, 11 page 3 (applies to read and write location select).
- Page-0 defaults (after power-up, MPR[7:0]): MPR0 = 01010101, MPR1 = 00110011, MPR2 = 00001111, MPR3 = 00000000.

### 4.10.3 MPR reads (§4.10.3, pp.44-46)
- Supported burst: BL8 and BC4 fixed only. BC4 on-the-fly is NOT supported for MPR reads.
- Back-to-back reads: page 0 may use tCCD_S or tCCD_L; pages 1, 2, 3 must use tCCD_L (not tCCD_S).
- BC4 reads: BA1:BA0 select the MPR location within the page; A10 and other address pins including BG1/BG0 are don't care; starting column A2:A0 may be 000 or 100.
- DBI not allowed in MPR reads: the DRAM ignores the Read DBI enable (MR5 A12) in MPR mode.
- Each MPR location is 8 bits wide; location chosen by BA1:BA0 of the RD command.
- Procedure: (DLL must be locked, MR1 A0 = 1) -> PREA -> wait tRP -> MRS MR3 A2 = 1 -> wait tMRD and tMOD -> RD with A[1:0] = 00 (burst order fixed starting at nibble); A[2] = 0 (BL8: order 0..7; BC4: 0,1,2,3 then T,T,T,T) or A[2] = 1 (BL8 not supported; BC4: order 4,5,6,7,T,T,T,T); A12/BC = 0 or 1 (BL8 / BC4-fixed only); when MR0 A[1:0] = 01 (BC4 on-the-fly mode), A12/BC must always be 1 in MPR reads (BL8 only); BA1:BA0 = MPR location. Data after RL = AL + CL (+ PL when CA parity latency enabled). Repeat reads as needed. After the last MPR read burst wait tMPRR, then MRS MR3 A2 = 0, wait tMRD and tMOD, then normal commands (e.g. ACT).
- A12 don't care when MR0 A[1:0] = 00 or 10; must be 1 when 01 (figure notes).
- Figures 19-21 (read timing, back-to-back, read-to-write with tMPRR before WR) not transcribed.

### 4.10.4 MPR writes (§4.10.4, Table 45, p.46; Figs 22-26 pp.47-48)
- 8-bit writes to MPR page 0 via A7:A0 (A7 -> location bit [7] -> UI0; A0 -> bit [0] -> UI7; mapping A7..A0 = UI0..UI7).
- Procedure: DLL locked -> PREA -> tRP -> MRS MR3 A2 = 1 -> tMRD and tMOD -> WR with BA1:BA0 = MPR location, A[7:0] = data (A10 and other pins don't care) -> wait tWR_MPR -> repeat writes/reads -> after last MPR access wait tMPRR (text: after end of last MPR read burst) -> MRS MR3 A2 = 0 -> tMRD and tMOD -> normal commands.
- Writes to read-only pages (1,2,3) are ignored by the DRAM. Page 0 content stays at defaults unless written; DRAM never changes it by itself.
- REF in MPR mode: figures 24-26 show REF after tMOD, after read (4+1 clocks after the read burst), and after write (tWR_MPR) with tRFC before the next command; 1x refresh only. Diagrams not transcribed.

### 4.10.5 Read data formats (§4.10.5, Tables 46-58, pp.49-54)
- MR3 A12:A11 select format; the DRAM must drive strobes in all formats.
- Serial: the same MPR bit pattern is returned on every DQ lane (UI0 = MPR[7] ... UI7 = MPR[0] per Table 45 mapping; example 0111_1111 gives 0,1,1,1,1,1,1,1 on each DQ). Pages 0-3 all allowed in serial. x4: DQ0-3; x8: DQ0-7; x16: DQ0-15.
- Parallel: MPR data returned in UI0 across lanes and repeated for UI1-7: DQ0 = MPR[7] ... in example 0111 1111: DQ0=0, DQ1..DQ7=1 repeated on all UIs. x4 uses only the first four bits (MPR[7:4]); x16 repeats the same pattern on upper byte (DQ8 = same as DQ0, etc.). Only page 0 allowed with parallel (pages 1-3 not allowed).
- Staggered: only page 0 allowed. A RD to MPRn drives MPR[n+k mod 4] on DQk (k = 0..3). Each DQ carries one whole MPR register serially over UI0-7 (UI0 = bit [7]), not one value repeated across UI0-7 (JESD79-4C Tables 52-54, pp.51-52). E.g. RD MPR0: DQ0..3 = MPR0,1,2,3; RD MPR1: DQ0..3 = MPR1,2,3,0; RD MPR2: MPR2,3,0,1; RD MPR3: MPR3,0,1,2. x8/x16: pattern repeats per nibble (DQ4-7 = DQ0-3 pattern, DQ8-11, DQ12-15 likewise). DRAM must support back-to-back staggered MPR reads at all DDR4 frequencies with no bubbles on the bus.
- Summary (Table 55 + text): Page 0 read/write and readable in serial/parallel/staggered; pages 1,2,3 read-only and serial format only.

### MPR page contents (Table 56, p.53-54; read from PDF)
Page 0 (training pattern, read/write): MPR0..MPR3 defaults above (bit [7] first column).
Page 1 (CA parity error log, read-only), bits [7:0]:
| Loc | [7] | [6] | [5] | [4] | [3] | [2] | [1] | [0] |
|---|---|---|---|---|---|---|---|---|
| MPR0 | A7 | A6 | A5 | A4 | A3 | A2 | A1 | A0 |
| MPR1 | CAS_n/A15 | WE_n/A14 | A13 | A12 | A11 | A10 | A9 | A8 |
| MPR2 | PAR | ACT_n | BG1 | BG0 | BA1 | BA0 | A17 | RAS_n/A16 |
| MPR3 | CRC error status | CA parity error status | CA parity latency = MR5 A2 | MR5 A1 | MR5 A0 | C2 | C1 | C0 |
- MPR2[1] (A17) is don't care when A17 is unused (higher density note: for devices without A17); MPR3[2:0] (C2:C0) are don't care for monolithic devices. Page-1 readout is enabled by MR3 A2.
Page 2 (MRS readout, read-only):
| Loc | [7] | [6] | [5] | [4:3] | [2] | [1:0] |
|---|---|---|---|---|---|---|
| MPR0 | hPPR | sPPR | RTT_WR (MR2 A11) | temperature sensor status | CRC write enable (MR2 A12) | RTT_WR (MR2 A10:A9) |
MPR1: [7] VrefDQ training range = MR6 A6; [6:1] VrefDQ training value = MR6 A5..A0; [0] gear-down enable = MR3 A3.
MPR2: [7:4] CAS latency = MR0 A6,A5,A4,A2; [3] RFU; [2:0] CWL = MR2 A5,A4,A3.
MPR3: [7:5] RTT_NOM = MR1 A10,A9,A6; [4:2] RTT_PARK = MR5 A8,A7,A6; [1:0] driver impedance = MR1 A2,A1.
(MPR0 [7],[6],[4:3] have no MR source bit shown in the table; see UNRESOLVED.)
Page 3: MPR0-MPR2 vendor use only (don't care). MPR3[3:0] = MAC (maximum activate count) decode; MPR3[7:4] don't care.
| MPR3 A2 A1 A0 (A7:A4 = X) | Meaning |
|---|---|
| 111 | Reserved |
| 110 | Reserved |
| 101 | MAC > 300K |
| 100 | MAC > 400K |
| 011 | MAC > 500K |
| 010 | MAC > 600K |
| 001 | MAC > 700K |
| 000 | Unknown (not tested for MAC) |
- Unlimited MAC: A3 = 1 with A2:A0 = 000 (no restriction on number of activates per refresh period as long as tRCmin and refresh requirements are met). (Tables 57-58)

## 4.11 Data Mask (DM), Data Bus Inversion (DBI) and TDQS (§4.11, pp.54-56)
- DM and DBI exist only on x8 and x16 devices; x4 has neither. TDQS exists only on x8 (not x4, x16).
- One shared bidirectional pin DM_n/DBI_n/TDQS_t, active low (VDDQ-referenced termination). The TDQS function does not drive a level on the pin.
- MR bits: MR1 A11 = TDQS enable; MR5 A10 = DM enable; MR5 A11 = write DBI enable; MR5 A12 = read DBI enable (each 1 = enabled, 0 = disabled). (Tables 60-62)
- Write: DM or write-DBI may be enabled but NOT both at the same time. If both are disabled the DRAM turns off the input receiver for the pin and expects no valid level.
- Read: only DBI applies. If read DBI is disabled the DRAM turns off the pin's output driver (no valid level driven).
- TDQS enabled (MR1 A11 = 1): DM, write DBI, read DBI are all NOT supported (must be disabled); TDQS_t/TDQS_c get the same termination as DQS_t/DQS_c. TDQS disabled: DM/DBI as in Table 59:
| MR1 A11 | DM (MR5 A10) | Write DBI (MR5 A11) | Read DBI (MR5 A12) |
|---|---|---|---|
| 0 | Enabled | Disabled | Enabled or Disabled |
| 0 | Disabled | Enabled | Enabled or Disabled |
| 0 | Disabled | Disabled | Enabled or Disabled |
| 1 | Disabled | Disabled | Disabled |
- DM on write: per byte lane, DM_n sampled low = write data of that lane is masked (not written); high = written.
- Write DBI: per byte lane, DBI_n sampled low = DRAM inverts the received DQ byte; high = data taken as received (non-inverted). The spec text of this section states the DRAM-side action keyed on the DBI_n level; it does not state a zero-count rule for the write direction (see UNRESOLVED).
- Read DBI: per byte lane (x8: one byte; x16: lower byte with DBIL_n and upper byte with DBIU_n, evaluated independently), if the number of '0' bits among the 8 DQ outputs of that byte is greater than 4 (i.e. 5 or more zeros) the DRAM inverts the byte and drives DBI_n low; otherwise it drives data as is and DBI_n high. (So after DBI at most 4 zeros per byte.)
- Frame formats (one DM/DBI bit per byte per transfer, UI0..UI7): x8 write = DQ[7:0] byte n with DM_n or DBI_n n; x8 read = byte n with DBI_n n. x16 write: DQL[7:0] with DML_n/DBIL_n and DQU[7:0] with DMU_n/DBIU_n; x16 read: DBIL_n, DBIU_n. (Tables 63-66)
- MPR reads ignore the read-DBI setting (see 4.10.3).

## 4.12 ZQ Calibration (§4.12, pp.56-57)
- ZQCL: full calibration of RON/ODT. First ZQCL after RESET gets tZQinit; every other ZQCL gets tZQoper. ZQCS: periodic short calibration, window tZQCS. Numeric values in timing.toml.
- One ZQCS corrects at least 0.5 % (ZQ Correction) of RON and RTT error within 128 nCK for all speed bins (assuming max sensitivities). ZQCS interval formula: interval = ZQCorrection / ((TSens x Tdriftrate) + (VSens x Vdriftrate)), TSens = max(dRTTdT, dRONdTM), VSens = max(dRTTdV, dRONdVM). Example in spec: TSens 1.5 %/C, VSens 0.15 %/mV, Tdrift 1 C/s, Vdrift 15 mV/s gives 0.5/(1.5+2.25) = 0.133 s ~ 128 ms.
- No other activity on the channel during tZQinit, tZQoper or tZQCS (quiet time). DRAM disables the ZQ current path after calibration.
- All banks must be precharged and tRP met before ZQCL/ZQCS. (Command encodings in section 4.1 / part of another file.)
- ZQ commands may be issued in parallel with DLL lock time after Self Refresh exit. SR exit does not trigger IO calibration; earliest ZQ command (short or long) after SR exit is tXS_Fast, tXS_Abort or tXS depending on mode.
- If devices share a ZQ resistor the controller must not overlap tZQoper/tZQinit/tZQCS between devices.
- Figure 27 notes: CKE continuously high during calibration; ODT held LOW and DRAM keeps RTT_PARK; all devices on the DQ bus Hi-Z or RTT_PARK.

## 4.13 DQ Vref Training (VrefDQ) (§4.13, pp.57-63)
### Electrical definitions (digital-relevant parts)
- Vref stepsize 0.5 % to 0.8 % VDDQ (a given design has one value; typical 0.65 %). Vref_time max 150 ns (Table 68; time from MRS to settle for one step up to a full range change; derated +10 ns at 0 pF DQ load and +15 ns/pF if Vref monitor enabled). Operating range limits (Table 68): range1 Vref_max >= 92 % and Vref_min <= 60 % VDDQ; range2 Vref_max >= 77 % and Vref_min <= 45 % VDDQ. Vref_new = Vref_old +/- n x Vref_step. Set tolerance +/-1.625 % VDDQ (full range) and +/-0.15 % VDDQ (n = 4 consecutive steps). Vref_val_tol +/-0.15 % is characterization only.
- Vref_time is measured from the MRS command clock (t0) to the Vref reaching its final level within Vref_val_tol (t1).

### Entry / setting / exit (§4.13 p.59; Fig 31, Table 67, scripts p.60)
- Enter VrefDQ calibration mode: MRS MR6 with A7 = 1, A6 = range select (0 or 1), A[5:0] = don't care for this entry MRS (no default initial value; whether the DRAM captures A[5:0] on entry is vendor specific).
- Legal commands once tVREFDQE (min 150 ns, all speed grades 1600-3200) has elapsed: ACT, WR, WRA, RD, RDA, PRE, DES, MRS (set VrefDQ value) and MRS (exit).
- The next MRS after entry sets the VrefDQ value: MR6 A7 = 1, A6 unchanged from the initial range selection, A[5:0] = desired value. If MR6 A7 = 0 then MR6 [6:0] are not written. After each VrefDQ-setting MRS, Vref_time must be satisfied before the internal VrefDQ is valid; Vref_time must also be satisfied before disabling training mode (depends on last step size, Fig 31 note 2).
- First VrefDQ calibration after initialization: "dummy" write commands may be issued before adjusting VrefDQ; bubbles allowed between them if other timings are met (example sequence of up to 50 WR separated by DES).
- Exit: when the DRAM is idle, MRS MR6 with A7 = 0 (A[6:0] don't care). The last A[6:0] written to MR6 before exit defines the range and value used internally. After the exit MRS only DES until tVREFDQX (min 150 ns, all grades) has elapsed, then any legal command.
- Example scripts: range 1 entry = MR6[7:6] = 10 with [5:0] = X; subsequent settings MR6[7:6] = 10, [5:0] = VVVVVV; last two MR6 commands before exit are the final value (VVVVVV', same range bits) and the exit MR6 [7]=0, [6:0] = X. Range 2 same with MR6[7:6] = 11.
- With PDA: the PDA rule that only MRS commands are allowed in PDA mode is not waived, so only the MRS entries (set values / exit) are usable from the VrefDQ legal-command list.
- Vref range (MR6 A6): 0 = range 1, 1 = range 2 (from Table 68 note 10 "range1 or 2 set by MR6 A6" and the example scripts: entering range 1 uses A[7:6] = 10, range 2 uses 11, so A6 = 0 -> range 1, A6 = 1 -> range 2).
- Table 68 (min/typ/max values) and Table 67 numeric values: see timing.toml. The A[5:0]-to-voltage code mapping is in the MR6 section (part 2 / other file), not here.

## 4.14 Per DRAM Addressability (PDA) (§4.14, pp.63-65)
- Allows programming a single DRAM on a rank (e.g. per-device ODT or Vref).
1. Write leveling is required before entering PDA mode.
2. Before entering PDA, RTT_PARK (MR5 A8:A6) and RTT_NOM (MR1 A10:A9:A8) can be set to enabled values.
3. Enable PDA with MR3 A4 = 1.
4. In PDA mode every MRS is qualified by DQ0 (x4, x8) or DQL0 (x16), captured with DQS_t/DQS_c (x4, x8) or DQSL_t/DQSL_c (x16) like a normal write. DQ0/DQL0 = 0: the DRAM executes the MRS; = 1: the DRAM ignores the MRS. The controller may drive all DQ bits.
5. Program the targeted devices/mode registers with MRS plus DQ0/DQL0 as in 4.
6. In PDA mode only MRS commands are allowed.
7. MRS-to-MRS spacing in PDA mode: AL + CWL + BL/2 - 0.5 tCK + tMRD_PDA + (PL) (PL only when CA parity latency is enabled). First MRS (enable) is followed by tMOD, then PDA-qualified MRS.
8. Exit PDA by MR3 A4 = 0 (this MRS itself requires DQ0 = 0 / DQL0 = 0 to be executed). Exit MRS requires programming the full MR3; this affects per-DRAM values in MR3 for devices on the rank that receive it, so the PDA enable bit is placed in a register (MR3) that has no per-DRAM PDA controls. Next valid command after exit MRS: tMOD_PDA (Fig 37 note; value in timing.toml).
- Dynamic ODT is not supported in PDA mode: use RTT_NOM with the ODT pin and the direct-ODT timing parameters DODTLon, DODTLoff (= WL - 3 each in the figures), tADC, tAONAS, tAOFAS (Table 69). Figures 36-37 show ODT/RTT_NOM active around the DQ0 sample window with tPDA_S / tPDA_H setup/hold.
- VrefDQ must be at its midpoint or Vcent_DQ(midpoint) so DQ0/DQL0 low is captured when entering PDA.
- Because PDA may also be used to set Vref, the DRAM can misread DQ at the first DQS edge and the last falling DQS edge. DRAM should sample DQ0/DQL0 on the first falling or second rising DQS edge (common to BC4 and BL8). The controller must drive DQ0/DQL0 stable low or high for the whole data transfer (BC4 and BL8). (Fig 38 = PDA with burst chop 4, not transcribed.)

## 4.15 CAL Mode (CS_n to Command Address Latency) (§4.15, pp.66-69)
- Power-saving: CAL = delay in clocks between CS_n and CMD/ADDR, set by MR4 A8:A6. After CS_n the DRAM enables CMD/ADDR receivers, latches the command, then may disable them; consecutive commands keep receivers on.
- MR4 A8:A6 (Table 72): 000 disabled (default); 001 = 3 tCK; 010 = 4; 011 = 5; 100 = 6; 101 = 8; 110, 111 reserved.
- tCAL(min) = max(3 nCK, 3.748 ns) in nCK (Tables 70-71) for all speed bins. Gear-down note: gear-down is not supported below DDR4-2666; in gear-down mode odd nCK values for tCAL are unsupported and the nCK value is rounded up to the next even integer (e.g. DDR4-2666 requires at least 6 nCK).
- MRS timing with CAL: when CAL is enabled or being enabled by an MRS, the earliest next valid command is tMOD_CAL = tMOD + tCAL; next MRS after enabling is tMRD_CAL = tMOD + tCAL. If an MRS may or may not change CAL the new tCAL setting is used.
- Self-Refresh with CAL (§4.15.2, Fig 45): entry/exit with CS_n-to-command latency; example values in the figure: tCAL = 3nCK, tCPDED = 4nCK, tCKSRE = 8nCK, tCKSRX = 8nCK, tXS_FAST = tRFC4(min) + 10 ns. At SRX, CS_n = H, other command pins don't care; after SRX only limited MRS (as in Self-Refresh section) and ZQCS/ZQCL are allowed until tXS.
- Power-down with CAL (§4.15.3, Figs 46-47): examples with tCAL = 3nCK, tCPDED = 4nCK, tPD = 6nCK, tXP = 5nCK, tREFPDEN = 1nCK. Active power-down and REF-to-power-down entry follow the usual rules with tCAL inserted between CS_n and the command/CKE sequences (diagrams not transcribed).

## 4.16 CRC (write CRC only) (§4.16, pp.70-77)

### 4.16.1 Polynomial and equations (pp.70-71)
- CRC is supported for WRITE only; no CRC on reads.
- Polynomial: ATM-8 HEC, x^8 + x^2 + x^1 + 1 (0x07), same as GDDR5. Initial value all 0. Input convention: the first serial data bit is D[71] (MSB-first, 72-bit word). A combinational implementation for 72 bits is 272 two-input XORs in eight 6-deep trees.
- Spec gives the 8 XOR equations NewCRC[7:0] = f(D[71:0]) explicitly (p.71). Checked: CRC[0] and CRC[7] tap sets are exactly the bit-0/bit-7 columns of an MSB-first bytewise-polynomial-0x07 division of D[71..0] with zero init (verified by script in this extraction). Implementers should generate the equations from the polynomial and check against p.71 rather than copying.
- Detection capability (Table 73): 100 % for random single-bit, random double-bit, random odd-count errors, and one multi-bit UI vertical column error excluding DBI bits.
- The data-bit label d(n) in the frame figures equals D[n] in the equations (confirmed by the BC4 equations which mark D[4..7] etc. as '1' for transfers 4-7).

### 4.16.2 x8 frame (Fig 48, p.72) - 10 transfers (UI0..UI9)
| lane | UI0..UI7 | UI8 | UI9 |
|---|---|---|---|
| DQ[k], k=0..7 | d(8k) .. d(8k+7), i.e. UI i carries d(8k+i) | CRC[k] | 1 |
| DM_n/DBI_n | d64 .. d71 (UI i carries d(64+i)) | 1 | 1 |
- DQ0 UI0 = d0 ... DQ7 UI7 = d63; the DM_n/DBI_n lane carries d64-d71 in UI0-7.

### 4.16.3 x4 frame (Fig 49)
| lane | UI0..UI7 | UI8 | UI9 |
|---|---|---|---|
| DQ[k], k=0..3 | d(8k+i) at UI i (d0-d31 total) | CRC[k] | CRC[k+4] |
- CRC tree has 32 inputs; D[71:32] are 1. No DM/DBI lane.

### 4.16.4 x16 frame (Fig 50)
- A x16 is treated as two x8: two identical CRC trees. CRC[7:0] covers d(0..71), CRC[15:8] covers d(72..143).
- Lower byte lane: DQ0-7 carry d(8k+i) (k = 0..7), DML_n/DBIL_n carries d64-d71, UI8 = CRC0..CRC7 on DQ0..DQ7, UI9 = 1 on DQ0-7 and on DML_n/DBIL_n UI8 and UI9 = 1.
- Upper byte lane: DQ8-15 carry d(72 + 8(k-8) + i), i.e. DQ8 = d72..d79 ... DQ15 = d128..d135; DMU_n/DBIU_n carries d136-d143; UI8 = CRC8..CRC15 on DQ8..DQ15; UI9 = 1; DMU_n/DBIU_n UI8 and UI9 = 1.

### 4.16.5 Write CRC rules (p.73)
- Controller generates the checksum and forms the frames. When CRC is enabled the frame is 10 UI. x8: controller must send 1s in transfer 9 on all lanes; if DBI is enabled it must send 1s in transfers 8 and 9 of DBI_n (the figures also show 1s there for the DM case). x16: same per byte lane (DBIL_n, DBIU_n).
- The DRAM compares the received CRC with the one computed over received D[71:0] and reports a mismatch on ALERT_n.
- x8: tree has 72 inputs; the upper 8 (D[71:64]) are used only when write DBI or DM is enabled (never both). If both disabled D[71:64] are 1. x16: two such trees; D[143:136] and D[71:64] are 1 when DM and DBI both disabled. x4: 32-input tree, D[71:32] = 1.
- For full writes the DRAM may write data into the core before the CRC check completes; if bad data is written the controller retries and overwrites it; controller owns coherency.

### 4.16.6 Error handling (p.73, Fig 51, Table 74)
- CRC errors share ALERT_n with CA-parity errors; controller can only tell them apart by reading mode registers. To speed recovery CRC errors are reported as a pulse.
- ALERT_n pulse: min 6 nCK, max 10 nCK (CRC ALERT_PW, measured from DRAM driver turning on low to release); latency tCRC_ALERT from the CRC-carrying transfer to ALERT_n (reference point per Fig 51, not transcribed): max 13 ns (Table 74, DDR4-1600..2400; the AC chapter table also lists a 3 ns min and the same values for higher grades; see timing.toml). Pulse may appear longer at the controller if multiple errors occur since ALERT_n is a daisy chain/wired line.
- On detecting a CRC error the DRAM sets the CRC Error Clear bit MR5 A3 = 1 and CRC Error Status (MPR page 1, MPR3 bit [7]) = 1. MR5 A3 stays 1 until the host clears it with an MRS.
- Controller must retry the write transactions, knows the worst-case ALERT delay (measured at init) to back up transactions, may correlate the error to a rank/transaction, and is responsible for reopening pages and coherent retry ordering.
- Data in the failing write is not guaranteed written (non-DM case); see 4.16.8 for DM.

### 4.16.7 BC4 frame format (pp.74-77)
- CRC works for BC4 writes. With CRC the frame is fixed at 10 UI for both BL8 and BC4; BL on-the-fly is supported with CRC (enabled in the mode register).
- x4 BC4 (Fig 52): UI0-3 carry d(8k+0..3) on DQk (k = 0..3); UI4-7 = 1; UI8 = CRC0..CRC3 on DQ0..3; UI9 = CRC4..CRC7. CRC tree input = 16 data bits, all other inputs 1.
- x8 BC4 (Fig 53): DQk UI0-3 = d(8k+0..3); UI4-7 = 1; UI8 = CRC[k]; UI9 = 1. DM_n/DBI_n lane UI0-3 = d64-67, UI4-9 = 1. Tree has 36 data inputs; d(64:67) used only if DBI or DM enabled, else 1.
- x16 BC4 (Fig 54): two trees of 36 bits each; lower d(64:67), upper d(136:139) used only if DBI/DM enabled else 1; upper lane layout as x16 BL8 but with UI0-3 only.
- DBI and CRC: the DRAM computes the CRC over the received d(71:0) BEFORE any DBI inversion; the data is inverted per DBI only before being written to the core.
- BC4 + CRC burst ordering: A2 selects which half is transferred first. A2 = 0: UI0-3 carry d(8k+0..3) (Fig 55, x8 example with DBI). A2 = 1: UI0-3 carry d(8k+4..7) (Fig 56; DM/DBI lane carries d68-71), UI4-7 = 1. For the CRC tree with A2 = 1, d(4:7) are used as the inputs at positions d(0:3), d(12:15) at d(8:11), and so on (and d(68:71) at d(64:67)); transfers 4-7 are treated as 1s in the tree. d(68:71) used only if DBI or DM is enabled, otherwise 1.
- The spec lists the explicit x8 BC4 equations for A2 = 0 (D bits at positions 4-7, 12-15, ... 68-71 forced to 1) and A2 = 1 (p.76, written in labels d4.. of Fig 56); equivalent to feeding the 72-bit tree with those positions = 1.

### 4.16.8 DM + CRC together (p.77)
- If both DM and write CRC are enabled the DRAM calculates the CRC before writing to the array; on CRC error it blocks the write and discards the data. For x16, vendors may mask all 16 DQs or only the byte lane whose CRC tree failed (DQ0-7 for the lower tree, DQ8-15 for the upper); both behaviors are valid.

### 4.16.9 Prohibited combinations (p.77)
- Write CRC with MPR Write (MPR write uses the address pins) is prohibited.
- Write CRC with PDA is prohibited (only MRS allowed in PDA and DQ0 is used for PDA detection).

## 4.17 Command Address (CA) Parity (§4.17, pp.77-83)
### Enable, scope, computation
- MR5 A[2:0] = C/A parity latency (PL); default disabled. Enabling is by writing a non-zero PL; the Parity Error Status bit must be 0 when enabling. Commands latched at rising CK_t with CS_n low are delayed by PL before execution (internal issue time determined by PL).
- With parity enabled only DES is allowed between valid commands. CA parity is supported only with DLL on; not allowed with DLL-off.
- PAR covers: ACT_n, RAS_n/A16, CAS_n/A15, WE_n/A14, the whole address bus including bank address and bank group bits, and C0-C2 on 3DS. CKE, ODT, CS_n are NOT included. Example 4Gb x4 monolithic: BG0, BG1, BA1, BA0, A16/RAS_n, A15/CAS_n, A14/WE_n, A13-A0, ACT_n. Unused address pins (e.g. stacking pins in a monolithic use) are internally treated as 0.
- Parity convention: EVEN parity - the number of 1s across all covered inputs plus PAR must be even (PAR = XOR of the covered inputs).
### MR5 definitions (Table 75, p.78)
- C/A parity latency MR5[2:0]: 000 disabled; 001 = 4 clocks (speed bins 1600/1866/2133); 010 = 5 clocks (2400); 011 = 6 clocks (RFU in this table); 100 = 8 clocks (RFU). The AC chapter table lists PL values 5,5,6,6 for four higher speed grades (see UNRESOLVED / timing.toml). 
- Parity Error Status MR5[4]: 0 = clear, 1 = error. Errant frame logged: C2-C0, ACT_n, BG1, BG0, BA0, BA1, PAR, A17, A16/RAS_n, A15/CAS_n, A14/WE_n, A13:A0.
- Notes (Table 75): PL applies to all commands; PL may change only from the disabled state (e.g. 4 -> disabled -> 5, never 4 -> 5 directly); PL is added to latencies: WL = AL + CWL + PL, RL = AL + CL + PL.
- PL bits are write-only; Parity Error Status is read/write but the controller may only write 0; writing 1 is not guaranteed to leave parity checking working (DRAM may block it); error log bits are read only.
- Persistent Parity Error Mode: MR5 A9 = 1. DRAM keeps checking parity after ALERT_n de-asserts even if the status bit is still 1; if multiple errors occur before the bit is cleared the MPR page-1 log is don't care. ALERT_n pulse is asserted/de-asserted by DRAM per tPAR_ALERT_PW min/max; the controller must start sending DES within tPAR_ALERT_RSP after seeing ALERT_n.
### Error response of the DRAM (p.77-78)
1. Ignore the erroneous command. Commands within the tPAR_UNKNOWN window (max PL nCK per AC table) before the error are not guaranteed to execute; a READ in that window that is not executed does not drive DQS.
2. Log the erroneous command/address bits in MPR page 1 (Table 76, see 4.10.5).
3. Set Parity Error Status (MR5 A4) = 1 before ALERT_n is released (before tPAR_ALERT_ON + tPAR_ALERT_PW(min)).
4. Assert ALERT_n (active low) within tPAR_ALERT_ON.
5. Finish in-progress commands (those received tPAR_UNKNOWN before the error). If the error occurs on a command issued between tXS_Fast and tXS after self-refresh exit, the DRAM may delay ALERT_n de-assertion because of an internal refresh in progress (Fig 61).
6. Wait tRAS(min) before closing all open pages (precharge all); no commands are executed during the window tPAR_ALERT_ON + tPAR_ALERT_PW.
7. After tPAR_ALERT_PW(min) the DRAM may de-assert ALERT_n, once back in a known precharged state.
8. After tPAR_ALERT_ON + tPAR_ALERT_PW the DRAM accepts commands again; parity latency stays in effect but parity checking does NOT resume until the controller clears the Parity Error Status bit with a 0 write (erroneous commands are executed until then) - unless persistent mode is enabled.
9. A REF may have been ignored in the window (or the first errant frame may be a REF), so the controller should issue extra refreshes as needed.
10. Status may be read any time after tPAR_ALERT_ON + tPAR_ALERT_PW; the log keeps the FIRST errant command until the status bit is reset.
- tPAR_UNKNOWN = PL nCK max, tPAR_ALERT_ON max = PL + 6 ns (the figure notes say N nCK + 6 ns when the error is on the first command after a PL change), tPAR_ALERT_PW and tPAR_ALERT_RSP values in the AC table; keep in timing.toml.
- Special cases (Figs 59-61): parity error on the command before power-down entry: only DES allowed, ALERT_n asserted, tXP+PL for exit; an erroneous SRE is masked and the DRAM enters precharge power-down instead (controller must not stop the clock until it could have detected a parity error); an error after SRX within tXS_Fast/tXS/tXSDLL windows: only limited MRS, ZQCS, ZQCL allowed before tXS. Diagrams not transcribed.
### Entry/exit timing (p.81-83)
- tMOD_PAR = tMOD + PL; tMRD_PAR = tMOD + PL. After an MRS that enables/disables/changes parity, wait tMRD_PAR before the next MRS and tMOD_PAR before any other command. PL in the formula = programmed PL of the MRS entering parity mode (entry), or the PL in effect before the MRS (exit). The parity check does not apply to the entering MRS itself (PL=0 still valid) nor to the command right after exit. (Figs 62-65)
### 4.17.1 Error log readout (Table 76, p.83)
- MPR page 1 (BA1:BA0 = 01 in MR3 select), identical to the Table 56 page-1 map in 4.10.5: MPR0 = A7..A0; MPR1 = CAS_n/A15, WE_n/A14, A13..A8; MPR2 = PAR, ACT_n, BG1, BG0, BA1, BA0, A17, RAS_n/A16; MPR3 = CRC error status, CA parity error status, parity latency MR5 A2:A0, C2, C1, C0. A17 don't care if unused; C[2:0] don't care in monolithic devices.

## 4.18 Control Gear-down Mode (§4.18, pp.84-86)
- Controlled by MR3 A3 (1 = enabled). Allowed only during initialization and self-refresh exit. DRAM powers up in 1/2-rate (1N) clock mode; gear-down puts CS_n, CKE and ODT into 1/4-rate (2N) operation using a low-frequency (N x tCK static) MRS followed by a 1N sync pulse (NOP) to align the clock edge. In 1N mode no gear-down MRS or sync pulse is needed.
- Entry during initialization: default 1N after reset -> reset de-asserted/CKE high -> MRS with MR3 A3 = 1 sent as an N x tCK static command qualified by 1N CS_n -> controller sends a 1N sync pulse (low-frequency NOP). tSYNC_GEAR is an even number of clocks; the sync pulse is on an even clock boundary from the MRS. Initialization (including tDLLK and tZQinit expiry) then runs in 2N mode after tCMD_GEAR from the sync pulse. Only DES allowed during tSYNC_GEAR. Fig 66 names tXPR_GEAR, tGEAR_setup, tGEAR_hold.
- Entry after self-refresh exit: DRAM resets to 1N during self refresh; after SRX the gear-down MRS (A3 = 1, N x tCK static, 1N CS_n) must meet tXS (MR4 A9 = 0) or tXS_Abort (MR4 A9 = 1); only REF is allowed before that MRS; then the 1N sync pulse (even-clock tSYNC_GEAR). Commands not requiring a locked DLL are valid in 2N mode after tCMD_GEAR from the sync pulse; commands needing a locked DLL after tDLLK from the sync pulse. If the operation after SR is 1N, no MRS or sync pulse is required and the first valid command is after tXS or tXS_Abort.
- Exit: 2N -> 1N only by entering Self Refresh (resets to 1N automatically). Any other way, including writing MR3 A3 from 1 to 0, can lose data and leaves DRAM operation uncertain.
- Required MR settings for 1/4-rate (gear-down) operation: CL (MR0 A[6:4,2]) even; WR and RTP (MR0 A[11:9]) even; AL (MR1 A[4:3]) = 0 or CL-2; CWL (MR2 A[5:3]) even; CAL (MR4 A[8:6]) even; CA parity latency (MR5 A[2:0]) even.
- CAL and CA parity must be DISABLED before the gear-down MRS; they may be re-enabled after tSYNC_GEAR and tCMD_GEAR.
- Example (Fig 68, CL = 16, tRCD = 16): with gear-down disabled AL = CL-1 gives RL = AL + CL = 31, AL = CL-2 gives RL = 30. Values for tXPR_GEAR (= tXPR), tCMD_GEAR (= tMOD), tGEAR_setup/hold (2 nCK) appear in the AC table (txt ~16995-17007), tSYNC_GEAR also there -> timing.toml.

## 4.19 DDR4 Key Core Timing (§4.19, pp.86-89)
This section is figures only; the rules in the notes are:
- tCCD_S: CAS-to-CAS delay between commands to DIFFERENT bank groups (WRITE-to-WRITE, READ-to-READ). tCCD_L: CAS-to-CAS delay for commands to the SAME bank group. (Figs 69-70)
- tRRD_S: ACT-to-ACT delay between different bank groups. tRRD_L: ACT-to-ACT delay between different banks of the SAME bank group. (Fig 71)
- tFAW: no more than four ACTs may be issued within tFAW (illustrated with four ACTs spaced tRRD and the fifth after tFAW). (Fig 72)
- tWTR_S: delay from the start of the internal write transaction (figure conditions: CRC and DM disabled) to an internal READ to a DIFFERENT bank group. tWTR_L: same but to the SAME bank group. With non-zero AL the external read command can be pulled in by AL. (Figs 73-74)
- tRTP and tWR are not illustrated in this section. Numeric values in timing.toml.


## UNRESOLVED (part 1)

1. MPR page 2 MPR0 (Table 56, p.53): bits [7] hPPR, [6] sPPR and [4:3] Temperature Sensor Status have no MR source bit shown in the table ("-"); mapping to MR bits not stated in this section.
2. Write DBI zero-count rule (§4.11, p.55): the text states the DRAM inverts a received byte when DBI_n is sampled low; only the READ direction gives a zero-count threshold (more than 4 zeros in the byte -> invert and drive DBI_n low). No statement of how the controller chooses DBI_n for writes was found in 4.11 (grep for the threshold wording finds only the read sentence). Not guessed.
3. WL/MPR timings tWLMRD, tWLDQSEN, tWLO, tMPRR, tWR_MPR (§4.7/4.10): numeric values are in the AC tables (txt lines ~16133-16135 and ~16398-16409: tMPRR = 1 nCK min, tWLMRD = 40 nCK min, tWLDQSEN = 25 nCK min, tWLO = 0..9.5 ns; tWR_MPR shown as "-" with value not captured); not verified against page images here; belongs in timing.toml.
4. CA parity latency values: Table 75 (p.78) lists PL = 4 (1600-2133) and 5 (2400) with 6 and 8 as RFU, while §4.6 (p.35) uses PL = 6 for DDR4-2933 and the AC table (txt ~16978) lists PL = 5,5,6,6 for four higher grades. Speed-grade-to-PL mapping for 2666/2933/3200 is inconsistent inside the text read; take it from timing.toml / AC table.
5. tCRC_ALERT: Table 74 (p.73) shows min "-" and max 13 ns for DDR4-1600..2400; the AC chapter (txt ~16983) lists min 3 ns, max 13 ns. Not reconciled.
6. Out of scope for this part: full MR1/MR2/MR5/MR6 bit layouts, tMOD/tMRD/tXS/tDLLK values, MRS command encodings, the VrefDQ A[5:0]-to-voltage table, section 4.20 onward.
7. Timing diagrams (Figs 12-14, 16-17, 19-26, 31-47, 51, 57-74) are not transcribed; parameters visible only in diagrams (placement of tWLMRD/tWLDQSEN, tPDA_S/tPDA_H values, tCPDED, tCKSRE/tCKSRX values) are not listed.
8. Page-number convention: cites use the printed page number of the page whose header precedes the text; the PDF index is printed page + 8 (verified for pp.41, 43, 53, 54).


# DDR4 (JESD79-4C) feature rules, part 2: sections 4.20 - 4.34 and electrical-chapter summary

Conventions: citations are `JESD79-4C §x.y Table n (p.N)`, N = printed page. "Diagram not transcribed" means the timing figure carries no extractable text beyond what is listed. Rules marked "(from figures)" are derived from the example figures (arithmetic checked against several figures) rather than stated in prose. Numeric speed-grade values (tCK-dependent AC values such as tRFC1/2/4, tREFI, tXP, tCKE, tMOD, tWR, tWTR_S/L, tRTP, tRCD, tRP, tCCD_S/L, tDQSCK, tDQSQ, tQH, tRPRE, tRPST, tWPRE, tDQSS, tDSS, tDSH, tDQSL/H, PL, tDLLK, tCAL, tDBI, tWR_CRC_DM, tWTR_*_CRC_DM) live in `timing.toml`; they are not repeated here except where a formula or a small constant is the rule itself.

Terminology: RL = AL + CL + PL (PL = CA parity latency, 0 when CA parity disabled); WL = AL + CWL + PL. BL8 = 4 clocks of data, BC4 = 2 clocks of data (before CRC/preamble effects).

## 4.20 Programmable Preamble

Source: JESD79-4C §4.20 (p.90-93).

- The DQS preamble is programmable to 1 tCK or 2 tCK via MR4[A12:A11]. The 1 tCK preamble applies to all speed grades; the 2 tCK preamble is valid only for DDR4-2400/2666/3200 speed bins (§4.20 p.90; Table 170 notes 41, 43 p.245).
- Encodings (§4.20.1 p.90, §4.20.2 p.91, Table 170 notes 40-43 p.245):
  - MR4[A12] = write preamble: 0 = 1 tCK, 1 = 2 tCK.
  - MR4[A11] = read preamble: 0 = 1 tCK toggle, 1 = 2 tCK toggle.
- DQS_t/DQS_c waveforms for the 1 and 2 tCK modes: diagram not transcribed (Figures 75, 79).

### 4.20.1 Write preamble (p.90-91)
- When running in 2 tCK write-preamble mode (§4.20.1 p.90):
  - tWTR must be increased by one clock cycle from the speed-bin-table requirement.
  - WR must be programmed one or two clock cycles (depending on available MR0 settings) greater than the speed-bin requirement.
  - CWL: prose says "CWL of the 1st set in MR2 Table 21 needs to be incremented by 2 nCK and CWL of the 2nd set does not need an increment". The figures instead state "CWL must be at least 1 clock greater than the lowest CWL setting supported in the applicable tCK range; CWL = 9 is not allowed in 2 tCK write preamble mode" and show WL = 10 with CWL = 9+1 (Figures 99, 101, 103, 109, 111, 131, 133, 135, 155; p.106-107, 110-111, 125-126, 138). Conflict recorded in UNRESOLVED (the MR2 CWL table itself is in part 1).
- Consecutive write command spacing with preamble modes (Figures 76-78, p.90-91):
  - tCCD = 4 nCK: allowed in both 1 tCK and 2 tCK modes (diagram shows preambles of back-to-back bursts merging; AL = PL = 0).
  - tCCD = 5 nCK: allowed in 1 tCK mode only; "not allowed in 2 tCK preamble mode" (explicit statement p.90, Figure 77 p.91).
  - tCCD = 6 nCK: allowed in both modes; each burst gets its own preamble (Figure 78 p.91).
  - Non-consecutive WRITE examples in the write-burst section: 1 tCK mode tCCD_S/L = 5 (Fig 132) and 6 (Fig 133 is 2 tCK, tCCD_S/L = 6, note "tCCD_S/L=5 isn't allowed in 2tCK preamble mode") (p.125).
  - With Write CRC enabled: 1 tCK mode shows tCCD_S/L = 5 (Fig 152, 153) and 6 (Fig 154); 2 tCK mode shows tCCD_S/L = 7 with note "tCCD_S/L = 6 isn't allowed in 2tCK preamble mode" (Fig 155) (p.135-137). Minimum tCCD with CRC in 1 tCK mode: see part 1 (CRC section); figures only show 5 and 6.

### 4.20.2 Read preamble (p.91-92)
- Selected by MR4[A11]. Read preamble toggle diagram: not transcribed (Figure 79).
- Consecutive READ spacing with preamble modes (from figures 92-95, p.103-104): tCCD_S = 4 works in both 1 tCK and 2 tCK modes (back-to-back bursts, preambles merge); tCCD_S/L = 5 works in 1 tCK mode and "isn't allowed in 2tCK preamble mode" (Fig 95 note 6); tCCD_S/L = 6 allowed in both (2 tCK shows a second tRPRE between bursts).
- Boundary of DQS low-Z occurs one cycle earlier in 2 tCK toggle mode (tLZ(DQS_c) reference crossing is RL-1 for 1 tCK, RL-2 for 2 tCK; §4.24.1.3 Figure 87 p.98; Table 170 note 44 p.245).

### 4.20.3 Read preamble training (p.92-93)
- Enabled by MR4[A10] = 1, only while the DRAM is in MPR mode. Read Preamble Training is illegal if the DRAM is not in MPR mode. Can be used for read leveling.
- During training, illegal READ commands, and any command during/initiating a READ process, are not allowed.
- After the MRS that sets MR4[A10], DQS is driven out after tSDO (Table 77 p.93): min "-", max tMOD + 9 ns, identical for all speed grades (DDR4-1600..2400 and 2666/3200). DQ is "quiet or driven". The diagram shows an MRS followed by a READ with DQS driven CL later (diagram not transcribed beyond that).

## 4.21 Postamble

Source: JESD79-4C §4.21 (p.93-94).

- 4.21.1 Read postamble: fixed, nominal 0.5 tCK, same for 1 tCK and 2 tCK read preamble modes (p.93). Not programmable.
- 4.21.2 Write postamble: fixed, nominal 0.5 tCK, same for both write preamble modes (p.94). Not programmable. Minimum tWPST = 0.33 tCK(avg) in Table 84 (DDR4-1600..2400, p.122); other bins in `timing.toml`.
- Note: the brief mentions 1.5 tCK; the text contains only the fixed 0.5 tCK postamble. No 1.5 tCK postamble exists in 4.21 (verified).
- Read postamble bounds: max postamble bounded by tDQSCK(min) + tQSH(min) on the left and tHZ(DQS)max on the right; min width = tRPST(min) (Figure 84 notes 6, 7, p.95).

## 4.22 ACTIVATE Command

Source: JESD79-4C §4.22 (p.93).

- ACT opens a row in a bank. BG0-BG1 (x4/x8) or BG0 (x16) select the bank group; BA0-BA1 select the bank within the group; A0-A17 select the row.
- The row stays open until a PRE or PREA to that bank. A bank must be precharged before a different row in the same bank is opened.

## 4.23 PRECHARGE Command

Source: JESD79-4C §4.23 (p.93).

- PRE deactivates the open row in one bank (or all banks with PREA, A10 high). The bank is available for a new ACT tRP after the PRE.
- Exception (concurrent auto precharge): a READ or WRITE to a different bank is allowed as long as it does not interrupt the data transfer of the bank in auto-precharge and does not violate other timings.
- After precharge the bank is idle and must be activated before any READ/WRITE.
- PRE is legal to a bank with no open row (idle) and to a bank already precharging; the precharge period is determined by the last PRE issued to that bank.
- Auto-precharge: A10 high on a READ or WRITE engages it. The RAS lockout circuit internally delays the precharge until tRAS is satisfied (so auto precharge may be issued with any read). For writes, the internal precharge does not begin until the last data of the burst write is stored in the array (WR). The bank is available tRP after the hidden precharge.

## 4.24 Read Operation

### 4.24.1 READ timing definitions (p.93-100)
Applied with DLL enabled and locked (§4.24.1 p.93).
- tDQSCK(min/max): allowed range of the rising DQS edge relative to CK_t/CK_c; tDQSCK is the actual position. tQSH/tQSL: DQS_t-DQS_c differential output high/low pulse width. tDQSQ: latest valid DQ transition associated with a DQS edge (both rising and falling edges of DQS; no tAC defined). tQH: earliest invalid DQ transition. (p.93, 95, 96)
- tDQSCKi: rising strobe edge variance window within a burst at constant voltage and temperature; over device/V/T variation the window can shift between tDQSCK(min) and tDQSCK(max) (Fig 84 note 1, p.95).
- Constraint between consecutive strobe edges: a rising edge at tDQSCK(max) at T(n) cannot be immediately followed by a rising edge at tDQSCK(min) at T(n+1); if tDQSCK(n+1) < 0 then tDQSCK(n) < 1.0 tCK - (tQSH(min) + tQSL(min)) - |tDQSCK(n+1)| (Fig 84 note 2, p.95).
- tLZ(DQS)min/tHZ(DQS)min are not tied to tDQSCKmin (early strobe), tLZ(DQS)max/tHZ(DQS)max not tied to tDQSCKmax (late strobe) (note 4). Max read preamble is bounded by tLZ(DQS)min on the left and tDQSCK(max) on the right (note 8); min preamble = tRPRE(min) (note 5).
- RL is measured to the first DQS rising edge position shown in Fig 84 (the point "RL measured to this point") (p.95).
- tDVWd / tDVWp: data valid window per device / per pin per UI, derived from (tQH - tDQSQ) per UI; characterized and guaranteed by design (§4.24.1.2 p.96).
- Data strobe to data relationship, example: BL8, AL = 0, CL = 11, preamble 1 tCK, RL = AL + CL + PL; output timings referenced to VDDQ; tDQSQ defines DQS-to-data skew, not DQS-to-clock; early data transitions may vary per DQ within a burst (Fig 85 notes, p.96).
- tLZ/tHZ definitions (§4.24.1.3 p.97-98): single-ended; the begin/end point is found by extrapolating between two switching levels Vsw1 = (0.70 - 0.04) x VDDQ and Vsw2 = (0.70 + 0.04) x VDDQ (Tables 78, 79 p.97-98). Reference crossings of CK_t-CK_c rising: tLZ(DQ) at RL; tHZ(DQ) at RL + 4 nCK for BL8 and RL + 2 nCK for BC4; tLZ(DQS_c) at RL-1 with 1 tCK preamble and RL-2 with 2 tCK preamble; tHZ(DQS_t) at RL+4 (BL8) / RL+2 (BC4). Low level of an output = VDDQ/(50+34) x 34 = 0.40 x VDDQ (driver RZQ/7 = 34 ohm into 50 ohm to VTT = VDDQ).
- tRPRE (§4.24.1.4 p.99): differential DQS_t - DQS_c pulse, thresholds Vsw1/Vsw2 = (0.30 -/+ 0.04) x VDDQ (Table 80); tRPST (§4.24.1.5 p.100): thresholds (-0.30 -/+ 0.04) x VDDQ (Table 81). Edge-extrapolation diagrams not transcribed.
- Clock-to-DQS parameters for DLL on/off are in §4.31 (below).

### 4.24.2 READ burst operation (p.101-110)
- BC4 or BL8 selected on the fly by A12 during the READ/WRITE command: A12 = 0 -> BC4 (burst chop); A12 = 1 -> BL8. A12 is used only for burst length control, not as a column address (§4.24.2 p.101). MR0[A1:A0] mode encodings referenced by the figures: 00 = BL8 fixed; 01 = BC4/BL8 on the fly (OTF); 10 = BC4 fixed. (Figures state e.g. "BL8 via MR0[A1:A0]=00 or 01 and A12=1"; "BC4 OTF via MR0[A1:A0]=01 and A12=0"; "BC4 fixed via MR0[A1:A0]=10".)
- Read latency: RL = AL + CL (+ PL when CA parity enabled). Examples: CL 11, AL 0 -> RL 11; AL = CL-1 = 10 -> RL 21 (Fig 91 p.102); CL 11 with PL 4 -> RL 15 (Fig 118 p.115).
- Read to read (Figures 92-97, p.103-104):
  - Different bank group: minimum spacing tCCD_S (example 4). Same or different bank group with tCCD_S/L = 5 or 6: non-consecutive bursts, each separated; with 1 tCK preamble the gap bursts share postamble/preamble where tCCD = 4.
  - BL8->BL8 back-to-back at tCCD_S = 4 produces continuous data with no gap.
  - BC4 -> BC4 at tCCD_S = 4: gap of 2 clocks between 4-beat bursts with own tRPST/tRPRE (Figures 96, 97).
  - Mixed lengths (Figures 104-107, p.109-110): BL8 then BC4 OTF at tCCD_S = 4 and BC4 then BL8 OTF at tCCD_S = 4 are shown legal (different bank group); the burst length of each command is set by its own A12.
  - tCCD = 5 not allowed with 2 tCK read preamble (see 4.20).
- Read to write command spacing (Table 85 p.138 and Figures 98-111, 119, 120, 121):
  - Table 85 (all DDR4-1600..3200): min Read-to-Write command delay = CL - CWL + RBL/2 + 1 tCK + tWPRE, same or different bank group. RBL = 8 for fixed BL8 and OTF BL8; RBL = 4 for fixed BC4 and OTF BC4 (note 2). Note 1: "these timings require extended calibration times tZQinit and tZQCS".
  - Figure form: READ to WRITE command delay = RL + RBL/2 - WL + 2 tCK with 1 tCK read and write preamble (tWPRE = 1 tCK); = RL + RBL/2 - WL + 3 tCK with 2 tCK write preamble (and WL incremented per 4.20.1). Checked: Fig 98 (11+4-9+2 = 8, WRITE at T8), Fig 99 (11+4-10+3 = 8), Fig 100 (BC4: 11+2-9+2 = 6, WRITE at T6), Fig 101 (11+2-10+3 = 6).
  - The READ's burst length (RBL) sets the term, not the WRITE's (Fig 108: BC4 read -> BL8 write, WRITE at T6; Fig 110: BL8 read -> BC4 write, WRITE at T8). Applies to BC4 fixed (Fig 102/103) and OTF (Fig 100/101) alike.
  - With CA parity: RL and WL both include PL, so the delay is unchanged (Fig 119: RL 15, WL 13, BL8: delay = 15+4-13+2 = 8, WRITE at T8).
  - With Write CRC enabled: same formula (Fig 120: BL8 read -> WRITE BL8 or BC4 OTF with CRC, +2 tCK; Fig 121: BC4 fixed read -> BC4 fixed write with CRC, RL + BC/2 - WL + 2 tCK). CRC beats on the write do not lengthen the read-to-write command delay.
  - After the WRITE data: "4 clocks" (BL8 or OTF BC4) / "2 clocks" (BC4 fixed) then tWR / tWTR start (see 4.25.5).
- Read to read with CS to CA latency (CAL) (§4.24.7 p.117, Figures 122-123): tCAL = 3 or 4 shown with BL8, tCCD_S = 4, RL = 11; "enabling CAL does not impact ODT control timings; keep the same timing relationship relative to the command/address bus as when CAL is disabled" (note 6). CS_n is registered tCAL clocks before the command on the C/A bus; RL is counted from the command cycle. Diagram labels inconsistent, see UNRESOLVED.

### 4.24.3 READ followed by PRECHARGE (p.112-114)
- Minimum external READ -> PRE spacing to the same bank = AL + tRTP (tRTP = internal read to precharge delay). tRAS(min) must also be satisfied.
- A new ACT to the same bank is allowed only if both: (1) tRP(min) satisfied from the clock at which the precharge begins; (2) tRC(min) from the previous activation satisfied.
- Examples (CL 11, tRTP 6, tRP 11): Fig 112/113 (1 or 2 tCK preamble, PRE at READ+tRTP = T7 with AL = 0); Fig 114 (AL = CL-2 = 9, RL 20); Fig 115/116 READ with auto-precharge (RDA) with tRTP = 6 set by MR0[A11:A9] = 001 (tRTP encoding itself is in the MR0 table, part 1). Precharge on BC4 and BL8 occurs at the same READ+AL+tRTP time.

### 4.24.4 READ with Read DBI (p.114)
- Fig 117 (BL8, CL 11, AL 0, 1 tCK preamble, tCCD_S = 4): with Read DBI enabled the data and the DBI_n beats appear tDBI = 2 tCK later than RL (first data at T13 for READ at T0, RL = 11) (from figure). tDBI value in `timing.toml`. Read DBI enable bit: MR5[A12] (§3.x, part 1).

### 4.24.5 READ with command/address parity (p.115)
- With CA parity enabled, RL = CL + AL + PL (Fig 118: PL 4, RL 15). The data positions shift by PL relative to the no-parity case; command spacing tCCD_S = 4 unaffected. Read-to-write delay unchanged (Fig 119, see above).

### 4.24.6 READ to WRITE with Write CRC (p.116)
- See formula above (Figures 120, 121). x4 devices send 2 CRC UI, x8/x16 send 1 CRC UI after the write data (diagram labels "CRC CRC" for x4 and "CRC" for x8/x16).

### 4.24.7 READ to READ with CS to CA latency (p.117)
- See §4.24.2 summary.

## 4.25 Write Operation

### 4.25.1 Write timing parameters (p.118-119)
- WL = AL + CWL (+ PL with CA parity; Fig 151 shows "WL = PL + AL + CWL = 13" for CWL 9, PL 4).
- The figures (124, 125) enumerate which DQS edges belong to a burst; for a valid burst all parameters for every edge must be satisfied, not only the edge drawn. tDQSS must be met at every rising clock edge (Fig 124 note 5).
- Definitions (Fig 124/125 p.118-119, Table 84 p.122): tDQSS = DQS rising to CK rising (tDQSS2 for 2 tCK preamble, no numeric in Table 84); tDSS = DQS falling edge setup to CK rising; tDSH = DQS falling edge hold from CK rising; tDQSL/tDQSH = DQS differential low/high pulse width; tDQSH2PRE = high pulse width at 2 tCK preamble; tWPRE/tWPRE2 = write preamble 1/2 tCK; tWPST = write postamble.
- Table 84 (DDR4-1600/1866/2133/2400 identical, p.122): tWPRE min 0.9 tCK(avg); tWPRE2 "-" (no value given); tWPST min 0.33; tDQSL 0.46-0.54; tDQSH 0.46-0.54; tDQSH2PRE "-"; tDQSS -0.27..+0.27 (1 tCK preamble); tDSS min 0.18; tDSH min 0.18 (all tCK(avg)). Values for 2666/2933/3200 and tDQSS2 (Table 170 shows NA for tDQSS2 min/max at 1600-2133, p.237): `timing.toml`. tWPRE2/tDQSH2PRE/tDQSS2 numeric values are not given in the text (UNRESOLVED).
- tWPRE/tWPST measurement thresholds (Tables 82, 83 p.121-122): tWPRE between VIHDiff_DQS x 0.1 and x 0.9; tWPST between VILDiff_DQS x 0.9 and x 0.1. tWPRE2 uses the same method.

### 4.25.2 Write data mask (p.119)
- One DM_n per 8 DQ on all organizations; same timing as data on writes; DM_n unused during reads for all organizations. On x8, DM_n can be used as TDQS_t when MR1[A11] enabled; on x8/x16 as DBI_n for writes when MR5[A11] enabled (DM vs DBI vs TDQS precedence table is in part 1, §3.x).

### 4.25.3 tWPRE and 4.25.4 tWPST calculation (p.120-122)
- Differential pulse methods: see Tables 82, 83 above. Diagrams not transcribed (Figures 126, 127).

### 4.25.5 Write burst operation (p.122-137)
- WL = AL + CWL (+ PL). Examples: WL 9 (AL 0, CWL 9, BL8; Fig 128), WL 19 (AL 10 = CL-1, CWL 9; Fig 129).
- Write to write (Figures 130-136 p.123-126, 143-144 p.130-131, 151-156 p.134-137):
  - Different bank group: tCCD_S = 4 for BL8 (continuous data) and for BC4 (gap between 4-beat bursts, with own tWPST/tWPRE). Same or different bank group: tCCD_S/L = 5, 6 (1 tCK) shown. 2 tCK preamble: CWL +1 (WL 10 in examples), tCCD 4 and 6 shown; tCCD 5 not allowed.
  - Mixed lengths allowed (BL8 -> BC4 OTF Fig 143; BC4 OTF -> BL8 Fig 144; different bank group, tCCD_S = 4).
  - With CA parity (Fig 151): WL = 13 (PL 4, CWL 9), tCCD_S = 4 continuous BL8; the PAR signal accompanies the command.
  - With Write CRC (Figures 152-155): 1 tCK mode tCCD_S/L = 5 and 6; 2 tCK mode tCCD_S/L = 7 with CWL 10. x4 devices append 2 CRC UI after BL8 (also after BC4 OTF); x8/x16 append 1 CRC UI.
- Write to read (Figures 137-142, p.127-129; "4 Clocks" / "2 Clocks" labels):
  - The tWTR_S/L reference edge is the first rising clock edge after the last write data. Minimum WRITE -> READ command spacing = WL + WBL/2 + tWTR_S (different bank group) or + tWTR_L (same bank group), expressed in nCK, where WBL/2 = 4 for BL8 and BC4 on-the-fly, = 2 for BC4 fixed by MR0 (Table 85 p.138: CWL + WBL/2 + tWTR_L/S, WBL = 8 for fixed BL8 and OTF 8 or BC4; WBL = 4 for fixed BC4 only; note: Table 85 expresses this with CWL; with AL/PL the figures use WL).
  - Equivalent statement (Table 170 note 1, p.245): the internal write transaction starts at the rising clock edge 4 clocks after WL for BL8 (fixed or OTF) and BC4 OTF, and 2 clocks after WL for BC4 fixed; tWTR runs from that point.
  - Checked in figures with example tWTR_S = 2, tWTR_L = 4: Fig 137 (WRITE T0, READ T15 = 9+4+2); Fig 138 (READ T17 = 9+4+4); Fig 141 BC4 fixed (READ T13 = 9+2+2).
  - "When AL is non-zero, the external read command can be pulled in by AL" (notes of Figures 74, 137-142).
  - 2 tCK write preamble: tWTR + 1 nCK (see 4.20.1).
  - CRC and DM both enabled: tWTR_S_CRC_DM / tWTR_L_CRC_DM replace tWTR_S/L, tWR_CRC_DM replaces tWR (Fig 156 p.138; Table 170 notes 9-11, 28-30 p.245). Reference edge in Fig 156 still 4 clocks after WL; the larger parameter values absorb the CRC clock. Values: `timing.toml`.
  - With Write DBI, tWR_DBI / tWTR_DBI are used (Fig 149, 150 p.134; values in `timing.toml`).
- Write to precharge (Figures 145-148, p.132-133): PRE to the same bank no earlier than tWR after the last write data (reference edge = WL + 4 for BL8/BC4 OTF, WL + 2 for BC4 fixed, i.e. the first rising edge after the last data); then tRP before the next ACT. tWR from MR0 (e.g. tWR = 12 in examples). WRA: the auto-precharge starts after WR is satisfied (same reference); tRP follows.
- Write DBI (Fig 149/150): DBI_n carried like data; uses tWR_DBI/tWTR_DBI.

### 4.25.6 Read and write command interval (p.138)
- Table 85 (DDR4-1600/1866/2133/2666/3200) (note: 2400 and 2933 are not listed in the header; see UNRESOLVED):
  - Same bank group: Read-to-Write min = CL - CWL + RBL/2 + 1 tCK + tWPRE; Read-after-Write min = CWL + WBL/2 + tWTR_L.
  - Different bank group: Read-to-Write min = CL - CWL + RBL/2 + 1 tCK + tWPRE; Read-after-Write min = CWL + WBL/2 + tWTR_S.
  - RBL = 8 for fixed 8 and OTF 8; 4 for fixed BC4 and OTF BC4. WBL = 8 for fixed 8 and OTF 8 or BC4; 4 for fixed BC4 only. Note 1: these timings require extended calibration times tZQinit and tZQCS.

### 4.25.7 Write timing violations (p.139)
- Assumption: the WRITE command itself, ODT, etc. have no timing violation.
- Data setup/hold offset violations (Tdqs_off, Tdqh_off, Tdqs_dd_off, Tdqh_dd_off) on any strobe edge of a write burst: wrong data may be written to the addressed location; later reads of it are unpredictable; the DRAM otherwise works properly. Relevant edges (example Fig, unnumbered): T9, T9.5, ... T12.5.
- Strobe or strobe-to-clock violations (tDQSH, tDQSL, tWPRE, tWPST, tDSS, tDSH, tDQSS): wrong data may be written to that location only, provided all of: (1) Write CRC and data-burst OTF both disabled and all other timings met; (2) the offending strobe (and preamble) arrives no earlier or later than six DQS transition edges from the write-latency position; (3) a READ following an offending WRITE from any open bank is allowed; (4) subsequent WR/WRA to the same bank group may be issued tCCD_L later but may write incorrect data; (5) subsequent WR/WRA to a different bank group may be issued tCCD_S later, may write incorrect data; (6) once PRE/PREA brings all banks idle after the offending WRITE, a subsequent non-offending WR/WRA to an open bank writes correct data.
- Otherwise a complete reset/initialization sequence is required.

## 4.26 Refresh Command

Source: JESD79-4C §4.26 (p.139-141).

- Encoding: CS_n, RAS_n/A16, CAS_n/A15 low; WE_n/A14 and ACT_n high at the clock rising edge. Address bits are don't care (internal address counter).
- Precondition: all banks precharged and idle for at least tRP(min) before REF. After REF only DES is allowed until tRFC(min) (Fig 157 note 1); after completion all banks are precharged/idle. tRFC depends on density and refresh mode (tRFC1 = 1x, tRFC2 = 2x, tRFC4 = 4x fine-granularity; values in `timing.toml`; Table 169/170 p.240 and p.244 list defaults and "optional-1/optional-2" settings for 16 Gb).
- Average refresh interval tREFI (1x), tREFI2 (2x), tREFI4 (4x); tREFI depends on Toper (Table 170 note 6 p.245).
- Postponing: at most 8 / 16 / 32 REF commands may be postponed in 1x / 2x / 4x mode (never more than that total outstanding). With 8 postponed in 1x the max interval between surrounding REF commands is 9 x tREFI; 2x: 17 x tREFI2; 4x: 33 x tREFI4 (Figure 158).
- Pull-in: up to 8 / 16 / 32 extra REF commands may be issued early in 1x / 2x / 4x mode, each reducing the number of later regular REF by one; pulling in more than that does not reduce further, so the max interval between two surrounding REF stays 9 x tREFI, 17 x tREFI2, 33 x tREFI4 (Figure 159).
- Burst limit: at any time at most 16 REF within 2 x tREFI (1x), 32 REF within 4 x tREFI2 (2x), 64 REF within 8 x tREFI4 (4x).
- Two refresh commands: spacing at least tRFC(min); Fig 157 note 2: the interval between two REF may extend to a maximum of 9 x tREFI.
- Self refresh interaction: after SRX at least one extra REF is required before re-entering SR or PD (see 4.27). hPPR WRA sequence permits REF with spacing constraints (see 4.32).
- Power down: REF to PDE spacing is tREFPDEN (see 4.28).

## 4.27 Self Refresh Operation

Source: JESD79-4C §4.27 (p.141-144).

### Entry
- SRE encoding: CS_n, RAS_n/A16, CAS_n/A15 and CKE low with WE_n/A14 and ACT_n high at the rising clock edge.
- Before SRE the DRAM must be idle with all banks precharged and tRP satisfied; idle = all banks closed (tRP, tDAL, etc. satisfied), no data bursts in progress, CKE high, and all previous operations' timings satisfied (tMRD, tMOD, tRFC, tZQinit, tZQoper, tZQCS, etc.).
- A DES must be registered on the last positive clock edge before SRE, and a DES at the next positive edge after SRE. CKE must be held low for the duration.
- On entry the DRAM disables ODT termination (Hi-Z) regardless of the ODT pin and RTT_PARK; DLL automatically disabled on entry.
- In SR all external control signals except CKE and RESET_n are don't care; VDD, VDDQ, VSS, VSSQ, VPP, VrefCA must remain valid. The internal VrefDQ generator may be on or off in SR; if off, it is guaranteed stable within tXS after exit. The first write or write-leveling activity may not occur earlier than tXS after SRX.
- The DRAM initiates at least one internal refresh within a tCKE period after entering SR (as stated in the text).
- Minimum time in SR: tCKESR (tCKESR_PAR with CA parity). The external clock may be changed or halted tCKSRE after SRE is registered (tCKSRE_PAR with CA parity); the clock must be restarted and stable tCKSRX before exit. Formulas (Tables 169/170, p.238/243): tCKESR = tCKE(min) + 1 nCK; tCKESR_PAR = tCKE(min) + 1 nCK + PL; tCKSRE = max(5 nCK, 10 ns); tCKSRE_PAR = max(5 nCK, 10 ns) + PL; tCKSRX = max(5 nCK, 10 ns); tCKE = max(3 nCK, 5 ns). Figure 160 timing parameters: tIS, tCPDED, tCKSRE, tCKSRX, ODTL, tCKESR / tCKESR_PAR, tRP, tXS_FAST, tXS_ABORT, tXSDLL (diagram not transcribed further).

### Exit
- Clock stable before CKE goes high. SRX = CKE high with a DES on the command bus. After SRX:
  - tXS: ACT, PRE, PREA, REF, SRE, PDE, WR, WRS4, WRS8, WRA, WRAS4, WRAS8 (commands not requiring a locked DLL). tXS = tRFC(min) + 10 ns (Tables 169/170).
  - tXS_FAST: ZQCL, ZQCS and limited MRS: MR0 CL, WR/RTP and DLL Reset; MR1 RTT_NOM; MR2 CWL and RTT_WR; MR3 gear-down; MR4 write and read preamble; MR5 RTT_PARK; MR6 tCCD_L/tDLLK and VrefDQ training value; only if the DRAM is not in per-DRAM addressability (PDA) mode. Other MRs need tXS. tXS_FAST = tRFC4(min) + 10 ns.
  - tXS_ABORT: if the self-refresh abort bit MR4[A9] is enabled, the DRAM aborts any ongoing internal refresh and does not increment the refresh counter; a command not needing a locked DLL may then be issued after tXS_ABORT = tRFC4(min) + 10 ns. If MR4[A9] is disabled the controller uses tXS. Only DES is allowed during tXS_ABORT (Fig 160 note 4). The "one extra refresh after exit" requirement is unchanged by the abort bit.
  - tXSDLL: RD, RDS4, RDS8, RDA, RDAS4, RDAS8 (commands requiring a locked DLL). tXSDLL = tDLLK(min). Synchronous ODT for writes and dynamic ODT by write commands also require a locked DLL.
- CKE must stay high for the whole tXSDLL period (except SR re-entry). DES must be registered on every positive edge during tXS. ODT must be sampled low on every edge during tXSDLL when DLL-on; in DLL-off mode asynchronous ODT may be allowed. On exit the DRAM enables RTT_PARK asynchronously during tXSDLL if RTT_PARK is enabled. DLL is re-enabled and reset automatically on exit.
- After exit the DRAM may re-enter SR or go to power down only after waiting at least tXS and issuing one REF (tRFC). Because an internal refresh may be missed on exit, at least one extra REF is needed before re-entering SR.
- ZQ calibration may be needed after long SR (see §4.12 in part 1); apply the ZQ timings.
- Notes of Fig 160: only MRS (restricted) / ZQCS / ZQCL allowed at VALID1; valid commands not requiring locked DLL at VALID2; requiring locked DLL at VALID3.

### 4.27.1 Low power auto self refresh (p.142-143)
- MR2[A7:A6] (Table 86 p.142 lists the columns as A6, A7): A6 A7 = 00 manual normal (0-85 C Tcase; industrial temp -40..85); 01 manual extended (0-95 C; -40..95); 10 manual reduced (0-45 C; -40..45); 11 ASR mode (DRAM automatically switches modes to optimize power; all ranges) (Tables 86, 87 p.142-143). In manual modes the user must keep the case temperature in range, otherwise data retention risk; the mode may be changed after SR exit and before the next SR entry.
- Note on bit naming: Table 86 labels the first column A6 and the second A7; as printed, "A6 = 0, A7 = 1" means extended. Cross-check MR2 table in part 1 (UNRESOLVED if the MR2 bit order differs).

### 4.27.2 Self refresh exit with No Operation command (p.143)
- SR exit may use NOP commands (CS_n low, ACT_n = RAS_n/A16 = CAS_n/A15 = WE_n/A14 = H) provided: (1) the DRAM entered SR with CA parity and CAL disabled; (2) tMPX_S and tMPX_LH are satisfied; (3) NOPs are only issued during the tMPX_LH window. No other command during tMPX_LH after SRX. The SRX with NOP at Tb2 is only allowed when a shared C/A bus is exiting Max Power Saving Mode. tXS_FAST and tXS_ABORT are not allowed in this case (Fig 161 note 5). tXS measured after the NOP window; tXS + tXSDLL for DLL commands.

## 4.28 Power-Down Mode

Source: JESD79-4C §4.28 (p.144-150).

### 4.28.1 Entry and exit (p.144-149)
- Entry: CKE registered low together with a DES. CKE must not go low while an MRS, MPR operation, ZQCAL, DLL locking, or a read/write is in progress. CKE may go low during row activation, precharge, auto-precharge or refresh, but the power-down IDD spec does not apply until those finish.
- Precharge power-down if all banks are closed after in-progress commands finish; active power-down if any bank is open (Table 88 p.144: both with DLL on, "fast" exit, tXP to any valid command).
- DLL should be locked at entry for fastest exit; DLL is kept enabled in PD.
- tCPDED: multiple DESs needed while CKE goes low and in the following cycle(s); CKE low deactivates the command/address receivers after tCPDED expires (tCPDED = 4 nCK, Tables 169/170).
- ODT in PD: MR5 bit A5 = 0: ODT input buffer stays on, ODT pin must be at a valid level; A5 = 1: ODT buffer deactivated, ODT pin may float, no RTT_NOM termination. RTT_PARK (MR5 A8:A6) termination continues if enabled. On PD exit ODT must be valid independent of MR5[A5] if RTT_NOM is enabled; if RTT_NOM disabled, ODT may float.
- In PD: CKE low, RESET_n high, stable clock; other inputs don't care (ODT must be valid). If RESET_n goes low during PD the DRAM leaves PD and resets. CKE low must be held until tCKE satisfied. Power-down duration is limited to 9 x tREFI.
- Exit: CKE registered high with DES; CKE high held until tCKE satisfied; any valid executable command after tXP (tXP = max(4 nCK, 6 ns); tXP_PAR = max(4 nCK, 6 ns) + PL when CA parity enabled, Table 89 p.150). tCKE = max(3 nCK, 5 ns).
- tPD (CKE low to CKE high minimum, entry to exit): min = tCKE(min), max = 9 x tREFI (Tables 169/170).
- Entry-to-command minimum spacing (Tables 169/170 p.238/243; speed-dependent small values in `timing.toml`; formulas):
  - tRDPDEN (RD/RDA to PDE) = RL + 4 + 1 nCK (Fig 164; no BC4MRS variant given in the AC table).
  - tWRPDEN (WR, BL8 OTF/MRS, BC4 OTF) = WL + 4 + (tWR / tCK(avg)) nCK, tWR rounded up per §13.5 (Note 4).
  - tWRAPDEN (WRA, BL8 OTF/MRS, BC4 OTF) = WL + 4 + WR + 1 nCK, WR from MR0 (Note 5).
  - tWRPBC4DEN (WR, BC4 MRS) = WL + 2 + (tWR / tCK(avg)); tWRAPBC4DEN (WRA, BC4 MRS) = WL + 2 + WR + 1.
  - tACTPDEN (ACT to PDE): 1 nCK at DDR4-1600/1866, 2 nCK at DDR4-2133 and above. tPRPDEN (PRE/PREA to PDE): same (1, 1, then 2). tREFPDEN (REF to PDE): same (1, 1, then 2). tMRSPDEN (MRS to PDE) = tMOD(min). Note 7: CKE may be low while these are in progress but PD IDD does not apply.
- Figures: Fig 162/163 (active PD entry/exit, MR5[A5] = 0 / 1), 164 (after RD/RDA), 165 (after WRA, tWRAPDEN), 166 (after WR, tWRPDEN), 167 (precharge PD), 168 (REF), 169 (ACT), 170 (PRE/PREA), 171 (MRS). Edge relations from figures: tIS/tIH around the CKE edge, tCPDED after CKE low, tPD measured CKE low to CKE high, tCKE low/high widths, tXP from CKE high.

### 4.28.2 Clarification (p.149)
- When CKE is registered low for PD entry, tPD(min) must be satisfied before CKE can be registered high for PD exit; tPD(min) = tCKE(min). Fig 172 shows enter, exit, re-enter sequence.

### 4.28.3 Entry/exit with CA parity enabled (p.150)
- Same flow as above (Fig 173), exit uses tXP_PAR = max(4 nCK, 6 ns) + PL. tXP_PAR shown for DDR4-1600/1866/2133/2400 (Table 89); for 2666/2933/3200 see UNRESOLVED.

## 4.29 Maximum Power Saving Mode (MPSM)

Source: JESD79-4C §4.29 (p.150-153).

- Purpose: lowest power mode, similar to SR with no internal refresh activity; no data retention guaranteed; DRAM does not respond to any external command except mode exit and RESET_n low.
- Entry (§4.29.2 p.150-151): by MRS setting MR4[A1] = 1 ("MPSM enable"). On devices with shared C/A, a single DRAM can be put in MPSM using a per-DRAM-addressability (PDA) MRS. CA parity, CAL and gear-down must be disabled before the entry MRS (large CS_n hold to CKE at exit would otherwise cause malfunction).
- After the entry MRS only DES is allowed until tMPED. After tMPED the DRAM ignores all inputs except CS_n, CKE and RESET_n, which are the only signals that must stay driven; others may be Hi-Z. CK must be valid for tCKMPE and then may be Hi-Z. PDA entry sequence (Fig 175): MRS with DQ0/PDA strobing; AL+CWL, tPDA_S, tPDA_H, tMPED, tCKMPE shown (diagram not transcribed).
- CKE toggling during MPSM is allowed; to stay in the mode CS_n must be driven high at the CKE low-to-high edge with setup tMPX_S and hold tMPX_HH (Fig 176 p.151).
- Exit (§4.29.4 p.152): the DRAM samples CS_n at CKE low-to-high (CK receivers are off, so CS_n low is captured by the CKE rising edge). If CS_n is low, internal exit begins. CK must be restarted and stable tCKMPX before exit. During tXMP only DES (no valid command except DES) is allowed; valid commands that need a locked DLL are not allowed until tXMP_DLL (symbol in Table 90: tXMPDLL). Exit uses NOP commands in the tMPX_LH window (Fig 177). On recovery the DRAM clears the MPSM MR bit: MR4[A1] returns to 0 automatically.
- Timing parameters (Table 90 p.152, same for DDR4-1600/1866/2133/2400 and 2666/2933/3200; defined relationships):
  - tMPED = tMOD(min) + tCPDED(min); tCKMPE = tMOD(min) + tCPDED(min); tCKMPX = tCKSRX(min); tXMP = tXS(min); tXMPDLL = tXMP(min) + tXSDLL(min); tMPX_S = tISmin + tIHmin; tMPX_HH = tXP(min); tMPX_LH min = 12 ns, max = tXMP - 10 ns (note 1: tMPX_LH(max) is defined with respect to actual tXMP in the system, not tXMP(min)).
  - The AC tables repeat these (Table 169 p.237, Table 170 p.243).

## 4.30 Connectivity Test Mode

Source: JESD79-4C §4.30 (p.153-158).

### 4.30.1 Introduction (p.153)
- CT mode is required for all x16 devices (any density) and optional for x8 and x4 with density >= 8 Gb. Test patterns are applied in parallel to test input pins and results read in parallel from test output pins after a fixed propagation delay (device appears asynchronous). RESET_n must be high and VrefCA stable before entering CT mode. Any ODT is turned off in CT mode. A reset of the DRAM is required after exiting CT mode.

### 4.30.2 Pin mapping (p.153-154)
- Pin types: Test Enable (TEN): high enters CT mode, the normal memory function is bypassed, IO pins become test pins; the DRAM sets internal VrefDQ to 0.5 x VDDQ (only time the DRAM takes direct control of VrefDQ); TEN is dedicated and unused in normal operation. Chip select CS_n: low enables the test outputs, high tri-states them (CS_n keeps its normal role). Test Input group A: BA0-1, BG0-1, A0-A9, A10/AP, A12/BC_n, A13, WE_n/A14, CAS_n/A15, RAS_n/A16, CKE, ACT_n, ODT, CK_t, CK_c, PAR (Table 91 omits A17; Table 98, "reference only", includes A17). Group B: DML_n/DBIL_n, DMU_n/DBIU_n, DM_n/DBI_n. Group C: ALERT_n. Group D: RESET_n (must be fixed high). Test outputs: DQ0-DQ15, DQSU_t, DQSU_c, DQSL_t, DQSL_c, DQS_t, DQS_c.
- TEN: CMOS rail-to-rail, DC high 80 % VDD (960 mV) and DC low 20 % VDD (240 mV) (Table 92); must be low in normal operation; internal weak pull-down 0.05-10 uA (Table 93).

### 4.30.3 Logic equations (p.155)
All terms are XOR (parity) of the listed signals. MTx are internal minterm signals.
- MT0 = XOR(A1, A6, PAR)
- MT1 = XOR(A8, ALERT_n, A9)
- MT2 = XOR(A2, A5, A13), or XOR(A2, A5, A13, A17) on 16 Gb x4 only (A17 only on that configuration)
- MT3 = XOR(A0, A7, A11)
- MT4 = XOR(CK_c, ODT, CAS_n/A15)
- MT5 = XOR(CKE, RAS_n/A16, A10/AP)
- MT6 = XOR(ACT_n, A4, BA1)
- MT7 = XOR( ((x16 and DMU_n/DBIU_n) or (not x16 and BG1)), ((x8 or x16) and DML_n/DBIL_n), CK_t )
- MT8 = XOR(WE_n/A14, A12/BC_n, BA0)
- MT9 = XOR(BG0, A3, (RESET_n and TEN))
- x16 outputs: DQ0..DQ7 = MT0..MT7; DQ8..DQ15 = NOT DQ0..NOT DQ7 respectively (DQ8 = !DQ0, ..., DQ15 = !DQ7); DQSL_t = MT8; DQSL_c = MT9; DQSU_t = !DQSL_t; DQSU_c = !DQSL_c.
- x8 outputs: DQ0..DQ7 = MT0..MT7; DQS_t = MT8; DQS_c = MT9.
- x4 outputs: DQ0 = XOR(MT0, MT1); DQ1 = XOR(MT2, MT3); DQ2 = XOR(MT4, MT5); DQ3 = XOR(MT6, MT7); DQS_t = MT8; DQS_c = MT9.
- In x4/x8 the "x16" qualifier in MT7 is false, so MT7 uses BG1 (x4/x8) with DML_n/DBIL_n only for x8 (x4 has no DM pin, term absent).

### 4.30.4 Input level and timing requirements (p.155-156)
- TEN: CMOS rail-to-rail, DC high/low 80 %/20 % VDD. CS_n and test input A: pseudo-differential vs VrefCA. Test input B: pseudo-differential vs internal Vref = 0.5 x VDD (VREFDQ = VDDQ x 0.5). RESET_n: CMOS, DC high above 70 % VDD. ALERT_n: terminated to VDD, swing TBD.
- All supplies must be valid and stable before TEN is asserted. On TEN assertion CK_t/CK_c are ignored and CT mode is entered after tCT_Enable. No refresh (external or self) is maintained in CT mode. TEN may be asserted after power-on completes; once the DRAM is initialized and VREFdq calibrated, CT mode may no longer be used. TEN may be de-asserted any time; on exit the device state is unknown and the array contents are not guaranteed, so full reset-initialization is required.
- Outputs are stable within tCT_Valid after inputs are applied with TEN high and CS_n low.
- Fig 178: tCTCKE_Valid >= 10 ns (CKE valid input), tCT_IS between input change and CS_n/TEN as drawn (tCT_IS >= 0 ns).
- Table 94: tCT_IS min 0 ns; tCT_Enable min 200 ns; tCT_Valid max 200 ns.
- Input levels (analog; recorded for completeness): TEN VIH(AC) 0.8 x VDD, VIH(DC) 0.7 x VDD, VIL(DC) 0.3 x VDD, VIL(AC) 0.2 x VDD, rise/fall <= 10 ns (Table 95); CTipA VIH(AC) VREFCA + 0.2, VIH(DC) VREFCA + 0.15, VIL(DC) VREFCA - 0.15, VIL(AC) VREFCA - 0.2, rise/fall <= 5 ns (Table 96); CTipB VIH(AC) VREFDQ + 0.3, VIH(DC) VREFDQ + 0.2, VIL(DC) VREFDQ - 0.2, VIL(AC) VREFDQ - 0.3, rise/fall <= 5 ns (Table 97, p.157). RESET_n same as normal operation (§4.30.5.1). ALERT_n: TBD (§4.30.5.2). Output drive characteristic and test load for CT mode are in §9.1.2, §9.6, §9.7 (electrical, not simulated).

## 4.31 CLK to Read DQS Timing Parameters

Source: JESD79-4C §4.31 (p.158-160).

- DDR4 supports DLL-off mode. Table 99 (all DDR4-1600..3200): tDQSCK (DLL On) min/max: refer to AC parameter tables (`timing.toml`); tDQSCK (DLL Off): vendor specific; tDQSCKi (DLL On): max per AC tables; tDQSCKi (DLL Off): max vendor specific; dTDQSCKdV (VDD sensitivity, DLL Off) and dTDQSCKdT (temperature sensitivity, DLL Off): vendor specific. Notes: DLL-on params apply in DLL-on mode, DLL-off ones in DLL-off mode; measured over full VDD/temperature range except tDQSCKi (fixed V, T); part variation excluded for tDQSCKi; verified by design/characterization; assumes no clock jitter.
- Definitions: tDQSCK(DLL On/Off) min limit = earliest, max limit = latest of tDQSCKi over all valid VDD/temperature, all DQS pairs and parts (p.159). dTDQSCKdT = |tDQSCK(Toper,max) - tDQSCK(Toper,min)| / |Toper,max - Toper,min|; dTDQSCKdV = |tDQSCK(VDD,max) - tDQSCK(VDD,min)| / |VDD,max - VDD,min| (Figs 183, 184 p.160).
- Fig 182: with DLL off the strobe edge position from clock is not locked to RL the way it is with DLL on (diagram not transcribed).
- DLL-off consequences for CL/CWL/AL/RL are in the DLL-off mode section (part 1).

## 4.32 Post Package Repair (hPPR)

Source: JESD79-4C §4.32 (p.160-163).

- hPPR is optional for 4 Gb and required for 8 Gb and above; support is indicated in the datasheet/SPD and in MPR0 page 2 (hard PPR supported: bit [7] = 1; soft PPR supported: bit [6] = 1; §4.32.4 p.162). Repairs one row per bank group by permanent electrical-fuse programming (irreversible). The controller must prevent unintended entry (e.g. during C/A training).
- Two sequences: WRA case (data retention maintained by refresh except for the 2 banks holding the repaired rows, BA[0] don't care) and WR case (no refresh in the sequence, so retention not ensured).
- Entry guard key (§4.32 p.160, Table 100): hPPR entry (MR4[A13] = 1) must be followed immediately by four consecutive MR0 commands, in order, no other command in between (no ACT/WR/RD/PRE/REF/ZQ/NOP/RFU or other MR), each spaced tMOD. If interrupted or out of order, hPPR does not execute (the offending command may or may not execute but will not lock the DRAM); later ACT/WR are normal; MR4[A13] must be set back to 0 before another hPPR or sPPR attempt. No error indication is given.
- Table 100 guard keys (MR0; BG1 is don't care on x16; A6:A0 may be 1111111 or, for 4 Gb/8 Gb dies only, don't care vendor dependent; Table 100 p.160):

| Guard key | BG1:0 | BA1:0 | A17:A12 | A11 | A10 | A9 | A8 | A7 | A6:A0 |
|---|---|---|---|---|---|---|---|---|---|
| 1st MR0 | 00 | 00 | X | 1 | 1 | 0 | 0 | 1 | 1111111 |
| 2nd MR0 | 00 | 00 | X | 0 | 1 | 1 | 1 | 1 | 1111111 |
| 3rd MR0 | 00 | 00 | X | 1 | 0 | 1 | 1 | 1 | 1111111 |
| 4th MR0 | 00 | 00 | X | 0 | 0 | 1 | 1 | 1 | 1111111 |

  After hPPR/sPPR, MR0 must be re-programmed to its pre-PPR state before the DRAM is accessed (note 3).
- MR bits (Table 101 p.161): MR4[A13] = 0 hPPR disabled, 1 enabled. sPPR uses MR4[A5].
- 4.32.1 WRA sequence (p.160-161):
  1. All banks precharged; DBI and CRC disabled.
  2. Set MR4[A13] = 1, wait tMOD.
  3. Four MR0 guard-key commands, each with a unique A[17:0], spaced tMOD.
  4. ACT with the failing row address (BG/BA of the target).
  5. After tRCD, WRA with a valid address (the address on the WRA is don't care).
  6. After WL (= CWL + AL + PL) all DQs of the target DRAM must be driven LOW for 4 tCK (this selects the DRAM). If all DQs are HIGH for 2 tCK or longer consecutively, the DRAM does not perform hPPR and retains data (given REF is properly issued). If DQs are neither LOW for 4 tCK nor HIGH for >= 2 tCK, hPPR execution is unknown.
  7. Wait tPGM for internal repair, then issue PRE.
  8. Wait tPGM_Exit after PRE (repaired address recognition).
  9. Exit with MR4[A13] = 0.
  10. Any valid command after tPGMPST.
  11. For more rows, repeat steps 2-9.
  - During tPGM and tPGMPST, REF commands are allowed starting PL + WL + BL/2 + tWR + tRP after the WRA, at a rate of tREFI or tREFI/2, with back-to-back REF at least tREFI/4 apart. REF behaves normally and retains data except in the 2 banks holding repaired rows (BA[0] don't care). No other command except REF is allowed during tPGM (incomplete repair).
  - Verify by writing/reading the repaired row after exit and tPGMPST.
- 4.32.2 WR sequence (p.161): same steps but WR (not WRA) in step 5 and step 6 uses "first 2 tCK" HIGH; no REF is allowed between hPPR MRS entry and exit.
- Timing (Table 102 p.163, DDR4-1600..2400 and 2666/3200 identical): tPGMa (x4/x8) min 1,000 ms; tPGMb (x16) min 2,000 ms; tPGM_Exit min 15 ns; tPGMPST min 50 us. Figures 185/186 (p.162) show tPGM(min) = 200 ms, tPGM_Exit(min) = 15 ns, tPGMPST(min) = 50 us and 5 x tMOD for the entry (WRA figure) vs tMOD (WR figure); the 200 ms conflicts with 1,000/2,000 ms in Table 102 (UNRESOLVED). Figures also show a recognition window: "4 nCK" of DQ low at WL, "tWR + tRP + 1 nCK" before the exit MRS (WRA case).
- Fig 185 note 1: allow REF(1x) from PL + WL + BL/2 + tWR + tRP after WR. Note 2: if REF is issued at Te1, DES must be issued at Te2; DES must be issued tRFC prior to PRE.

## 4.33 Soft Post Package Repair (sPPR)

Source: JESD79-4C §4.33 (p.163-165).

- sPPR: quick, temporary (volatile) repair of a row element in a bank group. Differences (Table 103 p.163):

| Topic | sPPR | hPPR |
|---|---|---|
| Persistence | volatile: persists while power is within operating range; cleared by power cycle or RESET and re-init | non-volatile, permanent |
| tPGM | WL + 4 tCK + tWR | > 1000 ms (tPGMa), 2000 ms (tPGMb) |
| Repair elements | 1 per BG | 1 per BG; once hPPR is used in a BG, sPPR is no longer supported in that BG |
| Simultaneous use | previous hPPR allowed before soft repair to a different BG | any outstanding sPPR must be cleared before a hard repair (clear = power-down/up or RESET + re-init) |
| Sequence | 1 method: WR | 2 methods: WRA and WR |
| Other bank without repair retains array data | yes | yes with WRA sequence (needs REF), no with WR |
| Bank with repair retains array data | yes except seed row and associated rows; sPPR must be performed outside the REF window (tRFC) | no |

- Entry uses MR4[A5] = 1 (hPPR uses MR4[A13]); same guard key sequence as hPPR (Table 100). Before sPPR entry an hPPR exit or sPPR exit must have been done last. ACT captures the target bank and seed row; a WR after tRCD selects the individual DRAM via DQ bits and transfers the repair address into an internal register; after write recovery and PRE, exit. If an sPPR/hPPR sequence is issued to a bank group whose PPR resource is unavailable, the DRAM ignores the sequence. sPPR is optional for 4 Gb and 8 Gb, required above 8 Gb.
- The repaired bank retains data in all other rows except the seed row and its associated rows on densities > 8 Gb (optional for <= 8 Gb). If data must be kept, back up and restore the seed row and its associated row addresses around sPPR. Associated row addresses (Table 104 p.164): row addresses differing in the bits BA0, A17, A16, A15, A14, A13, A1, A0 of the seed row (both BA0 states are affected, Table 103 note 1).
- 4.33.1 procedure (p.164; no refresh allowed during the sequence):
  1. All banks precharged; DBI and CRC disabled.
  2. MR4[A5] = 1, wait tMOD.
  3. Four MR0 guard-key commands (Table 100) with unique A[17:0], spaced tMOD.
  4. ACT with bank and row of the failing row (write data used later to select the DRAM).
  5. WR after tRCD with a valid column (column ignored).
  6. After WL (= CWL + AL + PL) the target DRAM drives all DQs LOW for 4 tCK; all HIGH >= first 2 tCK means no sPPR; anything else = unknown.
  7. Wait tWR, then PRE to the bank.
  8. Wait 20 ns after PRE (repaired-address recognition).
  9. Exit by MR4[A5] = 0 and wait tMOD (Fig 187 labels the exit MRS "A13 = 0"; see UNRESOLVED).
  10. One soft repair per BG; a second sPPR to the same BG replaces the earlier one; for another BG repeat steps 2-9.
  - Verify by write/read of the target row after exit.
- Fig 187: 5 x tMOD for entry (MRS4 + MRS0 guard keys), tRCD, tPGM, tPGM_Exit(min), tPGMPST(min). sPPR numeric tPGM_Exit/tPGMPST: Fig 187 only names them; prose says 20 ns after PRE; Table 102 values are listed for hPPR only.

## 4.34 Equalization Configuration Mode Registers

Source: JESD79-4C §4.34 (p.165).

- Rx CTLE is an optional feature. MR1[A13, A6, A5] = Rx CTLE control (Table 105): 000 = vendor-optimized setting (default); 001-111 = vendor defined. There is no disable option (CTLE cannot normally be bypassed); settings are not necessarily linear, so the host may sweep all 8 and pick the best. See the vendor datasheet. Behavioral model: store the 3 bits only; no functional effect.

## Electrical chapters (not simulated)

The digital behavioral model does not simulate any of the following; they define analog levels, loads, currents and capacitances, or non-digital derating methods. Chapter starts are line numbers in the txt.

- Chapter 5 (ODT, @11569) is not in my assignment; covered by another part.
- Chapter 6, Absolute Maximum Ratings (@12404): Table 115 absolute maximum DC ratings (VDD/VDDQ/VIN/VOUT -0.3 to 1.5 V, VPP -0.3 to 3.0 V, TSTG -55 to +100 C) with notes on VDD/VDDQ within 300 mV, VPP >= VDD, VREFCA <= 0.6 x VDDQ at low supplies, and overshoot area references.
- Chapter 7, AC & DC Operating Conditions (@12432): Table 116 recommended DC operating conditions (VDD, VDDQ 1.14/1.2/1.26 V; VPP 2.375/2.5/2.75 V; VDDQ <= VDD) and related supply notes.
- Chapter 8, AC & DC Input Measurement Levels (@12461): 8.1 single-ended logic input levels; 8.2 VREF tolerances; 8.3 differential signal levels (8.3.1 definition, 8.3.2 CK differential swing, 8.3.3 single-ended requirements for differential signals, 8.3.4 address/command/control overshoot and undershoot, 8.3.5 clock overshoot/undershoot, 8.3.6 data/strobe/mask overshoot/undershoot); 8.4 slew rate definitions (8.4.1 differential CK, 8.4.2 single-ended CMD/ADD); 8.5 differential input cross point voltage; 8.6 CMOS rail-to-rail levels (8.6.1 RESET_n); 8.7 DQS levels (8.7.1 definition, 8.7.2 differential swing, 8.7.3 peak voltage calculation, 8.7.4 cross point voltage, 8.7.5 slew rate).
- Chapter 9, AC & DC Output Measurement Levels (@13250): 9.1 output driver DC electrical characteristics (9.1.1 ALERT_n output drive, 9.1.2 CT-mode output driver); 9.2 single-ended output levels; 9.3 differential output levels; 9.4 single-ended output slew rate; 9.5 differential output slew rate; 9.6 single-ended output levels of CT mode; 9.7 CT mode test load.
- Chapter 10, Speed Bin (@13632): not mine (timing values in `timing.toml`).
- Chapter 11, IDD and IDDQ Specification Parameters and Test Conditions (@14174): 11.1 IDD, IPP, IDDQ measurement conditions and test patterns (IDD0, IDD0A, IDD1, IDD1A, IDD2N, IDD2NA, IDD2NL, IDD2NT, IDD2P, IDD2Q, IDD3N, IDD3NA, IDD3P, IDD4R, IDD4RA, IDD4W, IDD4WA, IDD5B, IDD5F2, IDD5F4, IDD6N, IDD6E, IDD6R, IDD6A, IDD7, IDD8, IDDQ2NT, IDDQ4R); 11.2 IDD specification tables (Table 162 is a blank example; no IDD values are normative in this document).
- Chapter 12, Input/Output Capacitance (@15657): Table 165 silicon pad I/O capacitance (CIO, CDIO, CDDQS, CCK, etc.) by speed grade and associated notes.
- Chapter 13.1 Reference Load for AC Timing and Output Slew Rate (@15835): effective 50 ohm reference load, Ron nominal 34 ohm, min low level 0.4 x VDDQ; 13.3 Clock Specification (@15894) and 13.4 Timing by Speed Grade (@15948) and 13.5 Rounding Algorithms (@17119) belong to other parts (13.3 is not in my list; flagged).
- 13.6, DQ input receiver compliance mask for voltage and timing (@17222): Rx mask (BER 1e-16) figure and tables.
- 13.7, Command, control, address setup, hold and derating (@17501): tIS/tIH derating tables versus slew rate, tVAC definitions, base values referenced at 1 V/ns single-ended and 2 V/ns differential clock; linear interpolation between table points.
- 13.8, DDR4 Function Matrix (@17601): not mine.
- The digital model should apply the AC timing values from `timing.toml`; the above items do not affect cycle-level behavior.

## UNRESOLVED (part 2)

1. 4.20.1 p.90 vs figures p.106-107, 125-126, 138: CWL adjustment for 2 tCK write preamble is stated as "1st set +2 nCK, 2nd set no increment" in prose but figures say "at least 1 clock greater than the lowest CWL; CWL = 9 not allowed; WL = 10 (CWL = 9+1)". Cannot reconcile without the MR2 Table 21 (part 1); prose likely refers to CWL set 1/set 2 split by tCK range.
2. Table 84 (p.122), 2 tCK preamble: tWPRE2, tDQSH2PRE have "-" in all four columns (no numeric); tDQSS2 shows NA in Table 169 (p.237). Numeric 2 tCK write-preamble limits not in this document.
3. Minimum tCCD with Write CRC enabled in 1 tCK mode (Figures 152-154 show 5 and 6 only); tCCD with CRC is a part-1 rule (CRC section); not stated in 4.25.
4. §4.24.7 Figures 122/123 p.117: command labels (COMMAND w/o CS_n at T4 vs note "READ at T3 and T7") are inconsistent, and the DQ labels show n, n+1, n+2, n+5 (typo); how RL is counted with CAL (from the command or from CS_n) is not stated in prose. Check the CAL section in part 1.
5. §4.24.4 Fig 117: Read DBI adds tDBI = 2 tCK after RL (read from the figure); the text of 4.24.4 has no prose. Defer to the DBI/AC definitions in part 1 and timing.toml.
6. §4.25.5 CRC: the exact reference edge for tWR/tWTR with CRC enabled and DM disabled is not stated in prose; figures (152-155) imply WL + 4 (BL8) with the CRC beat(s) absorbed; only the CRC+DM case has dedicated tWR_CRC_DM / tWTR_*_CRC_DM parameters (Table 170 notes 9-11).
7. §4.25.6 Table 85 header lists DDR4-1600/1866/2133/2666/3200 (no 2400, no 2933); assumed to apply to all grades.
8. §4.27.1 Table 86 p.142: the table lists columns "A6, A7" but the prose says "A6 = 1 and A7 = 1" for ASR; bit/mode mapping for 01 vs 10 should be cross-checked against the MR2 register table in part 1.
9. §4.28.3 Table 89 p.150: tXP_PAR listed for DDR4-1600/1866/2133/2400 only; 2666/2933/3200 not shown there (Table 170 p.244 does not list tXP_PAR in the rows read).
10. §4.28.1: Table 88 title mentions only "tXP to any valid command"; tRDPDEN given in Table 169/170 as RL + 4 + 1 with no separate BC4 variant; tWRPDEN/tWRAPDEN/tWRPBC4DEN/tWRAPBC4DEN formulas taken from AC tables (p.238, p.243).
11. §4.30.3.1: the minterm "MT7" for x4 devices: with x4 there are no DM_n pins, so the DML term is excluded by the qualifier ((x8 or x16) and DML_n/DBIL_n) -> 0; this follows the printed equation, not an explicit statement. Also Table 91 omits A17 from group A while Table 98 includes it; MT2 uses A17 on 16 Gb x4.
12. §4.30.4: ALERT_n input swing level "TBD"; tCT_IS drawn as >= 0 ns, tCTCKE_Valid >= 10 ns in Fig 178 but only tCT_IS/tCT_Enable/tCT_Valid are in Table 94. Diagram: which signals must be held and for how long around TEN rising is not transcribed.
13. §4.32.5 / Figures 185-186 p.162: tPGM(min) = 200 ms in the figures versus tPGMa = 1,000 ms (x4/x8) and tPGMb = 2,000 ms (x16) in Table 102 (p.163). Figure 185 shows "5 X tMOD" for entry while Fig 186 shows "tMOD"; Figures 185/186 also label the exit MRS "A13=0".
14. §4.33.1 p.164: step 9 says exit via MR4[A5] = 0 but Fig 187 labels the exit MRS "(A13 = 0)" (copy of the hPPR figure); sPPR tPGM_Exit and tPGMPST numeric values are not given separately (prose: 20 ns after PRE; Fig 187 names tPGM_Exit(min), tPGMPST(min)).
15. §4.33 Table 104 (p.164): table lists only column headers (BA0, A17, A16, A15, A14, A13, A1, A0); interpreted as the row-address bits that vary among associated rows; the document gives no explicit rule text.
16. §4.21: the brief mentions a 1.5 tCK postamble; none exists in the text. Only a fixed nominal 0.5 tCK postamble is defined (checked 4.21.1, 4.21.2).
17. §4.31: Table 99 numeric min/max for tDQSCK (DLL On) and tDQSCKi (DLL On) refer to the AC tables (timing.toml); DLL-off values are vendor specific (no numbers).
18. Chapter 13.3 Clock Specification (@15894) is not assigned to this part; included here only as a flag.
