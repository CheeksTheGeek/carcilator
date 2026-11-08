# v8-build4: the build-time items v8-build3 left (OpenTitan generator -8 s; small designs: nothing to win)

Lane v8-build4, base integ/v61 a7022773. Same method as v8-build3: CPUs 6-11 (`taskset`), `CARGO_BUILD_JOBS=6`, builds
capped at 16 GB, a fresh rustc target pool per build (so the runtime-crate build is inside every number), Verilator's
verilate + `make -j 6` on the same CPUs (with `CCACHE_DISABLE=1`: the first Verilator `make` I ran hit ccache and took
0.6 s). The host load was 13-21 throughout, so every number is an A/B taken back to back (A = a7022773 binary, F = this
branch). Result in one line: OpenTitan's generator is 8 s faster (source byte-identical), everything else is within noise.

## 1. Results

Build wall in seconds (generator + cargo, fresh pool). EL2 and Vortex: 3 A/F pairs; OpenTitan: one pair; XiangShan: two
pairs (the first F ran under a heavier load than its A, 219 s, so a second pair was run in the other order).

| design | A (a7022773) | F (this branch) | Verilator -j 6 (verilate + make) | build3 end state |
|---|---|---|---|---|
| VeeR-EL2 default | 29.7, 28.3, 27.5 (min 27.5) | 29.4, 27.2, 29.9 (min 27.2) | 5.7 + 8.4 = **14.1** | 28.3 |
| Vortex mini | 28.9, 28.3, 29.0 (min 28.3) | 28.1, 27.8, 28.2 (min 27.8) | 5.7 + 8.8 = **14.5** (verilate wall 14.9 under load; user 5.2 s) | 27.2 |
| OpenTitan default | 159.7 (generator 36.0) | **146.8** (generator 27.6) | 58.2 + 79.0 = **137.2** | 150.8 |
| XiangShan mini-chisel6 | 188.1, 188.7 | 219.2 (loaded), 190.3 | 512 (build3, not re-measured: 9 min) | 176.9 |

* OpenTitan: -12.8 s wall, of which -8.3 s is the generator stage (`sched-codegen` 36.0 -> 27.6 s), the rest cargo noise.
  It is now 1.07x Verilator's time on this load (was 1.06x: the Verilator side was 150.0 s in build3 and 137.2 s now,
  the host was quieter for it).
* XiangShan: the generator stage is 4.3 s shorter (36.3 -> 32.0), the cargo stage is what the load moves
  (136 s vs 172 s in the first pair); the second pair is 188.7 vs 190.3 s, i.e. no measurable change.
* EL2 and Vortex: no measurable change (1-3 % in either direction, spread between runs larger than that).

Run time, `perf stat -e instructions:u`, CPU 6, same inputs, stdout md5 equal in every row:

| design / test | A instructions | F instructions | F - A |
|---|---:|---:|---:|
| VeeR-EL2 dhry +iterations=400 | 10 181 181 443 | 10 181 181 054 | -0.000 % |
| Vortex mini sgemm +iterations=1 | 74 478 166 134 | 74 478 167 046 | +0.000 % |
| OpenTitan hello | 15 737 897 071 | 15 737 896 331 | -0.000 % |

## 2. Item by item

### 1. Dead constant bindings (commit 7a17b718): done, worth nothing measurable

`tidy::drop_dead_const_lets` (called from `tidy_parens`, so every crate written passes through it) removes
`let vN[: T] = <integer literal>;` lines that no other token of the same function names (a function = the text from one
column-0 `fn` to the next; a name bound twice appears twice and both stay; `.vN` fields are not locals). VeeR-EL2:
**17 155** of 186 419 `let` lines go (the brief's "42 000" counts every literal binding, including the 22 000 that are
used; only the unused ones can go without substituting the literal into its users). Unit test
`tidy::tests::drops_only_unused_constant_lets`. Switch `CARC_KEEP_DEAD_LETS=1`.

Measured on EL2's kept workspace, rustc only, pool warm, 4 back-to-back pairs: 22.1-23.2 s both ways, user CPU 66.5-67.8 s
without vs 66.2-66.8 s with (-1 %). rustc's phases (`-Ztime-passes`, EL2): parse 1.3, resolve 1.2, type check 2.9, borrowck
2.9, monomorphization collector 2.5, codegen 7.8, LLVM 11.7 + 6.5 waiting: a dead `let` of a literal costs MIR building
nothing visible. Substituting the *used* literal bindings too (21 900 of them) was started in a script and abandoned
(a mistake in my function-span regex broke the file, then the rustc run was stopped); not retried since the removal alone
showed the front end is not sensitive to this.

