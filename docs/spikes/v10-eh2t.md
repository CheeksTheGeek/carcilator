# v10-eh2t: VeeR-EH2 under the exact tier model: the whole 10 % that the tiers leave on the table is a region miss (19 variables), not codegen; three levers tried are negative

Lane v10-eh2t (2026-11-18), branch `lane/v10-eh2t` from b230a282. Opt-in code only (`CARC_TIER_FLOW`, `CARC_TIER_CLUSTER`, diagnostics under `CARC_TIER_STATS`), default output unchanged.
Fixture `tools/bench/rtlmeter_carc.py VeeR-EH2:default` (`ONLY_TESTS=dhry_mt,dhry`, `NATIVE_ONLY=1 RTLMETER_COMPAT=0`, `tb_top.sv` -> `tools/bench/v9/EH2_tb_top.sv`, self-profile trained on `hello`).
Scratch `/mnt/ssd/carc-lanes/v10-eh2t` (models, perf data, scripts: `bld.sh`, `cmp.sh`, `sum.py`, `cat3.py`, `fns.py`). All timing: CPU 15 (31 idle), `perf stat`, 4 interleaved runs, min, `+iterations=1500`
(tight: run-to-run spread under 1 %; BETWEEN sessions the machine moved by up to 5 %, so every ratio below comes from one session).

## 1. The four variants and Verilator (item 1)

Variants of one binary: `def` (LRM default), `two` (`RTLMETER_COMPAT=two-state`), `twin` (`CARC_TIERS=1 CARC_TIER_HOT=twin`, region = the `hello` recording `CARC_XRES_SAVE` of the `def` build, 9 760 of 31 177 variables),
`fine` (twin + `CARC_FINE=2`). The last row is the reference this lane found: `twind` = twin with the region recorded from a `dhry` training run (9 779 variables).
stdout is byte-identical to Verilator's (md5 of the lines without the harness timestamps; `TEST_PASSED`) in every variant and both tests.

| dhry_mt | cycles G | ratio | instr G | branch-miss G | ic_fill_miss G | L1d load miss G | G->S / deopts |
|---|---:|---:|---:|---:|---:|---:|---|
| Verilator | 31.237 | 1.000 | 77.10 | 0.032 | 1.24 | 0.130 | |
| def (LRM) | 36.086 | 1.155 | 91.60 | 0.078 | 2.44 | 0.667 | |
| two-state | 23.646 | 0.757 | 70.23 | 0.035 | 0.21 | 0.377 | |
| twin | 36.104 | 1.156 | 88.66 | 0.097 | 2.41 | 0.575 | **1 895 / 1 895** (300 it.) |
| fine (`CARC_FINE=2`) | 35.867 | 1.148 | 88.18 | 0.097 | 2.31 | 0.580 | 1 895 / 1 895 |
| **twind (dhry region)** | **32.696** | **1.047** | 85.32 | 0.085 | 1.94 | 0.521 | **24 / 24** |

| dhry | cycles G | ratio | instr G | branch-miss G | ic_fill_miss G | L1d load miss G | G->S / deopts |
|---|---:|---:|---:|---:|---:|---:|---|
| Verilator | 26.460 | 1.000 | 65.63 | 0.024 | 1.08 | 0.107 | |
| def | 25.344 | 0.958 | 65.24 | 0.072 | 1.19 | 0.523 | |
| two-state | 17.238 | 0.651 | 50.97 | 0.030 | 0.11 | 0.299 | |
| twin | 25.884 | 0.978 | 62.92 | 0.088 | 1.35 | 0.456 | 1 865 / 1 864 |
| fine | 25.601 | 0.968 | 62.53 | 0.087 | 1.31 | 0.462 | 1 865 / 1 864 |
| twind | 23.114 | 0.874 | 59.66 | 0.079 | 0.75 | 0.404 | 22 / 21 |

(dhry_mt also measured in two further sessions: def 1.145-1.237, twin 1.136-1.160, twind 1.022-1.098; the ordering never changed.)
Build (self-profile line): def 116 + 113 s, two-state 49 + 55 s, twin 161 + 169 s (+41 %).

Findings:
* The single-hart `dhry` is already under Verilator in every four-state variant; `dhry_mt` is the problem and it is a FOOTPRINT problem: `ic_fill_miss` doubles from dhry to dhry_mt (1.19 -> 2.44 G) while the instruction count only grows 1.4x; two harts run both copies of the pipeline every cycle.
* **The tiers as built gain almost nothing on EH2 (twin 36.10 vs def 36.09 G cycles; instructions -3 %)** because tier S is left 1 895 times per 300 iterations (6.3 per Dhrystone loop) and 37 % of the run time (`tsc`: 2.47 G of 6.6 G) is spent in tier G.
* **With the region recorded on `dhry` the same binary runs 9.4 % (dhry_mt) / 10.7 % (dhry) faster than with the `hello` region: 1.156 -> 1.047 and 0.978 -> 0.874.** Deopts 1 895 -> 24, tier S 99 % of the evaluations, `ic_fill_miss` -19 % / -44 %.

