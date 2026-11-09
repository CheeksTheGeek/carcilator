# v8-cold: feed rustc less source for run-once code

Lane v8-cold, branch `lane/v8-cold` from lane/v8-build4 d62a9d33 (integ/v61 + build4). Method as in v8-build3/4: CPUs 6-11
(`taskset`), `CARGO_BUILD_JOBS=6`, builds capped at 16 GB, a fresh rustc target pool per build, every build comparison an
A/B taken back to back (A = d62a9d33 binary, F = this branch), Verilator = verilate + `make -j 6` on the same CPUs with
`CCACHE_DISABLE=1`. The host carried load 12-21 from other lanes throughout, so single runs move by 10-20 %; each number
below says how many runs it is. Scripts and logs are in `/mnt/ssd/carc-lanes/v8-cold/` (not committed).

**Result in one line.** The constant initial storage of the big designs (`winit_*` / `wi<i>_init_*`: one `write` statement per
state field) was 11-20 % of the generated source and is now a hex table decoded by 60 lines of runtime code; the generated
source is 10-18 % smaller on all four designs, the single-crate designs build 14-23 % faster, OpenTitan and XiangShan 2-9 %
(their init code sat in side crates off the critical chain), and run-time instructions are unchanged on four of five tests
(-0.17 % ... +0.01 %). Vortex sgemm is +0.13 %, which is inside the +-0.6 % that moving a module boundary alone gives (section 5).
Nothing else that runs once is big enough to matter (section 6).

## 1. What runs once, and how much source it is

`census.py` classifies every `fn` of the generated workspace by name (all crates; `non-fn` = types, statics, impls).
Bytes of the generated source, base binary d62a9d33:

| design | total MB | constant storage init (`winit_*`, `wi*_init_*`) | settle at time 0 (`static_settle`, `setchunk_*`, `setcchunk_*`, `setloop*`) | `init<n>` (variable initialiser expressions) | `start`, `make`, `consts_*`, `wi*_new` | units `u<n>_<m>` (shared by settle and every cycle) | other per-cycle (`dc<n>`, `crun`, `icochunk`, ...) |
|---|---:|---:|---:|---:|---:|---:|---:|
| VeeR-EL2 default | 14.72 | **2.95 (20.0 %)**, 32 023 lines | 0.19 (1.3 %) | 0.02 | 0.01 | 5.51 (37 %) | 5.0 (34 %) |
| Vortex mini | 15.20 | **1.70 (11.2 %)**, 15 161 lines | 0.34 (2.2 %) | 0.05 | 0.02 | 6.49 (43 %) | 5.9 (39 %) |
| OpenTitan default | 126.63 | **20.53 (16.2 %)**, 177 515 lines | 1.67 (1.3 %) | 0.62 (0.5 %) | 0.24 | 50.0 (39.5 %) | 42.2 (33 %) |
| XiangShan mini-chisel6 | 140.24 | **15.57 (11.1 %)**, 225 665 lines | 1.37 (1.0 %) | 0.20 | 0.19 | 67.7 (48 %) | 43.2 (31 %) |

The remainder of each total is the non-function items (types, statics, impls: 4-12 %).

What each run-once function is:

* **`winit_<j>(p: *mut World)` / `wi<i>_init_<j>(p: *mut WI<i>)`**: write the initial value of every field of the storage
  structs, `max_ops` fields per `#[inline(never)]` function (`design::init_chunks`). All of it is constant: 99.9 % of the
  statements are `BitVec::zero(w)` / `all_x(w)` (variables) or `ops::fit(BitVec::from_planes(w, &[v], &[u]), w, false)`
  (parameters, localparams, constant-initialised state); the rest are `"P".as_bytes().to_vec()` strings, `f64`s and
  `vec![..]` of the same constants (Vortex ~100 of 15 000 statements, OpenTitan ~170 wide `from_planes` and ~70 `vec![..]` arrays of 3-170 elements). OpenTitan: 177 515 statements in
  60 functions, 20.5 MB. These are the functions v8-tier measured at 1-2 MB each with 0.1 % of the instructions.
* **`$readmemh`** costs no source: it is a runtime call (`memio::readmem(k, path, ..)`, 2-3 sites per design) inside a
  tiny `initial` process; the data comes from the file at run time. Memories themselves are zeroed allocations in the
  static state (`D0`, `std::mem::zeroed()` per group) with no per-element statement.
