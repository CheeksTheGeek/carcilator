<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ONFI lane: state and RESUME note

## Through the bar
* **SDR** (all six timing modes, common and device rules): model, checker, host with per-gap knobs, 39 rules with negative / at-limit / ps-exact
  cases (`tests/sdr_rules.rs`), four-state / level rules (`tests/sdr_extra.rs`), functional tests, rule catalogue gate, mutation, SV reference
  host (`rtl/onfi_ref`) end to end under Carcilator with `ONLY:<rule>` fault runs, 20-seed sweep, version history.
* **Rust-only closing work (this lane, 2026-12)**: maximum side of tDQSH / tDQSL (abs) and tRP / tREH (abs) with training in NV-DDR3 modes 20..22 (checker_ddr.rs
  `chk_max`, `Host::nv_clk_max` knob in host_ddr.rs, `ddr3_pulse_maximum_ps_exact`); mutation 242 killed / 62 NA / 8 survived (all 8 equivalent, `mutation-report.md`); NV-DDR latency rules ps-exact; DDR2/3 history 3.2..5.0.
* **NV-DDR2 / NV-DDR3** (`ddr.rs`, `checker_ddr.rs`, `host_ddr.rs`): functional tests (`tests/ddr2_func.rs`, 4 tests, none ignored), rule tests
  ONFI-D1..D9, V8, V9 and the RE_n pulse rules in NV-DDR2 modes 0..10 and NV-DDR3 modes 11..22, limit-1 / limit / limit+1 ps (`tests/ddr2_rules.rs`).
* **NV-DDR** (`nvddr.rs`, `checker_nvddr.rs`, `host_nvddr.rs`): device, 16 new rules (ONFI-N1..N12, V10..V13), CLK-generating host, functional
  tests in modes 0..5 (`tests/nvddr_func.rs`), rule tests in modes 0..5 (`tests/nvddr_rules.rs`).

## SV host and E2E (this lane, 2026-12-05): DONE, see README "SV reference host and end-to-end runs"
`rtl/onfi_ref/onfi_host_ref.sv` drives SDR, NV-DDR (`IFACE=1`, free-running CLK, W/R_n), NV-DDR2 and NV-DDR3 modes 0..22; `tools/onfi/run_all.sh` has
configurations for every mode and `ONLY:<rule>` runs for ONFI-N1..N12, V10..V13, D1..D9, V8, V9. Final pass: 8 shards (`SHARD_K / SHARD_N`, own OUT_ROOT each,
`/mnt/bulk/carc-scratch-models/flash-onfi/out-final-s0..7`, driver `final-shards.sh`), 20 seeds per PASS configuration. Counts (tree f3e4cac7): 47 configurations, 1011 runs executed
(shards 109 / 129 / 148 / 129 / 129 / 129 / 129 / 109), 1011 ok, 0 FAIL, 940 PASS (47 x 20 seeds) + 71 `ONLY:<rule>` runs; test.sh / cargo test -p onfi (36 tests) / clippy clean. `crates/onfi` is unchanged in this lane (no mutation rerun needed); `crates/onfi-carc` passes
`HOST_PERIOD_PS` to the target too.
Known and kept: ONFI-N11 in NV-DDR modes 0..2 also reports ONFI-V10 (target loses the last DQS edge when W/R_n rises before the last CLK fall; the model reacts to the
physical W/R_n edge, a documented shadow in `nvddr_tckwr_clock_count`): the E2E run uses modes 3..5. Fault runs for NV-DDR3 modes 20..22 are not made (see README).