## 2. Why: what the recording misses (item 2)

`CARC_TIER_STATS=1` (the top deopt bits): `rvtop.veer.lsu.dccm_ctl.GenL2U_0.dccm_data_lo_dc3ff.dout` 1 875 of 1 895; the rest are 8 ICache `BYPASS[*].rd_data_hold_ff.dout` flops. The diff of the two recordings
(`sort | diff` of `eh2.xres` and `eh2d.xres`) is **19 variables** (the dccm load-data chain: `dccm_data_lo_dc3ff.dout`, `dccm_data_lo_dc3`, `lsu_dccm_data_dc3`, `lsu_ld_datafn_dc3`, `lsu_ecc_decode_lo.{din_plus_parity,error_mask,ecc_check,..}`,
`dccm_dout_dc3`, `lsu_rdata_dc3`, ...). The mechanism: the D input of `dccm_data_lo_dc3ff` (`.din`, the DCCM RAM read data) is X in every sample of every training run (flags 7: the RAM array is never written
at the addresses read, and `hello` never loads), but the register's own `dout` is only loaded when its enable `dccm_data_lo_dc3_clken` fires, which `hello` never does, so it is recorded KNOWN. The first Dhrystone load puts X into it and into the 18 combinational variables behind it,
which stay X for about 17 clock cycles until the next load (34 static evaluations in tier G per deopt, independent of the re-entry back-off: `CARC_TIER_EVERY=1,2,4,16` give identical evaluation counts).
Per static evaluation tier G is 31 % slower than tier S (`tsc` 38.5 k against 29.4 k), so the excursions cost 0.37 x 0.31 = 11 % of the run time, which is what the `twind` build recovers.
This is the BlackParrot `fwd_mux_oh` miss of v10-tiers again, at 6 deopts per loop instead of 75 per run; nothing in the gate/bundle of tier S is wrong, the region is just a predictor.

### Class profile of tier S against two-state (perf `cycles:u`, 600 iterations, `CARC_DEBUG_LINES=1` builds of `twind` and `two`, line+column attribution)

Samples: twind 19 717, two-state 14 269 (+5 448 = the 38 % gap). By construct (all functions together):

| construct | twind | two-state | delta |
|---|---:|---:|---:|
| value-plane snapshot/compare (`track::`, `rb`/`rm`) | 7 806 | 6 295 | +1 511 |
| dirty marks (`dm`/`cm`, flags) | 2 337 | 929 | +1 408 |
| plain statements | 6 846 | 5 818 | +1 028 |
| prologue/spill (line 0) | 1 088 | 732 | +356 |
| plane ops, x-plane compare, guards, xbp | 686 | 0 | +686 |
| tier dispatch (`if s.tdeopt { dcN } else { dcN_t }`) | 204 | 0 | +204 |
| walk | 291 | 140 | +151 |

By function kind: comb (`dw` + `dcN_t` + units) 16 062 vs 12 643 (+3 419, +27 %); clocked (`crun_t` + `cra_t`) 3 103 vs 1 182 (+1 921, 2.6x; instruction samples 2 055 vs 794); the rest equal.
Only 101 of EH2's 2 357 clusters are hot twins (908 plane units): the hot part is NOT what costs here (v10-comb's Vortex finding does not carry over). The comb cold twins are two-state-sized per cluster (`dc614_t` is the same snapshot / unit calls / compare / marks as the two-state cluster);
the excess is mostly the CLUSTER COUNT (2 287 cold twins at the LRM default of 12 steps against 1 405 clusters of 32 steps in the two-state build), and the clocked arms (936 `cra*_t` functions, 2.6x the instructions of the two-state arms for the same triggers).

## 3. Levers tried (all negative; hand-back after three)

