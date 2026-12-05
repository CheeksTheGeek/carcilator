<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ONFI lane: state and RESUME note

## Through the bar
* **SDR** (all six timing modes, common and device rules): model, checker, host with per-gap knobs, 39 rules with negative / at-limit / ps-exact
  cases (`tests/sdr_rules.rs`), four-state / level rules (`tests/sdr_extra.rs`), functional tests, rule catalogue gate, mutation, SV reference
  host (`rtl/onfi_ref`) end to end under Carcilator with `ONLY:<rule>` fault runs, 20-seed sweep, version history.
* **NV-DDR2 / NV-DDR3** (`ddr.rs`, `checker_ddr.rs`, `host_ddr.rs`): functional tests (`tests/ddr2_func.rs`, 4 tests, none ignored), rule tests
  ONFI-D1..D9, V8, V9 in NV-DDR2 modes 0..10 and NV-DDR3 modes 11, 12, limit-1 / limit / limit+1 ps (`tests/ddr2_rules.rs`).
* **NV-DDR** (`nvddr.rs`, `checker_nvddr.rs`, `host_nvddr.rs`): device, 16 new rules (ONFI-N1..N12, V10..V13), CLK-generating host, functional
  tests in modes 0..5 (`tests/nvddr_func.rs`), rule tests in modes 0..5 (`tests/nvddr_rules.rs`).

## NOT through the bar (resume here)
1. **SV host DDR driver (task step 5)**: `rtl/onfi_ref/onfi_host_ref.sv` only drives SDR; `tb_onfi.sv` ties `dqs` to 1 and `h_dqs_oe` to 0, and
   `tools/onfi/run_all.sh` has SDR configurations only. To do: DQS pin on the testbench bus (host drive / target drive resolve), NV-DDR2/3 command /
   address latch on WE_n with DQS idle high, data input bursts on DQS (tWPRE / tWPST / tDQSS ...), data output with RE_n toggling and DQS capture;
   NV-DDR with a CLK generator and CLE/ALE/W/R_n sampling; constants typed in independently of the Rust tables; `run_all.sh` configurations
   `nvddr_m0..5`, `ddr2_m0..10`, `ddr3_m0 / m11 / m12` (+ `-G` parameters for the interface), 20 seeds each, and `ONLY:<rule>` fault runs for the
   DDR rules (host faults via `+FAULT=n`, device faults via `+ONFI_DEV_FAULT=` : tdqsd, tdqsre, tdqsck, tdqsq, tqh, tdqshz are in `DevFault` but not
   yet mapped in `crates/onfi-carc/src/nand.rs::fault_of`).
2. NV-DDR rules whose rule test is not ps-exact or not present (see `tests/nvddr_rules.rs`): tCAD(f) in modes 0, 1, 3, 5 (no clock period inside the
   mode's window puts the 25 ns limit on a whole number of cycles), tRHW in mode 0 (tCKWR governs), tWW / tITC / tRR / tCCS / tCS3 in NV-DDR (the
   same code as in SDR, anchored on asynchronous events: not landed on a clock edge). tCKWR is judged in whole clocks.
3. NV-DDR3 modes 13..22 have tables but only the training windows for data input (no tDS / tDH): only the command / address and RE_n period rules apply.
   Not exercised by the rule tests (modes 11, 12 are).
4. Version history of NV-DDR2/3 tables: only 5.1 and 5.2 could be parsed with the gen_tables anchors (`docs/ref/onfi/history-ddr.md` lists the
   unreadable revisions); NV-DDR history covers 3.2 .. 5.2.
5. `tools/onfi/test.sh` does not run the Carcilator clippy of `crates/onfi-carc` in CI form (run it by hand: it needs the generated Cargo.toml).

## Hazards learnt
* Editing `crates/onfi` while `tools/onfi/run_all.sh` builds makes the shard builds compile half-edited sources.
* A foreign module only runs at input changes and `wake` edges: device output timers run up to one wake period late. The SV host samples data
  `tREA + 2 ns` after RE_n falls; device faults use `FAULT_PS = 5000` so they exceed the wake granularity.
* NV-DDR host: a clock edge must be queued before the simulation time passes it (`Host::finish` / `sadv` / `settle` generate the clock first);
  an event queued in the past is clamped to `now` and shows up as 0 ps clock pulses.
* The DDR2 checker's burst-end timeout must outlast tRC + tDQSRE(max) and the tDQSRE deadline must let an edge that arrives AT the limit be judged
  by the arrival check (both were the cause of the first-DQS-edge "750 ps after the second RE_n edge" false reports: the timeout ended the burst
  during the 18 ns preamble).
* `mutate.sh` run twice at once writes one results file twice: check `ps` for an orphaned `nohup` instance before starting another.
