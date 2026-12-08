<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# DDR5 memory controller core (lane ddr5mc): state and resume note

Crate `crates/ddr5-mc` (controller on `crates/dfi-phy`'s `Ddr5Phy`, DFI 6.0.1 ratio 1:2, 1N, one rank). Part of memshell step 5 (docs/ref/memshell/wip/STATE.md); this lane did DDR5 only.

## Done (this lane)

* `src/params.rs`: every limit in nCK from `ddr5::Timings` (same tables as the device checker), MR0/6/8/13 codes, tRTW = (RL-WL)+8+2+tWPRE.
* `src/ctrl.rs` `Ddr5Mc::step(&DfiOut) -> DfiIn` (one DFI clock = two memory clocks):
  per-bank FIFO request queues (same bank = in order, so no RAW hazard), earliest-legal-clock functions `e_act/e_col/e_pre/e_refab/e_refsb` over a SHADOW of the
  bank/bank-group/refresh state (never reads the device), pick = refresh/RFM draining first, then column commands (same direction, different bank group, oldest first), ACT
  (different BG first), PRE; ACT/RD/WR/PRE/PREab/PREsb/REFab/REFsb/RFMab/RFMsb/MRW/MRR/MPC; refresh manager (tREFI tick, postponement `max_postpone`, REFab or REFsb round-robin
  in FGR mode with MR4 OP4; tREFI2/banks-per-group per REFsb); refresh management 4.41 (RAA per bank, RFM at RAAIMT, ACT blocked at RAAMMT; thresholds = the device defaults
  MR58 0x69 / MR59 0, "defined here": a real controller reads them by MRR); init over the DFI after `dfi_init_complete` (MR0, MR6, MR8, MR13, MR4, ZQ start/latch, DLL reset, MRR MR8, waits
  from the tables); write path (`dfi_wrdata_en` at CMD2 + tphy_wrlat for 8 data clocks, data from the request), read path (`dfi_rddata_en` at CMD2 + trddata_en, words collected in order into
  `Response`); PHY initiated update (`dfi_phyupd_ack` once every scheduled data enable has gone out, never later than tphyupd_resp); native user interface `submit(Request)`/`pop_response()` + `AddrMap`.
* `src/fault.rs`: knobs `Fault::Short(Lim)` (one nCK short), `BgConfuse(Lim)` (same-BG limit replaced by the different-BG one), `RefSkip{after}`, `RefBurst{at,extra}`.
* Tests (`cargo test --release -p ddr5-mc`, 15 tests): `tests/traffic.rs` (init, 20 seeds x 4000 random ops REFab, 20 seeds REFsb, row-thrash RFM both modes, no-RFM knob = RAAMMT only, x4/x16/other grades 20k ops,
  PHY update) and `tests/faults.rs`.
  Results: clean = 0 device + 0 DFI violations, 41937 reads data-checked over 20 AllBank seeds (55 REFab), 668 REFsb over 20 SameBank seeds; 15 `Short` faults, 4 `BgConfuse`, `RefSkip`, `RefBurst`,
  `Short(Tfaw)` (x16 only), each reported by exactly its own rule and no DFI rule.
* Not separable by construction (tests pin this down): tPPD = 2 nCK = the bus time of one command; tRC = tRAS + tRP (asserted); tCCD_S = 8 = BL16/2 (a one-clock-short tCCD_S overlaps two bursts: device
  X(write data)+tDQSS and DFI data rules fire too); tFAW = 4 x tRRD_S on 1K-page parts (use x16); tRAS(max) (a row held open 5 x tREFI1 needs refresh to be off too); tRFC/tRFM are one knob each.

## Model fixes made on the way (the checks exposed them; not papered over in the controller)

1. `ddr5::bench::Bench::drive_write` (also used by `Ddr5Phy`) drove a full preamble and postamble around every burst, so two writes at tCCD = BL/2 produced X on DQ and a late first DQS edge.
   Now implements the write interamble of JESD79-5 4.5.2 (seamless at tCCD min; overlapping static postamble/preamble levels give way to the toggles). Bursts closer than tCCD behave as before.
2. `ddr5::device` write-preamble pattern check: bits of the pattern that overlap the previous write burst's toggling are not checked (4.5.2 "toggles take precedence"); writes at tCCD+1 were flagged tWPRE.
3. `dfi_phy::ddr5::Ddr5Phy::link()`: `tphyupd_resp` = (max(WL,RL)+8)/2+8 DFI clocks (defined here) instead of the typical 16, which is shorter than one read command-to-enable latency, so no controller could ack
   an update on a busy bus without DFI6-UPD-6.
   Existing ddr5 / dfi-phy tests still pass (see report). Mutation re-run and the directed seamless-write test (crates/ddr5/tests/interamble.rs) are done in lane ddr5mc2 (see below).
* Note for later: `enc_refab(rir, rm)` needs `rm = true` for REFab (CA9 = H); `rm = false` encodes RFMab (the existing `dfi-phy/tests/ddr5_e2e.rs` sends `enc_refab(false, false)` = RFMab).
* Every command, one-cycle ones too, holds the bus two clocks (DFI6-CA-1; `Ddr5Phy` pairs a command with the clock after its chip select).

## Done in lane ddr5mc2 (2026-12-07)

* Carcilator E2E: `crates/ddr5-mc-carc` (foreign module `ddr5_mc_carc::Ddr5McCore`, `Cargo.toml.in`; the controller's view of the registered wire: `tphy_rdlat + 1`, `tphyupd_resp - 2`),
  `rtl/ddr5_mc/ddr5_mc_core.sv` (ports = the controller side of `rtl/dfi_ref/dfi_phy.sv` plus a pulse request port), `rtl/ddr5_mc/tb_ddr5_mc.sv` (own xorshift generator and an independent scoreboard:
  last data per address, ids exactly once, direction, read data, liveness), `tools/ddr5mc/{build.sh,run_all.sh}`.
  `tools/ddr5mc/run_all.sh <scratch dir>` (builds six models, ~25 min): 6 clean runs (x8 4800B REFab and REFsb, x16 5600B, x4 3200A, x8 6400C, x16 4800B), 6 x 20 seeds, 22 fault knobs each caught by exactly its own
  rule (15 `Short`, `Short(Tfaw)` on x16, 4 `BgConfuse`, `RefSkip`, `RefBurst`; the first occurrence of a plusarg wins, so a knob's own `+NOPS` goes first), `Short(TccdS)` pinned as the data-overlap cascade,
  two no-fault controls. Plusargs: `+SEED +NOPS +WRPCT +ROWS +COLS +ONLYBG +GAP +PHYUPD +MAXCLK +MCFAULT=short:<lim>|bg:<lim>|refskip:<n>|refburst:<at>:<extra>`.
* Model bugs found and fixed: controller and device checker related column commands only to the previous one (per-bank-group history now in both); a row past the open-time limit kept taking hits.
* `crates/dfi-phy/tests/ddr5_e2e.rs` sent `enc_refab(false, false)` = RFMab (a device without MR58 OP[0] treats it as REF, so the test passed): now `enc_refab(false, true)`, asserted by `decode_first`.
* Mutation: `docs/ref/ddr5mc/mutation-report.md` (318 mutants: 256 killed, 15 CFAIL, 47 survivors with arguments, zero unexplained). ddr5 bench/device lines: same report, last section.

## Remaining (resume here)

* ddr5 mutation on the previous lane's interamble lines: 25 survivors (23 in `bench.rs` `drive_write` tail bookkeeping, 2 in the device overlap check) are argued, not proven. Needs a waveform-level oracle
  for DQS/DQ between bursts, or a decision that they are equivalent (the device has no rule on DQS between bursts). Command: `/mnt/bulk/carc-scratch-models/ddr5mc2/mut_ddr5.sh` shape, see the report.
* E9 of the mutation report (scheduling preferences) is argued, not killed.
* The SV reference *controller* (rtl/ddr5mc_ref*, an independent SV scheduler) is not written: the E2E bench has an independent SV generator/scoreboard but the controller under test is the Rust model.
* Rule IDs/clause citations per scheduler constraint (docs table), version history, a design note `docs/design/ddr5-mc.md`.
* Not implemented: auto-precharge (RDA/WRA), BL32/BC8/partial writes, write CRC, 2N mode, power down / self refresh, MRR data return (`Ddr5Phy` does not return MRR data), multi-rank, a registered AXI4 front end
  (the native `submit/pop_response` interface is the front end; see `ddr4-mig/src/axi.rs`), LPDDR4/LPDDR5 controllers.
* Cleanup done: `/mnt/bulk/carc-target/ddr5mc2*` deleted; `/mnt/bulk/carc-scratch-models/ddr5mc2` holds only logs (delete when no longer needed).