1. **Static widening of the region by data flow (`CARC_TIER_FLOW=full|seq|seqcomb`, opt-in, `tiers::note_flow` records every four-state unit's reads/writes).** The idea: a cold variable that a unit writes from a hot one can hold X whatever the training run saw.
   Variables made hot (EH2, `eh2.xres`): `full` (any unit) **21 376 of the 21 395 cold variables** (the design goes tier G); `seq` (clocked units only, to a fixpoint) +1 893 (371 hot twins, 3 179 plane units against 101 / 908), which still does not cover the
   combinational cone behind the register that is the miss; `seqcomb` (seeds = cold variables written by a clocked unit from a hot one, 1 894 of them, closed over combinational units only) **+11 834**. The truth is 19 variables: nothing static can tell
   which of 1 894 latent X-loading registers will fire in a given program, so every closure that covers the real one covers the design. Not usable; kept as the tool that measures it.
2. **`CARC_CLUSTER=32` / `24` for the whole design** (clusters 1 010, tier S never entered: see 4): in tier G the instructions are 103 G (vs 91.6 G), cycles 1.19x / 1.30x. The 12-step default is right for tier G.
3. **Merging neighbouring cold clusters (`CARC_TIER_CLUSTER=<cap>`, opt-in; `tiers::merge_cold_clusters` after the planner, a cluster is cold when none of its steps reads or writes a region or X-birth variable).** EH2 at cap 32:
   2 357 -> 1 159 clusters, hot twins 93, hello region, same session as `twin`: **37.56 G cycles / 95.3 G instructions against 36.38 G / 88.7 G** (+3 %, +7.5 % instructions). A cluster runs every one of its units when any of
   them is dirty; the 12-step clusters were sized for wake locality (EL2: 32 steps 1.48 G, 12 steps 1.62 G on `--x-initial 0`, the reverse on X designs). The two-state build wins at 32 steps with a different order and a cost-model cut (`mincut`), not by size alone.
4. **Observation, not a lever: with the `dhry` region, whole-design 24/32-step clusters and the merged build (both self-profile builds) never enter tier S** (`G->S 0`, 86 k evaluations; the new `CARC_TIER_STATS` line `entry blocked by bit N <name>` shows the
   cold variables `rvtop.veer.pic_ctrl_inst.genblock.MIDDLE_FLOPS[*].level2_intpend_reg.{din,en}` still X at run time). The same merged build WITHOUT the self-profile (`SELF_PROFILE_TRAIN=none`, `CARC_XB_CHECK` build of the 32-step design: no check failure) prints the same
   values as the default build at the probed time (`din0=0`, `din9=000001001000`, 200 ns), and the merged build with the `hello` region enters tier S normally. I did not chase it (probe builds cost 6 minutes each and the lever is negative anyway); the next lane that
   changes cluster sizes should compare the interpreter's value of these two variables at a late time first: either the 12-step default hides a stale value or the bigger clusters keep a stale X.

## 4. What would pay (not built)

* **A better region without a better training program.** The 10 % is the whole EH2 gap that is not footprint. Options: (a) a longer or different training workload (`SELF_PROFILE_TRAIN=dhry` is a one-line change in the harness; the brief fixes `hello`, and v9-eh2 already
  showed that PGO training on `dhry` does not help the LAYOUT, so this is a REGION gain only); (b) a persisted deopt list: the model prints the deopt-causing variables at exit (the `CARC_TIER_STATS` list already exists; extending it to a file that a rebuild loads as
  `CARC_TIER_HOT_EXTRA` is a day of work) so a second build on the user's real program is `twind`; (c) a run-time promotion needs plane code for the promoted variable's readers and therefore a hot twin for every cluster that reads a cold variable (the design's
  rejected "runtime cold mask").
* **Clocked arms** (+1 921 samples = 35 % of the remaining gap on EH2): 936 out-of-line `cra*_t` plus 17 `crun*_t` against two-state's inlined arms; v10-carm showed the cold arms of S equal the two-state arm text on Vortex, EH2's excess has not been split between hot arms and call overhead yet.
* The per-cluster tdeopt dispatch (`if s.tdeopt { dcN(s,k) } else { dcN_t(s,k) }`, 1 % of the cycles and a second copy of every inlined cluster in `dw<N>_t`) can only be dropped when no earlier cluster of the pass can deopt; not exact in general (any earlier cluster or arm may), so not attempted.

## 5. Code, tests, checks

* `tiers.rs`: `note_flow` / `CARC_TIER_FLOW` (hot closure, off), `merge_cold_clusters` + `cold_cluster_cap` + `region_hot_name` + `is_birth` (cold-cluster merge, off), `tier_stuck_note` (the first six entry attempts print the cold bits that blocked them under `CARC_TIER_STATS`); `xres.rs`
  `recorded_x_name` (the recording by NAME, the cluster planner runs before `map_plan`); `stat.rs` two hooks (flow recording in the unit emitter, the merge after the planner's `starts`).
* `tiers::tests::neighbouring_cold_clusters_merge_up_to_the_cap`; `tests/tiers.rs::merged_cold_clusters_and_the_hot_closure_stay_exact` (`CARC_TIER_CLUSTER=6`, `CARC_TIER_FLOW=seqcomb|seq|full`, regions `hot:h`, `allcold`, `rand:9`, fuzz seeds 1-3, X and 0 initial values, `CARC_XB_CHECK=1`,
  native == interpreter; `counts()` now ignores the new `entry blocked` lines). `cargo test --release -p carc-codegen-native --test tiers`: 14 passed, 1 ignored.
* xspec corpus with `CARC_TIERS=1 CARC_TIER_HOT=twin CARC_TIER_REGION=rand:5 CARC_TIER_FUZZ=2 CARC_TIER_EVERY=2 CARC_XB_CHECK=1 CARC_TIER_CLUSTER=4 CARC_TIER_FLOW=seqcomb` (the opt-in knobs ON, 2 555 s): **237 passed, 15 failed, 2 ignored**, no output divergence
  (native != interpreter) anywhere. The 15 = the 13 source-shape tests of v10-carm section 3 plus two mutation reducers (`without_the_epilogue_the_cluster_reducer_fails`, `without_the_outputs_in_the_guard_the_clean_reducer_fails`: "the reducer cannot see the defect",
  left == right, both outputs correct) that pass again (2 passed) under the same env without the two new knobs: the closure makes the sabotaged path unreachable. `cargo fmt --all` and `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings`: clean.