* **`init<n>`** (OpenTitan 2 665, 0.62 MB): the initialiser expression of one static (native-typed) variable; 2 642 of
  them are `v0 = 0x1u8; return bv(1, v0 as u128)`, a constant. `start` calls each once (`{ let v = init0(w, k); w.sd.g47.v0 =
  ub(&ops::fit(v, 1, false)) as u8; }`) next to the 50 `new_thread` lines of the `initial` blocks.
* **`static_settle`, `setchunk_<n>`, `setcchunk_<n>`, `setloop<n>`, `setsnap<n>`**: the time-0 settle of the static
  combinational network, a list of `u<n>_<m>(s);` calls (OpenTitan 263 + 18 chunks of 17 KB). The units they call are the
  same functions the per-cycle eval calls, so the run-once cost is the call lists (1-2.5 % of the source), not the units.
  v8-build3 already moves them to O0 crates.
* **`start`, `make`, `real_main`, `consts_*`, `wi<i>_new`**: sequencing; 0.1-0.2 %.

So "run-once" is 12-22 % of the source (EL2 21.5 %, Vortex 13.9 %, OpenTitan 18.2 %, XiangShan 12.3 %), and 80-93 % of that is the
constant storage initialiser.

## 2. How much of rustc's front end it costs

`cargo check` of the generated workspace (type check + borrow check, no codegen; `-Zthreads` as the build) with the bodies of one
class of run-once functions replaced by `{ loop {} }` (`stub.py`, signature unchanged, nothing else touched). The stubs are
the same names the census uses. Wall seconds, one value per run, fresh target dir each, in the order the runs were taken
(two passes, host load 12-21, so read the minimum and the median, not a single value):

| design | full | `init` stubbed (`winit_*`, `wi*_init_*`, `consts_*`) | `settle` stubbed | `init<n>` stubbed | all three |
|---|---|---|---|---|---|
| VeeR-EL2 | 13.3, 12.0, 12.2, 12.1 | **10.5, 9.3, 9.5** | 12.7, 12.3 | 12.2, 12.2 | 8.5, 9.2 |
| Vortex mini | 11.7, 12.8, 13.4, 13.5 | **10.3, 10.8, 10.8** | 11.9, 13.2 | 11.6, (18.6) | 10.8, 11.7 |
| OpenTitan | 65.5, 65.3, 62.0, (79.1) | 61.7, 64.3, 61.3 | (119, 124) | 62.7, 62.3 | (125, 118) |
| XiangShan mini | 116, 93.6, 95.9, 91.4 | 90.2, 87.0, 82.1 | (157, 145) | 124, 96.5 | (150, 123) |

* Constant storage init is **22 % (EL2) and 17 % (Vortex) of the front-end wall** of a single-crate design (user CPU -8 ... -12 %).
  In the split designs it is 6-8 % of the wall (-7 % of user CPU: OpenTitan 198-212 s -> 183-191 s): their init functions are in
  crates of their own (n_c8, n_c9, n_c12 at O0), which cargo builds beside the long chain, so removing them shortens the wall
  less than the CPU.
* Settle call lists and `init<n>` stubs are within noise on EL2 and Vortex (12.3 / 12.2 against 12.1) and on OpenTitan
  (62.3-62.7 against 62-65): no measurable front-end cost.
* The bracketed values are not trustworthy and are not used: stubbing `settle` made the OpenTitan and XiangShan checks
  **slower** (119-157 s) in every pass, and an `initblk` run on Vortex took 18.6 s. I did not chase it (a stub that makes
  `cargo check` slower is a property of the stub, for example rustc's handling of the diverging `loop {}` in a 14 000-call
  function, not of the generated code). The conclusion for settle rests on the EL2/Vortex rows and on its 1-2.5 % share of the source.

## 3. Constant initial state as data (commits fb6fb268, 3daca962, 1195a92c)

`design::init_chunks` keeps its chunking (same function names `winit_<j>`, `wi<i>_init_<j>`, same entries per chunk,
same call order) but the fields of a chunk whose initialiser is a constant `BitVec` are written by one call per group:

```rust
unsafe fn wi0_init_3(p: *mut WI0) {
    // carc-lines: 3003
    ops::init_bitvecs(std::ptr::addr_of_mut!((*p).g4) as *mut BitVec, "0001000a0106...");
    ... (statements of the fields that are not constants, unchanged)
}
```

