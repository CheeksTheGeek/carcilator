<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD239F for internal use; the specification itself is not reproduced. -->

# GDDR7 (JESD239F) functional rules the device model implements

Citations are `JESD239F §section (p.N)` with N the printed page number. Everything here is a paraphrase of a rule; no spec text is
reproduced beyond short names. "defined here" marks a choice the specification does not make.

## 1. Organisation, channels, addressing (§2.1, §2.2, §2.5 Table 2 p.9)
- A device has 4 independent byte channels A-D (2-channel mode uses A and C with twice the channel density), selected at reset by
  CA0_A / CA0_C (§3.1 Table 19 p.37): HIGH on CA0_A..D = 4 CH, LOW on CA0_A and CA0_C = 2 CH.
- Per channel: 16 banks (BA[3:0], no bank groups), 256-bit array access (32n prefetch), burst = 16 symbols (PAM3) or 32 beats (NRZ),
  column address C[5:0] (C[6] only for 96 Gb 4K page), page 2 KB, rows R[13:0]..R[16:0] by density (Table 2).
  Densities 16/24/32/48/64/96 Gb; rows with the two top row bits both 1 do not exist at 6/12/24 Gb per channel (Table 2 notes 3, 4; §6.7.1 p.148).
- Rows in that absent range: ACT follows all protocol/timing rules, RD drives RCK with normal timing but no useful data, WR writes nothing (§6.7.1).

## 2. Clocking and CA (§2.4 p.5-7, §2.5, §6.1)
- WCK_t/WCK_c per channel is the only clock the pins carry; CA[4:0] are SDR sampled at every rising WCK edge; commands are 4 or 8 WCK
  cycles long (1 or 2 CK4 cycles). CK4 = WCK/4 is internal; its phase is set by the CSP command (§6.4 p.132).
- PAM3: 8 DQ + DQ8 + DQ9 + DQE carry 14 Gbaud (WCK 7 GHz example), 28 Gbps per 8 DQ; NRZ: 8 DQ + DQE at 2 x WCK (Table 1).
- fWCK <= fWCKNRZ(max) 2 GHz during initialisation and in NRZ mode; MR12 OP[8:4] announces the WCK range (Table 33).
- CABI (§2.6): when enabled (MR0 OP0 = 0) the DRAM inverts the 20 CA bits of a 4-cycle row+column frame when CABI (CA1 of cycle 0) sampled low;
  the host sets CABI low (inverting all 20 bits) when more than 10 of the 20 bits (18 CA + CABI + CAPAR) would be low, leaving at most 9 low; Figure 4 prints only "count > 10", the counted quantity (low bits) is defined here from the statement of at most 9 low CA inputs (p.11).
- CAPAR (§2.7, §7.4): even parity over the 20 bits including CAPAR (CA4, cycle 3 of each 4-cycle pair).

## 3. Commands (§6.2 Table 75 p.126-130; docs/ref/gddr7/commands.toml)
Row bus CA[2:0]: RNOP1/2, ACT, MRS, LDFF, PREpb, PREab, REFpb, REFab, RFMpb, RFMab, PDE, SLE, SRE, SRSE, PDX/SRX, CATE. Column bus CA[4:3]:
CNOP1/2, IRD, RDTR, RDWTEC, WRTR, RCKSTRT, RCKSTOP, RD, RDA, WR, WRA. CSP and CATX use all five pins. A row command that takes the
column bus (MRS, LDFF, PDE, SLE, SRE, SRSE, PDX/SRX, CATE, RNOP2) pairs with CNOP1 or CNOP2; the others pair with any column command.
ACT actually starts at its second CK4 cycle (§6.7 p.147); all timings refer to the last CK4 cycle of a command (Table 150 note 6).

## 4. Initialisation and states (§3, §2.12 Figure 11 p.31)
- Power-up (§3.1 p.35-36): RESET_n low >= tINIT1 (200 us), CA setup (CA0 mode, CA1 CA termination, CA2 WCK termination, CA[4:3] high, WCK_t low / WCK_c high)
  >= tATS before RESET_n high, hold tATH, RNOP2/CNOP2 on CA, WCK stable after tINIT2 (4 ms) for tINIT3 (100 nCK4), then the device enters CA training
  automatically; CATX, tCSP_PRE of NOP2, CSP, tCSP_POST of NOP2, then Info Read (optional), MRS, training (LDFF/RDTR/WRTR) and normal operation.
- Initialisation with stable power (§3.2): RESET_n low >= tRES (100 ns), then step 4 on. Controlled power-off §3.3.
- States: reset, CA training, bank idle, activating/active/reading/writing/precharging, refreshing, self refresh (+ intermediate), power-down,
  sleep, self refresh sleep, hibernate self refresh sleep, data training (§2.12).

## 5. Mode registers (§4; mode_registers.toml): MR0-MR31 as tabulated; FD_FLAG postponement of MR10-MR15; fields writable in bank active.

