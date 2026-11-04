# v8-pass: per-pass cost of the static evaluation

Branch `lane/v8-pass` from integ/v32, merged with integ/v34 (ddd30ce) in the middle. Machine was loaded (load average
~31), so every number below is **instructions** (`perf stat`, user); cycles are noted only where stable.

## 1. Where the instructions go (EL2 dhry, 106 412 static evals, v32)

`perf record -e instructions:u -c 400000` (the default `-c 100000` is throttled at 26 k samples/s and misleads).

| | share of instructions |
|---|---|
| `dc*` cluster functions (bodies + snapshot/diff/mark tracking, not separable by symbol) | 75.8 % |
| `dw*` (dirty-word dispatch) | 7.9 % |
| clocked unit functions | 3.8 % |
| `run_dirty`, `dirty_scan`, `sync_out`, kernel | 1.4 % |

New measurement mode `CARC_PROF_CL=<file>` (generation time, needs the default branch-free marks): the model counts per
cluster how often it ran and how often a run changed an output, and writes `<file>.counts` at exit; `<file>` maps
clusters to their steps (units) and written variables. Result, EL2 dhry: 459 clusters of 32 steps, **89 cluster runs
per eval (2 859 steps run per eval)**, and **40 % of the runs change no output**.

### The narrowed-reads +19 % (EL2 4.525 -> 5.399 G)
Same units in both models (14 683), different cluster composition. With `CARC_NARROW_READS=1` cluster runs go from
9.51 M to 11.08 M (+1.57 M, about 550 instructions each = the whole +0.87 G). The cause is composition, not read
sets: clusters are 32 *consecutive* steps of the topological order, and a cluster runs all its steps when any one
of them is woken. Two groups of steps that moved: 9 steps woken 4 times in the base (76 569 in nr) and 6 steps woken
3 245 times (99 898 in nr); each sits in a cluster with 23-26 steps that are woken rarely, so those clusters now run
on nearly every eval. Steps that were hot in the base (54 127 wakes) are in clusters with cold neighbours in the
other model and fall to 0. A different read-set precision moves the topological order slightly and with it the
neighbours: the schedule is insensitive to precision only if cluster membership is.

## 2. The change: `CARC_PGO=<profile>` (opt-in, default unchanged)

Cluster membership by measured activity. `fuse::activity_order` is a list scheduler over the same dependence graph as
`cone_order` (RAW/WAR/WAW from the original order, so the evaluation is the same): a cluster is started by the ready
step that comes first in the original order and filled with ready steps of the same activity class (class = 1 +
log2 of the wake count, 0 = never woken), then the nearest class. Cluster size stays 32.

Workflow: build once with `CARC_CLUSTER=<k> CARC_PROF_CL=<map>` (k=1 gives exact per-step wake counts; for a design
too large for that, any k gives every member its cluster's count), run the workload, `tools/pgo_profile.py <map>` ->
profile (`u<def>_<unit> <wakes>`), rebuild with `CARC_PGO=<profile>`. Same idea as Verilator's PGO for mtasks.

Tests: `fuse::tests::activity_order_groups_classes_and_keeps_dependences` and `activity_class_is_logarithmic`
(unit), `static_path::profile_guided_step_order_keeps_the_result` (native == interpreter with an alternating and an
empty profile). **Not red first**: the feature did not exist, the tests were written with it.

## 3. Results (instructions, `perf stat`, one CPU, outputs identical md5 across base/pgo; profile from the same workload)

Models on v34, Verilator `-O3` debug-free build from `/mnt/bulk/carc-scratch-ia/prof/vltd`.

| design | Verilator | v34 | v34 + PGO | |
|---|---|---|---|---|
| EL2 dhry | 4.300 G | 4.531 G | **3.834 G** | -15.4 %, below Verilator |
| C906 memcpy | 14.332 G | 11.301 G | **9.846 G** | -12.9 % |
| E906 cmark | 42.475 G | 37.815 G | **34.777 G** | -8.0 % |
| E902 cmark | 16.264 G | 13.130 G | **12.979 G** | -1.2 % |

EL2 cycles on a quiet moment: 2.14 G -> 1.97 G (-8 %, v32). Other lanes loaded the machine, so cycles elsewhere are noise.

**Caveat, measured**: a profile is workload-specific. The EL2 dhry profile applied to EL2 cmark: 30.24 G -> 32.08 G
(+6 %), outputs identical. Use a profile of the workload that matters or the sum of several (wake counts add).

OpenTitan hello: see section 4.

## 4. OpenTitan hello

v34 base: 45.742 G instructions, 307 759 static evals (~148.6 k per eval), stdout identical to Verilator. Cluster profile
(default size 32, 4 931 clusters): **93 cluster runs per eval, 36.6 % of them change no output**.
Profile with `CARC_PROF_CL` (cluster size 32; a `CARC_CLUSTER=8` build did not finish in 30 min, and even the size-32
counting build took 78 min / 22 GB to compile, the per-cluster atomics are expensive for rustc), `CARC_PGO` rebuild:

| | instructions | cycles (loaded machine, noisy) | L1d misses | stdout |
|---|---|---|---|---|
| v34 | 45.742 G | 34.0 G | 0.551 G | identical |
| v34 + PGO (coarse profile) | 45.677 G | 31.0 G | 0.556 G | identical |

-0.1 % instructions: **no gain on OpenTitan**. The profile is per cluster of 32 (every member gets its cluster's count),
so the activity classes inside a cluster are already averaged, and `dc*` is only ~40 % of OpenTitan instructions
(the rest are the unit functions in the group crates). The EL2/C906/E906 gain came from an exact per-step profile (EL2) or
size-4 clusters (the others). An exact OpenTitan profile needs `CARC_CLUSTER=1` (about 189 k cluster functions); not built.

## Not done
- A static activity predictor (no profile). The distribution is bimodal (EL2: 5 345 of 14 683 steps never wake, most of the
  rest wake in 2^12..2^16 of 106 k evals), but which is which depends on data, not structure.
- Variable-size clusters (cut at class changes) instead of the fixed 32; the cluster index arithmetic (`i / cs`) is
  in about ten places in `stat.rs`.
- Cheaper tracking for clusters that almost always change an output (run unconditionally): 40 % useless runs
  (OpenTitan 37 %) bound what that can gain, the tracking is not separable from the bodies by symbol.

## Edits outside my area
None (`crates/carc-codegen-native/src/{stat,fuse}.rs`, `tools/pgo_profile.py`, tests). Brief says v8-layout owns the
expression emission and state layout; I did not touch either.

## Regress
Scheduling filter, native-only: 402 rows, **0 pass->fail** against `docs/regress-status-native.tsv`. Interpreter: 402,
**0 pass->fail** against `regress-status-v2.tsv`. Hybrid mode through this harness fails the same way for every lane
(`Vt_x.mk: No such file`, 123 of 401 pass; hierstat and gaps2 hybrid TSVs show the same pattern), there is no hybrid
baseline TSV, and nothing I changed is in the hybrid generator. Crate tests of carc-codegen-native (`--test-threads 1`): all green.
