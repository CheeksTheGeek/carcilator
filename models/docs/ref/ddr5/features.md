<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD79-5 for internal use; the specification itself is not reproduced. -->

# DDR5 features the device model implements (JESD79-5 2020 Jul)

Citation form: `4.x Table n`. "Preview" = JESD79-5C.01 v1.31 (July 2024), of which only the contents list and sections 1-2 are in the file we
have (35 pages), so preview differences are visible as structural changes only.

## Command / bank sequencing (4.1, 4.2, 4.5-4.8)
- ACT opens a row in one bank (BG, BA); RD/RDA/WR/WRA/WRP/WRPA need the bank open (tRCD). PREpb closes one bank, PREsb the same bank in all
  bank groups, PREab all banks (Table 246 encodings). tRAS 32 ns min / 5 x tREFI1 max; tRC = tRAS + tRP; tPPD 2 nCK between PREs.
- Bursts: BL16 default; BC8 OTF (MR0 = 01; BL* in CA5 selects BC8), BL32 and BL32 OTF (x4 only, optional). Burst order Tables 242-245: reads
  start at (C3,C2) (BL32: C4..C2), writes always at 0 (BL16) or C3 (BC8). Auto precharge via CA10 = L of the second cycle.
- RL = CL (MR0 OP[6:2], 22..66 step 2); WL = CWL = CL - 2 (Table 26 note 2). Latency is counted from the CK edge of the first command cycle (figure 30/39;
  UNRESOLVED: the text states no explicit reference edge, only the figures).
- Column to column: tCCD_S 8 nCK, tCCD_L max(8nCK,5ns) (MR13), write to write same bank group tCCD_L_WR / tCCD_L_WR2 (Table 256: BC8 and partial BL16
  writes need tCCD_L_WR, non-partial BL16 tCCD_L_WR2 on x8/x16), BL32 same group 16 nCK (Tables 253-257). Read to write Table 252:
  CL - CWL + RBL/2 + 2tCK + (tRPST - 0.5tCK) + tWPRE; write to read CWL + WBL/2 + tWTR_S/L (tWTRA with read AP); +1 for a 1.5 tCK postamble (note 3).
- Activate: tRRD_S 8 nCK, tRRD_L max(8nCK,5ns), tFAW (4 ACT per window, Table 520-522 per page size).

## Refresh (4.13)
- REFab (tRFC1 normal / tRFC2 FGR), REFsb (FGR only; tRFCsb, tREFSBRD to ACT in other banks; tRRD_L), RFMab/RFMsb (tRFM = tRFC). Up to 4 REFab postponed,
  5 x tREFI1 maximum between refreshes, 5 within one tREFI1 (4.13.6). tREFI1 3.9 us (<=85C) / 1.95 us (85-95C), tREFI2 half; tREFIsb = tREFI/(2n).
- REFab/REFsb require all (the addressed) banks precharged. A REFsb of bank BA refreshes bank BA of every bank group (4.13.1).

## Mode registers, MPC (3.4, 3.5, 4.15)
- MRW/MRR: tMRW max(5ns,8nCK), tMRR/tMRD max(14ns,16nCK); MRW needs all banks idle; MRR returns BL16 on DQ after RL (CRC if MR50 OP[0]).
- MPC: single-cycle command; with CS Assertion Duration = 0 the multi-cycle CS rule applies (tMC_MPC_Setup/Hold 3 nCK, tMPC_CS 3.5..8 nCK, 4.15.3).
- MPC opcodes (Table 290) modelled: DLL RESET (tDLLK from MR13), ZQCal start/latch (tZQCAL 1 us / tZQLAT), 2N/1N, PDA enumerate/select, CS/CA training entry/exit,
  manual ECS, DQS interval oscillator start/stop (state), Apply VrefCA/CS/RTT, RTT settings (state only), tDLLK/tCCD_L shadow.
- Vref: VrefCA/VrefCS single-cycle commands (OP0..OP6) write a shadow value applied by MPC 0001 1111 (Table 290 note 8); VrefDQ is MR10 (Table 45).

