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
   `a_giant_design_flags_a_crate_with_a_mid_sized_function`). Ordinary designs keep 384 KB. **Run-speed cost: not measured per crate; see 4.**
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

## 3. Build budget, NVDLA, harness flow (`T_BUILD` 5400 s, 4 cores)

See the phase table in section 5 (filled from `CARC_BUILD_PHASES=1`).

## 4. Not done / caveats

* Run speed of the demoted crates is unmeasured: the 128 KB rule fires only on designs >= 256 MB of generated items (NVDLA, XiangShan
  mini), and it moves those crates from -O2 to -O1.
* 748 NVDLA units stay event-driven ("static function keeps a local between calls"), XiangShan's static plan fails once on "instances of
  one Definition with different children" (flattening then works): both old.
