# v6-codesize: where the generated Rust's bytes and build time go

Lane v6-codesize, main d21cb6d. Tools: `tools/codesize/{items,lines,dup}.py` (run on a generated `main.rs`).
Subject: VeeR-EL2 `default` (RTLMeter, `CARCILATOR_CODEGEN=native-only`, `--main --timing`), 12.7 MB / 441 680 lines
in one `c/n_top/src/main.rs`; the schedule says "no per-Definition static schedule (aliased port in the static
path); flatten: 18744 static units", so the whole design is ONE Definition (`D0`, 15 727 fields, 18 744 units).

## 1. Byte breakdown (EL2 default, 12 719 609 bytes)

| item | bytes | share | notes |
|---|---:|---:|---|
| static unit functions `u0_N` (18 744) | 6 718 342 | 52.8% | 360 B / 15.7 lines per unit |
| `dwN` activity dispatchers (245) | 1 811 781 | 14.2% | `match bit { n => { let o = s.vX; u0_N(s); if s.vX != o { s.dm[..] \|= .. } } }` |
| `wiN_init_N` (6, dynamic-world initialisers) | 1 162 687 | 9.1% | `BitVec::from_planes(..)` literals |
| other root items (main, World, consts, ...) | 695 951 | 5.5% | |
| `struct WI0` (16 525 fields) | 391 507 | 3.1% | one `BitVec`/`Vec` per dynamic variable |
| `impl D0` (`D0::new`, 15 733 field literals) | 356 617 | 2.8% | |
| `struct D0` | 312 061 | 2.5% | |
| `grpN_N` clocked groups | 235 858 | 1.9% | |
| `setchunk_N` + `icochunk_N` (77) | 380 828 | 3.0% | the same units called a 2nd and 3rd time |
| `pN` coroutine processes (49) | 162 536 | 1.3% | |
| the rest (loops, helpers, ...) | ~0.5 MB | ~4% | |

Inside the unit functions (6.68 MB, `tools/codesize/lines.py`):

