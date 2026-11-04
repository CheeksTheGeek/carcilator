# v8-cluster: profile-free clustering of the static comb steps

Branch `lane/v8-cluster` from main (ddd30ce, integ/v34) + `lane/v8-pass`. Machine load average was 30-40 the whole
time, so **instructions** (`perf stat`, user) are the reliable number; cycles are given as ranges over several
interleaved rounds and are only good to about +-5 %.

Result in one line: **no static predictor is on by default.** One static segmentation (`CARC_DOMAIN=4`) matches or
beats the exact-profile PGO on instructions (EL2 -20 %, C906 -12 %, E902 -10 %), but its cycles do not follow
(C906 +14..29 %, E902 +4..6 %, EL2 about -3 %), so it fails the "never loses" bar. Everything is opt-in; the default
output of the generator is unchanged.

## 1. What was built (all in `crates/carc-codegen-native/src/{fuse,stat}.rs`)

* **Variable cluster size.** `stat.rs` no longer computes `i / cs` / `c * cs` in about ten places: it builds
  `cl_start` (cluster `c` = steps `cl_start[c]..cl_start[c+1]`) and `cl_of[i]` once, and every use goes through them.
  Default = fixed 32 as before (the `CARC_CLUSTER` switch stays).
* **Wake domain** (`fuse::wake_domains`): the roots of a step are the variables no comb step writes (inputs, clocked
  and dynamic outputs); a written variable's domain is the union over its writers, a step's the union over what it
  reads (fixpoint for backward edges). Domain = 2048-bit hashed set (union = OR; `domain_weight` estimates the root
  count by linear counting).
* `CARC_DOMAIN=<mode>` (generation time, off by default), bounds `CARC_DOM_MIN` (8) / `CARC_DOM_MAX` (64):
  * `1` `fuse::domain_order`: list scheduler (same dependences as `cone_order`, keeps every RAW/WAR/WAW) that fills a
    cluster with ready steps of one domain, else the nearest domain until `min`, cut otherwise.
  * `2` the same, with a frequency class (half-powers of the estimated root count) as the nearest-domain rule.
  * `3` domain = hierarchical instance prefix of the written variable (`CARC_DOM_DEPTH`), same scheduler.
  * `4` `fuse::segment_by_domain`: **no reordering**; the schedule's own order is cut by dynamic programming
    minimising `sum (fixed + size) * P(wake)` with `P = 1 - exp(-lambda * roots(union of the members))`
    (`CARC_DOM_FIXED` 8, `CARC_DOM_LAMBDA` 0.05, max size `CARC_DOM_MAX`).
* Measurement aids: `CARC_DOMAIN_DUMP=<file>` (per step: unit key, estimated roots, class, written variable name),
  `CARC_DOMAIN_LOG=1` (cluster count/size histogram), and `CARC_WAKES=<profile>` (the exact per-step wake counts of
  a `CARC_CLUSTER=1 CARC_PROF_CL` run, joined by `tools/pgo_profile.py`) which prints a **cost proxy** of any
  clustering at generation time in 3 s: `sum over clusters of size x (most wakes of a member)`, divided by the sum of
  all step wakes (1.0 = perfect). EL2 dhry: fixed 32 = 2.22, exact PGO = 1.47. A generation-only run per idea instead
  of a 3-minute build+run per idea; it tracked the instruction results of the non-reordering variants.

## 2. Is the wake domain a predictor? (EL2 dhry, exact per-step wakes from a `CARC_CLUSTER=1` profile)

* 5 345 of 14 683 steps never wake in the workload; by class of estimated root count the never-woken fraction runs
  0.00 .. 0.80 with no monotone trend; Pearson(log roots, log2 wakes) = 0.21; AUC of "never woken has fewer roots"
  = 0.65. Weak.
* By instance (depth 4): `dma_ctrl` 427/438 steps never wake, `dbg` 154/165, `pic_ctrl` 1060/1483, `pmp` 560/835,
  `exu` 29/378: modules the workload does not use are cold, but that is data, not structure. The never-changing
  flops are flops that hold their reset value; finding them statically needs a sequential constant propagation (not
  done).

## 3. Measurements (instructions G, `perf stat`; stdout identical md5 in every row)

EL2 dhry, 100 iterations (Verilator -O3 4.300 G):