## 2026-12-07 (lane flash3): ZQ calibration, ODT Configure, training commands
The stopped lane a70688f05 left these as uncommitted edits; judged coherent and finished here (kept, not dropped): ZQ Calibration F9h / D9h (LUN address cycle starts
the busy; ONFI-V14 tZQCL / tZQCS max, device fault `tzq`), ODT Configure E2h (ONFI-O1 NV-DDR, O2 reserved Rtt, O3 tODT 40 ns SDR; matrix stored, retained across
resets), power-on defaults of FA 20h / 22h / 23h, Read DQ Training 62h, Write DQ Training Tx 63h / 64h, DCC training 18h; tests `crates/onfi/tests/zq_odt.rs`,
`training.rs`; SV host `zq_odt_features` / `training` + run_all fault runs (O3 sdr_m3 / m5, O2 sdr_m3 / ddr2_m3 / ddr3_m5, O1 nv_m3 / nv_m0, V14 five modes).
Fixes in this lane: SV `+FAULT=2` (ONFI-S6) also tripped ONFI-O3 right after an ODT Rtt2 cycle (a tWH-short gap is shorter than tODT: the fault now skips that cycle);
the committed SV fault 54 (ONFI-D10) was a no-op in every NV-DDR3 mode 13..22 because `w10` was never assigned (now tDS+tDH 266 ps / 0.48 UI rounded up): 7 configs
reported "want only ONFI-D10, saw []". `tools/onfi/mutate.sh` gained `LIMIT_ONLY` and the `zq_odt training` binaries; targeted mutation 13 mutants: 10 killed, 3 NA, 0 survived.
Not done: the 312-mutant full mutation was not rerun; 20-seed sweep of the new fault configs not run (run_all once, sharded 4 ways).
Still open from the list below: items 3 (modes 13..22 have no tDS / tDH; ONFI-D10 judges the DQ window instead, committed before this lane) and 5 unchanged.

## NOT through the bar (resume here)
1. (done, see above)
2. NV-DDR ps-exact coverage (`tests/nvddr_rules.rs`, `README.md` section "NV-DDR latency rules"): tWW, tITC, tRR, tCCS, tCS3 are now ps-exact in all six
   modes; tCAD(f) modes 0, 1, 3, 5, tCAD(s) mode 0 and tRHW mode 0 are provably not landable (cited arithmetic in the README), tCKWR is judged in whole clocks.
3. NV-DDR3 modes 13..22 have tables but only the training windows for data input (no tDS / tDH): the rule tests run them for the rules that apply (period, pulse, preamble, RE_n rules), not for DQ setup / hold.
4. Version history: `history-ddr.md` now covers NV-DDR2/3 in every revision 3.2 .. 5.2 (caption-delimited reader in `tools/onfi/history.py`, heading-derived modes, `ALIAS` / `MERGE` for renamed rows, mode -1 constants fallback; 0 cells printed twice with different values in 3.2..5.0; 5.1 / 5.2 keep the anchored reader; the two agree except 21 tDIVW / tDIPW cells split by a caption).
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
* (Superseded by the 2026-12-05 pass in the README: NV-DDR, NV-DDR3 modes 1..10 / 13..22, ONFI-D1 and V10..V13 are now run end to end.)

## For the SV / E2E agent (what the Rust changes mean for rtl/onfi_ref)
* ONFI-D2 / ONFI-D3 (tDQSH / tDQSL abs) and ONFI-S10 / ONFI-S11-style RE_n pulse rules in NV-DDR3 modes 20..22 now also reject pulses LONGER than 0.545 of the
  average period (0.455 .. 0.545). An SV host in modes 20..22 must toggle DQS / RE_n with 50 % duty (it does if it uses a half-period); the RE_n read preamble (first low
  pulse) is excluded from the maximum.
* NV-DDR host (`host_nvddr.rs`) changes a Carcilator-side NV-DDR driver would mirror: a data-input burst after a deselect lowers CE_n tCS3 (> 1 us deselect) / tCS before its first
  CLK edge; a read data output may start before R/B_n rises (W/R_n falls tWRCK before the data edge, which is >= tRR after R/B_n rises).
* (The SV host now drives NV-DDR, see the README; the notes above on what the Rust changes mean for `rtl/onfi_ref` are applied there.)
