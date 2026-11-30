<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209B and JESD209A-1 for internal use; the specifications themselves are not reproduced. -->

# LPDDR1 features and operation rules (JESD209B §3, §5; JESD209A-1)

Citations `JESD209B §x (p.N)`, N = the printed page. "defined here" marks a choice the standard does not make (the model documents it, tests it and exposes an option where one is reasonable).

## 1. Initialization (§3.1, p.10-13; Figures 4-5)
1. Power: VDD and VDDQ up together, CKE held HIGH. 2. Apply a stable clock. 3. At least 200 us of valid clocks with NOP or DESELECT on the command bus before any command.
4. PRECHARGE ALL. 5. NOP/DESELECT for tRP. 6. Two AUTO REFRESH commands, each followed by NOP/DESELECT for tRFC (may also be issued between steps 10 and 11). 7. MRS (mode register).
8. NOP/DESELECT for tMRD. 9. EMRS ("the order of base and extended mode register programming is not important"). 10. NOP/DESELECT for tMRD. 11. Ready for any valid command.
The registers have no default values; clock stop is not available until steps 1-11 are done. TQ is invalid until tTQ after the first MRS (§3.1.0.1).
Model: `INIT(200us)` (no command before 200 us of clocks with CKE high), `INIT(sequence)` (PRECHARGE ALL first; AUTO REFRESH and the two register loads only after it; two AUTO REFRESH
commands and both registers programmed before ACTIVE/READ/WRITE: `INIT(incomplete)`), tRP/tRFC/tMRD between the steps as ordinary rules. defined here: time zero is "power applied"; the 200 us run
starts at the first rising CK edge with CKE high (`Options::init_wait_ps`; `Options::fast_init` shortens it for simulation, the checks use the shortened value). CKE low during
initialization is reported (`INIT(CKE)`).

## 2. Bank, burst and data path (§5.4-5.8)
* ACTIVE opens a row (BA = bank, A = row); READ/WRITE only after tRCD; a row stays open until PRECHARGE or auto precharge; a different row of the same bank needs a precharge first; ACTIVE to ACTIVE of the same bank >= tRC,
  of different banks >= tRRD (§5.4, Figure 15). PRECHARGE closes one bank (A10 low, BA) or all banks (A10 high); it is a NOP to a bank with no open row or one already precharging (§5.7); tRP to the next ACTIVE.
* READ: first data CL clocks later per the CL definition (§3.2.1.3; Table 14 note 9: valid at n + (CL-1) tCK + tAC); DQS is driven low for the preamble (tRPRE) before the first rising edge, edge aligned with
  data, low for the postamble after the last (§5.5). CL = 2 uses the shorter preamble (Table 14 tRPRE). Read burst: 2, 4, 8 or 16 data elements; the programmed length is for both reads and writes (§3.2.1.1).
  Read to read: the new READ X cycles after the first where X = the desired data-out pairs; a longer burst is truncated (§5.5.1). Read burst terminate: BST X cycles after the READ truncates the burst to X pairs (latency = CL, §5.5.2, §5.5.5).
  Read to precharge: PRECHARGE X cycles after the READ, X = the desired pairs; BL/2 is the optimum and equals auto precharge (§5.5.4); tRAS still applies (Figure 24 note 5).
  Read to write: the read must be completed or truncated with BST before WRITE (§5.5.3; Table 8 note 13, Table 9 note 10; Figure 23: BST at n+1 then WRITE at n + CL + 1). defined here: a WRITE is legal at or after the clock edge following the last data-out edge of the (possibly truncated) read, i.e. n + CL - 1 + X + 1.
* WRITE: the first DQS rising edge is tDQSS (0.75-1.25 tCK) after the WRITE command; data and DM are registered on both DQS edges, centered; DQS low for the preamble tWPRE before the first rising edge and for the postamble tWPST after the last (§5.6).
  Nominally (tDQSS = 1 tCK) pair p is registered around the clock edge n + 1 + p. Write to write: a new WRITE on any following clock edge continues or truncates the burst, X cycles later for X pairs (§5.6.1).
  Write to read: tWTR measured from the clock edge after the last data-in pair that is written (Figure 32: edge n + 1 + BL/2; Figure 33: an interrupted burst of 4 writes one pair when the READ is tWTR after n + 2); pairs after that point must be masked with DM (§5.6.2, Table 8 note 12, Table 9 note 9).
  Write to precharge: tWR measured from the clock edge after the last data-in pair that is written (Figures 34-35); later pairs must be masked with DM (§5.6.3). defined here: an unmasked pair registered after the point the READ/PRECHARGE
  truncates is reported as a violation of tWTR / tWR (its beats are stored as X).
