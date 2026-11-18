# v10-pgo: activity classes from a training profile do not beat the default clustering (negative, default unchanged)

Lane v10-pgo, 2026-11-18, base e1c838ff. VeeR-EH1 `default`, harness build (`tools/bench/rtlmeter_carc.py`, TRST-fixed EH1 testbench), CPU 15 (31 idle),
`perf stat` `instructions:u`/`cycles:u`, interleaved, min of 2-3. Stdout md5 identical in every cell. Scratch `/mnt/ssd/carc-lanes/v10-pgo` (deleted at hand-back).
Profiles: a `CARC_CLUSTER=1 CARC_PROF_CL` build per mode (LRM default, `--two-state`), one run each of `hello`, `dhry +iterations=300`,
`cmark +iterations=2`, joined by `tools/pgo_profile.py` (fixed: the counts file has four columns now).

**Verdict: negative. Even the oracle (profile of the measured workload) loses to the default pipeline (clock-reader classes + blocked activity order + mincut
segmentation) in LRM mode, and the `hello` profile loses everywhere. Nothing is wired into the self-profile flow.**

## 1. Experiments (EH1 dhry 300; instr G / cycles G)

| # | variant | LRM instr | LRM cycles | two-state |
|---|---|---:|---:|---|
| 0 | base (self-profile build) | 7.352 | 2.695 | |
| 1 | old `CARC_PGO` = replace the whole order, fixed clusters of 12: (a) `hello` profile | 10.946 (+49 %) | 4.248 (+58 %) | not built |
| 1 | same, (b) dhry profile (oracle) | 11.201 (+52 %) | 4.491 (+66 %) | |
| 1 | same, (b) on cmark base 49.54 G / 17.16 G | 76.74 (+55 %) | 28.69 (+67 %) | |
| | (no self-profile builds below; base 7.367 / 2.60-2.63) | | | base 6.782 / 2.235 |
| 2 | profile gives the class of each step INSIDE the default pipeline (blocks of 128, mincut starts), log2 classes: (a) hello | 8.135 (+10.4 %) | 2.845 (+9.5 %) | 6.983 (+3.0 %) / 2.251 (+0.7 %) |
| 2 | same, (b) dhry oracle | 8.268 (+12.2 %) | 2.871 (+10.5 %) | 6.889 (+1.6 %) / **2.194 (-1.8 %)** |
| 2 | same, (b) on cmark (cross, base 49.47 / 17.22) | 56.59 (+14 %) | 19.48 (+13 %) | |
| 3 | coarse classes (never / <1/64 / <1/4 / >=1/4 of the busiest step): oracle | 8.043 (+9.2 %) | 2.898 (+10.2 %) | |
| 3 | 2 classes (>= 1/4 of the busiest step or not): oracle | 7.875 (+6.9 %) | 2.687 (+2.2 %) | |
| 3 | 4 / 2 classes from the `hello` profile | 8.124 / not run | 2.862 | |
| 3 | 2 classes, oracle on cmark (cross) | 53.38 (+7.9 %) | 18.47 (+7.2 %) | |

The only gain anywhere is the oracle in two-state mode (-1.8 % cycles, +1.6 % instructions; the `hello` profile there is +0.7 % cycles), which a
`hello`-trained flow does not reach. EL2/E902/BP/Servant pairs were not run: the condition of the brief (a wins on both EH1 tests) is not met.

## 2. Why

* Experiment 1 is the v8-pass `CARC_PGO` as it stands: the profile branch of `stat.rs` bypasses everything v9 added after v8-pass (`clksep` classes,
  `mincut` cost-model segmentation, 128-step blocks), so a +50 % loss is mostly the loss of those, not a property of profiles. That branch is kept only for
  the cone oracle and `CARC_PGO_REPLACE=1`.
* Experiments 2-3 put the profile where the clock-reader class used to be, keeping the rest. Rate classes group steps that wake at the same RATE, not in the same
  rounds; two steps that each wake on half the rounds in disjoint rounds make a cluster that runs on all of them. The default's static classes
  (reads a clock / not) plus the cut points of the cost model already capture what rate gives, and the oracle's finer classes only fragment the order
  (fewer classes lose less: 18 log2 classes +12 %, 4 classes +9 %, 2 classes +7 %).
* `hello` cannot pick the busy set on EH1: 1 038 cycles of reset and print; of the 7 301 steps 282 are at >= 1/4 of its busiest step's rate and 2 077 are in dhry's
  (log2 classes of hello and dhry agree on the hot classes but 400 steps that never or once wake in `hello` run at 2-8 % in dhry; same finding as v9-dense).
* Only a co-activity signature (which rounds a step wakes in, not how often) could beat the class order; not tried (needs a per-step per-round bit-set in the counting
  build and a similarity order; three experiments were spent).

## 3. What changed in the tree (opt-in only; default generated code identical)

* `stat.rs`: `CARC_PGO=<profile>` now feeds the measured class of each step into the default pipeline (blocks, mincut); the old whole-order replacement is
  `CARC_PGO_REPLACE=1` or `CARC_CONE=1`. Without `CARC_PGO` nothing differs. `static_path::profile_guided_step_order_keeps_the_result` (native == interpreter) passes.
* `tools/pgo_profile.py`: reads the four-column counts file.
* fmt, clippy -D warnings (carc-codegen-native, all targets) clean; no xspec (codegen default unchanged).

## 4. Self-profile wiring (not done, and what it would cost)

The generated cluster functions change with any reorder, so LLVM's own PGO profile (instrumented build of the OLD source) would not match them: the flow needs
generate (cluster=1 + counters) -> plain build (~1.5 min EH1) -> train -> regenerate -> instrumented build -> train -> profile build, i.e. about +60 % build time on EH1
(87 s + 84 s today), and the cluster=1 counting build is infeasible for OpenTitan-size designs (189 k cluster functions). Not worth it for a loss.