| line kind | lines | bytes | share |
|---|---:|---:|---:|
| `let vN: T = <expr>` (op results) | 50 934 | 2 244 995 | 33.5% |
| fn header / `#[inline]` / braces | 66 258 | 814 400 | 12.2% |
| `let vN: T = s.vM;` (field loads) | 30 518 | 701 891 | 10.5% |
| `let vN: T = 0x..;` constants (many unused) | 25 353 | 568 107 | 8.5% |
| `s.vN = ..` stores | 18 257 | 484 647 | 7.2% |
| `let mut vN: T = 0;` (multi-block units' declarations) | 23 305 | 484 056 | 7.2% |
| `return;`, `blk = N; continue 'run`, `match blk` arms | ~45 000 | ~0.8 MB | ~12% |

Duplication (`tools/codesize/dup.py`): 16 155 of the 18 744 units are `#[inline]` (<= 40 ops) and each is
called from three places: its `dwN` arm, one `icochunk_N` and one `setchunk_N` (15 467 / 15 132 / 15 068 calls), so
LLVM sees about 3 copies of every small unit. Distinct unit bodies with field numbers normalised: 9 071 of 18 744
(4 218 with constants normalised too). That is the saving a per-Definition (instance-shared) layout could reach
for this flattened design: about 50% of the unit bytes, not 30x. The design is mostly a single core, so
instance sharing is not the main cause of the 30x gap to Verilator on EL2; verbosity and what rustc does with
it are.

## 2. Where rustc's time goes (EL2 default, stable 1.97.1, `-Ztime-passes`, 16 CGUs, opt-level 2)

Baseline: 8 m 31 s wall (508 s of rustc), of which **LLVM_passes 468 s (92%)**; the front end is 40 s
(type_check 12.9, MIR borrowck 7.4, codegen_crate 4.7). `user` 9 m 35 s is about equal to wall: the LLVM work
is on **one thread** (`opt cgu.03` = 365+ s) while 15 cores idle.

Experiments (same `main.rs`, all measured):

| variant | wall | what it shows |
|---|---:|---|
| baseline, `codegen-units=16` | 8 m 31 s | |
| `codegen-units=128` | 7 m 49 s | more CGUs do not help: one item dominates |
| every `#[inline]` unit made `#[inline(never)]` | 8 m 03 s | inlining 3 copies of the small units is NOT the cause |
| `D0::new` built with `write_bytes` + the 40 non-zero fields | 7 m 57 s | the 15.7k-field literal is NOT the cause |
| `World.i0: ManuallyDrop<WI0>` | **1 m 03 s** | the cause |

Unoptimised-IR instruction counts per function (`--emit=llvm-ir -Copt-level=0`): `drop_in_place::<WI0>` **231 321**
instructions in one function (one `invoke` with an unwind cleanup edge per field of the 16 525-field struct),
`D0::new` 31 904, `static_eval` 27 565, `wi0_init_N` 18 000 each, `grp8_N` 14 000 each; every unit is < 6 400.
The drop glue of the big per-instance storage struct `WI0` (all `BitVec`/`Vec` fields) is a single function that
no CGU split can divide; at opt-level 2 it costs ~7 of the 8.5 minutes.

## 3. What was wrong, in the order it was found (EL2 8 m 31 s -> 53 s; EH2 hiperf > 40 min -> 3 m 46 s)

Every line below is measured on the same machine (shared, load average 14-45 throughout, so absolute wall times are
pessimistic; CPU seconds and rustc `-Ztime-passes` are the robust numbers).

1. **Drop glue of a huge storage struct** (`hier.rs`, commit 053ecf2). A per-instance storage struct `WI<i>` with more
   than `GenOptions::no_drop_fields` (1024) fields is stored as `std::mem::ManuallyDrop<WI<i>>` in `World`. The world
   lives until process exit, so its heap is reclaimed by the OS; small structs keep their glue. EL2 rustc 8 m 31 s ->
   63 s (`drop_in_place::<WI0>` was one 231 000-instruction function that no codegen-unit split can divide).
2. **All-pairs set intersection in the ico/comb merge** (`stat.rs`, 8d10765). `both_owned` compared every step with every
   other with a `BTreeSet<String>::intersection`: 62 000 steps = 3.9e9 intersections, 16 of the 19 minutes the EH2
   hiperf generator needed. An index of writers per variable replaces it; the output is byte-identical (EL2 diffed).
   EH2 hiperf generation 16 min -> about 40 s.
3. **`unused_parens` lint** (`tidy.rs`, 7f8ce21). The generator wraps every sub-expression, so `let v: u8 = (a & b);`
   gives rustc's early `unused_parens` lint a hit; building the suggestion costs time proportional to the position
   in the file even though `#![allow(unused)]` is set. EL2 has 56 000 hits, EH2 112 000: EH2 default sat > 6 min in
   `early_lint_checks` (gdb on the compile thread: `emit_unused_delims -> SourceMap::span_to_prev_source`). A line
   pass strips the parentheses around a whole assigned value; 293 hits remain in EL2 (multi-line statements).
4. **Generator gaps that left a whole flattened design on the dynamic event kernel** (`stat.rs`, `fast.rs`, 3e15f13).
   C906 produced 106 MB of dynamic `BitVec` code (never built) because flattening was refused by, in order: a trigger on a
   265-bit value (now: wide edge triggers look at word 0, wide change triggers compare the words), a trigger on an
   unpacked array (now: `always @(mem[4] or ..)` samples the element, `@(arr)` samples a clone), and a variable
   written both blocking and non-blocking by static units (now: those units are replanned dynamic, like the "written by
   both dynamic and static code" case, instead of failing the plan). C906 is now 33 MB and builds in 4 m 32 s.
5. **Field lookup in very large structs** (`tidy.rs`, e2ccff0). rustc looks a struct field up by name in a list; the cost
   grows faster than linearly (synthetic, 60 000 accesses: 2.1 s up to 4 000 fields, 4.8 s at 15 000, 15.2 s at
   60 000). The flattened EH2 hiperf state `D0` has 60 000 fields and about a million accesses: type checking took
   170 of its ~400 s. `split_state` groups the `v<N>`/`n<N>` fields into sub-structs of 1 500 (`s.v7 -> s.g0.v7`,
   text pass, only when `main.rs` holds exactly one state struct with more than 4 000 fields, so never for the grouped
   per-Definition crates, whose struct and accessors sit together in a group crate) and builds all-zero groups with
   `zeroed()`: type check 170 s -> 28 s, the rustc total 261 s -> 195 s. The accessors are `s.vN`/`s.nN` and
   `<anything>.sd.vN` (the model class uses `self.w.sd.v0`; the first full regress found that miss in
   `t_benchmark_mux4k_onecpu`, `t_dump_dfg`, `t_math_synmul`, fixed in the next commit). `--trace` builds of a design
   that big take the event-kernel path (no state struct), so they are unaffected.

## 4. Results (this worktree, final commit)

| design | main.rs before -> after | build before -> after (gen + cargo) | peak rustc RSS |
|---|---|---|---|
| VeeR-EL2 default | 12.7 MB -> 12.7 MB | 8 m 31 s -> 53 s (< 2 min target met) | 2.4 GB |
| VeeR-EH2 default | 27 MB -> 27 MB | 38 m -> 1 m 54 s | 4.7 GB |
| VeeR-EH2 hiperf | 49 MB -> 48 MB | > 40 min (timeout) -> 3 m 46 s (< 10 min met) | 7.8 GB |
| XuanTie-C906 | 106 MB (dynamic) -> 33 MB (static) | never -> 4 m 32 s (< 10 min met) | 9.3 GB |
| BlackParrot 1x1 | 52 MB (dynamic) -> 51 MB (static) | never -> 8 m 24 s with `MemoryMax=20G` (OOM at 10 G) | 9.9 GB |
| OpenTitan | 493 MB, unchanged | rustc OOM at 20 G, unchanged | > 20 GB |
| XuanTie-C910, NVDLA | not built | flatten refused: "instances with different time units" | - |

Per-cycle speed: EL2 `dhry +iterations=100`, same machine and load, sequential: 7.48 s before the changes (7.58 s for
the d21cb6d build) and 7.5-9.5 s after (a 9.48 s vs 9.91 s pair under load 24), stdout identical; E902 hello 0.76 s
before, 0.74 s after, stdout identical to Verilator. EH2 default hello is byte-identical to the baseline native run
(both differ from Verilator by one `minstret`: v6-eh2's problem). C906 hello is identical to Verilator.

## 5. What is not done, and why

* **Generated size is still 30x Verilator's** (EL2 12.7 MB vs 0.42 MB). The bytes are in the shape of the code, not in
  instance duplication: 53.8% is 18 744 unit functions at 360 B each (an SSA `let` per op, unused constants 8.5%,
  zero-initialisers of multi-block units 7.2%, `blk` state machines), 15% the `dw` dispatchers, 9% the initialisers of
  the dynamic world. Sharing Definition code between instances would save about 50% of the unit bytes on EH2 (15 844
  of 38 828 unit bodies are distinct) and less on EL2; the rest needs expression folding (a single-use `let`
  chain per unit) and a smaller unit ABI. A first prototype of dropping the dead constants removed only 6% of the
  bytes. I did not do either: the targets that needed them (OpenTitan, C910, NVDLA) are blocked earlier (below).
* **OpenTitan, C910, NVDLA still do not build.** OpenTitan: the per-Definition static plan is refused ("aliased port
  in the static path"), `flatten` is refused ("DPI export outside the top definition": `export "DPI-C"` inside
  `prim_util_memload`/`ibex_if_stage`, one per instance) and the design runs on the hierarchical event kernel
  (`hier.rs`), which emits per-instance process code over `BitVec`: 39 379 instances, 288 000 process bodies,
  493 MB. C910 and NVDLA: `flatten` refused for "instances with different time units"; relaxing it to definitions that
  use time would give the static path, but 803 000 static units (NVDLA) at 360 B are ~290 MB of Rust: rustc needs about
  190 bytes of memory per source byte, so these need code sharing per Definition (design-v2 section 3.3) and
  expression folding first, not more flattening.
* **Memory** is the next wall for the designs that now build: rustc RSS is ~190 B per source byte (parse 46 B/B,
  front end ~140 B/B). BlackParrot needs 9.9 GB (OOM under the 10 G cap). Splitting the static partition into chained
  crates would bound it; `#[inline]` units have to stay in the crate of the `dw` function that calls them (making
  every unit `#[inline(never)]` costs +50% on EL2 dhry: 7.5 s -> 11.4 s), so the split unit is "a dw function plus the
  units it calls", with `World` kept out of the group crates. Not started.
* **BlackParrot hello stops at 210 ps** (`CCE PMA violation` assertion in `bp_cce_fsm.sv:420` during reset) where
  Verilator continues. It is the first time BP builds natively, so there is no baseline; suspects are the units this
  work moved to the event kernel (9 363 dynamic units) or reset-time ordering. Repro: `mk.sh`-style generation
  with `--top-module testbench`, `+define+BP_CFG_FLOWVAR=e_bp_multicore_1_cfg` and the RTLMeter `1x1` flags.
* C906 `memcpy` did not finish in 600 s (output so far is correct): simulation speed of the static+dynamic mix, not
  build size.

## 6. Reproducing

`tools/codesize/{items,lines,dup}.py <main.rs>` print the tables of section 1. Time a design with
`/usr/bin/time` around `CARCILATOR_CODEGEN=native-only carcilator --binary --main --Mdir <d> <rtlmeter flags>`; for the
rustc phases copy the generated `c/n_top` into a scratch workspace (the build deletes it) and run
`RUSTC_BOOTSTRAP=1 RUSTFLAGS=-Ztime-passes cargo build --release`. The sampling that found items 2 and 3 was `gdb -p
<pid> -batch -ex "bt 40"` on the generator and on the rustc compile thread (it has symbols).

## 7. Regression evidence

* `cargo test --release -p carc-codegen-native`: all suites green (new: `huge_instance_storage_is_not_dropped`
  (a lowered threshold gives `ManuallyDrop<WI1>`, the default keeps the glue, and the ManuallyDrop build prints what the
  interpreter prints), `triggers_on_wide_values_are_static` and `level_triggers_on_an_unpacked_array_are_static`
  (output equals the interpreter's and `last_static_units() > 0`), and the `tidy` unit tests (parenthesis stripping and
  the state split, including `self.w.sd.v3` receivers and a second struct that must stop the split)).
* Full native regress (4 524 tests, `CARCILATOR_CODEGEN=native`, -j 4, the binary before the receiver fix): 2 422 pass
  against the baseline's 2 425; the three that went from pass to fail were exactly the receiver miss above. After the fix
  a 606-test filter that contains them, every 8th passing test and every wide/array/trigger/sens/nba/event/level/edge/gate
  test: 606/606 pass natively (0 hybrid); the same filter under the interpreter (untouched by this lane) gives 588 pass and
  18 fail, no pass -> fail against `docs/regress-status-v2.tsv`. The full run printed "using the
  hybrid" 7 times (`t_class_new_noparen`, `t_event_class_fire`, `t_opt_split`, `t_sys_file_basic_mcd`,
  `t_sys_random_concat`, `t_sys_readmem_dyn`, `t_union_unpacked`: classes, unions, `$strobe` in a function, `$readmem`
  to a dynamic target), none near this work.
