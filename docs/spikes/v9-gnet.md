# v9-gnet: why NVDLA gnet is ~5x slower than Verilator per cycle, and the fix that gives 1.48x

Lane v9-gnet (branch `lane/v9-gnet`, from main da98192b). CPUs 0-7,16-23, scratch `/mnt/ssd/carc-lanes/v9-gnet`.
NVDLA harness builds used: **2 of 2** (profiling build 8298 s / 18.7 GB, confirming build 8272 s / 18.4 GB; same build time and memory
with the fix). Four-state LRM default, no per-design switch, `axi_memory.v` testbench copy only.

## 1. The profile (build 1, main da98192b)

`perf record -F 999 -g` on CPU 7 (gnet 150 s bounded, conv to completion), per-simulated-cycle sample counts (1 sample = 1 ms):

| group (symbol family of the generated crates) | conv | gnet |
|---|---|---|
| `u0_<n>_b`: the **four-state body** of a static unit that has no fast body | 0.016 | **3.37** |
| `dw`, `crun`, `tsp_r`, `static_eval`, `rmvs`, `dc`, `shs` (everything else, together) | ~0.4 | ~1.8 |
| total | 0.62 | 6.9 |

`perf stat` (cycles, instructions, L1i/iTLB/branch/L1d misses): gnet IPC 1.26, 0.58 L1i misses per 1000 instructions, branch miss
5.0 %, 6 L1d misses per 1000 instructions; conv IPC 1.13, 1.8 L1i, 7.2 %, 37 L1d per 1000. gnet executes about **32 M instructions per
simulated cycle against 2.6 M for conv (12x)** and is not stalling worse: the gap is instruction count, not misses. Verilator's cost per
cycle is flat (1.33 ms gnet, 1.07 ms conv, no change detection).

One family explains it: 3509 distinct `u0_<n>_b` functions are hot in gnet (0.04 % each, 49.5 % of the whole run). Every one of them is a
unit that the generator logged (`CARC_NATIVE_LOG`) as `has no fast body: part select of a four-state value that may lie outside it`
(4288 units carry this reason, 3509 run in gnet: conv, relu and pool never wake them, the CMAC multiplier trees idle). They are the
`NV_DW02_tree` carry-save adder trees of the CMAC arrays (`u_core.u_mac_N.u_mul_N.u_tree_lNnN`, about 3700 instances), which are active in
gnet because gnet is the one test that streams convolution data through the MAC array.

## 2. The cause

`NV_DW02_tree` is written with module-scope `integer i, j, num_in` counters and nested constant-control loops
(`for (num_in = num_inputs; num_in > 2; num_in = num_in - num_in/3)`, a 288-bit copy loop `input_slice[j] = INPUT[i*W+j]`, ...).

* Lane v8-nvdla4 already had the answer for this exact module (`traceunroll.rs`, "3 700 instances in the CMAC arrays"): partial-evaluate the
  body, decide every branch from the constants, emit straight-line code with constant positions; `bitfold.rs` first turned the bit loops
  into word copies. Both were written for a two-state model.
* In the four-state default `bitfold` (two-state only) does nothing, and `traceunroll` only tracked a scalar written with a constant when
  the scalar was **two-state**: `integer` is four-state, so `i`, `j`, `num_in` were never constants, the first branch was not decidable and
  the pass left the body as a loop (`Some(val) if self.two_state(kt)`).
* The rolled body cannot have a fast body: the select `INPUT[i*36+j]` of a four-state vector has an unprovable position (module-scope
  counters are not covered by `loopr.rs`, which handles two-state locals with constant bounds), and a `Level` unit (`always @(INPUT)`
  reading state it also writes) cannot bail out of a fast body part-way (`unit_redo_why`: arrays are never "stored before read").
  So the unit runs the generic four-state loop at every change of the 288-bit input: about 1.5 us per tree evaluation (reducer below), 3509
  trees per cycle.

This is not an LRM matter: it is a performance-only rewrite that executes the same path the interpreter takes (the pass keeps every write
and every read of storage the body did not write itself); the LRM behaviour (X in, X out; out-of-range select reads X) is untouched, and
the new test runs with X and Z in the data against the interpreter.

## 3. The fix (default on, three commits)