## 6. Training (§5)
- CA bus training (§5.2 p.78-88): entered by CATE, automatically at reset, on SLX with SLX2CAT, on CAPARBLK error. CA values sampled at CK4_0/1 (DQE = H) or CK4_2/3 (DQE = L)
  come back on DQ[9:0] (Table 56: CA0..CA4 -> DQ0/1, DQ2/3, DQ4/5, DQ6/7, DQ8/9; even DQ = first phase of the pair, odd = second) tADR later; RCK toggles at nCK4 rate;
  exit by CATX (16 WCK cycles all-low); an accidental CATX is avoided if one CA stays high for 2 cycles in every 12; then NOP2 for tCATX and a CSP.
- ERR training (§5.3), data training (§5.4) [both modes modelled: see docs/design/gddr7.md]: Read FIFO (LDFF loads, RDTR reads) or LFSR (PRBS15 x^15+x^14+1 / PRBS11 x^11+x^9+1, 3 LFSR groups DQ[3:0], DQ[7:4], DQ[9:8]+DQE, seeds MR24/MR25,
  shift/invert/mask MR26, error counter read by RDWTEC); eye masking MR23; WRTR / RDTR commands. CAOSC (§5.5), DCC (§5.6): optional.

## 7. Operation (§6)
- ACT (tRCDRD/tRCDWR, tRC, tRAS, tRRD), RD/RDA (RL = MR1 + DQERL for DQE, explicit CAPARBLK_LAT adds to RL/WL/RCKEN/RCKSTOP_LAT), WR/WRA (WL), PRE (Table 90 p.192).
  RL/WL are in CK4 cycles + analog tWCK2DQO / tWCK2DQI. After a burst DQ/DQE drive +1 (PAM3) / H (NRZ) before ODT returns (§6.10).
- Auto precharge starts when both tRAS (MR3) and tRTPSB (MR4) / tWR (MR4) are satisfied (§6.11.1).
- RCK (§6.9): disabled / start with read / start with RCKSTRT / always on; the device drives the waveform (High-Z, static after tRCK2LZ, tRCK_ST, half rate RCK_LS, WCK rate, tRCKPST, static tRCK2HZ, High-Z; always-on restarts tRCK_AON_CATX / tRCK_AON_SLX; CK4-rate RCK in CA training: tCATE2RCK, tSLXCAT2RCK) and the host-side checks observe it (docs/design/gddr7.md). RCKLEVEL = half swing (+1 / 0) is a third level that the 1-bit RCK pins of the Carcilator shell cannot show (they carry high / not high); the Rust API has it (`PinsOut::rck_t`).
- Refresh (§6.12): REFab needs all banks precharged, <= 8 postponed (9 x tREFI max interval), tREFI max 1.9 us, REFab TR=H allows training in the tRFCab window after tKO, REFab also drives
  ECS (MR22) when TR = L and calibration updates; REFpb per bank: 16 per set, bank counter reset by reset / REFab / SRE / SRSE / sleep entry, tRREFD between REFpb, tRFCpb after a set, at most 9 x 16 REFpb per tREFI and 9 per bank.
- RFM (§6.13): ARFM (MR8), DRFM (MR8 BRC / tDRFM = 2 x BRC x tRRF), RFMab / RFMpb commands, RAA counters (vendor thresholds).
- Self refresh (§6.14): SRE (TR bit) needs idle banks, RNOP2/CNOP2 for tCPDED, min tSR, SRX then tXS = tRFCab; one internal refresh at entry; training commands only with TR = H.
- Sleep modes (§6.15): SLE / SRSE (+ MR8 Hibernate), tCPDED of NOP2, CA0 high holds the sleep, WCK may stop or change frequency, exit by CA0 low >= tSLX then CSP (or CA training when SLX2CAT/SRSLX2CAT = 0).
- Power-down (§6.16): PDE (idle or active/refreshing), PDX tXP, max tPD = 9 x tREFI. Frequency change (§6.17) only through sleep; DVS (§6.18).

## 8. Data integrity (§7)
- CRC (§7.1): CRC-9 0x14B over the even and the odd encoded bit streams, 18 bits on DQE after the data remainder; reads (MR0 OP3) and writes (MR0 OP4); a write CRC mismatch is reported on ERR after WRCRC2ERR.
- On-die ECC (§7.2): vendor code with the required capability: 100 % 1-bit correction, 100 % 2-bit detection; corrected on reads without write-back; severity (UE / NE) and poison flags in the read packet (SEV/PSN symbol on DQE);
  auto ECS during REFab TR=L / self refresh logs errors (MR22, Info Read IRA 16-24). ECC engine test mode (§7.3, MR30). The H-matrix is NOT specified.
- CAPAR (§7.4) and CAPAR with blocking (§7.5): error on ERR as trit -1 after CAPAR2ERR; with blocking the command is held until parity is verified, blocked afterwards, and the channel enters CA training with self refresh after tCAPAR_UNLOCK.
  CSP feedback (§7.6, MR15 OP2). hPPR (§7.7, MR31 guard key). DPP (§7.8, optional): parity bit replaces poison, ERR level 0 covers DPP parity.

## 9. Not modelled electrically: ODT values, drivers, VREF levels, DFE/CTLE/TX EQ, ZQ calibration, voltages, IDD (§8, §9, §11.3-11.5); register values are stored and reported, not simulated.
