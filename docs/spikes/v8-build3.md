# v8-build3: build time of the native model against Verilator's (OpenTitan 252 s -> 151 s)

Lane v8-build3, base main ce2b9ee. Question: our total model build (generator + rustc) was about twice
Verilator's (verilator + make/g++) on mid and large designs (OpenTitan default ~264 s against ~130 s). Where does the
time go, and what can be cut without touching run-time speed?

All numbers: the same 6 CPUs (6-11, `taskset`), `CARGO_BUILD_JOBS=6`, builds capped at 16 GB, Verilator's
verilate + `make -j 6` on the same CPUs, one fresh rustc target pool per build (so the 3.5-4.5 s build of
`carcilator-rt` and its dependencies is inside every cargo number; a persistent `CARCILATOR_TARGET_DIR` pays it
once). The host is shared and its load varied between 12 and 26 during the lane (a rustc build of the same
workspace took 34 s and 50 s in two hours), so every comparison below is an A/B taken back to back; where a
number is a single run it says so. Tools: `--stats` (stage times), `CARC_CARGO_TIMINGS=1` (cargo `--timings`,
new), `CARC_NATIVE_LOG=1` (now with a time stamp on every milestone), `-Ztime-passes` through a re-run of cargo
in the kept workspace (`<Mdir>/.Vsim_rsn`).

## 1. Baseline, phase by phase (before any change)

Designs: RTLMeter OpenTitan `default`, VeeR-EL2 `default`, Vortex `mini`, XiangShan `mini-chisel6`.
Generator stages are `--stats`; "cargo" is the `cargo build` of the generated workspace; seconds.

| design | slang parse+lint | elab -> CIR | CIR opt | schedule + codegen | cargo (rustc) | total | CPU user+sys | Verilator verilate + make (-j 6) | CPU |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| VeeR-EL2 default | 0.9 | 0.4 | 0.1 | 1.7 | 33.9 | 37.0 | 77 | 5.4 + 8.5 = **13.9** | 38 |
| Vortex mini | 1.0 | 0.6 | 0.1 | 2.1 | 36.1 | 39.8 | 78 | 6.0 + 10.4 = **16.4** | 57 |
| OpenTitan default | 12.3 | 9.0 | 0.7 | 34.7 | 193.4 | 250.2 | 957 | 62.0 + 88.0 = **150.0** | 367 |
| XiangShan mini-chisel6 | 9.2 | 4.7 | 1.1 | 32.8 | 212.3 | 260.1 | 558 | 64.7 + 447.3 = **512.0** | 1 205 |

(On the first, quieter measurement OpenTitan was 251.7 s and XiangShan 279.5 s; the table is the A side of the final
A/B.) So at 6 CPUs XiangShan mini was already 2x faster than Verilator, the two small designs were 2.7x and 2.4x
slower, and OpenTitan 1.7x slower.

### 1.1 What rustc does (single crate: VeeR-EL2, 15 MB `main.rs`, 30 s)

`-Ztime-passes`: parse 1.1, resolve 1.1, type check 4.4, **MIR borrow check 7.1**, monomorphization collector 2.3,
codegen to LLVM IR 6.9 (overlaps LLVM), LLVM passes 10.3 + 5.6 waiting for the last codegen unit. The front end up to
the first LLVM work is serial: about 16 s of the 30 s. The crate was 15.1 MB, under the 16 MB at which
`-Zthreads` was switched on, so it ran single-threaded.
Before the crate there is a serial 4.5 s: `carcilator-rt` and its six dependencies build before `n_top` can start.

### 1.2 What cargo does (split designs: OpenTitan, 18 crates, 134 MB)

`cargo --timings` of the base build: the crates form a **chain**. Every function crate imports the crate before it,
so crate k+1 starts when crate k's front end finishes (cargo pipelines on the metadata) and nothing runs side by
side except the LLVM tails. Sum of the per-crate front ends: 175 s of the 194 s cargo wall. The user CPU was
859 s, i.e. 143 s on 6 CPUs: the build was bound by the serial chain, not by the CPUs, and one crate was 50 s alone
(`n_c1`, 20 MB: the 177 000-field storage struct `WI0` together with its constructor and the 23 init functions that
name it).
XiangShan mini (24 crates) has the same shape: 225 s of cargo for 100 s of CPU-per-core.

Sum over the crates of rustc's own phases for OpenTitan (wall of each phase; they include waiting for LLVM):
LLVM passes 178 + waiting for the last unit 124 + codegen_crate 55, type check 81, metadata encoding 34,
MIR borrowck 30, collector 22, macro expansion 21 (glob imports), resolve 20 + 12, parse 13, link 4.