1. `ad2810f4` `traceunroll.rs`: a four-state scalar written with a constant **with no unknown bit** is tracked like a two-state one
   (`CARC_NO_UNROLL_4S=1` restores the old rule). Reducer: 0.245 s -> 0.077 s (16 trees, 10 000 cycles, same output).
2. `80c46360` `traceunroll.rs` `merge_bit_copies`: after unrolling, runs of adjacent single-bit copies `dst[d+k] = src[c+k]` (the 288
   unrolled `read; extract c+k,1; write slice[d+k +: 1]`) are merged into one `extract c, n` and one slice write (Verilator V3Const
   `ifAdjacentSel`). Conditions: different roots, destination a plain variable or local (no port alias, not public), positions inside both
   values, nothing else between two bits. Without it the unrolled body is 1716 ops (x 3500 instances of generated source); with it 316.
   (`CARC_NO_UNROLL_MERGE=1` keeps the bits.) Reducer: 0.077 s -> **0.030 s** (8x against the original 0.245 s).
3. `4f8f541e` clippy.

Test (red first, green after; `xspec.rs`): `constant_control_loops_over_four_state_integer_counters_unroll` (`tests/sv/gnet_tree4s.sv`: the
NVDLA tree plus a data-dependent loop that must stay a loop, with an X bit and a Z bit in the data): native == interpreter with
`CARC_XB_CHECK=1`, more bodies unroll than with `CARC_NO_UNROLL_4S=1` (red with it), and the generated source with the merge is much
smaller than with `CARC_NO_UNROLL_MERGE=1`, with the same output.

Gen-only census (`CARC_NATIVE_LOG`, with the fix against `CARC_NO_UNROLL_4S=1`): VeeR-EL2 default and BlackParrot 1x1 are **identical**
(17160 static units / 14202 comb / 44 clocked groups, 20 no-fast-body units and 151 cannot-leave units for EL2; 20966 / 15966 / 320, 1539 and
1472 for BP 1x1): the rule only fires where a four-state counter drives a constant-control loop.

## 4. Numbers (NVDLA, harness, stdout compared to Verilator's)

| test | before (main) | after | Verilator | cycles ours / Verilator | stdout / post-hook |
|---|---|---|---|---|---|
| hello | 3.5 s | 4.3 s | 3.1 s | 2401 / 2400 | identical, ok |
| **gnet** | **332.9 s** | **225.2 s** (1.48x) | 64.6 s | 48410 / 48409 | identical, ok |
| conv | 42.5 s | 41.5 s | 73.3 s | 68673 / 68672 | differs only by the known `$readmem` range warnings, ok |
| relu | 46.9 s | 47.4 s | 81.8 s | 80941 / 80940 | identical, ok |
| pool | 54.9 s | 54.5 s | 82.0 s | 81725 / 81724 | identical, ok |

(hello's 0.8 s difference is the 2400-cycle start-up: the model is 6 MB larger; noise on the other tests.) Build 8298 s -> 8272 s, 18.7 ->
18.4 GB peak. Per cycle gnet is now 4.6 ms (was 6.9 ms, Verilator 1.3 ms): 3.5x slower per cycle instead of 5.1x.

## 5. What is left in gnet (profile of the fixed model) and the next step

The trees did not move to a fast body: the family `u0_<n>_b` (3.37 samples/cycle) became `shs<n>` (the shared-structure bodies of
`sshare`, 1.11) plus `_x` (0.35): about 2.4x cheaper per tree, but still the four-state body. The reason the fast body is never taken is
data, not code: the guard of a fast body requires every four-state state it reads to be known, and the tree reads
`temp_array[k]` for the elements it never writes (`for (i=0; i<num_in; i++) input_array[i] = temp_array[i]` reads `num_in` elements after
writing only `num_in - num_in/3` of them): those elements are X for the whole run, so the guard fails at every evaluation. (Verilator is
two-state and never sees it.) The X is harmless to the outputs (`OUT0`/`OUT1` read `input_array[0..1]`), but nothing in the generator can
know that.

Design for the follow-up (not done here: it needs one more NVDLA build to confirm, and the lane had used both): in the unroller, forward
constant-index array element stores to loads (the tracer already holds scalar values; elements keyed by `(var, index)`), then drop the
writes to array elements that no body of the definition reads (constant-index read set of the array, not public/traced, no hierarchical or
whole-array read) -- the stale `temp_array[6..7]` reads and the `input_array[6..7]` writes they feed disappear, and the unit has a fast
body that the guard passes. Expected: the remaining ~1.4 samples/cycle of trees to ~0.3, gnet to ~150 s (2.3x of Verilator).
The rest of gnet's profile is conv-like machinery that is simply more active (`dw` 0.41, `crun` 0.33, `tsp_r` 0.29, `static_eval` 0.28:
all within 2-4x of conv per cycle, no single dominant item).

