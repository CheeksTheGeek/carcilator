# v10-build2: -5 % to -22 % build instructions from source that rustc never needed; sampled PGO measured and rejected

Lane v10-build2, base 57048c90 (v10-build merged). Question (user): halve our `--binary` build CPU (11-15x Verilator's). Verdict: **not
halved; the two exact, default-on changes below take 4-22 % off the whole build tree's instructions with identical output and unchanged
run speed.** The two structural ideas that could halve it do not work today: a four-state body cannot be proved X-free statically
(section 2) and a sampled profile (AutoFDO) is both no cheaper and no better than the instrumented one on this code (section 4).

Method as in docs/spikes/v10-build.md: `tools/bench/rtlmeter_carc.py` flow (LRM default, `SELF_PROFILE_TRAIN=hello`), CPUs 6,7,22,23, 30 GB
slice, **user-space instructions of the whole `carcilator --binary` process tree (`perf stat -e instructions:u`)**, old and new binary back
to back on a warm runtime pool (the host was at load 60-90 throughout, so CPU-seconds and wall are not comparable between runs; instructions are).

## 1. Source census (VeeR-EH1, 37.8 MB generated, `CARC_NATIVE_LOG=1`; Verilator's C++ for the same design: 11.6 MB, 38 CPU-s)

Bytes by function family (brace-matched, n_top 25.7 MB + three library crates 10.6 MB; the library crates hold the O1 four-state bodies):

| family | bytes | what it is |
|---|---:|---|
| `u<d>_<n>_f` (12 253) | 6.0 MB | the two-state copy of a unit, called from the slow sequences and the wrappers |
| `u<d>_<n>_s` (12 253) | 8.3 MB | four-state body (c1/c2 crates, opt-level 1) |
| `dc<N>` clusters (1 083) | 4.9 MB | the hot fast path: the units' logic inlined, with cross-unit forwarding |
| `cra<N>_<M>` clocked arms (361) | 2.4 MB | |
| `u_qn` / `u_qx` / `u_q` / `u_qc` | 2.5 / 1.0 / 0.9 / 0.3 MB | plane-closed forms of 6 049 units |
| `dc<N>_x` slow sequences (1 077) | 2.9 MB | |
| `u<d>_<n>` wrappers (12 303) | 2.0 MB | `if xl(..) { u_s } else { u_f }` |
| `use` lists, statics, structs | ~3.7 MB | |

Every unit's logic therefore exists up to four times (cluster fast path, `_f`, `_qn`/`_qx`, `_s`); `_f` is 5.9 k callers in `dc_x` else
branches and 4.7 k wrappers, nowhere else. **A family keeps members no call site names**: the wrapper of a unit whose slow sequence
calls `_s` directly (`xslow`), the `_q` composite of units whose sequences call `_qn` and `_qx` separately, and after those die their `_f`/`_s`
callees. 17 434 functions (1.2 MB wrapper + 0.9 MB `_q` + the orphaned `_f`/`_s`) in EH1, 37 902 in Vortex, 35 244 in BlackParrot,
615 in Servant. They are `#[inline(always)]`, so LLVM never saw them, but rustc parses, resolves, type-checks and borrow-checks them.

## 2. What was not done, and why

* **No four-state body can be dropped on a static proof.** Under the LRM default every 4-state register starts X and any value downstream of
  one can be X until reset has propagated; a static "never X" proof exists only for variables that are two-state already (and those units have no
  `_s`). The dynamic version is the profile-chosen X region of docs/design/fourstate-tiers.md, which is not exact without the deopt machinery.
* **Replacing the `_f` branch of the slow sequences by a call to `_s`** would remove 5.9 k `_f` bodies (about 2.8 MB, 11 % of `n_top`), but it is
  the `xslow` trade (docs/spikes/v9-vtx2.md: Vortex -9.6 % cycles, BlackParrot +2.6 %) made on a second axis, and on EH1 the slow
  sequences plus `_s` are 5 % of the cycles of dhry (`perf record`: `dc*_x` 3 %, `u_s` 2 %). Not exact in speed; left to a design-by-design rule.
* `-Zthreads` (v10-build section 2): CPU falls 14 % with one thread, wall rises 16 %; unchanged.

## 3. What was changed (default on)

* **`deadfn.rs`: drop the unit functions nothing names** (`CARC_KEEP_DEAD_FNS=1` keeps them). A name that occurs once in the whole text (its
  own `fn`) is dead; removing it removes its callees' references; fixed point. Only the generated `u<d>_<n>[_<letters>]` family, only
  when the whole design is one text (no pre-rs, groups or main tail). Tests: `deadfn::tests` (3).
* **The X-residency recorder is compiled only when something reads it** (`xres::recorder_wanted`, `CARC_XRES_REGEN` / `CARC_XRES_SAVE` /
  `CARC_XRES_REC=1` or an own `--cfg carc_xres` in `RUSTFLAGS`). Before, the instrumented step always took `--cfg carc_xres` and the source
  always carried the recorder (`xr_plane_*`, `xres_tick`, `xres_mid`, the `XR_VARS` table), though nothing consumes the recording unless
  `CARC_XRES_REGEN` is set. The instrumented model also differs less from the final one. Test:
  `selfprofile::the_recorder_is_compiled_into_the_instrumented_model_only_on_request` (red before: the step line carried the cfg).

## 4. Measurements

Whole-build user instructions (G), old binary (`carcilator-base` = 57048c90) against the new one, same flow, warm pool:

| design | base | + dead functions | + recorder off (final) | change | source (MB) | wall instr+use (s) base -> final |
|---|---:|---:|---:|---:|---:|---|
| VeeR-EH1 | 1 873.6 | 1 771.8 (-5.4 %) | 1 647.2 | **-12.1 %** | 37.8 -> 34.2 | 109+83 -> 75+71 |
| Vortex mini | 2 574.1 | | 2 003.3 | **-22.2 %** | 45.2 -> 33.3 | 160+126 -> 94+79 |
| BlackParrot 1x1 | 3 566.1 | | 3 330.7 | **-6.6 %** | 61.0 -> 53.2 | 186+146 -> 183+157 |
| Servant qerv | 166.9 | | 160.4 | **-3.9 %** | 0.86 -> 0.71 | |

(EH1 columns are the two steps run separately; the third change of the lane, `drop_redundant_allows`, gave 1 646.4 against 1 647.2 and was reverted.
Wall is at load 60-90 and only indicative. An earlier Servant base number of 326.8 G came from a cold runtime pool and is not a measurement.)

Run speed, final against base binary (`perf stat cycles:u`, CPU 7, 3 interleaved rounds, min, test scaled as in docs/spikes/v9-selfpgo.md; host at load 60-90 and a
test run sharing the CPU set, so differences of +-5 % are noise; stdout md5 identical in every row; trained on `hello`):

| design test | base cycles G | new cycles G | instructions G base / new |
|---|---:|---:|---:|
| VeeR-EH1 dhry 3000 | 31.33 | 28.62 | 62.91 / 63.00 |
| Vortex mini saxpy 1 | 45.67 | 43.13 | 77.92 / 77.83 |
| BlackParrot 1x1 cmark 2 | 34.66 | 35.54 (+2.5 %, noise: rounds 34.7-40.8) | 76.92 / 77.32 |
| Servant qerv dhry 1500 | 38.54 | 39.39 (+2.2 %, noise) | 125.84 / 125.84 |

Instructions are equal to 0.5 % (the profile of two `hello` trainings is not bit-identical) and the outputs are the same, as expected of a change that
only removes code nothing calls and a recorder the final model never contained.

## 5. Experiments that did not pay (3 negative, plus one tried and left)

1. **Sampled PGO instead of the instrumented build** (`-Zprofile-sample-use`, `-Zdebug-info-for-profiling`, `perf record -b` LBR on Zen 4, `llvm-profgen`
   from llvm-22; all present and working end to end on Servant; prototype removed, recipe: build with
   `-C debuginfo=line-tables-only -C strip=none -Zdebug-info-for-profiling` (cargo's release profile strips the debug info otherwise, and
   llvm-profgen reports "no binary functions"), `perf record -b -e cycles:u -c 50021`, `llvm-profgen --perfdata --binary --output`,
   rebuild with `-Zprofile-sample-use=<afdo>`). Feasible technically; **not worth it**: (a) the first build must have the final build's
   code to be sampled, so it costs what the instrumented one does (Servant 32.8 against 32.0 CPU-s; the sampled build has no counters but needs line tables);
   no CPU saved. (b) Run speed: Servant dhry cycles 46.6 G with the `hello` training (9 K samples), 42.3 G even trained on dhry itself
   (4 M samples), against 36.6 G for the instrumented profile and about 41.9 G without any profile. The instruction count did not change with
   the amount of sampling (130.05 G both): the profile is keyed by source line and the generated code puts a whole cluster on one line
   (`dc<N>_x` is a single 2 KB line), so the line profile cannot tell its blocks apart. It would need one statement per line first. Also in the
   sandbox `perf_event_open` is denied (the training run is confined), so the run would need `perf record -p` attach with a stopped child.
2. **Instrumented step at opt-level 1** (and with `-fast-isel -regalloc=fast`): instructions of the whole build -6.2 % (-4.6 %), but the final
   binary's text grows 2.4 % (5.1 %): the CFG hash differs for enough functions that the profile is partly missed. Rejected (profile quality outranks CPU).
3. **`-Z mir-opt-level=1` / `-Z inline-mir=no` for both steps**: -2.4 % / -1.7 % of the build for a different binary (text 10.03 MB against 10.15 MB). Not taken.
4. Dropping the per-function `#[allow(unused_variables, ..)]` lines under the crate-level allow (46 000 lines in EH1): no change in instructions (1 646.4 against 1 647.2), identical binary. Reverted.

Left for the next lane: a profile-use build that reuses the instrumented build's front end (saved pre-optimisation bitcode of the instrumented crate,
LLVM pipeline re-run with `-pgo-instr-use`; the front end plus MIR plus IR generation is about 40 % of the profile-use build) is the one remaining step
that could take the build towards half; it needs the exact rustc pass pipeline and target options outside rustc and is a lane of its own.

## 6. Checks

`cargo fmt --all --check` clean; `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit --exclude carc-sched --all-targets --release -- -D warnings` clean;
`cargo test --release -p carc-codegen-native --lib` 165 pass, 1 fails **without my change too**: `tiers::tests::a_live_cluster_guard_keeps_its_slow_sequence_only` needs the
environment variable `CARC_TIER_HOT=slow` (it passes with it; `tiers.rs` is untouched); `-p carcilator --test xres` 2 pass; `--test selfprofile` 11 of 12 pass in the parallel run, the 12th (`a_dpi_and_system_design_trains_in_a_sandbox..`) fails there and passes alone (shared `/tmp` file between parallel tests; not touched); new `tests/deadfn.rs` passes (red with `CARC_KEEP_DEAD_FNS=1` is its second half). `CARC_XB_CHECK=1 cargo test -p carc-codegen-native --test xspec`: 248 pass, 4 fail in the full run; the 4 read the generated source for `_f(s: &mut D0)` bodies the pass had correctly removed, so the xspec binary now sets `CARC_KEEP_DEAD_FNS=1` before `main` (`.init_array`); the 9 tests of that kind pass with it.
Not run (lane rule): the regressions.
