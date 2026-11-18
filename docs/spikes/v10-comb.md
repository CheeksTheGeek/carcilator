# v10-comb: the comb side of tier S on Vortex: where 15 G + 3 G go, and two more cluster forms twinned (Vortex saxpy -0.85 % instructions, BlackParrot cmark -3.1 % / -2.9 % cycles), exact

Lane v10-comb (2026-11-18), branch `lane/v10-comb` from b844cd62. Opt-in with `CARC_TIERS=1 CARC_TIER_HOT=twin` (like the lanes it builds on). Code: `tiers_hot.rs` (`direct_twin`, `is_dual_wrapper`,
`has_plain_unit_call`, word-guard branch of `cluster_twin`, the `xc` compare form), hook in `tiers.rs`. Tests: `tests/tiers.rs::level_memo_wrappers_are_not_replaced_by_the_unit_bodies`,
`tiers_hot::tests::{a_cluster_of_unit_wrappers_gets_a_straight_twin, only_the_plain_dual_wrapper_is_replaced}`. Switches: `CARC_TIER_DIRECT=0`, `CARC_TIER_WORDSLOW=0` (each turns one new form off, A/B).
Scratch `/mnt/ssd/carc-lanes/v10-comb` (scripts `scr/lines.py` perf IP -> generated source line + column, `scr/cat.py`, `scr/cat2.py`, `scr/cmpshare.py`).

## 1. Where the comb cycles are (twin build of main 8e306fb7 + `CARC_DEBUG_LINES=1`, Vortex mini saxpy `+iterations=1`, perf `cycles:u` 36.2 G, 18 K samples)

Method: `perf record -e cycles:u -c 2000003`, every sampled IP through `llvm-symbolizer --inlining` (JSON, line AND column: the generated functions are ONE source line each, so the column is what
tells the construct apart), the generated text at (line, column) classified by regex, and the inline frame chain classified by cluster (`dc<N>_xt`, `u*_p<N>`, `u*_f<N>`, `dc<N>_t`, `dc<N>(_x)`).

| share of cycles | G | what |
|---:|---:|---|
| 38 % | 12.4 | **hot cluster twins** (540 clusters): plane unit bodies 21 %, `dc<N>_xt` straight sequences 14 % (compares 8.5 %, marks 1.5 %, the rest plain), fast units 1.5 % |
| 9.5 % | 3.1 | **cold cluster twins** (about 450 clusters): near two-state cost already |
| 13.8 % | 5.0 | clusters that still ran tier G's text in S (194): `dc<N>` fast 4.5 %, `dc<N>_x` 4.2 %, out-of-line `u*_s` 5.1 % |
| 17.7 % | 6.5 | `cra*_t` 9.3 %, `crun*_t` 7.3-10.8 % (clocked side, lane v10-nba) |
| 6.4 % | 2.4 | `static_eval` (lane v10-nba), `dw*_t` own time 4.8 %, `ccm` 2.3 % |

So the comb side is 1.8x two-state because of ONE class: the hot twins (12.4 G for 540 clusters, against 3.1 G for the cold twins which are already two-state-sized). By construct, over all generated code
(single-line classes; shares of the 36.2 G): plain statements 37 %, snapshot/compare of change detection 16.5 % (value AND unknown planes), `Qn` plane ops 12.6 %, marks 11.4 %, guards 4.7 %,
NBA shadow copies 3.4 %, `xbp`/`xflip` 3.2 %, dirty walk 2.7 %, line 0 (prologue/spill) 2.5 %, tier dispatch (`if s.tdeopt`) 1.1 %.

