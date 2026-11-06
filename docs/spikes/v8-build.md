# v8-build: compile time and build memory against Verilator

Base integ/v39, CPUs 24-27 (every build `taskset -c 24-27`, `CARGO_BUILD_JOBS=4`), builds under the
shared `carc-lanes.slice`, harness `tools/bench/rtlmeter_carc.py` with `NATIVE_ONLY=1` (script
`/mnt/ssd/carc-lanes/v8-build/rm.sh`). Numbers are build wall seconds of the whole
`carcilator --binary` (slang front end + our passes + Rust generation + `cargo build`), user and sys
CPU seconds, and the peak RSS `/usr/bin/time` reports for it (the largest process of the tree).

## 1. Where the time went

VeeR-EH2 hiperf (generated source 55 MB, 2.2 M lines, 67 000 functions, one crate; Verilator's C++ is
50 MB in 407 000 lines), baseline build 966 s:

| phase | seconds |
|---|---|
| slang front end + elaboration + passes + scheduling + generation (`CARC_GEN_ONLY=1`, stats stages) | 13 (of which front 7) |
| `cargo build` of the carcilator-rt crate | a few |
| rustc on the one generated crate | ~950 |

So our own passes are 1.5 % of the build; rustc is everything. `-Ztime-passes` on that crate
(`RUSTC_BOOTSTRAP=1 cargo rustc -- -Ztime-passes`) lists 1 027 s total but only ~170 s in named passes
(MIR borrow check 44 s, codegen_crate 34 incl. LLVM 29, type check 20, collector 7, resolve 6,
parse 5). The other ~850 s were in no listed pass and **sys time was 715 s of 1 133 CPU s**.
`perf record -C 24-27` showed the process in `kernel_init_pages`/page faults/`madvise`, and `gdb -p`
on the busy thread (five of six samples) showed:

```
SourceMap::span_to_prev_source  <-  UnusedParens::emit_unused_delims  <-  EarlyLintPass::check_expr
  <-  early_lint_checks  <-  lower_to_hir
```

`unused_parens` / `unused_braces` build their "remove these parentheses" suggestion with
`span_to_prev_source`, which **copies the whole file up to the span** (tens of MB, zeroed by the kernel's
`init_on_alloc`) for every hit, *before* any lint level is consulted, so `#![allow(unused)]` and
`-A unused_parens` do not help (tried: still 440 s in the early lint). Cost = hits x file position:
about 6 000 `unused_parens` hits (counted by `--force-warn` up to line 2.18 M of 2.20 M: 4 514 assigned
value, 824 block return value, 541 match arm, 72 `if` condition, 24 function argument) plus the
`unused_braces` hits ("unnecessary braces around block return value": `{ { A } }`, one per unit of
the group dispatch; not counted) cost 850 s, i.e. about 50-100 ms per hit at a 28 MB average offset.
An earlier pass (`tidy::strip_assign_parens`,
v8 era) removed only single-line `x = (a & b);`; what was left were `x = (match .. { A => (e), .. });`
(not stripped: commas inside braces), block tails `{ (a << b) }`, match arms `=> (e),`, `if (c) {`
and `{ { A } }`. (Found by `--force-warn unused_parens --force-warn unused_braces` on the generated
crate: it prints every hit with its kind.)

## 2. Changes (each with an A/B switch)

1. `tidy::tidy_parens` (commit ce63064; `CARC_NO_PAREN_STRIP=1` = the old pass only). Removes the
   parentheses of the five positions above and the redundant outer braces of `{ { A } }`, line by line
   with bracket matching (lines with a string or char literal are left alone; a tuple, a call, an
   operand or a cast keeps its parentheses). Unit tests `strips_block_arm_and_condition_parentheses`,
   `strips_braces_around_a_block_value`, `paren_tidy_keeps_what_matters`. After it the crate has
   27 `unused_parens` hits (assigned values with a string in the line) and 24 function-argument hits.
   rustc alone on the EH2 crate: **1 034 s -> 122 s** (sys 715 s -> 9.5 s).
