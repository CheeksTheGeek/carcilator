# v10-flake: two self-profile tests failed in the parallel run only

## Symptom

`cargo test --release -p carcilator --test selfprofile -- --test-threads=2` failed
`the_instrumented_and_the_profile_build_give_the_generated_crate_the_same_hash` and
`the_recorder_is_compiled_into_the_instrumented_model_only_on_request`: the `CARC_STEP_LOG` file was empty
although the build printed "self-profile: instrumented build".

## What the empty log means

The step log is written by the `RUSTC_WORKSPACE_WRAPPER` script (`STEP_WRAPPER` in `rust_run.rs`). An empty log with a
successful self-profile means the generated crates were compiled WITHOUT the wrapper. That happens in exactly one place:
`cargo_build_pgo` installed the wrapper only inside `if let Some(pre) = prebuilt` (the pooled-runtime branch). When
`rtpool::seed` returns `None` (or `CARC_NO_RT_PREBUILD=1`), the `else` branch took the old placement: the step's
`-C profile-generate=` / `-C profile-use=` went into `RUSTFLAGS`, for every crate, the runtime and the cold crates included.

Reproduced deterministically: `CARC_NO_RT_PREBUILD=1` + the two tests fails at selfprofile.rs:729 and :761 with an empty log,
exactly as in the report. (The pool-less path is also reachable without the env var: `seed` returns `None` when
the pool directory cannot be created, the pool build fails, or copying the pool entry into the target fails.)

## Product or test bug?

Product, but mild: the self-profile still worked in that path (the profile matched, `-C metadata` does not include
`RUSTFLAGS`), so it was not a silent disable like the earlier `-C profile-rustflags` bug. What was lost silently: the step
flags reached the cold (opt-level 0/1, `CARC_STEP_SKIP`) crates and the runtime too, the runtime was built twice (different
`RUSTFLAGS` per step), and `invalidate_hot` did not run. The two code paths also differed in what they measured, so the tests
(and any diagnostic using `CARC_STEP_LOG`) only held on one of them.

## Why the pool path was not taken in the parallel run (not proven)

I could not reproduce a `seed` failure with 2 test threads (three full-file runs, cold and warm pool, with and without
sccache all passed), so the individual failure is not pinned down. `copy_tree` failing in `seed` used to return `None` without a
message, which is the one place that hides its own cause; the candidates are a pool entry pruned or modified while the copy ran
(the pool in `~/.cache/carcilator/rt-pool` is shared by every lane and had 119 entries / 3.7 GB), a full disk, or a cargo failure
in the pool build (that one does print "carc: prebuilt runtime unavailable").

## Fix

- `rust_run.rs`: the step's flags, the wrapper install and `invalidate_hot` are computed before the pool decision; both
  branches use them. Without the pool the step flags go to the generated crates only (through the wrapper), as with it.
- `rtpool.rs`: a failing `copy_tree` in `seed` now prints "carc: prebuilt runtime unavailable ... copying <dir>: <error>".
- `tests/selfprofile.rs`: new test `the_step_flags_reach_the_generated_crates_through_the_wrapper_without_the_runtime_pool`
  (`CARC_NO_RT_PREBUILD=1`; red before the fix, green after); the two existing tests print the build log and the step log
  when the step log has no profile lines, so a recurrence names its own cause.
