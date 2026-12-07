<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-6 for internal use; the specification itself is not reproduced. -->

# LPDDR6 (JESD209-6, July 2025) feature rules used by the model

Own-words summary with section citations. Numbers are in timing.toml, commands.toml, mode_registers.toml.

## Command protocol (7.1, 7.2)
* Commands are two CK cycles long (R1 F1 R2 F2) and may only start on an **even** CK_t rising edge; CS is a single-data-rate pin sampled at the even edge. The
  controller labels even/odd cycles by a CK sync: a **NOP** while CK is not in sync starts it (tCKSNCPRE toggle, tCKSNC of DES only); MPC CK-sync-off, reset,
  power-down entry (dynamic write NT-ODT off) and FSP-OP switching drop the sync (7.2.2, Table 255). Between two commands there are therefore an even number of CK cycles (>= 2).
* All latencies (RL, WL, tRCD, ...) count from the **second rising edge (R2)** of the command (7.4.2.2, 7.5.4); for ACT it is the R2 of ACT-2.
* ACT-1 must be followed by ACT-2; between them only CAS, WR, RD, PRE and REF to other banks (Table 254 note 4; the maximum gap tAAD is TBD).
* CA parity (MR2 OP[0] support, MR26 OP[2] enable): PAR over the CA bits of R1/F1/R2/F2 excluding CA3 at R1; errors are logged in MR97 OP[5] and raise ALERT (7.8.26).

## WCK (3, 7.3)
WCK runs at 2x CK; its divider can power up misaligned, so every read/write/MRR/WFF/RFF/RDC command with WS=1 (or CAS WS=1) starts a WCK2CK sync: the controller starts WCK
(WCK_t/c = L/H static) before tWCKENL_RD/WR/FS, then toggles; sync is valid after tWCKPRE_static + tWCKPRE_toggle (Tables 256-261). Auto-sync-off (default) ends the sync
WL/RL + BL/n_min + RD(tWCKPST/tCK) after the command (Table 263); WCK always-on mode (MR22) keeps sync until CAS(WS_OFF), power-down, self-refresh or reset. A command with WS=1 while synced is illegal.
Data on DQ is only valid in a synced state. WCK is sampled on both edges: one beat per WCK edge, 24 beats per BL24.

## Bursts and data (2.4, 7.5)
BL24 = 32 byte access (WR-S/RD-S), BL48 = 64 byte (WR-L/RD-L, two consecutive packets). Packet layout, system meta, DBI and link protection: Tables 5-11 (pinout.md).
* Read DBI (MR3 OP[0]): per two-byte group, invert when the count of ones exceeds eight, DBI bit high when inverted (7.5.5.1.2). Write DBI is "enhanced DBI-DC" (MR3 OP[1]): the received DBI bit
  selects MR93 (low) or MR94 (high); that register's 8 bits are XORed bit-wise onto the data bits of the two-byte group (defaults 0x00 / 0xFF = conventional DBI). Writes must carry at most eight ones per group when write DBI is on.
* Link ECC/EDC (7.8.21, MR23): 16 check bits of one H-matrix over D0-D255 + M0-M15; ECC mode corrects single-bit errors, EDC mode flags any error; write faults are logged in MR97 OP[1]/OP[2] and may raise ALERT.
* System meta (MR92 OP[7], 7.5.6): 16 meta bits per 32 byte column carried in the packet; 1/16 of the page (C 0x3C-0x3F) is carved out for meta storage.
* Read latency set: RL depends on read DBI and efficiency mode (Table 49-72 sets 0/1/2); WL set A/B by MR1 OP[5]; nWTP, nRTP, nACU by the MR1 band (Tables 49-72).

