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
   Existing ddr5 / dfi-phy tests still pass (see report). TODO: ddr5 mutation catalogue (tools/ddr5/mutate.py) has not been re-run on the changed bench/device lines; add a directed seamless-write test in crates/ddr5/tests.
* Note for later: `enc_refab(rir, rm)` needs `rm = true` for REFab (CA9 = H); `rm = false` encodes RFMab (the existing `dfi-phy/tests/ddr5_e2e.rs` sends `enc_refab(false, false)` = RFMab).
* Every command, one-cycle ones too, holds the bus two clocks (DFI6-CA-1; `Ddr5Phy` pairs a command with the clock after its chip select).

## Carcilator E2E: not done. A dfi-carc path EXISTS; what is needed

`crates/dfi-phy-carc` (foreign `dfi_phy_carc::DfiPhy`, SV shell `rtl/dfi_ref/dfi_phy_shell.sv`, SV controllers `rtl/dfi_ref/tb_dfi_ddr5.sv`, build `tools/dfi/build.sh`, gate `tools/dfi/run_all.sh`).
Missing: a foreign module wrapping `Ddr5Mc` clocked on the DFI clock. Plan:
1. `crates/ddr5-mc-carc` (Cargo.toml.in like `ddr4-mig-carc`, `Send` foreign module `Ddr5McCore`): ports = the DFI controller side of `dfi_phy_shell.sv` (read its port list; `dfi_phy_carc` Ports struct has the names)
   plus a user side (req_valid/ready/write/bg/ba/row/col/id/wdata[255:0], rsp_valid/id/rdata). Each edge: build a `DfiOut` from the PHY-side input ports, call `step`, drive the `DfiIn` outputs (nonblocking, as `dfi_phy_carc` does for its outputs).
2. `rtl/ddr5_mc/tb_ddr5_mc.sv`: instantiates the controller foreign module and `dfi_phy_shell`, an SV request generator + SV scoreboard (independent of the Rust oracle), `$finish` with a PASS line.
3. `tools/ddr5mc/run_all.sh` (copy `tools/dfi/run_all.sh` structure: clean run with `DFI VIOLATIONS: 0`, `DFI DEVICE VIOLATIONS: 0` and run counts, one run per fault knob by a `+MCFAULT=<n>` plusarg expecting exactly the rule of
   `Fault`/`Lim::rule`, 20-seed sweep with `+SEED=`). Use CARC binary /mnt/bulk/carc-target/models-bin-e97c/release/carcilator, CARC_SRC=/mnt/bulk/carc-scratch-models/carc-e97c, `--no-self-profile`.

## Remaining (resume here)

* The Carcilator E2E above (item 5 of the LANE-RULES bar), plus the SV reference controller bar item (rtl/ddr5mc_ref*), seed sweep under Carcilator.
* Mutation of `crates/ddr5-mc/src/ctrl.rs` + `params.rs` (tools/mutate/mutate.py, <= 8 workers, delete `/mnt/bulk/carc-target/ddr5mc-mut*` after each round) and the report `docs/ref/ddr5mc/mutation-report.md`.
* Rule IDs/clause citations per scheduler constraint (docs table), version history, a design note `docs/design/ddr5-mc.md`.
* Not implemented: auto-precharge (RDA/WRA), BL32/BC8/partial writes, write CRC, 2N mode, power down / self refresh, MRR data return (`Ddr5Phy` does not return MRR data), multi-rank, a registered
  AXI4 front end (the native `submit/pop_response` interface is the front end; an AXI adapter can follow `ddr4-mig/src/axi.rs`), LPDDR4/LPDDR5 controllers.
* Cleanup: delete `/mnt/bulk/carc-target/ddr5mc*` and `/mnt/bulk/carc-scratch-models/ddr5mc` when finished.
