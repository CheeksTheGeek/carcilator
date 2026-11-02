# v8-size: making OpenTitan, XuanTie-C910, Caliptra and NVDLA build

Lane v8-size, main 2356429. Scratch: `/mnt/bulk/carc-tmp/v8-size` (generated crates, logs, `gen.sh`/`run.sh`/`hello.sh`
drivers). All builds: `CARCILATOR_CODEGEN=native-only`, RTLMeter flags, CPUs 16-31 shared with another lane, one
`systemd-run` scope at `MemoryMax=20G`, `CARGO_BUILD_JOBS=6`.

## 1. Result

| design | generated Rust before -> after | crates (libs + bin) | wall, gen + cargo | peak scope memory | hello |
|---|---|---|---|---|---|
| XuanTie-C910 | 857 MB (hier) -> 232.6 MB (flat static path) | 30 + 1 | 1441 s (24 min) | 11.8 GB | **identical** to Verilator: hello 14.1 s (Verilator 1.96 s), memcpy 1070 s |
| OpenTitan | 498 MB -> 424 MB | 54 + 1 | 1117 s (18.6 min) | 14.8 GB | builds; not finished in 3000 s (Verilator 16.5 s) |
| Caliptra | 490.5 MB -> 284 MB | 36 + 1 | 1057 s (17.6 min) | 12.4 GB | builds; not finished in 1500 s (Verilator 3.4 s) |
| NVDLA | ~1.8 GB (hier) -> 1.51 GB generated, not built | 182 | - | - | - |
| VeeR-EL2 default (guard) | 12.7 MB, unchanged (below the 64 MB split threshold) | 1 | 51 s | 2.4 GB | hello identical 0.28 s; dhry identical, 789 s (RTLMeter 2026-11-02: 890 s) |
| XuanTie-C906 (guard) | unchanged | 1 | 410 s under load (bench 384 s) | 9.1 GB | identical |

The earlier failure was rustc OOM-killed at 20 GB on all four. Three of them now build inside the 20 GB / 40 min
target. Their `hello` runs are far slower than Verilator's: C910 finishes (7x slower), Caliptra and OpenTitan did not
finish inside the timeouts above (the interpreter also timed out on Caliptra `hello` at 180 s in the RTLMeter
2026-11-02 run). NVDLA does not build: see section 5.

## 2. Where the bytes were (generation only)

All four took the hierarchical event-kernel emitter (`hier.rs`), not the static path:

| design | why not static |
|---|---|
| Caliptra | `force`/`release` in the testbench disables the static partition for the whole design |
| OpenTitan | aliased port in the static path; flatten refused: `export "DPI-C"` outside the top (one per `prim_util_memload`/`ibex_if_stage`) |
| C910, NVDLA | aliased port; flatten refused: instances with different time units |

Item histogram (`tools/codesize/items.py`-style): process functions `pi<inst>_<n>` are 79-82% of every design
(Caliptra 156 361, OpenTitan 387 849, C910 530 829 of them, 1-2 KB each), then `ti` event-term functions 1-6%,
per-instance `WI<i>` struct + impl 4-10%, `start_p*` 2-5%.

## 3. Changes, in order of effect

1. **Time units in flatten** (`carc-schedule` `flatten.rs`): a definition under another `timescale` flattens when
   nothing in it depends on its unit (no `#` delay, no intra-assignment delay, no `$time`/`$stime`/`$realtime`/
   `$timeformat`/`$printtimescale`, no `%t`). C910 flattens (306 544 static units) and its generated source drops from
   857 MB to 232.6 MB; it is also the only one of the four that finishes `hello`. Test:
   `other_time_units_flatten_when_the_child_has_no_timing` (random hierarchies with every child at another unit,
   flat design equals the hierarchy). NVDLA flattens too, but see section 5.
2. **Crate graph** (`crates.rs`): a generated source of 64 MB or more (`CARCILATOR_SPLIT_MIN`) is cut into library
   crates of about 8 MB (`CARCILATOR_CRATE_BYTES`) along the items' own reference graph: top-level items by
   `modsplit::items`, `impl` glued to its type, an edge for every top-level name an item mentions (words in string
   literals and comments do not count: a `$display("start")` had joined every process into the start-up cycle),
   Tarjan SCCs, dependencies first. Packing is in three passes: types and constants, then functions, then cold code
   (start-up functions `start*`/`winit_*`/`consts_*`/`initi*`/`wi*_init_*`, `real_main`, and the model class), so the
   function crates depend only on the type crates and build in parallel (an earlier single-pass packing chained each
   crate to the one before it: one rustc at a time). `use`, macros and `thread_local!` statics are copied or moved as
   named items; everything is `pub`. A library item that needs something pinned to the binary (`main`,
   `#[no_mangle]`, `extern`, `#[used]`) refuses the split; DPI, VPI, a C++ main and extra dependencies keep one crate.
3. **Optimisation level of split designs**: the workspace profile is `opt-level = 1` (the runtime stays at 2): the
   same 8 MB crate took 257 s at -O1 and 673 s at -O2. Cold crates and any crate holding a function of 1 MB or more
   build at -O0: a crate with the model class instantiates the drop glue of the whole `World` (39 000 instance
   structs), which LLVM -O1's inliner turned into 21 GB (OpenTitan crate 51, 229 s then SIGKILL); at -O0 it is 25 s and
   1.7 GB. `RUST_MIN_STACK=1 GiB` is set for the generated build (rustc overflowed its stack on a 130 000-local
   function).
4. **A 65 536-entry RAM cleared by `'{default:'{default:8'h00}}` was one write per element** (`carc-elab`
   `pattern()`): one Caliptra process function was 65.9 MB / 1.31 M lines, 14% of the design. A constant default or
   replicated pattern over 16 or more elements now lowers to a fill loop. Test
   `large_default_pattern_is_a_fill_loop`. Generation time 297 s -> 62 s.