### 2. OpenTitan generator double work (commit 7d4e2fdb): done, -8.3 s, source byte-identical

Timeline of the base (seconds into the stage): per-Definition plan 4.7 s that always fails with "aliased port in the
static path"; flatten; flat plan: analysis 2.6, schedule 3.7, unit emission 6 s that fails on four units, schedule
again 2.5, unit emission again 12 s. Two changes:
* `plan_with` runs `walk` (the check that refuses an aliased port / instances with different children) before the analysis and
  schedule: it needs only the design. The failing per-Definition plan now returns at t+0.0 instead of t+4.7.
  `CARC_NO_EARLY_WALK=1` restores the old place.
* The four units that fail are `real`-valued continuous assignments (`non-bit value in the static path (real)`). The
  placement pre-scan (next to the `always @*` check) now flags a static unit whose body has a value of type `real` and
  returns before emitting any unit, so the first flat round costs the schedule only (the 6 s emission is gone). Same four
  units, same second round. `CARC_NO_REAL_PRECHECK=1` restores the old behaviour. A unit with `real` that the emitter
  would have accepted could only be made dynamic, which is always correct (the emitter has no `real` support at all).

Check: `CARC_KEEP_DEAD_LETS=1` generator output of F against the base: `diff -rq` of the whole generated workspace is empty;
the log shows the same four forced-dynamic units. What I did not do: cache the emitted unit text across the two rounds. The
emission also fills shared state (the function sink, `fn_io`, level fields, delayed-write sites) and depends on the
schedule (`cfwd`, clocked/other membership), so a cache needs a replay of all of it; the pre-scan removes the same 6 s
for this design with none of that, but a design whose units fail for another reason still pays the repeat.

### 3. Overlap the runtime-crate build with the generator: not done, not clean

Cargo timeline (EL2 base): deps 0.1-1.1 s, `carcilator-trace` 1.1-1.7, `carcilator-rt` 1.4-4.8 s (1.4 front end, 2.0
codegen), `n_top` starts at 4.8 s. `n_top` is a bin crate, so cargo waits for the full rlib of `carcilator-rt` (pipelining
on metadata only applies to lib-on-lib); that is the 4.5 s.

A background `cargo build` started before the generator finishes only helps if cargo then finds the dependencies fresh, and
what decides their fingerprint is known only after generation: `RUSTFLAGS` (`-Zthreads=N` depends on the biggest crate
and the crate count; `-C llvm-args=-unroll-threshold` on the single-crate marker), the `[profile.release]` of the
generated workspace (opt-level 1/2 by source size), and the workspace root (path dependencies hash their path relative to
it). A prediction that is wrong costs a blocking wait on the target-directory lock and a second dependency build. The lane
rule was "if it is clean in rust_run.rs / lib.rs"; it is not, so it is left. The clean version would be to make those
three inputs independent of the design (for example `cargo rustc -p n_top -- <flags>` for the per-crate flags and a fixed
profile for the runtime), which changes the code generated for the runtime crate and needs its own run-time measurement.

### 4. Other cheap front-end work on EL2 / Vortex: nothing found

Same kept-workspace method (rustc only, 3 pairs): removing the 17 000 `#[allow(unused_variables)]` function attributes
(the crate already has `#![allow(unused, ...)]`) gives 23.3/23.8, 25.3/23.0, 22.0/21.9 s (before/after): noise. What is left
of the 22 s is LLVM (11.7 s + 6.5 s waiting for the last codegen unit), the serial monomorphization collector (2.5 s),
type check and borrowck (2.9 + 2.9 s on 6 threads). The rest needs either lower optimisation (costs run time) or
splitting the crate (+4.9 % instructions, v8-build3 section 3). A single-crate design is within 2x of Verilator, and
the fixed 4.5 s runtime build is 15 % of it.

## 3. Checks

* `cargo test --release -p carc-codegen-native -p carcilator --lib --tests --no-fail-fast`: 106 test binaries, 0 failures.
* `cargo fmt --all --check` and `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit
  --exclude carc-sched --all-targets --release -- -D warnings`: clean.
* Scheduling filter (401 tests, `-j 6`): interpreter 268 pass vs 267 on the same set in `docs/regress-status-v2.tsv`,
  **0 pass -> fail**; native 284 vs 283 in `docs/regress-status-native.tsv`, **0 pass -> fail** (1 fail -> pass each, as in
  build3).
