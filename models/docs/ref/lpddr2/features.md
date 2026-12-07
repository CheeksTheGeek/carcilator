<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. Data extracted from JEDEC JESD209-2F for internal use; the specification itself is not reproduced. -->

# LPDDR2 features and the rules they imply (JESD209-2F)

Citation form: `JESD209-2F <clause> (Table n)`; printed page numbers are PDF page - 6. Each rule below is one `Rule` of crate `lpddr2` (`rules.rs`).

## Device kinds (S2 / S4 / NVM as configurations)
| | S2 (2n prefetch) | S4 (4n prefetch) | NVM (LPDDR2-N, 4n) |
|---|---|---|---|
| banks | 4 (64Mb-2Gb) / 8 (4Gb+) Table 3 | 4 (64-512Mb) / 8 (1Gb+) Table 3 | 4 or 8 row buffers (MR20) |
| open / close | ACT / PRE, auto-precharge | same | PREACT (RAB) + ACT (RDB), no AP |
| tCCD | 1 | 2 | 2 |
| burst interrupt / BST | any clock | even clocks, BL8/16 only | even clocks, BL8/16 only |
| read-to-PRE | Table 52 | Table 51 | n/a (ACT >= BL/2 after RD) |
| write recovery | tWR before PRE | tWR before PRE | tWRA before ACT |
| ZQ calibration | ignored | yes | yes |
| REFpb | 4 Gb+ (8 banks) | 1 Gb+ (8 banks) | no |
| PASR | MR16 PASR 2 bits | MR16 bank mask + MR17 segment mask | no |
| DPD | yes | yes | no |
| bins | 1066 933 800 667 533 400 333 | same | all ten (466/266/200 NVM only, Table 103 note 5) |