2. rustc's parallel front end (commit 34c4fac; `CARC_NO_RUSTC_THREADS=1` = off,
   `CARC_RUSTC_THREADS=n`): `cargo_build` sets `RUSTC_BOOTSTRAP=1 RUSTFLAGS=-Zthreads=n` (n = CPUs the
   process may use, at most 8) when one generated crate has at least 16 MB of source; a design cut
   into 8 MB library crates already runs one rustc per crate. Type check + borrow check of the EH2
   crate 63 s -> 23 s, rustc 122 s -> 87 s. Tried and dropped: `-C panic=abort` (85 s against 87 s,
   no gain).
3. The slang compilation is freed after elaboration (commit 9c3bed1; `CARC_KEEP_FRONT=1` keeps it):
   `main_rust` took the `sv_lang::Design` by reference and held it through scheduling and generation.
   Generator peak RSS (`CARC_GEN_ONLY=1`): BlackParrot 2x2 5 030 -> 3 432 MB (-32 %),
   EH2 hiperf 1 580 -> 1 196 MB. Tried and dropped (no measurable effect): `emit_with` taking the
   `Plan` by reference instead of a clone (5 030 -> 5 011 MB).

## 3. Results (build wall / user / sys s, peak MB; stdout identical to Verilator's on `hello`; EH2 also `cmark`)

Baseline = the same binary with `CARC_NO_PAREN_STRIP=1 CARC_NO_RUSTC_THREADS=1 CARC_KEEP_FRONT=1` (EH2: the
pre-change binary, same code path).

| design | baseline | + tidy_parens | + rustc threads (all three) | Verilator (verilate + C++ build) |
|---|---|---|---|---|
| VeeR-EH2 hiperf | 966 / 420 / 649, 7 030 | 136 / 211 / 12, 7 038 | **98 / 245 / 15, 7 278** | 27 + 40 |
| BlackParrot 1x1 | 455 / 312 / 235, 6 649 | 178 / 257 / 18, 6 635 | **153 / 299 / 20, 6 984** | 12.1 + 8.6 |
| OpenPiton 1x1 | 147 / 139 / 65, 3 416 | 75 / 108 / 5, 3 424 | **53 / 129 / 7, 3 587** | 23.3 + 7.2 |