* DM: high masks the byte lane of that data beat (Table 6). x16 has LDM/UDM, x32 DM0-DM3, each covering eight DQ.
* Auto precharge (A10 high with READ/WRITE, non persistent, §5.8): the precharge is initiated at the earliest valid stage: for READ as if PRECHARGE were issued at the earliest possible time that still accesses all data (BL/2 clocks after the READ, not before tRAS from ACTIVE);
  for WRITE when tWR ends after the last data-in pair (Table 9 note 5). The next ACTIVE is tRP after that; tDAL = ceil(tWR/tCK) + ceil(tRP/tCK) clocks after the last data-in pair for writes (Table 14 note 26). No command other than NOP to the bank while auto precharge is pending (Table 8 note 5).
  During the access period of an auto-precharge command only ACTIVE and PRECHARGE may go to other banks (Table 9 note 5): rule `AP(access)`, with `Options::ap_access_check = false` as an escape hatch (defined here).
* Burst terminate (§5.5.5): reads without auto precharge only, any bank (the most recent READ), `BST(use)`. defined here: legal from one clock after the READ until the burst completed (X in 1..BL/2); a BURST TERMINATE with no such read is `BST(use)`.

## 3. Refresh (§5.9-5.11)
* tREF: all rows in any rolling 64 ms; tREFI per density/width (Table 2); AUTO REFRESH needs all banks precharged; tRFC to the next command; at most 8 refresh commands can be posted: the maximum interval between a refresh command and the next is 8 x tREFI (Table 14 note 30).
  The model checks the interval (`tREFI(max)`) from the end of initialization and across power-down ("power-down duration is limited by the refresh requirements", §5.12); self refresh and deep power-down restart it. When the interval is exceeded the array is poisoned (cells read X), defined here as "retention not guaranteed".
  While TQ is high (device at or above 85 degC) tREF is 16 ms, i.e. the interval limit is tREFI x 0.25 x 8 (§3.2.4, Figure 8 note 5; defined here via `set_temperature_c`).
* Self refresh (§5.11): AUTO REFRESH with CKE low, all banks precharged; CKE held low; the clock may stop one clock after the command; the minimum time in self refresh is tRFC (`tSR(min)`); exit: the clock is stable, CKE goes high (asynchronously), tXSR (200 ns, at least two clock pulses, note 27) before a command other than NOP/DESELECT;
  an extra AUTO REFRESH is recommended after exit (not required: the model restarts the refresh interval at exit). defined here: tXSR is measured from the CKE rising transition.
* PASR (§3.2.2.1): in self refresh only the selected part is refreshed, the rest is lost: BA1 = 0 (half), BA1 = BA0 = 0 (quarter), plus row MSB(s) = 0 (1/8, 1/16); the model poisons the unselected cells at self refresh exit.
  TCSR (§3.2.2.2): the EMR sets the maximum case temperature of the self refresh (70/45/15/85 degC); if the device temperature (`set_temperature_c`) exceeds it while in self refresh the array is poisoned and `TCSR(range)` is reported (defined here: "max temp" read as the largest temperature the setting supports).
  Devices with internal TCSR ignore A4:A3 (`Options::internal_tcsr`).

## 4. Power-down, deep power-down, clock stop (§5.12-5.14)
* Power-down (§5.12): entered when CKE is registered low (NOP/DESELECT at that edge) with no access in progress; precharge power-down if all banks are idle, otherwise active power-down; input buffers other than CK, CK#, CKE are disabled and every other input is a don't care; CKE low minimum tCKE;
  exit synchronously when CKE is registered high with NOP/DESELECT, a valid command tXP (25 ns) later; the clock toggles at least once during tXP. defined here: "no access in progress" = no read data still to be output or write data still to be received, no bank precharging/activating/refreshing and no mode register load pending.
  CKE high pulse >= tCKE (2 tCK).