## 6. Not done / limits

* The fast body for the trees (section 5), and `loopr.rs` for module-scope counters with non-constant bounds (not needed once the loops unroll).
* `traceunroll` still only touches `always @(events)` bodies (and four-state `always_comb`) with explicit/constant control; a loop whose
  trip count depends on data stays as written (tested).
* No regress run (lane rule); `cargo test --release -p carc-codegen-native` and fmt/clippy at the end, see the hand-back.

## 7. Follow-up (lane v9-gnet2): element forwarding and dead element stores

Branch `lane/v9-gnet2` (from integ/v125 bca689c1), scratch `/mnt/ssd/carc-lanes/v9-gnet2`. NVDLA harness builds used: **1 of 1** (8915 s,
18.8 GB).

### 7.1 What was built (default on, `traceunroll.rs`)

1. **Element forwarding** (`CARC_NO_UNROLL_ELEM=1` off): the tracer keeps, per unpacked array of vectors, the value last stored to each
   constant-index element (`elems: (var, position) -> value`). A later load of the same element in the unrolled body is that value (the
   types must be equal). Anything that can change an element in a way the tracer does not follow forgets the array: a store with a
   run-time or unknown index, a partial store (`m[1][3:0] = ...`), a whole-array store, a non-blocking store, a hierarchical or other
   non-variable root. A load of an element the body has not stored to is kept: it reads the stored state (read-before-write).
2. **Dead element stores** (`CARC_NO_UNROLL_DEADELEM=1` off; needs 1): after all bodies of a definition are unrolled, the stores to
   element `e` of array `a` are dropped when `a` is a plain variable (not public / `public_rd` / forceable / `proc_tri`), no hierarchical
   place or inout alias of the design resolves to it (each hierarchical place is resolved from every instance of the definition that owns
   the body), nothing outside the model can see it (`Config::observable`: trace, `$dump`, VPI, a C++ main; `--lib-create` always), every
   use of `a` in every body of the definition is a whole-element access at a constant index (no whole-array, indexed, partial, event-term,
   argument or target use), and no body reads `e`. Dropping a store frees the reads that fed it (the `temp_array[6..7]` stale loads of the
   tree), which can free further stores: iterated to a fixpoint.
3. `Config` gained `elem_fwd`, `drop_dead_elems`, `observable`; `rust_run.rs` sets `observable` from the trace/VPI/C++ options, `libcreate.rs`
   sets it always.

### 7.2 Tests (`xspec.rs::element_stores_are_forwarded_and_dead_element_stores_dropped`, `tests/sv/gnet_tree_elem.sv`)