Final binary (all three changes), harness rerun: EH2 hiperf 91 / 224 / 14, 7 307 MB; BlackParrot 1x1
139 / 267 / 19, 6 977 MB; OpenPiton 1x1 47 / 114 / 6, 3 588 MB (machine noise is +-10 %).
BlackParrot 1x1 `cmark` prints the same 50 lines with the old and the new build (md5 equal; it
differs from Verilator's output at baseline too, an existing item of docs/bench/rtlmeter.md).

OpenTitan hello (the one end-of-lane build, slice, CPUs 24-27): 585 s wall, 1 589 user, 313 sys CPU s,
peak 6.2 GB (v8-cal4, other base and load: 681 s, 7.5 GB). It is a split design (18 crates, the
largest 23 MB): `--force-warn unused_parens/unused_braces` on one 9 MB crate (n_c8) finds no hit and
its 50 s are 60 % LLVM at opt-level 1, so OpenTitan is LLVM-bound and does not benefit from changes 1-2.
There is no A run for OpenTitan (one build per lane).

Simulation (EH2 hiperf `cmark`, one run, CPUs 24-27, same Vsim before/after the change; stdout md5 equal):
16.23 s (old build) vs 16.17 s (new build); Verilator 59.4 s. The generated code differs only in
redundant parentheses and braces, so run time is unchanged by construction.

Peak memory: rustc is 7.0-7.3 GB on EH2 (3.3 GB after parse + expand + resolve of the 55 MB file,
+3.2 GB in MIR borrow check); `-Zthreads` adds 4 %. See section 4 for the generator.

## 4. Memory: where the big designs die

The OOM rows of docs/bench/rtlmeter.md for BlackParrot 4x4 and OpenPiton 8x8 end in our own generator
(last log line "flatten: 777406 static units" / "copy forwarding: 35203 variables"), not in rustc: designs
over 64 MB are cut into crates of 8 MB whose rustc stays below 4 GB (v8-cal4). Generator timeline for
BlackParrot 2x2 (RSS sampled each second): front end ends at 18 s with 2.2 GB (slang), the per-Definition
plan fails ("a unit of a child instance runs dynamically") at 21 s, the flattened design is planned
and emitted three times (3 s + 10 s each round: the cascade of excluded arrays) up to 4.8 GB. After
change 3 the same run peaks at 3.4 GB. BlackParrot 4x4 reached 17 GB in its second planning round
before my watchdog stopped it (the shared slice was at 61 GB: other lanes use 40-45 GB of the 60 GB, so a
4x4 generation of ~20 GB could not be tried safely). Not measured: whether 4x4 and HammerBlade 16x8 now
fit.

## 5. Not done
* The flat design is planned three times (excluded-array rounds) and held in memory beside the
  per-Definition one; each round recomputes the schedule. Reusing the schedule across rounds when only
  an array leaves the native fields would cut both time (about 20 s of the 60 s of BlackParrot 2x2's
  generation) and the peak.
* EH2's 87 s is now serial front-end work (parse 4 s, resolve 5 s, collector 6 s, LLVM wait 28 s).
* `-Zthreads` needs `RUSTC_BOOTSTRAP` on the pinned stable (rustc 1.97.1).

## 6. Validation
* `cargo test --release -p carc-codegen-native -- --test-threads 1`: 405 passed, 0 failed (the
  `static_path` binary sets environment variables and must run single-threaded; at `--test-threads 2`
  `array_loop_element_marks_cross_clusters` races on `CARC_CLUSTER` and fails, alone it passes with the
  switch on and off). New unit tests in `tidy.rs` (3). `cargo clippy -D warnings` clean on
  carc-codegen-native and carcilator.
* Scheduling filter (401 tests), native: 283 baseline passes -> 284, 0 pass->fail; interpreter: 267 -> 268, 0
  pass->fail (docs/regress-status-native.tsv, docs/regress-status-v2.tsv).
* `carcilator` crate tests were not run (touched: `cargo_build`, `main_rust` signature; both are
  exercised by every harness/regress build above).

# Round 2

## 7. Generator memory (BlackParrot)
* The slang compilation was already freed in round 1, but glibc kept the pages: RSS stayed at 2.2 GB
  (2x2) / 7.2 GB (4x4) after the drop (`CARC_NATIVE_LOG=1` now prints `mem <milestone>: rss`). A
  `malloc_trim(0)` right after it (`CARC_NO_TRIM=1` = off) takes 2x2 to 0.13 GB (4x4 to 0.15 GB)
  at the start of planning. The 2x2 peak does not change (3.35 GB: the front end's 2.2 GB peak is
  below the flattened design's plan + emission), so the win is for the big designs, where the
  retained front-end pages sat under the flat plan. BlackParrot 4x4, `CARC_GEN_ONLY=1`: the
  per-Definition plan (949 010 units, discarded: "a unit of a child instance runs dynamically") now ends
  at 2.3 GB instead of 7.8 GB, and the flat plan was at 9.9 GB and rising when my watchdog stopped it
  because the shared slice reached 62 GB (it never ran with less than 45 GB used by the other lanes);
  the previous binary was at 17 GB in the same round. Whether 4x4 completes is still unknown.
* The per-Definition plan is already dropped when flatten is chosen (it is an `Err`, nothing is
  retained). The analysis (`analyze_design`: sorts of accesses and the arc builder were 17 % of the
  generator's profile) is now shared by the array-exclusion rounds of one design
  (`stat::AnalysisCache`, `CARC_NO_AN_CACHE=1` = off): BlackParrot 2x2 52.9 s -> 48.5 s of
  generation, peak unchanged. The schedule itself cannot be shared: a round's excluded arrays move
  units to the event kernel, i.e. change the schedule.

## 8. OpenTitan: the 265-second type check
OpenTitan hello, start of round 2 (same binary family, CPUs 24-27): 662 s wall, 1 814 user, 353 sys, 6.0 GB; hello
2.67 s, 20.04 G instructions. Generated crates have no debuginfo (`debug = false`, `strip=debuginfo`).
Per crate (`cargo rustc -p n_cK -- -Ztime-passes`): the 8-9 MB crates take 45-55 s, 60 % LLVM;
**`n_c1` (23 MB) took 328 s, 265 s of it `type_check_crate`**, so one crate was the critical path of the
whole build. It holds the one `pub struct WI0` of the flattened chip: 177 000 `pub s<N>: BitVec`
fields, and 177 000 `addr_of_mut!((*p).s<N>)` initialisers: rustc finds a field by scanning the list
(the same effect `tidy::split_state` removes for `D<k>`).

Change (commit 8d58256): the hierarchy emitter groups the fields of an instance with more than 4 000
variables into sub-structs of 1 000 (`i0.g12.s34567`, group structs `WI0g12`; the initialisers write
`(*p).g12.s34567` in place). Off for `--vpi` / trace (they address `i<k>.s<v>`).
`CARC_NO_WI_GROUP=1` = one flat struct, `CARC_WI_GROUP=n` = group size. Test
`hier::big_instance_storage_is_grouped` (group size 1: grouped source equals the interpreter, the switch
gives the flat struct); the hier, model_tb, shared_tb and native_log tests also pass with
`CARC_WI_GROUP=2`.

| OpenTitan hello | before | after |
|---|---|---|
| build wall / user / sys | 662 s / 1 814 / 353 | **333 s / 802 / 75** |
| peak RSS | 5.97 GB | 6.02 GB |
| hello task-clock (1 CPU) | 2.67 s | 2.42 s |
| instructions | 20.04 G | 20.03 G |
| stdout (without `- ` lines) | md5 8373576493af | identical |

## 9. LLVM time, what does not help (on `n_c8`, 45 s at -O1, `cargo rustc` with a flag)
-Zinline-mir=no 45 s, -Zmir-opt-level=0 45 s, `-Cllvm-args=-fast-isel` 46 s, `-regalloc=basic` 45 s,
`-regalloc=fast` 42 s (-7 %), `-Copt-level=0` 16 s. The last is not usable: EH2 hiperf cut into 7 crates
(`CARCILATOR_SPLIT_MIN=1 CARCILATOR_CRATE_BYTES=8000000`) builds in 88.5 s at -O1 (cmark 17.6 s) and 79.9 s at
-O0 (cmark 269 s, 15x slower), so -O1 stays. A hand-written pass pipeline
(`-Cno-prepopulate-passes -Cpasses=...`) aborts on instcombine's fixpoint check.

# Round 3 (lane v8-split): the configs that could not build

All builds `rtlmeter_carc.py` `NATIVE_ONLY=1`, inside `carc-lanes.slice` with `MemoryMax=40G`, CPUs 28-31 (Vortex:
12-27), `CARGO_BUILD_JOBS=4`. "peak" is the harness's `/usr/bin/time` maximum resident set of the largest process of the
tree (the generator or the largest rustc), not the sum.

## 10. DPI designs are cut into crates (`CARC_NO_DPI_SPLIT=1` = the old single crate)
`crates.rs` already keeps `main`, `#[no_mangle]` exports and `#[used]` items in the binary crate. The only things
that stopped the split were three conditions in `lib.rs` (`em.uses_dpi`, `dpi_archive`, a non-empty `build.rs`
body): the exports sit in the binary and call library functions, the library crates reach C through the
`extern "C"` declarations of `mod dpi_c` (resolved by the final link, which carries the `build.rs` link lines of
the binary), and every library now depends on `carcilator-dpi`. Not covered: a Rust DPI module (`dpi_rust`,
`crate::dpi_user::..` is a path into the binary crate), still one crate.
Test `crates/carcilator/tests/dpi_split.rs` (two designs, a hierarchy with a `context` import and an export called from
C, and a flat one): forced into 22 / 15 crates (`CARCILATOR_SPLIT_MIN=1 CARCILATOR_CRATE_BYTES=3000`) the native
output equals the interpreter's and the unsplit native build; red with `CARC_NO_DPI_SPLIT=1` ("expected several
library crates, got 0").

| config | build wall | peak | hello | dhry |
|---|---|---|---|---|
| OpenPiton 4x4 (was one 334 MB crate, rustc killed at 40 GB) | 588 s | 5.0 GB | 6.49 s vs Verilator 8.29 (0.78) | 38.0 vs 50.4 (0.75) |
| OpenPiton 8x8 (1.36 GB source) | 2329 s | 18.8 GB | 79.3 vs 63.7 (1.25) | 221.8 vs 187.5 (1.18) |

stdout equals Verilator's for 4x4 and for 8x8 `hello`; 8x8 `dhry` differs in the order of two `$display` lines of
the same time stamp (harts 7 and 56; post-hook ok).

## 11. Arcs are not built by the generators (`CARC_ARCS=1` = old)
`Arcs::build` (the cone and leaves of every state unit: 1.69 M units on HammerBlade 16x8, killed at 40.9 GB) fills
`DefAnalysis::arcs`, which nothing outside the analysis tests reads. `AnalysisOptions::arcs` (default true, the
library API) and `AnalysisOptions::lean()` (what the three generator call sites use; `CARC_ARCS=1` re-enables).
Test `lean_analysis_skips_arcs_and_changes_nothing_else`. Census check, OpenPiton 2x2 `CARC_GEN_ONLY=1`: the
`schedule has` / `dynamic by first reason` lines are identical with and without (md5 of the census equal).
HammerBlade 16x8, generator only: 383 s, peak 14.9 GB (was killed at 40.9 GB). Full build 2102 s, peak 22.4 GB;
`hello` finishes in 276 s against Verilator's 24.2 s (11.4x slower; stdout lines equal as a multiset, the time-0
`instantiating` lines come in another order); `amoadd` did not finish in 10x Verilator's 188 s.

## 12. The idle generator beside rustc (`CARC_NO_TRIM=1` = old)
After `generate` the plan and the emitted text are freed but glibc keeps the pages, so the 12-20 GB generator
shared the cgroup with rustc. `release_free_memory()` before `cargo_build`: OpenPiton 2x2 1149 -> 171 MB, Vortex
huge generator 20 GB -> 1.4 GB while rustc runs. Vortex huge's first build died when rustc on the 142 MB crate
`n_c7` (a single strongly connected component, over the 8 MB budget) reached 20.9 GB beside the idle generator
(cgroup OOM at 40 GB); with the trim it builds.

## 13. The others, one try each (40 GB)
* XiangShan default-chisel3: generator passes copy forwarding (the old kill point at the 18 GB cap), builds in
  2783 s, peak 21.9 GB. `hello` does not finish in 1500 s (Verilator 14.5 s): gdb shows the sim thread in
  `static_eval -> dirty_scan` of a 1.65 M-unit static schedule, i.e. a run-time problem, not a build one.
* Vortex huge (with the section 12 trim): builds in 2640 s, peak 24.0 GB; `hello` 1440 s against Verilator's 1208 s CPU
  (1.19x), stdout identical.