## Rules (name: source)
**Initialization (3.4.1, Table 15, Fig 6)**: `tINIT1` CKE low >= 100 ns after the ramp; `tINIT2` clock stable >= 5 nCK before CKE rises; `tINIT3` >= 200 us of NOPs after CKE high before the MRW Reset;
`tINIT4` >= 1 us of NOPs after the Reset; until Device Auto-Init completes (MR0.DAI) only MRR and power-down are legal (`init_order`); `tCKb` the clock period must be 18..100 ns while an MRR is issued before DAI completes; ZQ init `tZQINIT`; reinit after DPD needs the whole sequence (5.15).
**Bank sequencing (5.1, 5.9, Tables 51/52)**: `tRCD`, `tRPpb`/`tRPab` (all-bank for 8-bank devices is longer), `tRAS` and `tRAS(max)` 70 us, `tRC`, `tRRD`, `tFAW` (8-bank; REFpb counts as an activation), `tCCD`, `tRTP`, `tWR`, `tWTR`, read-to-write `RL + RU(tDQSCKmax) + BL/2 + 1 - WL`, auto precharge starts `BL/2 + max(2, RU(tRTP)) - 2` (S4) / `BL/2 + RU(tRTP) - 1` (S2) after a read and `WL + BL/2 + RU(tWR) + 1` after a write, then tRPpb (`ap_busy`: any command to the bank during auto precharge is illegal).
**NVM sequencing (5.1.2, 5.8)**: `tRP(NVM)` PREACT->ACT 3 nCK, `tRCD(NVM)`, `tRRD(NVM)`, `tRC(NVM)`, `tRAS(NVM)`, `tWRA` (write to ACT of the same RB: `WL + BL/2 + 1 + RU(tWRA)`), read to ACT `BL/2`, writes via the overlay window only.
**Bursts (5.3-5.7, Tables 21/22)**: BL 4/8/16, sequential / interleaved, wrap / no-wrap, `burst_interrupt` (even clocks, S4/NVM BL8/16), `bst_state` (BST only inside a burst, even clocks for S4/NVM, effective BL = 2 x clocks), DM masks write data (Table 67).
**Mode registers (5.12, 5.13)**: `tMRR` = 2, `tMRW` = 5, MRR after RD >= BL/2 and after WR >= WL + 1 + BL/2 + RU(tWTR) (bursts are never truncated by MRR), `mr_state` (SDRAM MRW only with all banks idle), MR4 temperature + update flag, DQ calibration MR32/MR40.
**Refresh (5.10, Tables 53, 101, 102)**: `tRFCab`, `tRFCpb`, REFab needs all banks idle and tRP met; REFpb the round-robin bank idle (`refpb_bank`); `tREFW` (R commands per rolling window, scaled by MR4, R* with self refresh), `tREFBW` (<= 8 REFab per 4 x 8 x tRFCab); at least one refresh between a self refresh exit and re-entry (`sr_reentry_refresh`).
**Self refresh (5.11)**: all banks idle on entry, NOP after entry, `tCKESR`, `tXSR` = tRFCab + 10 ns, 2 clocks of stable clock before exit, PASR bank / segment masks (masked regions are not refreshed: their data becomes X, defined here).
**Power down (5.14, Tables 61/64)**: `tCKE`, `tXP`, NOP after entry (`pd_nop`), entry spacing after RD / WR / MRR / MRW (`pd_entry`), no CKE low during a burst, idle vs active power down state.
**Deep power down (5.15)**: all banks idle, `tDPD` 500 us minimum, contents lost (X), full re-initialization on exit.
**Clock (5.16, 12.1, Table 103)**: `tCK(abs)`, `tCH(abs)`, `tCL(abs)` checked per period; clock stop / frequency change legal only with CKE low (idle) or CS_n high and nothing in flight.
**I/O timing (5.2, 5.4, 5.5, Table 103)**: `tIS`/`tIH` (CA and CS_n, both CK edges), `tISCKE`/`tIHCKE`, `tIPW`, `tDS`/`tDH`, `tDIPW`, `tDQSS`, `tDQSH`/`tDQSL`, `tDSS`/`tDSH`, `tWPRE`/`tWPST`. Output side (tDQSCK, tDQSQ, tQH, tRPRE, tRPST, tLZ/tHZ) is produced by the model: DQ/DQS leave at the CK edge, the shell may delay them.
**ZQ (5.13.4)**: MRW MR10 codes; `tZQINIT`/`tZQCL`/`tZQCS`/`tZQRESET`; nothing else on the bus while calibrating; ignored by S2.
**Data Not Valid (5.4.2)**: NVM option; DM/DNV is bidirectional. The model implements `dnv_supported = false` (MR0.DNVI = 0, DM never driven) and the DNVI = 1 retry encodings as a configurable response (`Options::dnv`), defined here.

## NVM overlay window (4.1-4.7)
Overlay base address MR25-27 (8 KiB aligned), enable/disable MR24, register map Table 23 (query string "PFOW" at 0x00, command code 0x080, command data 0x084, command address 0x088, multi purpose 0x090, execute 0x0C0, suspend 0x0C8, abort 0x0CA, status 0x0CC, program buffer at the vendor offset), command codes Table 35 (0x0020 block erase, 0x0041 single word program, 0x0042 single word overwrite, 0x00E9 buffered program, 0x00EA buffered overwrite, 0x0061 lock, 0x0062 unlock, 0x0063 lock-down, 0x00D0 resume), status register Table 32 (SR.7 DRB ready, SR.6 erase suspended, SR.5 erase error, SR.4 program error, SR.3 VACC error, SR.2 program suspended, SR.1 block locked, SR.9:8 CMSB/OMSB; W1C bits). All blocks are locked after reset (4.7.1).
Defined here (vendor-specific in the specification): overlay revision and size, program buffer offset and size, block size, erase / program durations, program semantics on a non-erased location (bits can only be cleared by Program; Overwrite replaces), array writes outside the overlay window (ignored, informational counter).

## Not simulated
Electrical chapters (6-10, 11 IDD, 12.5/12.6 derating of setup/hold with slew, jitter equations beyond the per-period `tCK(abs)` check), power supply sequencing (tINIT0, tPOFF), VREF levels, ODT (LPDDR2 has none).
