# v10-build: where the `--binary` build spends its CPU, and what a safe cut is worth (-4.5 % to -39 % instructions, run speed unchanged)

Lane v10-build, base 0ebc4bc6. Question (user): beat Verilator on compiles as well as runs. Verdict: **not reached.** The default `--binary` build
(LRM, self-profile trained on `hello`) costs 11-15x Verilator's CPU seconds on the four big designs; the changes that keep run speed take 4.5-7 %
off the big ones and 39 % off Servant. The one lever that takes 27-35 % off (compile the four-state body crates once instead of twice) costs
3-10 % of run speed and is therefore opt-in (`CARC_PGO_SHARE_COLD=1`). Three build bugs were found on the way (section 6), one of which silently threw away the whole
profile.

Method. The harness flow (`tools/bench/rtlmeter_carc.py`, `NATIVE_ONLY=1 ONLY_BUILD=1`, `RTLMETER_COMPAT=0` = LRM default, `SELF_PROFILE_TRAIN=hello`), one
design per build, `systemd-run` slice with MemoryMax 30G, `taskset` on CPUs 6,7,22,23 (2 physical cores, 4 logical; that is **4 CPUs, not 2**: builds
need the parallelism, CPU-seconds are what the tables compare). New: `CARC_BUILD_PHASES=1` prints wall and CPU seconds (user+sys of the process and its children, `getrusage`)
of every step of the self-profile build. **The host was at load 20 for the baseline and 80-150 for the later runs**: wall and CPU seconds of
single builds are inflated by SMT and cache contention (EL2's identical flow measured 429 CPU-s at load 40 and 576 at load 140). Every claimed saving below is therefore
either a *paired* run (old and new flow back to back, user-space **instructions** by `perf stat -e instructions:u` over the whole build tree, which
does not depend on the load) or says it is not.

## 1. Baseline (the 0ebc4bc6 flow, plus the one-line fix of section 6.1 that BlackParrot needs to build at all)

Wall (s) / CPU (s) per step. "front+gen" = slang, elaboration, planner, emission (one process; for Vortex the 42 CPU-s include the 26 s of the runtime pool being built by the
prefetch thread on the cold pool, the warm value is 16). Peak RSS of the largest process tree.

| design | front+gen | instrumented build | train | merge | profile-use build | **total wall / CPU** | peak RSS | Verilator verilate + C++ (wall / CPU) | CPU ratio |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Vortex mini | 17 / 16 | 103 / 300 | 1 / 1 | 0 | 99 / 284 | **220 / 627** | 4.8 GB | 6.0 + 7.9 = 13.8 / 5.7 + 50.2 = 56 | 11.2x |
| BlackParrot 1x1 | 24 / 28 | 128 / 444 | 0 | 0 | 117 / 325 | **270 / 797** | 1.8 GB | 12.1 + 8.6 = 20.7 / 11.8 + 48.6 = 60 | 13.2x |
| VeeR-EH1 | 10 / 11 | 86 / 238 | 0 | 0 | 76 / 208 | **171 / 458** | 3.6 GB | 3.6 + 8.2 = 11.9 / 3.6 + 34.3 = 38 | 12.0x |
| VeeR-EL2 | 14 / 14 | 112 / 297 | 0 | 0 | 110 / 279 | **236 / 590** | 4.4 GB | 5.2 + 7.6 = 12.7 / 5.2 + 33.7 = 39 | 15.2x |
| Servant qerv | 1 / 1 | 14 / 35 | 0 | 0 | 20 / 52 | **34 / 87** | 0.5 GB | 0.1 + 4.1 = 4.3 / 0.1 + 18.2 = 18 | 4.8x |

(Verilator numbers: `/mnt/bulk/carc-bench/rtlmeter/work/<design>/<cfg>/compile-0/{_verilate,_cppbuild}/time.json`; its C++ build is parallel, so its wall is not comparable to a 4-CPU rustc build.)
Front end + generation is 3-8 % of our CPU; **92-97 % is the two rustc builds**, which are the same size twice (the instrumented one is 5-10 % dearer).

Generated source per crate (bytes) and rustc wall per crate (cargo `--timings`, instrumented / profile-use build, seconds, 4 CPUs):

| design | crates (source) | rustc wall per crate |
|---|---|---|
| Vortex mini | n_c0 2.4 M, n_c1 5.9 M (O1), n_c2 3.7 M (O1), **n_top 35.6 M (O3)** | instr: rt 9.5, c0 10.6, c1 20.0, c2 12.7, n_top 72 (starts after c1/c2: it imports them); use: rt 8.9, c0 2.7, c1 15.6, c2 10.0, n_top 46.5 |
| VeeR-EH1 | c0 1.6 M, c1 5.7 M (O1), c2 3.2 M (O1), **n_top 25.7 M** | n_top alone: 51 s wall / 125 CPU-s instrumented, 47 s / 108.6 CPU-s profile-use; c1 12.6 s / 33.5 CPU-s, c2 7.0 s / 18.6, c0 1.9 s / 2.8, rt 5.6 s / 17 |
| VeeR-EL2 | c0 2.3 M, c1 5.7 M, c2 5.8 M, c3 0.6 M, **n_top 33.8 M** | instr: c0 5, c3 4, c1 18, c2 21, n_top 70 |
| BlackParrot 1x1 | 13 library crates of 0.4-8.7 M (66 M in all; c2, c4, c12 at O0), n_top 1.5 K | instr: c5 25, c6 18, c7 14, c8 25, c9 32, c10 36, c11 28 (a dependency chain: the later crates wait for the front end of the earlier ones) |
| Servant | n_top 0.9 M | 14 s instrumented (rt included), 4 s profile-use |

Where the CPU goes inside the big crate (VeeR-EH1 `n_top`, `-Ztime-passes`, `-Zthreads=3`; `perf record` of the instrumented build: libLLVM 48 %, rustc 35 %, kernel 10.5 %):
parse 2.0 s, expand 1.1, resolve 2.4, type check 5.9, MIR borrow check 5.5, monomorphization collector 3.9, codegen to IR 1.3, LLVM passes 13 s wall (16 codegen units);
**47 s wall for 108.6 CPU-s** (profile-use), **51 s for 125 CPU-s** (instrumented: counters, the recorder tables, `--cfg carc_xres`). The link is 0.15 s (`run_linker`): `mold`/`lld` have nothing to win.
The top rustc symbols: `rustc_mir_transform::liveness::..maybe_suggest_unit_pattern_typos` 4.9-6.1 % (section 3, P), `FnCtxt::check_expr_field` 3.5 % (linear field lookup in the 1 500-field
state-group structs; not touched), LLVM `BasicAAResult::alias` 3.4 % and `MemoryDependence` 2 % (GVN/dse on 25 MB of straight-line code).

## 2. Levers, measured, ranked by CPU-seconds saved on VeeR-EH1 (458 CPU-s)

| lever | what it saves | run speed | status |
|---|---|---|---|
| **S** compile the opt-level 0/1 crates (four-state `u_s` bodies, start-up) once instead of in both builds | -123 CPU-s EH1 (458 -> 335), -219 Vortex (627 -> 408), -164 EL2 (590 -> 426); wall -23 to -27 % | **Vortex saxpy +9.7 % cycles (42.75 vs 38.96 G, 3/3 runs), EH1 +1..4 %** | opt-in `CARC_PGO_SHARE_COLD=1` |
| R the runtime (`carcilator-rt`, 17 CPU-s) taken from the pool in both builds, not rebuilt with the profile flags | -32 to -41 CPU-s per design | none (BP, Servant, EL2, EH1, Vortex equal) | **on** |
| THR `-Zthreads` 2 instead of 3-4 (whole EH1 profile-use build, 4 CPUs: 1 thread 172 CPU-s / 86 s wall, 2: 186 / 75, 3: 200 / 74, 4: 209 / 73) | -14 to -23 CPU-s per build | none | not changed: on a 32-CPU host the wall difference is unmeasured |
| P rename an unused function parameter to `_name` (rustc's unused-variable report is quadratic) | -27 CPU-s in EH1's profile-use build (149 vs 176, unpaired) | none (generated text differs by one `_`) | **on** |
| I instrumented build without inlining and vectorisation (`-C no-vectorize-slp -C no-vectorize-loops -C llvm-args=-inline-threshold=0`) | -9 to -16 CPU-s per design | none: counts unchanged (below) | **on** |
| F `-C llvm-args=-fast-isel -regalloc=fast` for the instrumented build | -6 CPU-s of 125 (backend only) | none | not taken (I covers more) |
| O2 instead of O3 for the instrumented build | -9 CPU-s of 125 | profile differs in 6 hash / 3 missing functions of 17 794 | not taken |
| mold / lld | 0 (link 0.15 s) | | no |
| `-pgo-cold-func-opt=optsize` (cheap build of what `hello` never ran) | LLVM 22 has no such option | | no |
| profile-use build reusing the instrumented build's front end | up to ~35 of the 108 CPU-s of `n_top` per build | `-C incremental` turns MIR inlining off (`Inline::is_enabled`) and re-partitions the code | not tried (changes the code) |
| fewer/larger or more/smaller crates, `codegen-units` | not measured | cross-crate inlining changes (v8-build3: +4.9 % instructions for a split EL2) | not tried |

Paired result of R + P + I (old = the final binary with `CARC_PGO_RT=1 CARC_KEEP_UNUSED_PARAMS=1 CARC_PGO_FULL_INSTR=1`, which is the old flow;
`perf stat` user-space instructions of the whole `carcilator --binary` process tree, G; CPU and wall at the (high, equal) load of the pair):

| design | old instr | new instr | change | old CPU-s / wall | new CPU-s / wall |
|---|---:|---:|---:|---:|---:|
| Servant qerv | 273.7 | 166.9 | **-39.0 %** | 71 / 34 | 43 / 22 |
| VeeR-EH1 | 2 004 | 1 858 | **-7.3 %** | 456 / 207 | 424 / 190 |
| Vortex mini | 2 623 | 2 475 | **-5.6 %** | 620 / 356 | 563 / 272 |
| BlackParrot 1x1 | 3 642 | 3 478 | **-4.5 %** | 849 / 409 | 794 / 314 |

(Servant gains most because its model is 0.9 MB: the runtime was 60 % of its build. Wall falls more than CPU because the runtime is no longer built in series with the design.
Unpaired runs at the end of the lane, load 120-150: EH1 418, Vortex 555, EL2 576, BP 809, Servant 42 CPU-s; they only show that the numbers move with the load.)

Run speed of the final binary against the baseline binary (`perf stat cycles:u`, CPU 7, 3 interleaved rounds, min, test scaled as in docs/spikes/v9-selfpgo.md, host at load 100+ so +-2 % is noise;
trained on `hello`; stdout md5 identical to the baseline's in every row; instructions equal to 0.05 %):

| design test | base cycles G | new cycles G | instructions G base / new |
|---|---:|---:|---:|
| Servant qerv dhry 1500 | 34.92 | 34.64 | 125.83 / 125.84 |
| VeeR-EH1 dhry 3000 | 23.95 | 24.28 (+1.4 %, noise) | 63.81 / 63.78 |
| Vortex mini saxpy 1 | 40.16 | 40.63 (+1.2 %, noise) | 81.85 / 81.84 |
| VeeR-EL2 dhry 3000 | 22.73 | 22.80 | 65.13 / 65.15 |
| BlackParrot 1x1 cmark 2 | 32.38 | 32.00 | 76.90 / 76.93 |

I's profile equivalence: on VeeR-EH1 the instrumented `n_top` with the cheap flags and with the default flags give profiles with the same 17 794 functions, 0 hash differences and
1 count difference (a timing-dependent counter); the final binaries have the same text size (`size`: 0xbdeae8) and the same instruction count to 1 000 in 7.5 G.

## 3. What was changed (all default on unless said)

* **R + the profile trap** (`rust_run.rs`). The self-profile steps' flags (`-C profile-generate`, `-C profile-use`, `--cfg carc_xres`) used to go through `RUSTFLAGS`, which reaches
  the runtime too: its fingerprint then differed from the pooled build and cargo built it (17-20 CPU-s) once per step. They now go to the generated crates only, through
  `RUSTC_WORKSPACE_WRAPPER` (a 10-line `sh` script `carc-step-wrapper.sh` in the generated workspace). **Two ways to do this look right and are wrong**, and the test
  suite did not notice either: (1) `profile.release.rustflags` (`-Z profile-rustflags`): the profile's rustflags enter cargo's `-C metadata`, hence the crate hash in every
  symbol name; the instrumented and the profile build then name their functions differently, the profile matches nothing, and `-pgo-warn-missing-function=false` says nothing:
  BlackParrot +36 % cycles, Servant +16.6 %, Vortex +31 %, EL2 +6.7 %, EH1 -2 % (the one design that does not need the profile); (2) a wrapper whose **path** differs between the two steps
  (a script in each target directory): cargo mixes the wrapper's path into `-C metadata` too (found by logging the two `rustc` command lines: `metadata=77b0..` against `metadata=c1d1..`). The script
  therefore lives in the workspace, one path for both steps. Because the flags are invisible to cargo's fingerprint, `invalidate_hot` drops the fingerprints of the packages that take
  the profile whenever the step changes (`<target>/.carc-step`). `CARC_PGO_RT=1` restores the old placement; `CARC_STEP_LOG=<file>` logs every compilation that takes the flags.
  Tests: `rust_run::tests::the_step_wrapper_adds_the_flags_to_the_crates_that_take_the_profile`, `a_changed_step_drops_the_fingerprints_of_the_hot_packages_only`, and
  `tests/selfprofile.rs::the_instrumented_and_the_profile_build_give_the_generated_crate_the_same_hash` (reads `CARC_STEP_LOG`, compares the `-C metadata` of both steps' `n_top`; red on both wrong variants).
* **P** (`tidy.rs::underscore_unused_params`, `CARC_KEEP_UNUSED_PARAMS=1` keeps the names). Of 46 319 functions in EH1's `n_top`, 1 518 have a parameter nothing names (`k: &mut Kernel<World>` of
  the 1 076 `dc<N>_x` and 361 `cra<N>_<M>`). rustc's liveness pass builds a "fully unused variable" report for each, and doing so scans every definition of the crate (the filter shows in the call
  graph as `AssignmentResult::report_fully_unused`; `--cap-lints allow` and the per-function `#[allow(unused_variables)]` do not stop it): 4.9-6.1 % of the CPU of the 25 MB crate. An identifier is
  renamed only when it occurs once in its function (a name inside a string counts as a use; `0..w` is the variable `w`, `x.w` a field). Test `tidy::tests::unused_parameters_get_an_underscore`.
  The first version missed `for i in 0..w` and broke the build of the instrumented model: the pattern is now in the test.
* **I** (`selfpgo.rs::Step::flags`; `CARC_PGO_FULL_INSTR=1` for the full pipeline): the instrumented build only has to count, and the counters are inserted per function before the inliner.
* `CARC_BUILD_PHASES=1`: `%Info: carcilator: phase <step>: wall .. s, cpu .. s` lines (`selfpgo.rs::Phases`).
* The skip message of a failed instrumented build now shows cargo's first `error` line instead of "cargo build of generated crate n_top failed:".

**S** (opt-in, `CARC_PGO_SHARE_COLD=1`; `lib.rs::pgo_plain_crates`, `low_opt_crates`): the crates the manifest builds at opt-level 0/1 and the crates they depend on take no profile, keep their `.carc_cold` section,
and both builds use one target directory, so cargo compiles each of them once. Only when the dependencies of the low crates are under a quarter of the source (BlackParrot: a start-up crate sits on
nearly everything, so nothing is shared there). Measured with the profile matching (after the wrapper fix): Vortex saxpy **+9.7 %** (42.75 against 38.96 G, 3/3 interleaved runs), EH1 dhry +1 to +4 %
(noisy), instructions +0.3 %. The slow bodies (`u<d>_<u>_s`) run a lot in a four-state design with X, and the profile's hot/cold function placement is what they lose (v9-bp5).
Not default: the rule of this lane is that run speed does not move. A tiered build (section 5) can use it for the crates that are cold by construction.
Test: `pgo_crate_tests` (low crates from the manifest, dependencies pulled along, the BlackParrot shape shares nothing, off by default).

## 4. What did not work (so that it is not repeated)

1. **Profile flags in the profile's `rustflags`** (to keep the runtime pooled): see R; it dropped the whole profile silently. Cost me the first two sets of numbers (the "+36 %" rows).
2. `-fast-isel -regalloc=fast`, O2 for the instrumented build, `-pgo-cold-func-opt`: section 2.
3. A bare `-Zthreads` cut: the saving (14-23 CPU-s) is paid back in wall on a many-CPU host; left alone.

## 5. Item 3: the tiered design's extra build (xres -> regenerate -> instrumented -> profile-use)

Measured pieces (EH1; Vortex in brackets where known): regeneration 8-10 s wall (Vortex 13-17 s, docs/spikes/v10-xres.md); the instrumented build 225 CPU-s / 83 s; the profile-use build 150-180 CPU-s / 70 s; **a build of the
same source at `opt-level=0` with `--cfg carc_xres` (everything, runtime included): 134.6 CPU-s (118.8 user + 15.8 sys), 68 s wall** (the runtime, 17 CPU-s, comes from the pool in the real flow).
Today's whole build is 424 CPU-s / 190 s. The sound flow of v10-xres section 3 (recorder build, regenerate, instrumented build of the *new* source, profile-use) is today + a recorder build (118-135 CPU-s,
+30 % CPU, +35 % wall) + the regeneration, and the tiered source is itself larger than today's (the design says 1.3x): about **+60 % CPU** against the budget of +20 %.

Proposal, in the order I would try:

1. **Do not compile the recorder at all: take the X region from the interpreter** (`carc-interp` runs the elaborated IR four-state by construction; `hello` is 0.1-0.5 s native). Zero rustc CPU for the region; cost = the interpreter's
   run time of `hello` (to be measured; v9-selfpgo's training budget is 10 s) and a check that its sampling points match the native recorder's (end of a static evaluation and after each settle round, v10-xres section 5; an interpreter
   has no such rounds, so the definition of "X-free after reset" has to be re-stated on the interpreter's own schedule). If that is not accurate enough, fall back to 2.
2. If the recorder must be compiled: ride it in a build that is needed anyway. With **both tiers always generated** (the 1.3-2x source of fourstate-tiers section 5) and the region given as *data* (a table read when the model is built,
   not a constant folded into the functions), the instrumented build can record the region **and** the profile in one run, and the profile-use build only changes the table: no regeneration, no second instrumented build.
   The table must be read through an opaque load (`black_box`/`static`) so that the CFG the instrumentation hashes is the same in both builds; `selfpgo`'s hash check above is the test.
3. Whatever remains cold by construction in the tiered source (tier-G clusters that run only in reset, the slow bodies of cold clusters) goes into crates at opt-level 1 that take no profile and are compiled once, which is exactly
   S: -27 to -35 % of the CPU at today's size. That alone pays for a +30 % larger source; **S is only safe for code that really is cold**, and today's `u<d>_<u>_s` bodies are not (Vortex +9.7 %).
4. Not to be done: regenerating between the merge and the profile-use build (v10-xres warns: the profile then misses exactly the code that changed), and putting any step flag into the profile's `rustflags` (section 3).

## 6. Bugs found in the flow (fixed here)

1. **BlackParrot 1x1 (any design cut into crates that has two-plane variables) did not build at all** at 0ebc4bc6: `use n_c1::{XR_VARS}` imports an item that exists only under `--cfg carc_xres`
   (`error[E0432]: unresolved import n_c1::XR_VARS`); the fallback normal build fails the same way. Fix: `crates.rs::use_lines` imports a gated item on a line of its own with `#[cfg(carc_xres)]`
   (f91510c9; test `an_import_of_a_recorder_item_is_configured_out_with_the_item`).
2. **The instrumented build of any design without two-plane variables failed** (`cannot find function xres_mid`): `stat.rs` emitted `#[cfg(carc_xres)] xres_mid(s);` in `static_eval` unconditionally and the definition
   only when the design has `xb` variables. Every self-profile of a two-state-only design silently fell back to the normal build; `tests/selfprofile.rs::a_bare_run_that_has_to_be_cut_is_not_used_but_one_with_args_is`
   and the new hash test were red on it. Fixed in `stat.rs` (the call follows the definition).
3. The profile loss of section 3 (no message at any level: a symbol-name hash mismatch looks like a profile that happens to be empty).

## 7. Checks

`cargo fmt --all --check` clean; `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit --exclude carc-sched --all-targets --release -- -D warnings` clean;
`cargo test --release -p carc-codegen-native --lib` 145 pass (the new `crates`, `tidy`, `pgo_crate_tests` among them), `-p carcilator --lib` and `--test selfprofile` (11 tests) pass,
`CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native --test xspec` 250 pass, 0 fail (2 ignored). Not run (lane rule): the regressions.

Files: `crates/carcilator/src/{rust_run,selfpgo}.rs`, `crates/carc-codegen-native/src/{crates,tidy,lib,coldsec,stat}.rs`, `crates/carcilator/tests/selfprofile.rs`. Scratch (not committed): `/mnt/ssd/carc-lanes/v10-build/`.
