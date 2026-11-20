# v10-big: NVDLA and XiangShan at the LRM default (four-state) build inside the harness budget

Lane v10-big, base 051c0ee8 (main after v10-nightly2). Machine: CPUs 13-15,29-31 (`CARGO_BUILD_JOBS=4`, slice `carc-lanes.slice`, 55 GB),
scratch `/mnt/ssd/carc-lanes/v10-big`. Builds are the harness' own command line (`tools/bench/rtlmeter_carc.py`, `RTLMETER_COMPAT=0`,
native-only, LRM default, self-profile trained on `hello`), run directly so the log is readable while it runs, and every full build
started from an empty runtime pool (no cached crates). NB: without `RTLMETER_COMPAT=0` the harness passes `--verilator-compat`, a
different (and, for NVDLA, much cheaper) build.

## 1. The failure, and why it was also the build time

`NVDLA:default` died with `static unit u0_21641 (Always, class Latch, writes [...r_nv_ram_rwsp_20x289.muxed_Di_w0]) cannot be emitted:
wide four-state value stored to a place that is not a two-plane variable`. That message is the LAST link of a chain:

1. NVDLA's RAM wrappers have `always @(dout[287:0] or muxed_Di_w0[287:0] or ram_bypass)`, a level term on a 288-bit constant part of a
   289-bit four-state variable. `Fast::trigger_read` handled a constant part of a two-plane variable only up to `MAX_QUAD` (64) bits:
   `static plan failed: trigger on a part of a four-state variable (level term ...muxed_Di_w0)`.
2. A failed plan replans with that variable kept out of the native fields. The next plan fails on the NEXT RAM instance
   (`r_nv_ram_rwsp_245x514`, `Data_reg_r0` of the `rws_256x512` banks, ...): **one RAM bank per round**, each round a full plan + emission
   of a 2 GB design (4 minutes at least, the first rounds 10 minutes). That is the harness' 5400 s timeout.
3. With the variable out of the native fields, the latch unit that stores the wide value into it (`muxed_Di_w0 = ...`) can no longer be
   emitted: "wide four-state value stored to a place that is not a two-plane variable". On a small reducer that is non-fatal (the unit
   is replanned dynamic); the whole-design run never got that far.

Fix (6583376a): `trigger_read` samples a wide constant part as a `[u64; kw(2w)]` of the value plane of the bits (low) and their unknown
plane (above), the same convention as the narrow case; a change of either plane is a change (LRM 9.4.2). Test
`crates/carcilator/tests/wide_part_trigger.rs`: a 100/129/289-bit variable with an `always @(.. or m[W-2:0] ..)` reader, X and Z in the
selected part and in the unselected bit; native-only (no hybrid fallback, log has no `trigger on a part` and no `wide four-state value
stored` line) == interpreter. Red against the old binary (`CARCILATOR_TEST_BIN=...`: the plan fails on the term), green now.
After the fix the NVDLA plan has exactly two rounds (the second only to put 748 units with "static function keeps a local between calls"
dynamic, an old and unrelated rule). The latch store itself needs no new native form: with the variable native it is a two-plane store.

## 2. Where the time went (NVDLA four-state, 1.98 GB of generated source, 207 crates)

| step | before | after | change |
|---|---|---|---|
| plan rounds | one per RAM bank (this lane saw 12+ before stopping) | 2 | 6583376a |
| front end + generation, CPU | 1 634 s | 575 s | c13a678c, 73d9bff8 |
| instrumented rustc, wall (4 jobs) | > 75 min, not finished (n_c96 alone 25 min, n_c138 > 16 min, n_c202 > 37 min) | 2 170 s | 672289f6, 4dc14cda |

### 2.1 Generator (perf, `--call-graph dwarf`)