5. **Force-aware stores** (`body.rs`): a model that uses `force` spelled five lines (about 450 bytes) around every
   store; 242 000 of them were 112 MB of Caliptra. A bit-vector store is `k.store_f`/`store_fs`, a net driver store is
   `k.store_net_f`/`net::drive`/`net::drive_only` (carcilator-rt). Native regress `t_(force|tri|strength|inout|net|wire)`:
   90 pass, no pass->fail.
6. **Shared instance types**: instances whose `WI<i>` struct and impls are identical up to the name share one type
   (`pub type WI<n> = WI<first>`): OpenTitan 51 MB -> 8 MB of struct/impl text.
7. **`static_eval` of a design with thousands of clocked groups** (`evalsplit.rs`, hooked from `stat.rs`): C910's was
   8.4 MB / 130 000 locals in one function (rustc: SIGSEGV, then 16 min and 9 GB). Trigger and group flags move into
   two arrays and every 200 statements or `if g<N> {}` blocks become an `#[inline(never)]` function; the function is
   now 0.7 MB. Active above 3 000 groups plus triggers, so every other design keeps its exact output.
8. **Terms function of `always @(..)`** (`hier.rs`): declared every value and constant of the whole body (a 2 500-arm
   ROM `case` gave a 363 KB function for two terms); now only what the terms read.

## 4. Verification

* Native regress, scheduling filter plus `hier|param|generate|time|scale|interface` (885 tests): 622 pass, the
  baseline's 622, no pass->fail against `docs/regress-status-native.tsv`. Interp regress over the same filter plus
  `array|pattern|default|force` (1 027 tests): 664 pass = baseline, no pass->fail.
* `cargo test --release` for carc-codegen-native, carcilator-rt, carc-schedule, carc-elab at HEAD (8 `crates.rs` and 2
  `evalsplit.rs` unit tests among them); `cargo clippy --workspace -D warnings` clean.
* EL2 `hello` identical (0.28 s), C906 `hello` identical; the generated source of both is unchanged by the
  64 MB threshold.

## 5. Not done, and why

* **NVDLA.** The hier path generates 1.51 GB (182 crates), 3.6x OpenTitan's 424 MB, which took 18.6 minutes: about
  an hour, not built here. With flatten allowed the planner (`stat::plan` replans: "a variable written by both
  dynamic and static code", "nets driven by dynamic code leave the native fields", ...) did not finish in 2 h 45 min
  (11 GB, CPU-bound after the last "schedule has 441 769 static units, 263 488 of 705 621 dynamic" line); NVDLA is
  four-state heavy ("four-state value in the static path"). That planner is v8-speed's code.
* **Sharing code between instances of one Definition** (design-v2 section 3.3) was measured on the generated text but
  not implemented. With the instance number, cell ids and driver ids as parameters Caliptra's 156 707 process functions
  have 38 554 distinct shapes (340 MB -> 161 MB, 2.1x, because 151 MB are shapes that occur once), OpenTitan's 387 849
  have 61 094 (399 MB -> 79 MB, 5x before 388 k per-instance spawn wrappers). It needs per-instance storage reached
  through pointers (an aliased port points into the parent) and a per-thread parameter block in the kernel.
* **Run speed of the event kernel on these hierarchies.** Caliptra and OpenTitan `hello` do not finish in 40 / 15 min
  (gdb on the running Caliptra model: `settle` -> `notify_now_inner` -> `check_waiter` -> `BitVec::clone`, one clone per
  waiter per change). That is v8-speed's area.
* `export "DPI-C"` outside the top blocks flattening of OpenTitan (which would move it to the compact static path);
  hoisting it needs a scope-keyed export table.
* Caliptra's 2.4 MB `unique case` ROM function (`ecc_pm_sequencer`) is still emitted arm by arm; a constant-table
  lowering would shrink it 10x.

## 6. Edits outside the lane's owned files (for the integrator)

| commit | file | what |
|---|---|---|
| 017663d | `modsplit.rs` (v8-speed) | `items()` and `strip_prefix_attrs()` made `pub(crate)`; the only change |
| 340147c | `stat.rs` (v8-speed) | one call to `evalsplit::split` before `static_eval` is written (inactive below 3 000 groups + triggers) |
| 84f168a, f63b4ae | `carcilator-rt/src/native/kernel.rs` (v8-speed) | new `Kernel::store_f`, `store_fs`, `store_net_f` (about 80 added lines, no existing line changed) |
| 3e9cfae | `carcilator-rt/src/native/net.rs` | new `net::drive`, `net::drive_only` |
| 84f168a, 3e9cfae, f63b4ae, 9b46db8 | `body.rs` `store_core*` (force/store emission; v8-dumpforce may touch it) | the force-aware store text becomes one call |
| ce37995 | `carc-schedule/src/flatten.rs` (+ its test) | time-unit gate; the brief put timescale handling in carc-elab, but the gate has to sit where the refusal was |
| f452e1f | `carc-elab/src/expr.rs` (+ test, fixture) | fill loop for constant default patterns |
| a3334c9 | `hier.rs` | terms function declares only what it reads |

Two behaviour changes reach every native build, not only the split ones: `RUST_MIN_STACK` is set to 1 GiB for the
cargo run that builds generated crates (`build()` in `lib.rs`), and a design whose generated source is 64 MB or more
is split into crates built at `-O1` (cold and 1 MB+ function crates at `-O0`).

Verilator code read: none for the time-unit gate (V3Timing/V3Delayed were not read: delay scaling per module was not
implemented, see section 3.1; the gate refuses what it cannot scale); `V3Inline.cpp` as cited by `flatten.rs`.
