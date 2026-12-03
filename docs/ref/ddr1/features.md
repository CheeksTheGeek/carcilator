<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Rules paraphrased from JEDEC JESD79F for internal use. -->
# DDR SDRAM features and rules (JESD79F Functional Description)

Every rule below is a `Rule` of `crates/ddr1/src/rules.rs` (name = the label printed in a violation).

## Initialization (Functional Description, Initialization, p.7)
200 us of stable power and clock, then NOP / DESELECT and CKE high (`INIT(clock stable)`); PRECHARGE ALL; EMRS with the DLL enabled; MRS with the DLL reset; 200 clocks before any executable command (`tDLLK`); PRECHARGE ALL; two AUTO REFRESH
(`INIT(2 REF)`); MRS with A8 = 0. The registers in the wrong order are `INIT(order)`, a command before the end is `INIT(incomplete)`, CKE low is `INIT(CKE)`.

## Mode registers (Figures 4, 6)
MR: BL (A2:A0 = 001 / 010 / 011 for 2 / 4 / 8), BT (A3), CL (A6:A4 = 010 CL 2, 110 CL 2.5, 011 CL 3), A7 = 0, A8 DLL reset. EMR: A0 DLL enable (0) / disable (1), A1 weak drive (optional), A2 = 0. BA1:BA0 = 00 / 01; every other bit
must be 0 (`MR(reserved)`, `MR(CL)` for a CL outside the sort's tCK band).

## Reads and writes
READ: the first data beat 2 x CL half clocks after the command, DQS driven low one clock before it. A READ, a BURST TERMINATE or a PRECHARGE X clocks after a READ truncates it to X pairs. BURST TERMINATE only applies to a read burst without auto precharge
(`BST(usage)`). WRITE after a READ only after the read data is complete (`tRTW`). WRITE: the first DQS rising edge 0.75 (DDR400 0.72) .. 1.25 tCK after the command (`tDQSS`), DQS low at the command edge (`tWPRES`), preamble `tWPRE`, postamble `tWPST`,
`tDQSH` / `tDQSL`, `tDSS` / `tDSH`, DQ / DM setup / hold `tDS` / `tDH`, pulse widths `tIPW` / `tDIPW`. A WRITE X clocks after a WRITE truncates it to X pairs. WRITE to READ: 1 + BL/2 + tWTR; PRECHARGE after the write data: tWR.

## Precharge, auto precharge, refresh (Table 11)
tRAS (and at most 70 us for DDR333 / DDR400, 120 us for DDR266 / DDR200), tRC, tRP, tRRD, tRCD (tRAP for READ / WRITE with auto precharge). The internal precharge of a READ with auto precharge starts BL/2 clocks after it, of a WRITE tWR after the write data, in both
cases not before tRAS; the next ACT is tRP later (`tDAL` = tWR + tRP for a write). At most eight AUTO REFRESH are postponed: 9 x tREFI (`tREFI(postpone)`, in power down `tPD(max)`).

## Self refresh, power down
Self refresh needs all banks idle (`SR(banks idle)`); exit with NOP / DES then tXSNR (non-read) or tXSRD = 200 clocks (read). Power down entry not during an MRS or a read / write burst (`PD(busy)`); a command one clock (`tXP`) after the exit.