### 1.3 What the generator does (OpenTitan, 35 s of "schedule + codegen")

From the new time stamps (seconds into the stage): first per-Definition plan 4.4 (it fails: "aliased port in the
static path"), flatten 0.7, `seqconst` 1.8, `guardq` 0.8, plan of the flat design **23.5** (analysis 2.1, schedule 2.6,
emission of the static units 5.0 in the first round which finds four units it cannot express, then the schedule again
2.6 and the emission again 11.0), emit 1.3, crate split 1.4, write 0.5. Plus slang 12.3 and elaboration 9.0 before it.
The stages are single-threaded (perf of the whole run shows no hotspot: `cfree` 4.6 %, `Sched::run` 3.4 %,
`getHierarchicalPath` 2.4 %).

## 2. What was changed (all behind a switch; run-time code identical or measured)

| # | change | switch (restores the old behaviour) |
|---|---|---|
| 1 | `-Zthreads` (rustc's parallel type/borrow check) from a 2 MB crate, was 16 MB | `CARC_RUSTC_THREADS_MIN_MB=16` |
| 2 | 3 front-end threads per rustc (not 6) when the workspace has more than 4 crates: crates build side by side and the extra threads only add system time | `CARC_RUSTC_THREADS=n` |
| 3 | crate packing: components in **level order** (a component's level = longest chain of components below it), and **tree pieces**: a function component that exactly one other component calls travels with its caller (the units of a chunk sit in the chunk's crate); a subtree over the budget closes its largest children as pieces; crates are cut at a level boundary when the next level does not fit. Crates of one level are independent, cargo builds them side by side | `CARC_NO_LEVEL_PACK=1`, `CARC_NO_TREE_PACK=1`, `CARC_NO_LEVEL_CUT=1` |
| 4 | an item only another crate names is `pub`; the rest keep the visibility they had in the single crate (`pub(crate)` for functions, which sit in `pub mod m<k>`): smaller metadata, internal linkage | `CARC_ALL_PUB=1` |
| 5 | a crate imports the items it names (`use dep::{a, b}`), not `use dep::*` of a crate with 100 000 public items | `CARC_GLOB_USE=1` |
| 6 | `WI<i>::new` of a chunked instance is the free function `wi<i>_new` (the `impl` had to live in the struct's crate, and it calls the init chunks, which name the struct: one 20 MB crate) | `CARC_WI_ASSOC_NEW=1` |
| 7 | cold by name (run once, built at opt-level 0 in crates of their own, separate from hot pieces): `static_settle` and its `setchunk_*`/`setcchunk_*` chunks, `wi<i>_new` (with `wi<i>_init_*` this puts the 177 000-field constructor at O0) | `CARC_NO_COLD_SETTLE=1` |
| 8 | the body of a settle loop is cut into chunks of at most 400 calls, and a snapshot of more than 64 variables is built by a function of its own (it was written twice in the loop function) | `CARC_NO_LOOP_CHUNKS=1` |
| 9 | instrumentation: `CARC_CARGO_TIMINGS=1`, `CARC_NATIVE_LOG` time stamps and the planner milestones, `CARC_SPLIT_DEBUG=1` (the cross-crate edges between neighbouring crates) | |

Why each (data):

* **1, 2.** VeeR-EL2 rustc alone, 6 CPUs, back to back: 49.4 s -> 32.9 s with `-Zthreads=6` (type check
  4.4 -> 2.8 s, borrowck 7.1 -> 2.7 s). The threshold of 16 MB left both 15 MB single-crate designs and every design
  cut into 8 MB crates on one thread. XiangShan mini, same workspace, only the thread count changed: 6 threads
  145.7 s, user 620 s, sys 71 s; 3 threads **127.5 s**, user 493 s, sys 29 s; 2 threads 136.2 s, user 474 s.
* **3.** The base crate graph of OpenTitan has 105 MB of 134 MB on one dependency chain; after packing in level
  order with tree pieces 70 MB (63 MB with the cold split), and the first five crates after the types start together.
  The shape of the call graph is units (shared by the settle, ico and eval chunk functions) -> helper functions ->
  chunks -> `run_dirty` -> `static_eval`, 14 levels, four of them heavy (OpenTitan: 120 000 components / 59 MB at
  level 2, 56 000 / 17 MB at level 3, 8 000 / 49 MB at level 5). A unit has several callers, so the tree rule alone
  only glues the units a chunk owns; the level cut is what keeps the unit crates independent of each other.
* **4, 5.** Summed over the crates, OpenTitan's `macro_expand_crate` was 21 s and `resolve_crate` 32 s with glob
  imports of 10-14 crates each; the generated crates re-exported every function through `pub use m<k>::*` as well.
  Together with 3 the user CPU of the whole OpenTitan run went from 859 s to 659 s (single run, loaded machine).
* **6, 7.** `n_c1` of the base build: 20 MB, 50 s (23 s front end, 27 s LLVM). After 6 its pieces are the 7 MB
  `wi0_init` crate (O0: 24 s of LLVM -> 6-11 s) and a 28 KB struct crate. 7 also turns the 218 + 138 settle chunks
  (332 000 lines, which LLVM at -O2 inlined every unit under: 30 s of LLVM) into O0 code; `start` calls
  `static_settle` once.
* **8.** One crate of OpenTitan (`n_c18`, 4.7 MB) took 52 s: a settle loop of 14 000 members (a 214 KB snapshot tuple
  written twice and 14 000 calls, every unit inlined into the one function): 20 s of LLVM on one thread. With the
  body in chunks the crate takes 24 s. `icoloop` is not executed by `hello` (not in the perf profile), the loop is
  rare; the chunk calls add 35 calls per iteration to 14 000 units.

Not changed: the opt level of any hot code (opt-level 2 for split designs up to 1.5 GB, 1 beyond), `codegen-units`,
the linker (mold is installed at `/usr/bin/mold` but the link is 4 s of 150 s; not used).

## 3. Results

Same 6 CPUs, A = base binary, F = this branch, back to back. Builds: VeeR-EL2 and Vortex mini three pairs
(min of 3 shown, the range in brackets); OpenTitan and XiangShan one pair each (cost: 4 min per build).
"cargo" includes the 4.5 s of runtime-crate dependencies in a fresh pool.

| design | A total | F total | A -> F | A cargo | F cargo | A CPU (user+sys) | F CPU | Verilator -j 6 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| VeeR-EL2 default | 36.0 (36.0-37.0) | **28.3** (28.3-28.9) | 0.79 | 33.9 | 25.4 | 77 | 86 | 13.9 |
| Vortex mini | 39.1 (39.1-39.8) | **27.2** (27.2-27.9) | 0.70 | 36.1 | 23.9 | 78 | 87 | 16.4 |
| OpenTitan default | 250.3 | **150.8** | 0.60 | 193.4 | 93.2 | 957 | 505 | 150.0 |
| XiangShan mini-chisel6 | 260.2 | **176.9** | 0.68 | 212.3 | 129.0 | 558 | 602 | 512.0 |

OpenTitan is now level with Verilator (150.8 s against 150.0 s; was 1.67x), XiangShan 2.9x faster than Verilator
(was 2.0x), VeeR-EL2 2.0x and Vortex mini 1.7x slower (were 2.6x and 2.4x). With a persistent target pool the runtime crates are cached and the two small designs lose another 4-5 s (not
measured separately: the rustc timeline of both starts `n_top` at 4.5-7 s).

Generator stages are unchanged (OpenTitan 12.2 / 9.3 / 0.7 / 35.2 s; the planner milestones are in section 1.3); the
whole gain is in cargo: OpenTitan 193 -> 93 s, XiangShan 212 -> 129 s, VeeR 34 -> 25 s, Vortex 36 -> 24 s.

Run-time speed (`perf stat -e instructions:u`, CPU 6, same Vsim as above; stdout md5 equal in every row, the `- `
footer lines left out):

| design / test | A instructions | F instructions | F - A |
|---|---:|---:|---:|
| OpenTitan hello | 15 756 890 497 | 15 754 057 476 | -0.02 % |
| VeeR-EL2 hello | 165 278 115 | 165 275 074 | -0.00 % |
| VeeR-EL2 dhry +iterations=400 | 10 521 793 546 | 10 521 789 873 | -0.00 % |
| Vortex mini hello | 1 823 525 701 | 1 823 524 391 | -0.00 % |
| Vortex mini saxpy +iterations=1 | 91 155 857 238 | 91 155 858 878 | +0.00 % |
| XiangShan mini hello | 2 112 817 148 | 2 112 884 168 | +0.00 % |
| XiangShan mini dhry +iterations=60 | 31 923 848 619 | 31 906 794 120 | -0.05 % |

(Two runs of the same OpenTitan binary differ by about 150 instructions, so the single-crate rows are identical.)
Cycles differ by -1.8 % ... +1.1 % between the two binaries in both directions (VeeR dhry -1.8 %, XiangShan hello
+1.1 %): machine noise, no trend.

An experiment that was **not** adopted: cutting VeeR-EL2 (16 MB) into 3-7 crates (`CARCILATOR_SPLIT_MIN=1
CARCILATOR_CRATE_BYTES=5000000`) builds in 23.7-24.3 s instead of 28.5 s, but dhry runs 11.04 G instructions instead of
10.52 G (+4.9 %): the split designs lose cross-crate inlining. Single crates stay single crates.

## 4. Tests

* `crates::tests::a_callee_with_one_caller_travels_with_it` (tree pieces: a unit with one caller goes with it, a unit
  with two callers is its own root, a subtree over the budget closes its largest child, a huge function is never glued).
* `crates::tests::only_what_another_crate_names_is_public_and_imported_by_name` (a function nothing else names is
  `pub(crate)` and not `pub`, no glob import of a dependency crate; with `CARC_ALL_PUB=1 CARC_GLOB_USE=1` the old text
  comes back). The first version of the visibility change left a function private inside its module and XiangShan
  failed to build (`make` called from the root); the test pins `pub(crate)`.
* `split::a_long_settle_loop_is_cut_into_chunks` (a settle loop of 70 members: the snapshot is a function, the body is
  in `lb` chunks with `max_ops_per_fn = 10`, native output equals the interpreter's with the production limit and with
  limits 1 and 7; red with `CARC_NO_LOOP_CHUNKS=1`).
* `cargo test --release -p carc-codegen-native -p carcilator --lib --tests`: 104 test binaries, 0 failures
  (`dpi_split` forces 22 / 15 crates through the new packing and equals the interpreter). `cargo clippy --release
  -p carc-codegen-native -p carcilator --all-targets -- -D warnings` and `cargo fmt --check` are clean.
* Scheduling filter (401 tests), `xtask regress` at `-j 6`: interpreter 268 pass against the baseline's 267 on the same
  set (docs/regress-status-v2.tsv), **0 pass -> fail**; native (`CARCILATOR_CODEGEN=native`) 284 against 283
  (docs/regress-status-native.tsv), **0 pass -> fail**. These tests build single crates, so they exercise the
  `wi<i>_new`, cold-name and settle-loop changes and the threads switch, not the multi-crate packing; that is
  covered by the crate tests, `dpi_split` and the two split designs above (OpenTitan and XiangShan mini produce
  the same stdout and the same instruction counts as the base build).

## 5. Not done, and what is left

* **Small designs are still 1.7-2x Verilator's time.** What is left of VeeR-EL2's 28 s: generator 3.1, runtime
  crates 4.5 (once per pool), then one rustc of 21 s: parse 1.1 + resolve 2 + type check 2.8 + borrowck 2.7 +
  collector 2.1 = 11 s serial, LLVM 10 s. Splitting costs +4.9 % instructions (above). Lowering the opt level costs
  run time. Generated-code idioms were not touched: the unit bodies carry unused `let vN = <const>;` bindings
  (42 000 of 186 000 `let` lines in VeeR, many unused) and one `'uN: { .. break 'uN; }` block per unit; removing them
  would cut MIR building and borrowck work but needs a liveness pass in the emitter.
* **OpenTitan: the generator is now 40 % of the wall** (47 s of 151 s: slang 12.2, elaboration 9.3, planner 23.5).
  The first per-Definition plan (4.4 s) always fails for a design that then flattens; the flat plan runs its unit
  emission twice (5.0 s then 11.0 s) because four units the emitter cannot express are only discovered during the
  emission; caching the emitted unit text across the two rounds, or running the emission on several threads (the emitter
  keeps state in `thread_local!`s, so this is not a small change), would take 10-15 s.
* **Peak memory with parallel crates.** The chain used to hold one rustc (about 1-2 GB for an 8 MB crate) at a time;
  now up to `-j` of them run together. OpenTitan and XiangShan stayed under the 16 GB cap at `-j 6` (largest single
  process 4.0 and 5.0 GB; sum not measured). The 400 MB-class designs (NVDLA, Caliptra, C910, BlackParrot 4x4) were not
  rebuilt: `CARGO_BUILD_JOBS` bounds it, and `CARC_NO_LEVEL_PACK=1` restores the chain.
* The runtime crates (`carcilator-rt` + 6 dependencies, 3.5-4.5 s) could be built while the generator runs; not done.
* `-Zthreads` is still enabled through `RUSTC_BOOTSTRAP=1` (stable toolchain).
* OpenTitan's crates at level 2-3 (59 + 17 MB of units) still dominate the LLVM time; the
  next lever there is run-time-neutral work in LLVM (`-C llvm-args`) or hotness-based opt levels, neither tried.