## Power states (4.9-4.12)
- Self refresh: SRE (CS_n pulse >= tCSL), entry needs all banks precharged; exit via SRX (3 NOPs / CS low >= tCSL_SRexit), tXS = tRFC1 for commands not needing the DLL,
  tXS_DLL = tDLLK; tCKSRX before exit. SREF = entry with frequency change (CA9 = L).
- Power down: PDE after tACTPDEN/tPRPDEN/..., minimum tPD, exit PDX (NOP-coded) then tXP. MPSM (MR2 OP[3]): tMPSMX = tMRD.

## Training (4.16-4.21)
- PDA (Table 291-298): MPC enumerate/select; with a Select ID that differs from the Enumerate ID the device ignores MRW/MPC/VrefCA.
- Read training pattern (4.17): MRR to MR31 returns BL16 of the pattern of MR26/MR27 (serial, MR28/MR29 inversion) or LFSR (x8^6^5^4^1... Galois 8-bit); continuous burst mode.
- Read preamble training (MR2 OP[0], 4.18): DQS driven continuously, toggling during a preamble + the burst only; tSDOn/tSDOff.
- CA training (CATM, 4.19): the CA sample XOR is returned on DQ; CS training (CSTM, 4.20): the sampled CS_n values returned on DQ; both exit by their MPC/CS pulse.
- Write leveling (4.21, MR2 OP[1]): DQS rising samples CK; DQ returns 0/1 feedback; tWLPEN, tWLO, tWLOE, tWL_Pulse_Width; MR3 internal cycle alignment.

## CRC, DM, write pattern, ECC (4.34-4.37)
- Write/read CRC (MR50): ATM-8 HEC X^8+X^2+X+1 over 64 bits per nibble (equations of 4.37.1 transcribed as masks), data at transfers 0-15, CRC at 16/17 (Figure 130-132);
  write CRC error -> ALERT_n low 12..20 nCK after tCRC_ALERT 3..13 ns, status MR50 OP[3]; BC8: chopped transfers read as all ones (4.37.10). Write CRC and DM exclusive.
- DM_n (x8 MR5 OP[5], x16): a write UI with DM_n low is not stored (x4 has no DM).
- Write Pattern (WRP/WRPA): burst source is MR48, no DQ traffic (4.34).
- ECS (4.36, MR14/15): manual ECS (MPC 0000 1100, needs MR14 OP[7] = 1) takes tECSc and blocks commands for it. See "On-die ECC and ECS" below.

## On-die ECC and ECS (4.35, 4.36, `ecc.rs`, `memory.rs`)
- 128 data + 8 check bits per code word (x4: 32 beats x 4 bits; x8: 16 x 8; x16: 16 x 8 per byte lane, two code words per beat group). The H matrix is
  vendor specific and "defined here" (136 distinct non-zero columns: 56 + 56 + 8 of weight 3 / 5 / 7, 8 of weight 2, unit vectors for the check bits).
  Single-bit errors (data or check bit) are corrected; a syndrome that matches no column is a DUE (the stored data is returned).
- Reads correct on the way out and never write back (4.35); writes read-modify-write the code word (the internal read corrects a single stored error before
  the merge, the check bits are recomputed); a code word with a never-written or unknown cell is unprotected. Error injection: `Memory::inject_data_flip`,
  `inject_check_flip`, `Device::arm_fault` (flip after the write that completes a code word), `+DDR5_ECC_FLIP`.
- ECS: one operation per MPC (manual) or per tECSint at a REFab / REFsb (automatic, MR14 OP[7] = 0) or per tECSint in self refresh (MR14 OP[7] = 0 or MR15 OP[3] = 1).
  An operation scrubs the code word at the address counter (column, row, bank, bank group order, Table 358 counts per pass); EC counts rows (default) or code words
  with errors; MR20 EC[x] = EC in ETC x density x 2^x .. twice that - 1; MR16-MR19 hold the row with the most errors and REC (RETC 4); both load when the counter
  wraps, then the counters reset. MR14 OP[6] resets; OP[7] / OP[5] / MR15 OP[3] may not change after the first operation unless a reset follows (`ECS(modechange)`).
  `Options::ecs_total_cw` shrinks the pass for simulation (defined here).