* `qsplit::rewrite` rebuilt the `BTreeMap` of all split variables (100 000+ in NVDLA) for **every store statement** (it recurses on the
  stored expression) and `apply` once per text: 55 % of the emission time. `rewrite_in` takes the map; emission 630 s -> about 150 s
  (c13a678c; generated text byte-identical on the reducer).
* `plan_with` asked `!qsplit_vars().is_empty()` (which copies the whole set) per unit: 98 % of a 610 s stretch. `qsplit_any()` (73d9bff8).

### 2.2 rustc: three different pathologies

1. **One 300 KB function at -O2 (instrumented step): `n_c96` 25 min, 6 GB.** perf: 31 % `RAGreedy::selectOrSplit`, 27 %
   `SplitAnalysis::analyzeUses`, i.e. the register allocator on one huge live-range problem. The same crate with `-C opt-level=1`: **35 s**.
   (`-C llvm-args=-regalloc=fast` on top of -O2 just moves the time to `LazyValueInfo`.) The existing `BIG_FN_BYTES` rule (384 KB, from
   XiangShan's 544 KB function: 840 s at -O2, 49 s at -O1) was above this function. A design of >= 256 MB of generated items
   (`GIANT_DESIGN_BYTES`, `CARC_GIANT_DESIGN_BYTES`) now uses 128 KB (672289f6; test
   `a_giant_design_flags_a_crate_with_a_mid_sized_function`). Ordinary designs keep 384 KB. **Run-speed cost: not measured per crate (sections 3, 4: NVDLA and XiangShan run faster than Verilator).**
2. **The scheduler's `static_eval` (`n_c202`, 62 000 lines, 14 MB), opt-level 0: 30+ min, all of it rustc's type checker.** perf:
   80 % `ObligationForest::process_obligations`, called from `check_overloaded_binop -> resolve_vars_with_obligations`. Cause:
   `u8: Shl<?int>` has an impl for every integer type, so a shift by an unsuffixed literal (`(x as u8) << 1`, 14 000 of them in the trigger
   code) leaves an ambiguous obligation pending until the function's integer fallback, and every later binary operator re-scans the
   pending set: quadratic. Measured on the real crate source (type check only, `--emit=metadata`):

   | input | type check |
   |---|---|
   | first 3 000 `let tN;` lines, as generated | 64.8 s |
   | same, shift amounts suffixed `u32` | 12.7 s |
   | first 6 000 lines | 321 s -> 19.7 s |
   | whole function | not finished after 22 min -> **202 s** |

   Fix: `tidy::suffix_shift_amounts` (4dc14cda) gives `<< 3` / `>> 12` the amount type `u32` in every generated crate (string literals,
   comments, `<<=`, `0x..`, `1u8`, `1.5` untouched; `CARC_NO_SHIFT_SUFFIX=1` restores the old text; unit test with those cases). Semantics
   are unchanged (the literal fits any amount type; rustc's builtin-shift rule keeps the result type of the left operand). Two `xspec`
   tests matched `>> 40)` / `>> 32)` in the generated text and now match the suffixed form. The residual superlinearity (202 s for the whole
   function against about 80 s if linear) was not chased.
3. Everything else builds at 5-6 crates a minute on 4 jobs.

## 3. NVDLA: build budget and run speed (harness flow, `T_BUILD` 5400 s, 4 cores)

Two clean builds (empty runtime pool, `CARC_BUILD_PHASES=1`). The first (`filelist.abs` as the harness makes it) is the build the fixes
were validated on; it stalls in `hello` (see below), so the second uses the harness' `axi_memory.v` testbench copy
(`tools/bench/v9/NVDLA_axi_memory.v`, the `FILE_SUBST` of v9-nvp, LRM 6.8: the memory model's response outputs initialised) and is the one
measured. The v9 stall (`hello` prints `Iteration 0` and never reaches `$finish`) is exactly that missing testbench fix, not a
regression: with it `hello` finishes in 2.8 s.

| phase | build 1 (gates ran on the same CPUs) | build 2 (idle machine) |
|---|---|---|
| front end + generation | 575 s CPU (about 9 min wall) | 745 s CPU |
| instrumented rustc (205+2 crates) | 2 170 s wall, 7 557 s CPU | **1 743 s** wall, 6 332 s CPU |
| training run (`hello`) | 10.7 s | 4.1 s |
| profile merge | 2.1 s | 2.1 s |
| profile-use rustc | 2 087 s wall, 6 913 s CPU | **1 704 s** wall, 6 055 s CPU |
| **total wall** | **4 795 s** | **4 150 s** (user 12 360 s), peak RSS 21.4 GB (the generator) |

Before: the harness hit its 5400 s timeout in the plan rounds (this lane's own un-fixed runs: front end alone 1 634 s CPU, instrumented
step not finished after 75 min). The v9 build of the same design took 8 452 s on 8 CPUs.

Run speed, CPU 13 (sibling 29 idle), `Vsim +verilator+quiet [+iterations=1]` of the harness, Verilator's own `Vsim` of the same checkout
back to back (`/usr/bin/time`, user+sys seconds; stdout compared without the `- ` statistics lines):

| test | Verilator (s) | ours (s) | ours / Verilator | stdout |
|---|---|---|---|---|
| hello | 3.16 | 2.76 | 0.87x | identical |
| conv | 74.6 | 25.7 | **0.34x** | identical except 6 `$readmem ... more data than the specified range` warnings (documented since v9-nvp) |
| relu | 82.5 | 28.8 | **0.35x** | identical |
| pool | 82.5 | 34.1 | **0.41x** | identical |
| gnet | 63.8 | 155.5 | **2.44x (slower)** | identical |

`anet` (about 300 s in Verilator) was not run. gnet is the known slow one (v9-t0e: "5x slower per cycle than the other NVDLA tests, not
investigated"; it is now 2.4x slower than Verilator while the other four are 2.4-2.9x faster). Not investigated here either.

## 4. XiangShan mini-chisel6 (598 MB of generated source, 93 crates)

Before: harness `TIMEOUT` at 5400 s, no error. Static plan: one failure ("instances of one Definition with different children", old),
then the flattened plan; generation 230 s CPU. Everything was rustc, and the same two kinds of pathology as NVDLA, one more:

* `n_c9`: the 5.5 MB `dirty_scan_go` (the out-of-line body of `dirty_scan`; `dirty_scan` itself was already on the cold list) was built at
  -O1 as a "mid" function (< `MID_FN_BYTES` 6 MB): 35 minutes in the instrumented step. perf: first 99.6 % `computeExtTspLayout`
  (`-enable-ext-tsp-block-placement`, quadratic in the block count), with `-ext-tsp-block-placement-max-blocks=2000` 85 % `DominatorTree::dominates`
  in InstCombine: the function is just too big for -O1. `dirty_scan_go` is now cold huge code (opt-level 0) like `dirty_scan` (6af5894d;
  red/green in `a_moderately_huge_unit_is_not_built_at_opt_level_0`).
* `n_c58`: the 2.9 MB process `p3762` at -O1, over 30 minutes (36 % `LiveIntervals::extendSegmentsToUses`), once per build step. In a giant
  design a `p<N>` of 2 MB or more now takes the opt-level-0 path of the huge functions (bbfec674, `a_big_process_of_a_giant_design_is_built_at_opt_level_0`).
  The 4.2 MB static unit that the mid rule was measured on (5 minutes at -O1) is unaffected.
* The shift-suffix pass (section 2.2) and the generator fixes apply as for NVDLA.

| phase | wall |
|---|---|
| front end + generation | 220 s CPU |
| instrumented rustc | 1 386 s (cpu 5 340 s) |
| training run (`hello`) | 1.5 s |
| profile-use rustc | 1 117 s (cpu 4 380 s) |
| **harness build total** | **2 701 s** (user 9 597 s), peak RSS 6.7 GB |

Run speed, CPU 13, Verilator's `Vsim` of the same checkout (`work/XiangShan/mini-chisel6/compile-0/obj_dir/Vsim`) back to back,
`+verilator+quiet +iterations=1` as the harness; the build used the harness' own `XS_INIT` defines and `arrays.v` copy (v9-xsr):

| test | Verilator (s) | ours (s) | ours / Verilator | v9-xsr (before) | stdout |
|---|---|---|---|---|---|
| hello | 1.79 | 0.55 | 0.31x | 1.11x | identical |
| cmark | 98.5 | 62.7 | **0.64x** | 1.49x | identical |
| dhry | 114.8 | 75.0 | **0.65x** | 1.57x | identical |
| microbench | 117.7 | 69.2 | **0.59x** | 1.45x | identical |

(The v9-xsr numbers were measured on a different main; the large gain is the work of the lanes since, not of this one. What this lane
shows is that the build now fits the budget with the run speed of main, i.e. the -O0/-O1 demotions above did not cost XiangShan
run speed: its hot code is not in the demoted functions.)

## 5. Tests and gates

* New: `crates/carcilator/tests/wide_part_trigger.rs` (native == interpreter on the wide-part level term; red on the old binary);
  `tidy::tests::a_shift_by_a_plain_literal_gets_the_amount_type`; `crates::tests::a_giant_design_flags_a_crate_with_a_mid_sized_function`,
  `a_big_process_of_a_giant_design_is_built_at_opt_level_0`, `dirty_scan_go` in `a_moderately_huge_unit_is_not_built_at_opt_level_0`.
* Changed: two `xspec` tests that matched `>> 40)` / `>> 32)` in the generated text now match `>> 40u32)` / `>> 32u32)`.
* `cargo test --release -p carc-codegen-native`: lib 201 passed, 2 ignored, `--test xspec` with `CARC_XB_CHECK=1` 255/255 (after the two test-text updates;
  the two failures of the first run were exactly those), `--test tiers` 22 passed 1 ignored; `wide_part_trigger` passes; `cargo fmt --all`;
  clippy `-D warnings` over the workspace (without carc-passes/ast/emit/sched) clean.
* Not run (speed override): the Verilator regression, other RTLMeter designs' run speed. The two rules that change opt-levels
  (`GIANT_DESIGN_BYTES` = 256 MB of generated items) only fire on NVDLA and XiangShan mini among the designs in the sweep (the next
  largest, BlackParrot 1x1, is 50 MB); the shift suffix and the generator fixes apply to every design (text change only).

## 6. Not done / caveats

* The opt-level demotions are justified by build time; the run speed of NVDLA/XiangShan did not suffer visibly (sections 3, 4), but no
  per-crate A/B was made (it would need a second build of each).
* NVDLA `gnet` is 2.4x SLOWER than Verilator (the other four are 2.4-2.9x faster): v9-t0e's "5x slower per cycle, not investigated"
  still stands; `anet` was not run.
* NVDLA's `n_c202` type check is 202 s after the shift fix (about 80 s if it were linear): some other pending obligation remains;
  its codegen at -O0 adds a few minutes. The instrumented O0 build of a crate that carries no profile is wasted work (a "plain crate"
  could skip the step flags) but sharing it between the two steps needs its dependencies to be shared too (`pgo_plain_crates`, opt-in,
  `CARC_PGO_SHARE_COLD`, off because of a measured run-speed cost on small designs).
* 748 NVDLA units stay event-driven ("static function keeps a local between calls"), XiangShan's static plan fails once on "instances of
  one Definition with different children" (flattening then works): both old and not this lane's.
* NVDLA `hello` at the LRM default needs the harness' `axi_memory.v` testbench copy (v9-nvp); without it the model stalls on X in the
  CSB response path, exactly as v9-nvdla found.