## Refresh (7.6)
REFab (all banks) and REFdb (dual bank: one bank in each half, bank pair given by dBG/BG/BA, eight REFdb cover all 16 banks in a fixed counter order, Table 299); a REFab or reset or SRX resynchronises the bank counter. tRFCab/tRFCdb/tdbR2dbR_S/L/tdbR2act (Tables 300, 302).
Up to 8 REFab postponed or pulled in, max interval 9 x tREFIe, at most 16 REF per 2 x tREFIe; MR4 gives the refresh multiplier (Table 78/301). Optimized refresh (MR25 OP[7]) freezes the refresh timer across self refresh; at least one REFab (or 8 REFdb) must follow an SRX before the next SRE.

## Power states (7.6.5, 7.7)
Self refresh (SRE, PD flag for SR with power down), exit with SRX; tSR, tXSR; only PDE/MRR/CAS/DES/SRX/MPC/RFF/WFF/RDC/MRW during self refresh; MRR/MRW-1/WFF/RFF/RDC/MPC allowed tSRX_MR (2 nCK) after SRX, MRW-2 not.
Power down: PDE then CS may go high after tCSPD, CK valid tCSLCK; PDX by CS pulse (tCSH/tCSL/tCSCAL), tXP; input receivers of CA/CS stay (asynchronous CS). WCK stops after tCSLCK.

## PRAC and RFM (7.8.27)
Per-row activation counters are initialised by the host (MR85 OP[2]=1, only REF/MRR allowed, DRAM sets OP[3] when a full refresh pass completes). When a counter reaches the (adaptive, MR86 OP[3:2]) threshold the DRAM asserts ALERT and sets MR85 OP[5]; the host may issue ACT for tABO_ACT, then RFMab commands (REF with RFM=1, tRFMab = 5 x tRRFab) the number set by MR86 OP[1:0]; the DRAM clears the flag at the end of tABO_Recovery. BAT, tABO_PW and ABO_Delay are TBD in this revision: the model takes a configurable threshold (**defined here**, default 1024) and a pulse width of tABO_ACT + tABO_Recovery.

## ECS (7.8.28), efficiency mode (7.8.29), PPR (7.8.16-17), training (4.2), MBIST (7.8.31), loopback (7.8.32), ZQ (4.2.2), temperature (7.8.12)
Summarised in the model's gap list; modelled: efficiency mode SC selection, sPPR/hPPR guard key and row remap, CS training, CBT, WCK2CK leveling, RDC/WFF/RFF FIFO training, MR4 temperature/refresh multiplier, ZQ latch/reset as timed commands, DVFS/VRCG/VREF/FSP timing.
Not modelled: electrical levels, ODT resistances beyond recording, MBIST execution, loopback, per-pin DFE, pre-emphasis, duty-cycle adjuster internals, ECS error scrubbing (counters only).

## Clock-validity windows and VREF step time (added in the memory-gap work)
* `Options::clock_stop` (off by default, defined here: a bench that moves time without clocking would read as a clock stop; a gap of more than eight clock periods between CK_t rising edges is a stop): the last CK edge before a stop in
  self refresh must lie Max(5 ns, 3 nCK) after the SRE R2 edge (`tSRECK`, Table 303), in power-down Max(5 ns, 4 nCK) after the PDE R2 edge (`tCSLCK`, Table 306 note 1); the SRX R2 edge must follow the restart edge by 2 tCK + tXP
  (`tCKSSR`, Table 303; tXP = Max(7 ns, 4 nCK)); `tCKCSH` (clock valid before CS high at power-down exit) is checked as before. `tWCKSTOP` (Table 262): WCK keeps toggling until Max(2 nCK, 6 ns) after the CAS(WS_OFF) R2 edge: at the first
  CK edge after that window the last WCK edge must lie within a quarter clock of its end (tolerance defined here).