| model | clusters | instructions | cycles (rounds) |
|---|---|---|---|
| fixed 32 (main) | 459 | 4.525 | 2.12-2.46 |
| `CARC_PGO` exact profile (v8-pass) | 459 | 3.834 | |
| mode 1, 256-bit domains, 8..64 | 1 140 | 4.895 | 2.68-2.95 |
| mode 1, 2048-bit, 16..32 / 32..32 / 32..64 | | 5.44 / 5.70 / 5.87 | |
| mode 2 (classes), 16..32 / 32..32 / 32..64 | 523 / 459 / 283 | 5.41 / 5.63 / 6.15 | |
| mode 4 max 32 | ~2 950 | 3.87 | 2.10 |
| **mode 4 max 16** | ~3 300 | **3.60** (-20.5 %) | 2.07-2.44 (about -3 %) |
| mode 4 max 8 | | 3.62 | 2.89-2.92 (+20 %) |

Every reordering variant (1, 2, 3) is **worse** than the fixed order: it moves producers away from their readers, so
fewer wires stay cluster locals (fusion) and the snapshot/compare work grows more than the false wakes shrink. Only
cutting the existing order (mode 4) wins, and the proxy ranked those correctly (max 16: 1.69, 32: 1.94, 48: 2.11).

Mode 4, fixed 8, lambda 0.05, other designs:

| design | main instr | mode 4 max 16 instr | main cycles | mode 4 cycles |
|---|---|---|---|---|
| E902 cmark | 13.124 | 11.852 (-9.7 %) | 6.65-7.20 | 7.18-7.72 (+4..6 %) |
| C906 memcpy | 11.29 | 9.975 (-11.7 %) | 8.30-9.39 | 10.73 (+14..29 %) |
| E906 cmark | 37.80 | 34.11 (-9.8 %) | 21.6-22.8 | 26.0-29.3 (+17..35 %) |

E902 variants (instr / cycles, noisy): max 32 12.57 / 6.96-7.19; max 24 11.83 / 6.92-7.49; fixed 16 max 16
11.90 / 6.95-7.60; fixed 64 max 64 14.72 / 6.59-7.52; fixed 32 max 48 13.32 / 6.83-7.17. Instructions and cycles
decouple: fewer instructions with 3x the clusters means a bigger dispatch table (`dw*`, dirty-word scan) and more
mispredicted cluster branches, IPC falls by up to 14 %. A model with more than ~1 000 clusters pays that; C906
(5-6x clusters) pays most. A cluster-count-aware cost in the DP did not fix it (fixed 16/64 above).

OpenTitan hello: generation-only census (`CARC_GEN_ONLY=1`, 3 min) of mode 4 max 16: 157 847 comb steps, 8 986
distinct domains, **33 341 clusters** (23 393 of them a single step) against 4 931 clusters of 32 on main. Given
C906/E906 (5-6x the clusters, +14..35 % cycles), and that rustc already needed 78 min for the 4 931-cluster counting
build, a 7x larger cluster count was not built end to end: the main model stays 45.7 G instructions / 5.4 s, 2.1x
Verilator, unchanged by this lane.

## 4. Tests

* `fuse::tests::wake_domain_follows_the_roots_through_the_graph`, `domain_order_cuts_clusters_at_domain_changes`,
  `domain_order_respects_the_size_bounds` (written first and run red against `unimplemented!()` stubs),
  `segmentation_cuts_between_unrelated_domains`, `path_domain_is_the_instance_prefix` (written with the code).
* `static_path::wake_domain_clusters_keep_the_result`: modes 1-4 with 1..3-step clusters, native == interpreter,
  at least two cluster functions. **Not red first** (written after the implementation; the switch did not exist
  before, so there was nothing to fail).
* Crate tests of carc-codegen-native (`--test-threads 1`): all green (41 result lines ok).

## 5. Regress (scheduling filter, ~400 tests, `-j 2`)

| mode | filter rows | pass | pass->fail vs baseline TSV |
|---|---|---|---|
| interpreter (default) | 402 | 267 | 0 (baseline `regress-status-v2.tsv`, 267) |
| native-only (default) | 401 | 283 | 0 (baseline `regress-status-native.tsv`, 283) |
| native-only, `CARC_DOMAIN=1` | 401 | 283 | 0 |
| native-only, `CARC_DOMAIN=4 CARC_DOM_MAX=16` | 401 | 283 | 0 |

(`t_fork_finish` excluded; no fail->pass either.) clippy `-D warnings` on carc-codegen-native clean.

## Not done
* A default-on predictor: none passes the cycles bar (section 3). The remaining idea with real signal is a
  sequential constant propagation (flops that only ever hold their reset value are the never-woken steps), which
  makes domains smaller and truer; it needs ternary reasoning over the clocked units and is a lane of its own.
* Hybrid regress: the harness cannot run hybrid mode (see v8-pass, `Vt_x.mk: No such file`), and nothing here
  touches the hybrid generator.
* OpenTitan end-to-end A/B of a clustered model (a build is 1 h+ at this load and the EL2/C906 results say it would
  lose cycles); the census above shows the cluster counts.

## Edits outside my area
None.