The NVDLA tree plus a load before the first store, a partial write, a run-time and an unknown index (store and load), an element read by
a continuous assignment (only that element keeps its stores), an element named in an event control (nothing dropped), an array named
hierarchically by the test bench (its module has the variables the tree's arrays have the indices of), X and Z in the data and a data-
dependent loop. Native == interpreter with `CARC_XB_CHECK=1` in the three switch combinations, and the same output in all three. The
tree unit runs its fast body 37 times and the four-state body 12 (the evaluations with X or Z in the data) against 0 and 49 with either
half switched off, and the generated source is smaller (122 / 137 / 157 KB). Red-verified by mutation: no `forget_elems` on a partial
write (native differs from the interpreter), no hierarchical-name guard, the by-index hierarchical rule (the tree stays on the
four-state body: 0 / 49).

Gen-only census (`CARC_NATIVE_LOG`, with against `CARC_NO_UNROLL_ELEM=1`): BlackParrot 1x1 identical (20966 static units / 15966 comb /
320 clocked groups, 1555 no-fast-body units, 1474 cannot-leave); VeeR-EL2 17160 / 14202 / 44, 20 and 151, unchanged from section 3.

### 7.3 What the NVDLA build showed

| test | v9-gnet (225.2 baseline) | this build | Verilator | stdout |
|---|---|---|---|---|
| hello | 4.3 s | 3.5 s | 3.1 s | identical |
| gnet | 225.2 s | **213.6 s** (-5 %) | 64.6 s | identical |
| conv | 41.5 s | 40.0 s | 73.3 s | known `$readmem` warnings only |
| relu | 47.4 s | 46.4 s | 81.8 s | identical |
| pool | 54.5 s | 53.6 s | 82.0 s | identical |

Only -5 % in gnet, not -33 %: **the dead-store half did not fire in this build**. The first version of the hierarchical-name rule keyed
a hierarchical reference by *variable index alone, over every definition*: the port connections of `NV_NVDLA_CMAC_CORE_mac` name its
ports 0..26 hierarchically, which are also the indices of `input_array` and `temp_array` (5 and 6) of `NV_DW02_tree`, so both arrays
counted as named from outside and every store was kept. A small reducer cannot show this (its children are inlined or have few ports);
the CMAC `mac` reducer below does (the small reducer's modules have too few ports to reach the indices 5 and 6). Fixed in the last commit (each hierarchical place is resolved to its definition from every instance;
the test module `hr` is built to collide); the NVDLA numbers above are therefore element forwarding only (-11.6 s in gnet) and the harness build has **not** been repeated (budget: 1 build).

### 7.4 The real-RTL reducer that does show it (`NV_NVDLA_CMAC_CORE_mac` alone, 100 s to build)

`/mnt/ssd/carc-lanes/v9-gnet2/red` (`tb_mac.v` drives known random int8 data for 400 cycles; build with `CARC_XSPEC_STATS=1`, run with
`CARC_RT_STATS=1 CARC_XSPEC_ALL=1`; per-unit fast / four-state run counts, units named by the variables they write):

| | trees (232 units) fast / four-state runs | all units fast / four-state |
|---|---|---|
| `CARC_NO_UNROLL_ELEM=1` (v9-gnet) | 0 / 64 159 | 960 627 / 152 127 |
| fixed (this lane) | 8 564 / 289 | 330 313 / 83 907 |

The trees now take their fast body (the 289 four-state runs are the first evaluation of each unit and the evaluations with X inputs);
the four-state runs fall by 45 %, and 92 % of those that remain are two other unit families (below).

### 7.5 What is left, ranked

NVDLA gnet, `perf record -F 999` on the v9-gnet2 build (118 468 samples, first 120 s, pre-fix model), share of samples by symbol family:
`shs` (shared four-state bodies) 20.9 %, `dw` 8.6 %, `_x` 7.9 %, `crun` 7.4 %, `tsp_r` 6.5 %, `static_eval` 6.4 %, `dc` 5.0 %, `n_c` 3.0 %,
`rmvs` 2.5 %, `xaa` 1.8 %. The `shs` family is where the fix lands (it was 24 % before); the rest is conv-like machinery.

After the fix, in the CMAC reducer the four-state runs left are:

1. **`u_mul_N.pp_fp16_{0,1}_sft` and `u_mul_N.pp_sign_tag`** (3072 units in the full CMAC; 77 k of the 84 k remaining four-state runs in
   the reducer, no fast run at all): `(~cfg_is_fp16_d1[2] | exp_sft[3]) ? 0 : (x >> {exp_sft[2:0], 2'b0})`. They have both bodies
   (no X birth, no emitter error), but the guard of the fast body fails at every evaluation: the exponent-path inputs are X in the reducer
   (its output `acc` is X). The result is a known 0 whenever the known `~cfg_is_fp16_d1[2]` operand decides the OR, so a guard that tests
   only the deciding operand (the `CARC_XDOM` idea of v9-dom) is the next step. Not confirmed on the real gnet run (no profile of the fixed
   model).
2. `res_tag_bN` (8 units, 3168 runs, a few fast): the consumers of `pp_sign_tag`; they follow item 1.
3. The rest (under 2 %): `ps_nNbN`, `wt_cur_exp`, `exp_sum_N` (the X exponent chain), about one run per cycle each.

Not measured: gnet after the fixed build (needs one more NVDLA build, about 2.5 h at 4 jobs).
