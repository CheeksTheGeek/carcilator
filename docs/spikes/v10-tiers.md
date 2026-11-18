# v10-tiers: M3, the exact two-tier four-state model (`CARC_TIERS=1`): exact and fuzz-tested, but on its own NOT faster (Vortex saxpy 38.0 G vs 38.4 G base; BlackParrot cmark -7 %)

Lane v10-tiers (2026-11-18), branch `lane/v10-tiers` from 50ce691b. Default off. Code: `crates/carc-codegen-native/src/tiers.rs` (+ a few generator hooks in `stat.rs`, `lib.rs`, `xres.rs`, `crates.rs`),
tests `tests/tiers.rs` (hand tests) and `tests/xspec.rs` (the corpus under the knob).

## 1. The model that was built

Tier G is today's code, unchanged. Tier S is a second set of walkers next to it, sharing state, dirty marks and NBA machinery.

* **Invariant of tier S: every cold variable (not in the X region) is X-free while S code runs.** The bitmap `xb` stays EXACT in both tiers (every unknown-plane store goes through
  `xbp`/`xflip`: checked on the generated text, `xb_put` only exists with `CARC_NO_XCOUNT`). This is a deliberate change from the design note (which stops maintaining `xb` in S and rebuilds it
  on deopt): with exact `xb` there is nothing to rebuild, `CARC_XB_CHECK` keeps checking in S too, and the deopt store check is ONE line in `xflip`, which is cold code.
* **Deopt = `xflip(b, on = true)` of a cold bit while `s.tier_s`** (`s.tdeopt = true`). That is the design's store check for every route of section 4: a hot cluster/arm store, an NBA commit
  (`ccm` ends in `xbp`), out-of-range read, division by zero, `'x`, a dynamic process, DPI/VPI, force, a testbench port write. S walkers finish the storing cluster/arm and switch to G for the
  rest of the pass IN THE SAME ORDER (the clocked run resumes at `s.tpos`, the dirty walk calls tier G's cluster for every later bit), so no cluster is visited early or twice (the first
  version restarted the walk from bit 0 and `xspec_cluster_epi` diverged: an arm re-marked a lower bit that the original pass only sees in the next pass). `tier_on()` at every walker call site
  also catches an X made by code that ran between steps (testbench, dynamic processes) before any S code runs.
* **G -> S** (`tier_try`, at the start of a static evaluation, every N evaluations, back-off x2 up to 4096, `CARC_TIER_EVERY=n` for the tests): `xb | nb` AND the cold mask == 0 (`nb` is required: cold S
  arms never touch the shadow unknown planes), after rescanning cold arrays whose lazy bit is still set (`xau<v>`). `CARC_XB_CHECK` runs right after every re-entry.
* **Cold twins** (text pass over the finished source, after `sshare`): a function `dc<N>` / the arms of `crun<W>`'s `match b` / callees (`cra*`, `u*_f`, `fast*`) is copied with the guards of
  cold bits as constants (`s.xb[W]` of a byte with no hot bit -> `0u8`, `xbw`, `s.cx[K]` of a counter whose set has no hot bit, `xbc(s, cold)` -> `false`: exact while the invariant holds) and
  guarded branches whose guard folds to a constant (tiny evaluator) taken. **A twin that can make X (it names a four-state body, `dc<N>_x`, `shs*`, `bail`, `xbp`) keeps tier G's text**:
  the first version applied the constants to such clusters and Vortex finished with `Final state of memory is incorrect` (an X made into a cold variable by an early unit, then a later fast unit
  `xbc`-ing the same variable: the constant said "clear", the planes kept a stale unknown bit). Hot clusters/arms are therefore tier G's code (the swap point for lighter plane bodies:
  `CARC_TIER_HOT=slow` makes the hot cluster's `dc<N>_t` its slow sequence only, the form v10-ceil measured).
