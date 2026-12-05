<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ONFI lane: state and RESUME note

## Through the bar
* **SDR** (all six timing modes, common and device rules): model, checker, host with per-gap knobs, 39 rules with negative / at-limit / ps-exact
  cases (`tests/sdr_rules.rs`), four-state / level rules (`tests/sdr_extra.rs`), functional tests, rule catalogue gate, mutation, SV reference
  host (`rtl/onfi_ref`) end to end under Carcilator with `ONLY:<rule>` fault runs, 20-seed sweep, version history.
* **NV-DDR2 / NV-DDR3** (`ddr.rs`, `checker_ddr.rs`, `host_ddr.rs`): functional tests (`tests/ddr2_func.rs`, 4 tests, none ignored), rule tests
  ONFI-D1..D9, V8, V9 and the RE_n pulse rules in NV-DDR2 modes 0..10 and NV-DDR3 modes 11..22, limit-1 / limit / limit+1 ps (`tests/ddr2_rules.rs`).
* **NV-DDR** (`nvddr.rs`, `checker_nvddr.rs`, `host_nvddr.rs`): device, 16 new rules (ONFI-N1..N12, V10..V13), CLK-generating host, functional
  tests in modes 0..5 (`tests/nvddr_func.rs`), rule tests in modes 0..5 (`tests/nvddr_rules.rs`).

## NOT through the bar (resume here)
1. **SV host NV-DDR driver (task step 5, NV-DDR only)**: `rtl/onfi_ref/onfi_host_ref.sv` now drives SDR, NV-DDR2 (`-G IFACE=2`) and NV-DDR3
   (`-G IFACE=3`, VccQ 1.2 V power-up); `tools/onfi/run_all.sh` has `ddr2_m0..10`, `ddr3_m0 / m11 / m12` configurations with PASS runs and
   `ONLY:<rule>` fault runs (host faults 30..37 = ONFI-D2..D9, device faults tdqsd / tdqsre). Not done: an NV-DDR (CLK, W/R_n) driver in the SV host
   (needs a CLK generator, CLE / ALE / W/R_n sampled on CLK edges, DQS bursts: the Rust host `host_nvddr.rs` is the template), NV-DDR3 modes 1..10
   and 13..22 end to end, an ONFI-D1 (tDSC) host fault, device faults for ONFI-V10..V13 in the SV runs (`fault_of` knows them already).
2. NV-DDR rules whose rule test is not ps-exact or not present (see `tests/nvddr_rules.rs`): tCAD(f) in modes 0, 1, 3, 5 (no clock period inside the
   mode's window puts the 25 ns limit on a whole number of cycles), tRHW in mode 0 (tCKWR governs), tWW / tITC / tRR / tCCS / tCS3 in NV-DDR (the
   same code as in SDR, anchored on asynchronous events: not landed on a clock edge). tCKWR is judged in whole clocks.
3. NV-DDR3 modes 13..22 have tables but only the training windows for data input (no tDS / tDH): the rule tests run them for the rules that apply (period, pulse, preamble, RE_n rules), not for DQ setup / hold.
3b. Max sides of the NV-DDR3 mode 20..22 pulse limits (tDQSH / tDQSL (abs), tRP / tREH (abs) with training: 0.545) are not checked (mutation survivors in `mutation-report.md`).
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

## E2E record (Carcilator, `tools/onfi/run_all.sh`, final SV host)
* SDR (`sdr_m0..5`, one pass after the DDR changes of the SV host): 41 runs ok (6 PASS + 35 `ONLY:<rule>` fault runs), 0 FAIL.
* NV-DDR2 `ddr2_m0..m10` and NV-DDR3 `ddr3_m0 / m11 / m12`: 280 PASS runs (14 configurations x 20 seeds, `SEEDS="1 .. 20"`), 0 FAIL on the final SV host;
  15 `ONLY:<rule>` fault runs ok: ONFI-D2, D3, D4, D5, D6, D7, D8, D9, V8, V9 on `ddr2_m3`, D2 / V8 on `ddr2_m0`, D4 on `ddr2_m5`, D6 / V9 on `ddr3_m0`.
  The sweep ran as separate shards (shard logs under `/mnt/bulk/carc-scratch-models/flash-onfi/{s1..s8,t11,t12,u8,v}`), not as the single pass the
  task asked for. Earlier shard runs on SV hosts that still had the capture / DQS-idle bugs (fixed in the final host) were discarded and rerun.
* Not run end to end: NV-DDR (no SV driver), NV-DDR3 modes 1..10 / 13..22, ONFI-D1, V10..V13 fault runs.