* VREF step time (Tables 338-340, "VREF Step Time Long / Short", Min 250 / 200 ns + 0.5 tCK): consecutive MRW writes of MR12 (VREF(CA)), MR14 (VREF(DQ)) or MR15 (VREF(CS)) are at least that apart, Long after a change of two or more codes,
  Short after a single code (the previous write's step size decides; defined here as the reading of the step time for MRW updates). `tVREF*_Weak` stay analog.

## Training modes, WCK2CK leveling, oscillators, PDX-NT (added in the memory-gap work, `crates/lpddr6/src/train.rs`)
* CS training (4.2.1) and CBT (4.2.3): entry is the MRW to MR16 (OP[6] = CST, OP[5:4] = FSP); DQ[11] (FSP switch + CK sync off), DQ[10] (VREF strobe from DQ[6:0], output-mode switch) and DQ[9] (LFSR / counter reset) are
  sampled by WCK_t rising edges. Reading choices **defined here**: the rising edge samples; the margin of a DQ change to the next sampling edge is the set-up (`tWCK2DQ11H`, `tDStrain`), the margin of the previous sampling edge
  to a DQ change is the hold (`tDQ11HWCK`, `tDHtrain`); DQ[6:0] is compared against the edge that samples the DQ[10] rise; nWCK = tCK / 2; the FSP-OP register set is not switched. Rules (all ps-exact, `lit` mutation hooks):
  `tCBTWCKPRE`, `tWCK2DQ11H`, `tDQ11HWCK`, `tDQ11HCK` (clock stop after DQ[11] high, `Options::clock_stop`), `tDQ11FSP` (first CS after a DQ[11] transition), `tDQ112DQ`, `tDStrain`, `tDHtrain`, `tDQ9PW`, `tRST2CBT`, `tCBTRTW`,
  `tCA2DQ10L`, `tVREFCA(train)` / `tVREFCS(train)` (settle 250 / 200 ns + 0.5 tCK before the first pattern) and `TRAIN(sequence)` (a pattern before a VREF setting; exit MRW before DQ[11] low, detectable in CST only: in CBT every
  CS slot after the sync NOP is a CA pattern). PRBS16 (x^16 + x^14 + x^9 + x^4 + 1, Galois form mask A108h per Figure 23, KAT Table 28: seed 4411h, first word 8300h) is compared per CA lane / phase (Table 27) and the flags are driven
  on DQ[7:0] while DQ[10] is high; CS training samples CS on 32 rising edges (even high, odd low) and reports DQ[7:6] (0 = pass). TBD entries (`tDQ11HCK` of Table 23, `tMRZ`, `tCKSNC`, `tCKSNOFF` of the training tables) are not rules;
  the DQ input-to-output switch margin (`tDHtrain` Max) has no pin-level marker and is not checked.
* WCK2CK leveling (4.2.4, MR16 OP[2]): the WLV pulse follows a WFF by WL and lasts 2 tCK; the last WCK rising edge in the window of the WFF is the sample and all DQ carry it; rules `tWLVWCKON`, `tWLV_Write`, `tWLVWCKOFF`.
* WCK2DQ interval oscillators (7.8.14): `OSC(state)` (start while one runs, stop without start, MPC stop with MR37 / MR40 not zero), the interval timer (MR37 / MR40: 16 n, 2048, 4096, 8192 clocks), the count in MR35/36 / MR38/39,
  and `OSC(lost)` (a PDE while an oscillator runs or sooner than `tOSCPD` after its MPC loses the count; reading it is flagged). `tOSCODQI/O` and `tOSCINT` are TBD.
* PDX-NT (Table 254 note 15, Table 306): with dynamic Write NT-ODT enabled (MR20 OP[5:3] not zero) a CS-high-at-R1-and-R2 frame after a power-down is the exit and the CK sync command; `tXPNT` = Max(10 ns, 4 nCK) from its R2 edge to the
  next command. Without dynamic Write NT-ODT the frame is an ordinary command before CK sync (`CK(sync)`). (The earlier "not applicable" argument is withdrawn: note 15 and 7.7.1 define PDX-NT as the exit of a power-downed device with
  dynamic Write NT-ODT, which a one-rank model can be.)