* Dirty walk twins `dw<W>_t` (all three dispatch forms: bit-ordered tests, `DT` table, `match`), clocked run twins `crun<W>_t`, dispatch at every call site, `tier_pick` at the start of `static_eval`.
* Region: `XRegion` (`CARC_XRES_IN=<file>`) or, for tests, `CARC_TIER_REGION=allcold|allhot|rand:<seed>|hot:a,b`; `CARC_TIER_HOT_EXTRA=a,b` adds hot names (a profile miss, below).
* Fuzz: `CARC_TIER_FUZZ=<seed>` (generation and run time): forced G->S attempts at 3/4 of the evaluations, forced S->G at 1/4, and a forced deopt before 1/32 of the cluster/arm calls in S.
* `CARC_TIER_STATS=1` prints G->S, S->G (deopt), forced switches, static evaluations and `rdtsc` in each tier, and the top 12 variables that caused a deopt.
* Not done: not maintaining `xb` in S with a rebuild at deopt, plane bodies for hot units without `xbp`, the two-state arm shape for cold arms (cold arms are tier G's fast branch text with constants, which LLVM
  folds), v10-light's DEMIX/FOLD (main d7d171ab; main was not merged: the exact FOLD needs "no hot twin stores the variable" per twin, designed in section 5, not built).

## 2. Tests

* `tests/tiers.rs` (4, all green, native == interpreter, `CARC_XB_CHECK=1`, tiers must be entered >= 2 times, left by a deopt, plus fuzz seeds 1-3 with X and 0 initial values): X made into a cold variable by a hot
  cluster (`hot:h`), an NBA commit (register + shadow), out-of-range read, division by zero, `'x` literals, force/release of X; with the region `allcold`, `hot:h`, `rand:4`.
* `xspec` corpus under `CARC_TIERS=1 CARC_TIER_FUZZ=<seed> CARC_TIER_EVERY=2` and a region (`allcold`, `rand:5`); with the knob each reducer also runs `--x-initial 0` with and without tiers (equal output).
  See section 4 for the pass counts.
* unit tests in `tiers::tests`: constants, guard folding, cluster slow-only, twins and dispatch.

## 3. Measurements (trained on `hello`, region from the training run: `CARC_XRES_IN=x.<design>.hello.e8.txt`, `CARC_TIERS=1`; CPU 9, 25 idle, `perf stat`, saxpy `+iterations=1` / cmark `+iterations=1`)

stdout is byte-identical to the base build's on every row (md5 of the whole stdout equal, `TEST PASSED` / `[BSG-PASS]`). Switch counts from `CARC_TIER_STATS=1`.

| Vortex mini saxpy | cycles G | instr G | ic_fill_miss G | branch-miss G | G->S / deopts | evals in S |
|---|---:|---:|---:|---:|---|---:|
| base LRM | 38.29-38.63 | 81.85 | 0.69-0.72 | 0.242 | - | - |
| tiers, region as recorded (default hot form) | wall 12.5 s vs 10.6 s | | | | **88 090 / 88 089** | 26 % |
| tiers, + `decode.op_type`, `commit_out_data` hot, default (dual) hot form | **38.04-38.13** | 80.45 | 0.64-0.69 | 0.253 | 1 / 0 | 99.4 % |
| tiers, same, `CARC_TIER_HOT=slow` (hot clusters slow only) | 43.7-44.2 | 91.11 | 0.95-1.0 | 0.277 | 1 / 0 | 99.4 % |
| v10-ceil / v10-light, inexact (reference) | 29.8 / 26.1 | 70.3 / 59.1 | | | | |
| Verilator / two-state | 26.5 / 18.25 | 76.3 / 38.7 | | | | |

| BlackParrot 1x1 cmark | cycles G (2 runs) | instr G | ic_fill_miss G | branch-miss G | G->S / deopts |
|---|---:|---:|---:|---:|---|
| base LRM | 20.20 (24.2 disturbed) | 44.92 | 0.24 | 0.053 | - |
| tiers (default) | **18.77**-19.21 | 44.75 | 0.18-0.22 | 0.055 | 76 / 75 (`fwd_mux_oh.data_o/data_masked`, 66 of them) |

* **Profile miss on Vortex.** One variable (`...core.decode.op_type`) is X in saxpy 88 062 times and not in `hello`'s region window: each time a deopt, and S was entered again only after the back-off (26 % of the
  evaluations in S, +18 % wall). Hot-listing it (and `commit_out_data`, 27 deopts) gives ONE entry and no deopt. The design's premise ("X is structural, a short run trains it") holds for 4771 variables but the tail
  of a few data-dependent ones decides whether tier S runs at all; BlackParrot has two such variables (66 deopts, S 99.6 % of the evaluations all the same). A real flow needs either a longer training program,
  a promotion of variables that deopt (a rebuild), or a runtime cold mask (not baked into twins).
