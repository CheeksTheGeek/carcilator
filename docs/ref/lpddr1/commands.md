<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209B for internal use; the specification itself is not reproduced. -->

# LPDDR1 commands (JESD209B section 4)

Machine-readable: `commands.toml` (Table 5 commands, Table 6 DM, Table 7 CKE). Citations `JESD209B §x Table n (p.N)`, N = printed page.

* Commands are registered at the rising CK edge (the crossing of CK going high and CK# going low), §4 intro (p.21). CS# high is DESELECT; CS# low with
  RAS# = CAS# = WE# = H is NOP; both are interchangeable (Table 5 note 2). A10/AP is the auto-precharge / all-bank bit (READ, WRITE: H = auto
  precharge, non persistent, note 3; PRECHARGE: H = all banks, BA don't care, note 6).
* With CS# low the (RAS#, CAS#, WE#) codes are: HHH NOP, LHH ACTIVE, HLH READ, HLL WRITE, HHL BURST TERMINATE, LHL PRECHARGE, LLH AUTO REFRESH, LLL MODE
  REGISTER SET. All eight codes are defined; Table 5 note 1 says every state or sequence not shown is illegal or reserved.
* BURST TERMINATE applies only to READ bursts with auto precharge disabled; it is undefined for read with auto precharge and for writes (note 4, §5.5.5).
  With CKE low at that edge it is DEEP POWER-DOWN entry (note 5, Table 7).
* AUTO REFRESH with CKE high; with CKE low SELF REFRESH entry (note 7). Both need all banks precharged (note 9).
* MODE REGISTER SET with BA1:BA0 selecting the register: 00 mode register (§3.2.1), 10 extended mode register (§3.2.2), 01 status register read (§3.2.3);
  11 is not defined (Table 5 note 10 says BA0 and BA1 select between MRS and EMRS). It needs all banks idle and no burst in progress (§5.3).
* Table 6: DM high on a data beat masks (inhibits) that byte lane of that beat, DM low writes it; DM is sampled on both DQS edges together with DQ (§2.2 Table 3, §5.6).
* Table 7 (CKE): CKE is sampled at each rising edge together with the command; the previous sample is CKE(n-1). L/L maintains power-down, self refresh or deep
  power-down. L/H with NOP or DESELECT exits (power-down: synchronous, §5.12; self refresh: asynchronous, Table 3 CKE row; deep power-down: §5.13 procedure). H/L registers
  entry: NOP/DESELECT = precharge power-down (all banks idle) or active power-down (a bank active); AUTO REFRESH = self refresh entry; BURST TERMINATE = deep
  power-down entry. Notes: tXP elapses before a command other than NOP/DESELECT after power-down exit (note 6; the clock toggles at least once during tXP, note 9);
  tXSR after self refresh exit (note 7; at least two clock pulses during tXSR, note 10).

## Tables 8 and 9 (current state / command), as the model implements them

Bank n (Table 8): Idle (precharged, tRP met) accepts ACTIVE, AUTO REFRESH, MODE REGISTER SET (these last two need every bank idle, note 10); Row Active (tRCD met) accepts READ,
WRITE, PRECHARGE; Read (auto precharge disabled, burst not terminated) accepts READ, WRITE (note 13: after the read burst completed, otherwise BURST TERMINATE first), PRECHARGE,
BURST TERMINATE (note 11: not bank specific, affects the most recent read burst); Write (auto precharge disabled) accepts READ (note 12: appropriate DM masking), WRITE, PRECHARGE
(note 12). The states Precharging (tRP), Row Activating (tRCD) and Read/Write with AP enabled must not be interrupted by a command to the same bank (note 8); Refreshing (tRFC),
Accessing Mode Register (tMRD) and Precharging All must not be interrupted by any executable command (note 9).

Bank m (Table 9): bank n Idle: any command to bank m. Bank n Row Activating/Active/Precharging, Read, Write: ACTIVE, READ, WRITE, PRECHARGE to bank m (READ after WRITE: DM
masking, note 9; WRITE after READ: after the data output or BURST TERMINATE, note 10). Read/Write with AP: the access period (command registration to the start of the
precharge period) permits only ACTIVE and PRECHARGE to other banks, the precharge period permits ACTIVE, PRECHARGE, READ and WRITE (note 5). For read with AP the precharge
period is defined as if the burst ran with AP disabled followed by the earliest PRECHARGE that still accesses all data; for write with AP it begins when tWR ends (note 5). A BURST
TERMINATE cannot be issued to another bank (note 7).