## Maximum power saving mode (4.12)
- MR2 OP[3] = 1, or OP[5] = 1 with PDA Enumerate ID 1111 (Table 276), enters MPSM idle: every command except MRW, PDE, SRE and NT ODT is ignored silently; PDE / PDX give MPSM
  power down (tXP), SRE / SRX MPSM deep power down (tXS); the leaving MRW starts tMPSMX = tMRD. No refresh is owed; the array becomes unknown on entry (data retention is not
  guaranteed, defined here), mode registers and soft repairs are kept.

## Refresh management (4.41)
- MR58 / MR59 (vendor, defined here: 0x69 / 0x00). The device mirrors the controller's RAA count per bank: ACT +1; REFab / REFsb(BA) decrement by MR59's amount, RFMab / RFMsb(BA) by
  RAAIMT, never below 0, self refresh keeps it; an ACT at RAAMMT is `RAAMMT`; the busy time of an RFM command is `tRFM` = tRFC. Without MR58 OP[0] RFM is a REF.

## Post package repair (4.29, `ppr.rs`)
- MR23 enable, four MR24 guard keys (0xCF 0x73 0xBB 0x3B), ACT to the fail row, WRA (hPPR) / WR (sPPR) with every DQ low (selected) or high (deselected), tPGMa / tPGMb (x16)
  / WL + 8 + tWR, PRE, tPGM_Exit = tRP, MR23 exit, tPGMPST 50 us / tMRD. REF is ignored in hPPR mode and is a violation in sPPR mode. The repair maps (bank, row) to a spare row
  (a hard repair is per bank, survives RESET_n, clears the array; a soft repair is per bank group, is volatile and keeps the array). MR54-MR57 show the free hard resources.

## On-die termination (5, `odt.rs`)
- `PinsOut::odt_dq` / `odt_dqs`: 0 off, 1 RTT_PARK, 2 RTT_WR, 3 RTT_NOM_WR, 4 RTT_NOM_RD, 5 driving. Windows per command at the latencies of Table 387 with the MR37-MR39 offsets; self refresh and
  a power down without the ODT option turn it off. `MR(ODTL)` rejects offset pairs with ODTLoff < ODTLon (Table 386).

## DFE registers (3.5.74-3.5.79)
- MR111 and the per-pin MR112..MR255 are state with reserved-code and pin-existence checks; `tDFE` 80 ns between an MRW to one and the next RD / WR.

## Initialization (3.3)
- RESET_n low >= tINIT1, CS_n low >= tINIT2 before RESET_n high; CS_n low >= tINIT3 (4 ms) after; clock stable tINIT4; >= tINIT5 NOPs; first configuration command after tXPR.
- Default mode after reset is 2N (MR2 OP[2] = 0); CA/CS training is optional.

## Preview (5C.01) structural differences visible from its contents list
- Speed grades to DDR5-8800 (Tables 37/38/41-43 name 3200-4800 / 5200-8800 / 7200-8800 groups); the 2020 text stops at 8400 and has TBD cells from 5200.
- Registers renumbered/extended: MR21/22 Rx CTLE, MR37 ODTL write offset, MR38/39 NT ODTL, MR40 read DQS offset, MR41 RFU, MR60 PASR (Tables 57/58),
  MR13 encodes tCCD_L / tCCD_L_WR / tCCD_L_WR2 / tDLLK together (Table 28), MR6 is "Write Recovery Time and tRTP" in both revisions.
- New sections: 4.12 MPSM moved earlier, 4.42 Refresh Management (RFM), 4.44 CS Geardown mode, 4.45 IO features, 4.43 package output driver test, Table 39 VswM reference voltages.
- None of the preview's numeric AC content is in the supplied file; every number in timing.toml is the 2020 value.