* **The exact tier S, as built, is not a speedup on Vortex (-1 %) and -7 % on BlackParrot.** The savings on cold clusters/arms are small (v10-arm saw the same: the cold fast text of the LRM build is already near
  two-state); what costs on Vortex is the hot part (the slow path was 15.1 G of 39.4 G in the design note) and tier S does not change it: hot clusters are tier G's code. Making them slow-only with exact `xb` is 14 % WORSE
  (`xbp` stores and guards on every output, 589 hot clusters, cold units inside them in plane form). The ceiling build's 29.8 G came from not maintaining `xb` (neutered `xbp`/`xflip`/`xbc`), inlined
  `_s` bodies and zero-start planes; v10-light's 26.1 G adds DEMIX and FOLD. None of that is in this exact version yet: it needs (a) `xb` not maintained in S + `tier_rebuild` (xb, xn, cx, nb from the planes) at deopt, (b) hot
  unit twins with `xbp(s, b, nz)` -> cold b: `if nz { deopt }`, hot b: dropped, `xbc` -> cold `false` / hot `true`, (c) FOLD: in a twin, `Qn::raw(s.qv<N>, s.qx<N>)` of a cold variable N that no hot twin of the
  closure stores -> `Qn::raw(s.qv<N>, 0)` (the "never stored by a hot twin" condition is needed: a hot unit may make X into a cold variable and a later unit of the same cluster reads it), (d) DEMIX: a cold unit
  of a hot cluster runs `_f` when none of the variables it stores is hot. (a)-(d) are the next lane; the machinery in this branch (invariant, deopt, switching, fuzz, tests) is what they plug into.
* Build time (Vortex, self-profile line): base `instrumented 129.7 s + profile 125.2 s`; tiers `~196 + ~167 s` in the first measurement (machine loaded by the corpus runs; twin source is +20 % functions: 1079 cluster twins, 73 callee twins, 19 walk twins, 3 clocked-run twins).
  BlackParrot: 948 cluster twins, 8 clocked-run twins.
* Executed bytes were not measured.

## 4. Corpus

Full `xspec` (252 tests, 2 ignored), each reducer also run with `--x-initial 0`, `CARC_TIER_EVERY=2`:
* run B: `CARC_TIER_REGION=rand:5 CARC_TIER_FUZZ=2 CARC_TIER_HOT=slow` (hot cluster twins + cold twins): **249 passed, 1 failed** (source-count test, below);
* run C: `CARC_TIER_REGION=allcold CARC_TIER_FUZZ=1` (maximal deopt stress): **247 passed, 3 failed** (all source-count/budget tests, below);
* default off, `CARC_XB_CHECK=1`: **250 passed, 0 failed** (default output unchanged).
Failures found and fixed on the way: the restart-from-bit-0 order bug (`xspec_cluster_epi`); constants applied to clusters that can make X (Vortex `Final state of memory is incorrect`).
Failures that are not divergences (they count source text): `clocked_unit_arms_have_an_x_free_branch_behind_one_guard` ("16 branches with it, 16 without": the twins duplicate and fold guards) and
`selection_forwarding_reads_the_source_bits_and_keeps_the_x` ("2 reads of the wires") and `the_x_free_arm_copies_share_a_code_budget` (a code-size budget over the generated source: the twins add arm copies). No output divergence remained in either run.

## 5. Other things found

* BlackParrot's self-profile build was broken on main (`unresolved import n_cK::XR_VARS`: the cross-crate import of the xres recorder's `#[cfg(carc_xres)]` statics): fixed in `crates.rs` (imports of `XR_VARS`, `xr_*`, `xres_*` carry the cfg).
* Units with a four-state-only body (v10-light: `u0_3476`, 1.1 G on Vortex) are plane code in every tier and are hot by construction here (they name no `_f`).

Reproduce: build 1 with `CARC_XRES_SAVE=<file>` (or take `x.vortex.hello.e8.txt`), build 2 with `CARC_XRES_IN=<file> CARC_TIERS=1 [CARC_TIER_HOT_EXTRA=<names>]` in the environment of the harness; run with `CARC_TIER_STATS=1`.

## 6. Merged-main levers (v10-light, v10-light2: HOTX, STORE, DEMOTE, FOLD, DEMIX)

Not applied (main was not merged into this branch). In the exact model each is justified by the invariant: STORE is the deopt check (`x == 0`, then a value-only store) in the hot-unit twin; FOLD/DEMOTE need the "no hot twin of the closure stores this variable" condition of section 3; the cold clocked arms' two-state shape (+1.4 G on Vortex) is the largest remaining lever and is where this lane's cold arm twins stop (they keep the LRM arm text with constants).
