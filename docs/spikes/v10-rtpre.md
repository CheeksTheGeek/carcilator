# v10-rtpre: workspace-test failures of the full check on main b844cd62

Base cd2146f4. Two reds in the full check (`cargo test --release --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit --exclude carc-sched --no-fail-fast`); the 5400 s timeout in `selfprofile` was the same defect as the first one.

## 1. `rt_prebuilt::concurrent_builds_share_one_prebuilt_runtime`: two `libcarcilator_rt` rlibs in the design target

Cause: v9-o0hot made the hot crates (and the one-crate manifest) build at opt-level 3. A one-crate design's `[profile.release]` therefore had `opt-level = 3`, while the pool builds the runtime from `rt_pool_manifest()` at opt-level 2. Cargo mixes the resolved profile of a crate **and of its dependencies** into `-C metadata`, so the runtime (and libc, flate2, carcilator-trace, ... and the build scripts) had another hash in the design than in the pool: the seeded copy was ignored and the runtime compiled again (17-20 CPU-seconds per design, plus a second rlib; the instrumented/profile-use builds of the self-profile paid it too, hence the selfprofile timeout). Not a consequence of the runtime pool / wrapper / profile-flag changes; the test's assumption (one runtime rlib) is right and is kept.

Measured with `cargo build -v` (`-C metadata` of `carcilator_rt`): pool 8736..; design at opt 2: same; design at opt 3: different; a `[profile.release.package.carcilator-rt] opt-level = 2` override alone does not help (the dependencies still follow the base level); `[profile.release.package."*"] opt-level = 2` in the design manifest only helps if the pool manifest carries the same section, because the `"*"` override also reaches the build scripts (they then take opt-level 2 instead of the build-override default).

Fix (`carc-codegen-native/src/lib.rs`): `NON_MEMBER_PROFILE` (`[profile.release.package."*"] opt-level = 2`) is appended to `rt_pool_manifest()`, to the one-crate manifest (`workspace_toml`, when its level is not 2) and replaces the `carcilator-rt` override of the split manifest. Unit test `the_one_crate_manifest_keeps_the_runtime_at_the_pool_level`; `rt_prebuilt` green (2/2), `selfprofile` 13/13 in 42 s. The pool key hashes the manifest, so existing pool entries are rebuilt once.

## 2. `tiers::a_hot_arm_sets_the_shadow_x_bit_of_a_cold_target`: "entered tier S 1 time(s), the re-entry never happened"

Not a codegen bug (native equals the interpreter; the deopt happens: G->S 1, S->G deopt 1). The design `tiers_nba2.sv` can never re-enter tier S: `w[99:8] <= w[91:0] + 92'd3` is a 4-state addition, one unknown bit in `w[91:0]` makes the whole sum unknown, and the sum feeds `w[91:8]` again, so `w` stays unknown after cnt 6 for good. The test file (v10-nba) was never green on this assertion. Fix: the design flushes the wide register (`(cnt == 10) ? 0 : ...`). Green on cd2146f4+fix and on main af3761e2 (v10-carm merge) with the same file.

## 3. Whole workspace run

Run per test binary (`cargo test --release -p <pkg> --test <t>`, 1800 s each, CPUs 8-12,24-28). Every binary of every package in the set passed (carc-analyze, carc-codegen-native (xspec in two parts: 1800 s timeout at 239/254 tests, the other 13 rerun, all ok), carc-codegen-rt, carc-codegen-rust, carc-dpi, carc-elab, carc-front, carc-interp, carc-ir, carc-lint, carc-number, carc-opt, carc-options, carc-passtest, carc-schedule, carc-treediff, carc-util, carcilator-{dpi,rt,trace,vpi}, carcilator: 44 test binaries, lib, bins), doc tests included, except the two above (now fixed). Slow ones: carc-codegen-native `xspec` (~35 min), `random` (346 s), `static_path` (247 s), `evalsplit` (164 s). A single `cargo test --workspace` therefore needs a timeout of at least 90 minutes for the carc-codegen-native package alone; the 5400 s limit of the full check is tight even without the rebuild defect.

Last run on the fixed branch; fmt clean, clippy -D warnings clean on carc-codegen-native (all targets).
