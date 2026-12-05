<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ONFI lane: state and RESUME note

## Through the whole bar (SDR data interface, all six timing modes, common and device rules)
Model (`Device` + `Nand`), checker (`Checker`), tables from ONFI 5.2, host with per-gap knobs, 39 rules with negative / at-limit / ps-exact
cases in every applicable mode (`tests/sdr_rules.rs`), four-state / level rules (`tests/sdr_extra.rs`), functional tests, rule catalogue gate,
mutation (144 mutants, 1 explained survivor), SV reference host (`rtl/onfi_ref`) running end to end under Carcilator with `ONLY:<rule>` fault
runs, 20-seed sweep, version history.

## NOT through the bar (resume here)
1. **NV-DDR2 / NV-DDR3** (`ddr.rs`, `checker_ddr.rs`, `host_ddr.rs`, `tests/ddr2_func.rs`, currently `#[ignore]`d):
   * Device layer written (command / address cycles, DQS data in with doubled Set Features bytes, RE_n / DQS data out with tDQSD / tDQSRE and the
     tDQSQ unknown window, release at the end of the burst), checker rules ONFI-D1..D9, V8, V9 written (listed in `NOT_THROUGH_THE_BAR` in
     `tests/sdr_rules.rs`), host `din_burst` / `dout_ddr2`.
   * Update: Set Features in DDR now works (host sent the data WE-latched; it now sends the doubled bytes as a DQS burst) and `ddr2_set_features_doubled_bytes` is un-ignored and passes. Program / read data now round-trips correctly; what remains is the checker: `Tdqsre` (pairing of RE_n edges with DQS edges, first DQS edge appears paired with the second RE_n edge) and `Tdqsd` false reports in `ddr2_status_id_param` / `ddr3_power_up_and_modes` (those 3 tests are `#[ignore]`d with that reason).
   * Older status: status / ID reads work in the modes tried (0, 3, 7, 10); `ddr2_func` still fails: (a) a `Tdqsre` pairing error at high modes (DQS edge
     reported 750 ps after its RE_n edge at mode 10: the FIFO pairing of RE_n edges and DQS edges is off by one when DQS lags by more than one
     half period, check `Checker::ddr_edges` and how the device schedules `push_dqs`), (b) Set Features data in DDR (the doubled bytes) reads back zeros,
     (c) program / read round trip has a spurious first-byte X at mode 0.
   * To do for the bar: fix the above, write `tests/ddr2_rules.rs` (every rule x every mode 0..10 and NV-DDR3 11, 12, with the host knobs: `Host::din_burst`
     already moves exactly one gap per `Knobs` entry), the NV-DDR3 power-up (VccQ 1.2 V: `Cfg::power_up`), CE_n-based timing mode change for NV-DDR3,
     apply 5.2 ECN 002 (tWB of Set Features starts at the P4 DQS falling edge), mutation of the DDR limits (`tools/onfi/mutate.sh` skips them via `LIMIT_SKIP`
     / `ID_RE`), SV reference host for NV-DDR2 (SDR host in `rtl/onfi_ref/onfi_host_ref.sv` is the template; DQS preamble / toggling), run_all configs, sweep.
   * Modes 13..22 have tables but only the training windows for data input (no tDS / tDH): only the command / address and RE_n period rules apply.
2. **NV-DDR** (`nvddr.rs`, `checker_nvddr.rs` are empty stubs): CLK on the WE_n pin, W/R_n on RE_n, CE_n / CLE / ALE sampled on CLK rising edges, tCADf / tCADs,
   DQS data in (tDQSS, tDSS / tDSH, tDQSH / tDQSL), data out with tDQSCK / tAC / tDQSQ / tQH, tWRCK, tCKWR, tDQSHZ. Tables are already generated
   (`nvddr` rows, `NVDDR_TCK_PS`).
3. (done) Parameter page revision bits 12..14 (5.2 ECN 003).
4. `tools/onfi/test.sh` does not run the Carcilator clippy of `crates/onfi-carc` in CI form (run it by hand: it needs the generated Cargo.toml).

## Hazards learnt
* Editing `crates/onfi` while `tools/onfi/run_all.sh` builds makes the shard builds compile half-edited sources (two builds failed that way).
* A foreign module only runs at input changes and `wake` edges: device output timers run up to one wake period late. The SV host samples data
  `tREA + 2 ns` after RE_n falls; device faults use `FAULT_PS = 5000` so they exceed the wake granularity.

## E2E record (Carcilator, `tools/onfi/run_all.sh`)
Six SDR configurations (modes 0..5): 120 PASS runs (20 seeds each, `SEEDS="1 .. 20"`), 31 `ONLY:<rule>` fault runs ok on the main run; faults 2, 11, 20, 22
needed SV host-scenario fixes (shadow with tADL on a data cycle, CE_n fall tCS, no cycle inside tWB, tITC needs a Set Features mode change) and were rerun
(see the final report). The SV host has no NV-DDR2/3 or NV-DDR driver yet.