* **Layout.** A group struct (`WG<j>` of the flat model, `WI<i>g<j>` of an instance) whose fields include `BitVec`s becomes
  `#[repr(C)]` with its `BitVec` fields first (`inittab::prepare_group`; fields are accessed by name, so only the position
  moves; a group of only `BitVec`s keeps its order). Slot `k` of the table is then field `k` of the group.
  `String`/`f64`/`Vec` fields of a mixed group keep their statements.
* **Table** (`inittab.rs`): hex of a byte stream of LEB128 records `skip kind w [w2] [value limbs] [unknown limbs]`; kinds:
  zero, `ops::fit(from_planes(w, ..), w2, false)` (w2 = w or another width), two-state value of at most 64 bits (the
  common case, 3-5 bytes), all-X, all-Z, all-ones. Only expressions that parse exactly (and whose limb counts are the
  width's) are tabled; anything else stays a statement. 177 515 OpenTitan statements become 1.5 MB of hex.
* **Decoder** (`carcilator_rt::native::ops::init_bitvecs`, ~60 lines, -O2, compiled once in the runtime crate): builds each
  value with the constructors the statement called (`zero`, `from_planes` + `fit`, `all_x`, ...; three direct
  constructors `zero_init`/`small_val`/`from_exact_planes` in `bitvec.rs` avoid the zero-then-fill of `from_planes`) and
  writes it into its slot. Four-state semantics are the constructors', not re-implemented.
* **Why hex in a string literal and not `include_bytes!`**: no new file in the generated workspace (the writer, the
  cross-crate packer and the VPI/trace patchers all work on text); a 2 MB string literal is one token for rustc.
* **Module-split weight.** The generator splits functions into `mod m<k>` blocks of 20 000 lines (`modsplit.rs`, and
  `crates.rs` for split designs). A table function declares `// carc-lines: <n>` (the lines of the statements it replaced) and
  both splitters count that instead of its newlines, so every other function lands in the same module as before (checked:
  the module of each of Vortex's 1 683 and EL2's 712 functions is identical to the base build). Section 5 shows why.
* Switch: `CARC_NO_INIT_TABLE=1` gives the old statements, the old group structs and the old module split.

Source after (bytes; EL2 12.04 MB, Vortex 13.64 MB, OpenTitan 107.89 MB, XiangShan 126.22 MB):

| design | total before -> after | constant storage init before -> after |
|---|---|---|
| VeeR-EL2 | 14.72 -> 12.04 MB (-18 %) | 2.95 MB / 32 023 lines -> 0.27 MB / 129 lines |
| Vortex mini | 15.20 -> 13.64 MB (-10 %) | 1.70 MB / 15 161 lines -> 0.14 MB / 216 lines |
| OpenTitan | 126.63 -> 107.89 MB (-15 %), 4.90 M -> 4.72 M lines | 20.53 MB / 177 515 lines -> 1.78 MB / 848 lines |
| XiangShan mini | 140.24 -> 126.22 MB (-10 %), 5.53 M -> 5.31 M lines | 15.57 MB / 225 665 lines -> 1.58 MB / 4 281 lines |

Tests (all red first: `CARC_NO_INIT_TABLE=1` makes each fail on the table assertion):

* `inittab::tests::expressions_parse_to_records`, `encoding_is_hex_varints_with_gaps`, `group_bodies_put_bitvecs_first`:
  the parser accepts exactly the constant forms, the byte layout is the documented one, a mixed group puts `BitVec`s first.
* `inittab::roundtrip::the_loaded_values_are_the_constructors_values`: 4 000 random records (width 0-300, values with bits
  above the width, unknown bits, a second width, every kind, gaps between slots) encoded, loaded by the real
  `init_bitvecs` and compared with `from_planes` + `fit` / `zero` / `all_x` / `all_z` / `ones`: width and both planes equal.
* `modsplit::tests::a_table_function_counts_the_lines_it_replaced`: the weight moves the module boundary.
* `hier::constant_initial_storage_is_a_table`: a two-instance design with 100-bit four-state parameters (with X and Z bits),
  a `bit [7:0]`, an `int`, a 131-bit two-state variable, a `string` and a `real` sharing groups with them; groups of 1 and 2
  fields (`CARC_WI_GROUP`) and `CARC_NO_INIT_TABLE=1`; native output equals the interpreter's in all three, the table and
  `#[repr(C)]` are in the source of the first two and not of the third.
* `hier::constant_initial_world_storage_is_a_table`: the same for the flat model's `WG<j>` groups (`CARC_WGROUP=1`), a
  statically scheduled design with 200-bit four-state state.
* The hier tests that set `CARC_*` switches now serialise on one mutex: `cargo test` runs them on several threads and the
  process-wide variables raced (my first full run failed one test for that reason).

## 4. Results: build wall

Build wall seconds, generator + cargo, fresh pool. F = this branch's final binary. Runs in the order taken.

| design | A (d62a9d33) | F | change (median) | CPU user A -> F | Verilator -j6 (verilate + make) | F / Verilator (A / Verilator) |
|---|---|---|---:|---|---|---|
| VeeR-EL2 default | 33.1, 33.0, 30.3 | **27.3, 25.2, 25.4** | -23 % (min 30.3 -> 25.2: -17 %) | 98 -> 77 s | 5.4 + 7.6 = **13.0** | 1.95x (2.5x) |
| Vortex mini | 29.9, 31.2, 30.8 | **25.2, 26.5, 26.5** | -14 % | 88-95 -> 82 s | 5.7 + 9.3 = **14.9** | 1.78x (2.07x) |
| XuanTie-E902 (extra) | 23.3 | 19.1 | -18 % (one pair) | 54 -> 46 s | | |
| OpenTitan default | 139.7, 140.7 (earlier session: 151.2, 150.8) | 139.5, 133.6 (earlier: 170.1 (loaded), 139.7) | -1.8 % ... -5 % | 445-450 -> 406-408 s | 59.6 + 76.4 = **136.0** | 1.00x (1.03x) |
| XiangShan mini-chisel6 | 184.8, 180.8 (earlier: 193.9, 219.2) | 156.9, 175.8 (earlier: 166.6, 186.7) | -9 % | 604 -> 493-552 s | 512 (build3, not re-measured: 9 min) | 0.33x |

The single-crate designs gain what section 2 predicts (the init functions were 17-22 % of their front end and ran at O2).
OpenTitan's gain is smaller than the 15 % source reduction because the three crates that held `wi*_init_*` were O0 side crates
beside the 14-level chain; its user CPU drops 8-9 %. The generator stage is unchanged (EL2 2.9 s, OpenTitan 47.7 s: the table
is encoded in the same pass). OpenTitan is now level with Verilator (136.5 s against 136.0 s).

## 5. Results: run time (exact `instructions:u`, CPU 6, same inputs, stdout md5 equal in every row)

| design / test | A | F | F - A |
|---|---:|---:|---:|
| VeeR-EL2 dhry `+iterations=400` | 10 182 425 879 | 10 183 573 822 | **+0.011 %** |
| VeeR-EL2 hello | 161 363 900 | 159 270 577 | -1.30 % (start-up: the table decodes faster than O2 statements ran) |
| Vortex mini sgemm `+iterations=1` | 74 476 679 585 | 74 575 163 066 | **+0.132 %** |
| Vortex mini hello | 1 321 752 769 | 1 321 431 614 | -0.02 % |
| OpenTitan hello | 15 738 248 575 | 15 711 842 759 | **-0.168 %** |
| XuanTie-E902 cmark | 11 236 541 121 | 11 235 550 141 | **-0.009 %** |
| XiangShan mini dhry `+iterations=60` (extra) | 28 022 251 506 | 28 016 625 779 | -0.020 % |

Four of the five required rows are inside 0.05 % (or better). **Vortex sgemm is not**, and the cause is not the table's
values or the start-up cost but where the code lands in rustc's code generation units:

* The first version of this change (no module-split weight) gave Vortex sgemm **+0.58 %** (74 911 082 776, reproduced by
  three rebuilds: deterministic) and hello +0.69 %. A perf diff of the two binaries shows the same generated hot
  functions but `Kernel::run`/`push_run`/`exec_item` inlined differently and `VecDeque<Item>::push_back`/`pop_front`
  and `BinaryHeap<Timed>::pop` out of line in F (+0.5 G instructions in those three, -0.3 G elsewhere).
* A build with the repr(C) group layout and the table switched off (a debug switch, since removed) gave 74 476 685 301 = A. So
  the table itself, not the layout, moved the number.
* **Control on the unmodified base binary**: changing only `CARC_MODSPLIT_LINES` (where the 20 000-line module boundaries
  fall; no semantic change at all) gives Vortex sgemm 74 428 720 365 at 19 000 (-0.064 %) and **74 913 403 724 at 21 000
  (+0.587 %)** - the same +0.58 % the table produced. Which side of the inlining decision a design falls on is decided by how
  rustc merges the module-sized units into 16 code generation units, and any change of the source set can flip it.
* So the weight (section 3) keeps every module boundary where it was; what is left (+0.13 %) is the changed size estimate of
  the one module that held the init functions. I did not tune it further: picking the split that makes one test look best
  would fit the lottery, not remove it. A fix that does (making the kernel's queue operations `#[inline]` so they do not depend on
  the unit they land in, or `codegen-units` per hot module) changes run time code of every design and is a lane of its own.

## 6. The rest of the run-once code (step 3): measured, not done

After the table the run-once code left is the settle call lists (1.1-2.5 % of the source, already in O0 crates since
v8-build3 for the split designs), `init<n>` + `start` (0.2-0.8 %), `consts_*`/`wi*_new` (0). Section 2: stubbing them changes
`cargo check` by nothing visible on EL2 and Vortex. Moving them to a cold O0 crate would save LLVM time only, and for the split
designs that is already the case; `init<n>` sits in a hot O2 crate but is 0.62 MB of 108 (0.6 % of the source, ~0.4 s of
OpenTitan's front end at 0.65 s/MB). I also built (and then dropped) the next cheap thing, emitting the 2 642 constant
`init<n>` of OpenTitan as literals in `start` instead of functions: it removes 34 650 lines, but it is the same kind of change
as the table (it moves the module boundaries of the hot functions after it, so it re-rolls the lottery of section 5) for
0.5 % of the source, and it would have needed the full A/B again. `init<n>` bodies are not always constant (they call
functions), and an automatic variable's initialiser is hot, so there is no safe "cold by name" rule for them either.

## 7. Checks

* `cargo test --release -p carc-codegen-native -p carcilator --lib --tests`: 106 test binaries, 663 tests, 0 failures (includes
  `dpi_split` through the multi-crate packing and the new tests above).
* `cargo fmt --all --check`, `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit
  --exclude carc-sched --all-targets --release -- -D warnings`: clean.
* Scheduling filter (`t_(order|latch|clk|gate|comb|always|delay|event|sched|loop|alw|assign|nba|timing|tri|strength|inout|net|wire)`):
  `xtask regress` at `-j 6`, 401 tests: interpreter 268 pass against
  267 in `docs/regress-status-v2.tsv` on the same set, **0 pass -> fail**; native (`CARCILATOR_CODEGEN=native`) 284 against 283 in
  `docs/regress-status-native.tsv`, **0 pass -> fail** (1 fail -> pass each, as in build3/4). These tests build single crates with small
  designs, so they exercise the unchanged paths (`CARC_WI_GROUP`/`CARC_WGROUP` shapes are in the crate tests); the table itself
  is exercised by the four big designs above (stdout md5 equal in every run row).

## 8. What is not done, and why

* Vortex sgemm +0.13 % (> 0.05 %): section 5; a measured code-unit artefact with a +-0.6 % spread, not a regression of the
  generated code.
* Strings, `f64`s and `vec![..]` constants of the storage structs keep their statements (about 100 of 15 000 fields on
  Vortex, 80 in OpenTitan); `Vec<BitVec>` array constants too.
* `init<n>` constants, settle call lists: section 6.
* The `settle`-stub slowdown of section 2 is unexplained.
* Peak memory, hybrid backend, the VPI/trace patchers: untouched. The `--vpi` and traced models keep flat fields and so
  never take the table path (their group structs are not created).

Files: `crates/carc-codegen-native/src/inittab.rs` (new), `design.rs` (`init_chunks`, `WG<j>`), `hier.rs` (`WI<i>g<j>`),
`modsplit.rs`, `crates.rs` (weight), `lib.rs`; `crates/carcilator-rt/src/native/ops.rs` (`init_bitvecs`), `bitvec.rs`
(three constructors used only by it); tests in `inittab.rs`, `modsplit.rs`, `tests/hier.rs`.