Per-function shapes inside the hot twins (calls counted by the call site's generated text):

| construct | share of all cycles |
|---|---:|
| `track::ne_all` + `ne_range` + `diff_t` + `snap` (value-plane change detection of WIDE variables, same code as two-state) | 8.7 + 4.0 + 1.3 + 2.5 |
| `to_planes` (wide plane stores; 441 hot-target `_nz` stores) | 4.4 |
| `qsel_pl` / `qput_pl` (wide selects and part stores on planes) | 2.9 / 1.75 |
| `xld` / `xne` (the unknown-plane snapshot/compare of hot outputs) | 0.6 / 1.1 |

The 766 plane units that ran form a flat tail (the biggest is 0.61 %, the top 50 hold 7.8 %, the top 200 hold 15 %): there is no hot unit to fix, only templates.

## 2. Levers

### 2.1 Twin the 194 clusters that ran tier G's text in tier S (the `u*_s` / `dc*_x` question)

Why `u*_s` / `dc*_x` ran in S: not a profile miss, they are the bodies of the clusters the twin pass gave up on. Their callers (from the generated text of the 5 % `u*_s` samples): 2.4 % `dc<N>` (clusters made of
per-unit dual wrappers, no `dc<N>_x`), 1.6 % `dc<N>_x` (the `_qc` and the array-word clusters), 0.5 % `crun`. The 194 split three ways, not two as in v10-cover:

* **25 direct clusters** (one function `dc<N>` calling the unit wrappers `u<D>_<U>(s)`, no `dc<N>_x`: the generator's inline form). Not recognised as hot because `can_x` looks for a four-state body and the wrappers hide
  it. NEW `direct_twin`: the same straight sequence as the `dc<N>_xt` pass (`xseq`, `direct = true`), the whole function renamed `dc<N>_t`, its compare entries in the `{ let xc = xne(..); f |= xc; xf |= xc; }` form
  (narrow `WC` outputs compare `qx != 0`, cold ones are dropped). **Exactness trap found by the xspec corpus**: 6 of the 25 call a LEVEL-MEMO wrapper (`u0_2(s)` of an `always @(m)` term: `if !s.lvi.. { .. } else if c != s.lp.. { u0_2_b(s) }`), which
  is not a dual wrapper; the first version replaced it by the unit's bodies and `edges_through_x_and_z` counted 8 changes for 7 (and `xtickdyn`). `is_dual_wrapper` (the whole body is `if guard { u_s(s) } else { u_f(s) }`, nothing else) now gates it:
  **19 direct twins on Vortex, 56 on BlackParrot**. (The Vortex output was byte-identical even with the wrong version: that design has no such event wait in those clusters; the corpus is what caught it.)
* **110 word-guard clusters** (`if xl((word >> 58) != 0) { dc<N>_x } else { fast }`, the X-present word of one array element): v10-cover left them because `slow_only_forced` needs a counter guard and the always-slow form was 14 % worse. NEW: keep the dual
  path, call the straight sequence `dc<N>_xt` as the slow branch (`dc<N>_t` = the cluster text with the call renamed; the X-free fast branch stays, run-time guard unchanged). **98 on Vortex**, 8 on BlackParrot. The 12 that stay: a unit
  call form `xseq` does not know.
* **84 `_qc` clusters**: NOT done. Each is a small cluster of group-level duals (`if xbw(..) & mask != 0 { u_q; u_qn; u_qx } else { u_f; .. }`, `_qc` accumulators). Folding the guards of hot bits to `true` removes branches but
  not the out-of-line `_q*` bodies; making them plane units needs `uN_q/_qn/_qx/_qc` forms in `xseq` and a seeded `classify` for the wide variable the `_qc` group stores. They are 3.0-3.5 % of cycles (`dc*_x` self) + the `u_s` they call;
  a 25 % saving is 0.9 % of the run, not attempted.

Measurements (CPU 9, 25 idle, interleaved; the machine had load 20-30 from other lanes throughout, so cycles carry +-3 %; instructions are exact). stdout identical to the base twin build on every row (md5 of the 633 `%Error` lines, `TEST PASSED` / `[BSG-PASS]`);
tier stats Vortex G->S 1 / deopts 0 as before.

| Vortex mini saxpy | cycles G (min / median of 7 paired) | instr G | note |
|---|---:|---:|---|
| base twin (main 8e306fb7, integrator's model) | 33.43 / 34.36 | 69.86 | |
| + 25 direct twins (first version, 6 of them wrong) | 32.73 (min of 3) | 68.46 | not kept as is |
| + 19 direct (fixed) + 98 word-guard (`d4`) | **33.12 / 33.49** | **69.27 (-0.85 %)** | |
| word-guard alone, on top of the 25 | 36.4-37.5 vs 38.5-39 (d2, same session) | 68.59 vs 68.49 | no instructions, fewer ic fills (0.36-0.49 vs 0.45-0.55 G) and backend stalls: kept |

| BlackParrot 1x1 cmark | cycles G (5 runs) | instr G |
|---|---:|---:|
| `CARC_TIER_DIRECT=0 CARC_TIER_WORDSLOW=0` (= base twin) | 18.48 (18.48-19.43) | 48.34 |
| new (56 direct, 8 word-guard) | **17.95** (17.95-18.02) | **46.83 (-3.1 %)** |

Vortex: -0.85 % instructions and about -1 to -2.5 % cycles, below the build-to-build layout noise (v9-codeden: up to 3 %); BlackParrot: -3.1 % instructions, -2.9 % cycles, also ahead in the paired minima. Small, exact, opt-in with the twin model.
Build wall is about the same (Vortex self-profile line of the d1 build `instrumented 207.6 s + profile 209.8 s`; v10-cover's twin build, a quieter session: 203.9 + 218.5 s).

### 2.2 Combined compare of both planes for hot outputs: bounded, not built

The unknown-plane snapshot/compare of the hot outputs (`xld`/`xne`) is 1.7 % of the cycles (0.6 + 1.1). Even a free combined compare saves less than that. The big change-detection class (16.5 %) is the VALUE-plane compare of wide variables
(`ne_all` 8.7 %, `ne_range` 4.0 %, `snap` 2.5 %, `diff_t` 1.3 %), which the two-state build pays too: it would need a fused store-and-compare (`to_planes` that returns "changed" while it stores, no entry snapshot) for single-writer wide
outputs, in the plane units AND the `_f` units AND the generator's own wide stores. That is a change to the generic emitter, not a tier-S lever; estimated 3-5 %, not started.

### 2.3 Hot units whose outputs are cold-stored: bounded, not built

3 019 of 7 050 plane units end in a checked store of a cold variable. The check needs the unknown plane the unit computes, so its work cannot be skipped once the check passes (the unit has to run to produce `ux`); the cheap-path variant is
v10-tiers2's `CARC_TIER_DUAL=1` (test the hot inputs' planes at run time and run `_f` when known), measured +2.2 % instructions because the hot inputs are unknown most of the time. A value-only wide checked store (`qput_pl` / `to_planes` of a cold
`WC` variable -> `qput_v` / `to_planes_v` when `q.u == 0 && !s.tdeopt`) would save part of the 1.75 % `qput_pl` and the cold part of the 4.4 % `to_planes` (most `to_planes` stores are to hot variables): at most about 0.6 %, not built.

### 2.4 Not touched (owned by v10-nba)

`cra*_t`, `crun*_t`, `static_eval`, `ccm`, the `nb_put` / shadow flag folding of v10-cover section 6.

## 3. Tests and corpus

* `cargo test --release -p carc-codegen-native --test tiers`: 9 passed (8 + the new level-memo test; configs `xspec_edges_x` / `xtickdyn` under `rand:5` fuzz 2 and `allhot`; both were red with the first direct-twin version).
* `tiers_hot` unit tests: 6 passed (new: the direct-cluster twin text, the dual-wrapper discriminator).
* xspec corpus `CARC_TIERS=1 CARC_TIER_HOT=twin CARC_TIER_REGION=rand:5 CARC_TIER_FUZZ=2 CARC_TIER_EVERY=2 CARC_XB_CHECK=1`: first run (with the level-memo bug) 237 passed / 15 failed: the 13 source-shape tests of v10-cover section 7 plus
  `a_lone_clock_toggle_step_takes_the_fast_path_and_equals_the_interpreter` and `edges_through_x_and_z`, which were REAL divergences caused by this lane's first version (native != interpreter) and are fixed (green with `CARC_TIER_DIRECT=0`, green again
  after `is_dual_wrapper`). Final run (all three commits): **239 passed, 13 failed, 2 ignored**; the 13 are exactly the source-shape tests listed in v10-cover section 7 (they count guards, shared bodies or functions in the generated text), every output test passes.
* `cargo fmt --all` and `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings`: clean.

## 4. What the next lane should know

* The comb side is the hot twins (38 % of the run). Of their cost, 18 points are wide-variable change detection and plane stores/selects, shared with the two-state build; a fused store-and-compare for single-writer wide outputs is the one
  lever with a few percent left on the comb side, and it belongs to the generic emitter.
* Profile attribution needs line AND column: `scr/lines.py` (copy it from the scratch dir if it is gone) maps the sampled IPs to `file:line:col`; the generated text is on ONE line per function.
* Any new "wrapper" call form in a twin must be checked against its text first (`is_dual_wrapper`): `u<D>_<U>(s)` is not always the dual wrapper (level memo, bail forms).