* Deep power-down (§5.13): BURST TERMINATE with CKE low, all banks idle and no data-bus activity; every generator stops, all memory data and both mode registers are lost; CKE held low. Exit: clock stable, CKE high, NOP for at least 200 us, then re-initialization steps 4-11 (Figure 42 note 4: PRECHARGE ALL, two AUTO REFRESH, the register loads).
  TPD (optional pad) does the same asynchronously, not modelled.
* Clock stop (§5.14): allowed when the last command (ACTIVE, READ, WRITE, PRECHARGE, AUTO REFRESH, MODE REGISTER SET) has completed including data-out, the related timings (tRCD, tWR, tRP, tRFC, tMRD) have been met and CKE is high; CK is held low and CK# high.
  Restart: at least one NOP before the next access command; the clock may then run at another frequency (the clock frequency may only change in clock stop, power-down or self refresh, Table 14 note 12). Model: a gap between rising edges above tCK(max) is a legal clock stop only if every pending window had ended by the last edge (`CK(stop)`), and the first edge after it must carry NOP/DESELECT (`CK(restart)`);
  the tCK/tCH/tCL checks skip the stopped period. Not available before initialization is complete. defined here: tCK(max) = 100 ns for every grade (see `timing.toml` unresolved).

## 5. Status register read and TQ (§3.2.3, §3.2.4)
`SRR(sequence)`: MRS with BA1:BA0 = 01 only with every bank idle and no burst; tSRR >= 2 tCK to the READ (any bank, no ACTIVE needed); only NOP/DESELECT in between; BL fixed at 2; the next command tSRC = CL + 1 after the READ. Data format: `mode_registers.md`.
TQ: high at 85 degC or above, valid tTQ after the first MRS (X before, defined here), never high impedance.

## 6. Optional features (configuration, `Options`)
CL = 2, CL = 4, BL = 16, PASR half/quarter and 1/8-1/16, TCSR, SRR, TQ, quarter/octant/three-quarters drive strength: using a feature the configured part does not have is `OPT(feature)`.
CL = 4 additionally needs a CL = 4 clock window in Table 14 (LPDDR370/400).

## 7. 1.2 V I/O addendum (JESD209A-1, March 2009, amends JESD209A; JESD209B restates only the 1.8 V I/O)
Digital differences: the EMR drive-strength codes (A7:A5): 000 reserved for full strength, 001 optional half, 010 reserved for quarter, 011 reserved, 100 three-quarter (`Options::io_1v2`: DS 000, 010 and 011 are `MR(reserved)`, half is optional).
Everything else of the addendum is electrical and recorded only: VDD 1.7-1.9 V, VDDQ 1.14-1.30 V (VIH 0.9 x VDDQ, VIL 0.1 x VDDQ, VIHD(AC) 0.9 x VDDQ, VILD(AC) 0.1 x VDDQ, DC levels 0.8/0.2 x VDDQ), VID, VIX (unchanged ratios), the I-V
tables for three-quarter and half drive strength at nominal 37 and 55 ohm. The AC timing table of JESD209B is not restated for 1.2 V; the model applies the same timing.

## 8. Not simulated (electrical / analog)
Absolute maximum ratings (§6, "not specified herein"), Table 10 operating temperature, Table 11 capacitance, Table 12 DC/AC levels and Table 13 IDD (§7), slew rate Table 15, overshoot Table 16, driver I-V tables 17-18 and Figures 44-47 (§7.1). tAC/tDQSCK/tHZ/tLZ/tDQSQ/tQH/tQHS/tRPRE/tRPST/tHP/tTQ describe the device's outputs: the model produces
its outputs at nominal timing (the SV shell adds an in-window skew) and the checker does not judge them. The setup/hold tables are given for fast (>= 1.0 V/ns) and slow (0.5-1.0 V/ns) input slews; slew is not simulated, `Options::slow_slew` selects the column (defined here).
