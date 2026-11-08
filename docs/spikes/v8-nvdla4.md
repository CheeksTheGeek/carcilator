# v8-nvdla4: why NVDLA's CMAC comb costs 4x Verilator's

Lane v8-nvdla4, branch `lane/v8-nvdla4` from `lane/v8-nvdla3` 7799942. CPUs 22-31, everything under
`/mnt/ssd/carc-lanes/v8-nvdla4`. Input: after v8-nvdla3 the clocked passes are sparse and gnet/anet run 1.34x/1.49x
Verilator; the two CMAC arrays are 75-78 % of the comb steps run and 98 % of their cluster runs change an output, yet
Verilator's whole anet period is only 5.3 M instructions. Brief: find out why Verilator's CMAC is cheap in the real run
before building anything.

## 1. Findings (one profiled NVDLA build, gnet)

### 1.1 Instruments added (measurement only, generation time)

* `CARC_PROF_STEP=<file>` (new): per comb step, how often the step changed a variable it writes (FNV hash of the
  state variables / fused locals the step writes, compared around the step's text). `<file>` is the map
  (step, cluster, measured variables, first written name), `<file>.stepc` the counts at exit; the runs of a step are
  those of its cluster (`CARC_PROF_CL`). The joins are `docs/spikes/v8-nvdla4/steps.py` and `wake.py`.
* The three dumps (`CARC_PROF_CL`, `_STEP`, `_WAKE`) each emitted their own `use std::sync::atomic::..`; any two
  together failed with E0252. They now share one import (CL+WAKE together never built before).
* Build: `CARC_PROF_CL CARC_PROF_STEP CARC_PROF_WAKE CARC_PROF_GEN CARC_NATIVE_LOG`, 2 205 s wall, 11.8 GB peak. The
  profiled exe runs gnet in 741 s (108 s plain), so every perf share of it below is a share of the instrumented run.

### 1.2 What runs (gnet, 48 409 clock periods)

Steps run per period 55 206 (as v8-nvdla2), of which **46.9 % change the variable they write** (step level, new):

| group | steps | step runs / period | of which the step changed its output |
|---|---:|---:|---:|
| CMAC array ma | 41 144 | 20 758 | 52.7 % |
| CMAC array mb | 41 144 | 20 354 | 53.5 % |
| cacc | 70 202 | 5 193 | 29.9 % |
| cbuf | 110 268 | 3 804 | 27.6 % |
| cdma / csc / sdp / rest | | 5 000 | 4 - 43 % |

Inside the two CMAC arrays (41 114 step runs per period), by module:

| module under `u_mac_N` | steps | step runs / period | share | changed |
|---|---:|---:|---:|---:|
| `u_mul_N` (65 steps per multiplier, 1 024 of them) | 46 080 | 24 035 | 58.5 % | 56 % |
| mac top (exp / nan / sums) | 13 710 | 5 585 | 13.6 % | 62 % |
| `u_mul_N.u_tree_lNnN` (NV_DW02_tree) | 9 216 | 4 945 | 12.0 % | 68 % |
| `u_mul_N.u_booth_N` | 8 192 | 4 252 | 10.3 % | 7.5 % |
| mac-level `u_tree_lNnN` | 1 920 | 1 405 | 3.4 % | 75 % |

Cluster level (`CARC_PROF_WAKE`, ma): 31.3 M cluster runs, 29.78 M (95 %) end with a marked output changed, 0.32 M
wasted; the wakes are real data (read variable, real wakes in M): `pp_out_lNnN` 24.7, `src_data` 13.6, `pp_out_lNnN_dN`
11.4, `dat_actv_data` 9.4, `pp_in_*` 8.2 / 8.0, `sel_data` 6.2, tree `input_array` 5.1. Mark granularity and same-value
writes are not it (class "slice" is 0). Each of the 16 MACs runs about half of its steps per period (2 400 of 4 860);
no cluster runs more than once per period on average.

### 1.3 What Verilator does (same RTL, same test, one concurrent run each)

`perf probe` on the RTLMeter Vsim (symbol offsets minus 0x1000 for the first R+E segment):

* `Vsim___024root___eval_nba` runs 328 342 times in 48 409 periods (6.8 per period).
* `..._u_mac_5__5` (one of the six `nba_comb` functions of one MAC) runs 41 115 times: **0.85 per period**. Its gate
  is the clock-gate trigger of that MAC (`posedge u_slcg_op_N...p_clkgate.Q | negedge reset`), a trigger bit
  evaluated each iteration, not a data compare. **Verilator's CMAC is not skipped; it runs almost every period.** The
  brief's premise (Verilator gates the CMAC off) is wrong; ours runs half of the steps of each MAC per period, i.e.
  fewer than Verilator does.
* Whole run: 244.9 G instructions (5.06 M per period), `perf record` over the full run: `eval_triggers` 48.8 %,
  `nba_comb` (other) 13.0 %, `eval_body__nba` 12.3 %, **CMAC comb 11.9 %** (29 G instructions, 0.6 M per period,
  about 44 k instructions per MAC evaluation), `act_comb` 7.8 %.
* The generated CMAC code shows why a MAC evaluation is that cheap: Verilator unrolled the `NV_DW02_tree` loops and
  the 288-bit unpack and folded them to word expressions
  (`u_tree_l3n0__DOT__OUT0 = (__Vdfg_Regularize_854409 & ...)`), 13 352 straight-line statements for the largest of
  the six functions of one MAC, executed at about one instruction per statement.

### 1.4 What ours does: the same trees, executed as written

`perf record -e instructions:u -c 200000003` of the profiled gnet run (10 991 samples, 2.2 T instructions;
instrumentation dominates it: step hash 8.7 %, `extend_from_slice`/`wk_cmp` 40 %, cluster wrappers 17 %), symbols
grouped:

| symbol class | samples | instructions |
|---|---:|---:|
| Level-unit bodies `u0_N_b` (894 functions) | 1 238 | 248 G |
| fused cluster bodies `dcNb` | 609 | 122 G |
| unit functions `u0_N` | 160 | 32 G |
| instrumentation, wrappers, runtime, other | 8 984 | |

The Level bodies alone execute 248 G instructions: as many as Verilator's whole run (245 G). 94 % of them are one
module: `NV_DW02_tree` (`u_tree_lNnN` of the 16 MACs: 5.86 % + 5.75 % of the 12.35 %). The generated body of one
tree, `u0_4560_b`, is the Verilog source run as written: the loop counters `i`, `j`, `num_in` are module-scope
`integer`s kept in the state struct, `input_slice[j] = INPUT[i*36+j]` is 288 iterations of a checked `w_get` plus a
`setb64` (about 30 instructions each), the carry-save loops divide and take `%` on signed 64-bit values and index
`input_array`/`temp_array` through `checked_sub/checked_mul/contains`.

The reducer `red/tree` (64 `NV_DW02_tree #(8,36)` fed new data every cycle) confirms it outside NVDLA: **8.0 k
instructions per tree evaluation in ours** (10.26 G instructions for 20 000 cycles x 64 trees), 13.4 k in Verilator
(which also leaves the 36 single-bit `input_slice` writes of that standalone module un-folded; in NVDLA its
dataflow pass folds them).
In the `mac16` reducer 71.5 % of the instructions are in Level bodies too (652 functions).

Why bitfold (v8-unroll) does not fire on them: its loop recognizer requires the induction variable to be a *local*
(`Place::Local`) and, for a destination that is a variable, that the loop reads no variable. Verilog-2001
`integer i, j; reg [W-1:0] input_slice;` declared at module scope are variables, and the loop reads the port `INPUT`
and the outer counter `i`. The whole Verilog-2001 idiom is excluded.

## 2. The two fixes

Verilator code read first: `V3Unroll.cpp` (`UnrollOneVisitor`, `UnrolllBindings`): it unrolls a loop by executing it
symbolically: a binding table maps a variable to a constant, each iteration substitutes the bound variables
(`process`), a write to a bound variable drops or rebinds it, a call that is not pure, a fork or a timing control stops
it, and the iteration count is capped by `--unroll-count` / `--unroll-stmts`. `V3Const` and the dataflow pass then
join the single-bit selects. Nothing in the order of the two fixes below is Verilator's; the content is.

Not re-tried: cluster formation by read set, merged cones, 65..128-bit slicing (v8-cone, v8-wake2 measured them as
losing). They change which steps share a function; the loss here is inside the code of one unit.

### 2.1 `CARC_NO_BITFOLD_VAR=1` (default on): bit loops over module-scope variables (commit 8edc007)

`bitfold.rs` folded `for (j) y[j] = x[b+j]` into one word write, but only when the induction variable was a local and
the destination a variable only if the loop read no variable ("ports may alias storage"). Now:

* the induction variable may be a plain module variable (`Iv::Var`): kind `Variable`, not `public`, not tri-driven.
  The folded loop writes its final value like the loop left it;
* a destination variable that the loop does not read (the loop may read other variables, such as the port `INPUT` and the
  outer counter `i`) is folded when it is a plain module variable. A port, a net or a `public` variable stays a loop
  (a port connection may alias its storage; `plain_module_variable_destinations_fold_but_ports_do_not`).

Tests (`tests/unroll.rs`): `verilog2001_module_scope_loop_variables_fold` (a V2001-shaped unpack: module `integer i, j`,
`reg slice`, port `INPUT`; folds, native == interpreter, the display prints the final `j`/`i`),
`the_var_loop_switch_restores_the_loop` (red against the old behaviour: with `vars: false` nothing folds),
`plain_module_variable_destinations_fold_but_ports_do_not` (replaces `module_variable_loops_stay_loops`, whose
assertion was the old rule).

Reducer `red/tree`: 10.26 G -> 2.64 G instructions (3.9x), the 288-iteration unpack leaves the profile.

### 2.2 `CARC_NO_TRACEUNROLL=1` (default on): constant-control loops unrolled completely (commit 35360e8)

What is left of a tree after 2.1 is the carry-save part: `for (num_in = 8; num_in > 2; num_in = num_in - num_in/3)`
with inner loops over `i < num_in/3`, `num_in % 3`, `i < num_in`. Every branch is decided by constants of the
instance (row counts 8, 6, 4, 3), but run as written it keeps `i`, `num_in` in the state struct, does signed 64-bit
divisions and checked array indexing: about 2 000 instructions per tree evaluation.

`crates/carc-codegen-native/src/traceunroll.rs`: a partial evaluation of one run of a process body, run after
`fold_bit_loops` (also from `libcreate.rs`). It follows the CFG from the entry; keeps the constant a scalar variable /
local was last written with; evaluates every pure op whose operands are constants with `carc_interp::pure::eval_pure_op`
(the evaluator `carc-opt`'s fold uses: the folded value is the interpreter's); decides each branch from its constant
condition; and copies everything else into one straight-line block. Reads of a scalar the body wrote with a constant
become that constant; a whole-scalar write that is overwritten before anything reads it is dropped, the last one stays;
every other read and write stays. Dead values are removed afterwards.

Applies to the bodies of `always @(events)` / `always_ff` processes (explicit sensitivity, event list not indexing with
body values), used by no other process or function. It gives up (body unchanged) on a branch or switch whose
condition is not a constant, any op other than reads, writes and pure arithmetic (calls, system tasks, triggers,
aggregates), a suspending terminator, more than `stmts` (30 000) executed ops, a result longer than 2 000 ops. Implicit
sensitivity lists (`always_comb`, continuous assigns) are not touched: the list is computed from the reads, which this
pass changes.

Tests: `constant_control_loops_unroll_completely` (three instances of the real `NV_DW02_tree` source, 8 x 36; no
loop of the source is left in the generated Rust; native == interpreter; the display prints `u0.i`, `u0.j`, `u1.num_in`,
`u2.input_slice`: the final values the loops left), `data_dependent_loops_are_left_alone` (a trip count read from
data: nothing unrolled, native == interpreter). Red without the pass: `CARC_NO_TRACEUNROLL=1` fails `constant_control_loops_unroll_completely` with "no body was unrolled".

Reducer `red/tree`: 2.64 G -> 0.726 G (a tree evaluation: 8 000 -> about 570 instructions including the testbench's
accumulate); 14x less than the original.

## 3. Reducers (same carcilator binary, switches at generation time, perf stat min of 3, pinned CPU 22)

`off` = `CARC_NO_BITFOLD_VAR=1 CARC_NO_TRACEUNROLL=1`. `tree`: 64 `NV_DW02_tree #(8,36)`, 20 000 cycles; `EVERY=k` moves the
input every k-th cycle. `mac16`: two `NV_NVDLA_CMAC_CORE_mac`, 2 000 cycles (a 16-cell version of v8-nvdla2's reducer);
`EVERY=2` feeds new data every second cycle (the real run runs about half of the steps of a MAC per period). Instructions G
/ cycles G; `acc=` is identical in every pair.

| reducer | off | on | instructions | cycles |
|---|---:|---:|---:|---:|
| tree, EVERY=1 | 10.259 / 2.253 | 0.726 / 0.274 | 14.1x | 8.2x |
| tree, EVERY=4 | 2.700 / 0.600 | 0.317 / 0.108 | 8.5x | 5.5x |
| mac16, EVERY=1 | 1.899 / 1.110 | 0.459 / 0.583 | 4.1x | 1.9x |
| mac16, EVERY=2 | 0.957 / 0.564 | 0.241 / 0.288 | 4.0x | 2.0x |

(41 % of the remaining mac16 instructions are `carcilator_rt` `BitVec` code, apparently the testbench's 1 024-bit
`^` / replicate on the generic wide-vector path, so the DUT part shrinks more than the ratio shows: roughly 475 k ->
70 k instructions per MAC evaluation, estimated from the perf split; Verilator's real-run figure is 44 k.)

## 4. NVDLA (two builds of the same source, differing only in the two switches)

Builds: `B` = both switches off (the v8-nvdla3 behaviour, plus the instrument), 1 242 s wall, 10.9 GB peak; `N` = on,
978 s wall, 10.3 GB peak. A run-time switch would have needed both versions of every tree body in one binary, so
the A/B is two builds; instruction counts do not depend on the layout, cycles do (see the noise below).
Stdout (without the `- ` report lines) is the same in all 18 runs (base, new, Verilator; gnet and anet).

Instructions are exact (`perf stat`, `instructions:u`, equal in every round of a column); times are CPU seconds
of base, new and Verilator running at the same time on CPUs 27, 28 and 26, one round at a time. Rounds 1-3 are
base / new / Verilator, round 4 is new / Verilator only (the host is shared with other lanes; the Verilator seconds
alone move 236 - 359 on anet).

| | instructions G | cycles G (rounds 1 / 2 / 3 / 4) | seconds (rounds 1 / 2 / 3 / 4) |
|---|---:|---|---|
| gnet base (switches off) | 349.4 | 431 / 467 / 391 | 119.1 / 128.7 / 108.0 |
| gnet new | **93.5** | 164 / 162 / 213 / 183 | 45.5 / 44.8 / 59.0 / 50.4 |
| gnet Verilator | 244.9 | 348 / 346 / 312 / 241 | 96.5 / 95.8 / 86.7 / 66.5 |
| anet base | 1 558.6 | 1 953 / 1 901 / 1 752 | 537.5 / 525.3 / 481.9 |
| anet new | **391.1** | 911 / 1 437 / 1 303 / 1 391 | 251.9 / 397.0 / 358.8 / 381.7 |
| anet Verilator | 837.7 | 1 280 / 1 298 / 1 111 / 859 | 353.4 / 359.3 / 307.0 / 236.4 |

* Instructions: new / base = **0.268 (gnet)**, **0.251 (anet)**, i.e. 3.7x and 4.0x fewer; new / Verilator = **0.38** and **0.47**.
  The base binary executes more instructions than Verilator (1.43x, 1.86x), as v8-nvdla2 measured (1.88x, 2.30x before the sparse passes).
* Time, same-round ratios new / base: gnet 0.38, 0.35, 0.55 (2.6x, 2.9x, 1.8x faster); anet 0.47, 0.76, 0.74 (2.1x, 1.3x, 1.3x faster).
  New / Verilator: gnet 0.47, 0.47, 0.68, 0.76; **anet 0.71, 1.10, 1.17, 1.61**. gnet is faster than Verilator in all four windows.
  On anet the verdict depends on the window: the new binary's cycles per instruction (2.3 - 3.7 on anet, 1.7 - 2.3 on gnet;
  base 1.1 - 1.3, Verilator 1.0 - 1.5) change with what the neighbouring lanes do to the memory system while
  its instruction count does not. Quiet-window numbers (round 1, and a separate gnet run with counters:
  `perf stat` of one run each, back to back: 42.0 s for new against 66.8 s for Verilator) favour the new binary; the loaded windows do not on anet.
  I do not claim the anet gap to Verilator closed.
* hello: 0.40 s (base) / 0.38 s (new), Verilator 3.2 s.
* Where the cycles of the new gnet binary go (`perf record -e cycles:u -c 20000003`, 7 494 samples): fused cluster functions 20.7 %,
  Level-unit bodies 20.0 % (of which the CMAC `u_mul_N` always-blocks 14.8 %, the trees only 3.2 % now), unit functions
  19.2 %, `crun` 9.7 %, clocked passes 3.0 %, libc (memcpy/memcmp class) 9.1 %.

## 5. Small designs (does anything lose?)

One carcilator binary, `CARC_NO_BITFOLD_VAR=1 CARC_NO_TRACEUNROLL=1` (off) against defaults (on), stdout identical to
Verilator in all ten builds; perf stat min of 3, interleaved; instructions G / cycles G.

| test | off | on |
|---|---:|---:|
| OpenTitan hello | 17.795 / 7.698 | 17.791 / 7.594 |
| VeeR-EL2 default dhry | 402.727 / 134.715 | 402.727 / 135.662 |
| VeeR-EH1 hiperf dhry | 414.040 / 134.000 | 414.040 / 133.343 |
| Vortex mini sgemm | 415.739 / 173.965 | 415.679 / 169.947 |
| XuanTie-E902 cmark | 1 320.581 / 455.816 | 1 320.581 / 454.510 |

None of the five has a body the pass can unroll or a Verilog-2001 loop it can fold: the generated code is the same, the
instruction counts agree to 4 significant digits.

## 6. Tests and regress

* `cargo test --release -p carc-codegen-native`: 475 passed, 0 failed in 70 binaries (the `unroll` binary 11 tests, 5 of them new); `-p carcilator` passes;
  clippy (`-D warnings`, `carc-codegen-native` and `carcilator`, all targets) clean; `cargo fmt --all`.
* Scheduling filter (401 tests), binary of this branch: interpreter 268 pass, **0 pass->fail** against
  `docs/regress-status-v2.tsv` (`t_timing_class` fail->pass, as in v8-nvdla3); native 284 pass, **0 pass->fail** against
  `docs/regress-status-native.tsv`.
* A loop-heavy filter, `t_(for|loop|unroll|array|math)` (314 tests), native: 212 pass, **0 pass->fail**
  (`t_array_query_with`, `t_forceable_sampled` fail->pass).

## 7. Not done, caveats

* **The new binary is no longer limited by instruction count.** gnet, quiet window: 93.5 G instructions against
  Verilator's 244.9 G, but IPC 0.62 against 1.02 (151.6 G cycles against 239.6 G); L1i misses 185 M / 654 M, L1d
  1.2 G / 3.5 G, branch misses 1.07 G / 5.4 G, iTLB 129 M / 131 M. Fewer misses of the counted kinds, still lower IPC:
  the stalls are not in the events I counted (L2/L3/DRAM latency is the candidate, which fits the cycle swings
  between rounds). No second profile build was made (the brief allows one at the start), so this is open. Next
  candidates by cycles: the CMAC `u_mul_N` Level units (14.8 % of cycles: many tiny `always @(...)` blocks with
  data-dependent control and a memo compare each), the memcpy/memcmp class in libc (9 %: Level memos and cluster
  snapshots of wide values), and the per-step waste of section 1.2 (47 % of steps run do not change their output).
* Intermediate writes of a loop counter are dropped, also when the counter is `public`: a VPI value-change watcher sees fewer
  callbacks inside the body (Verilator's unroll does the same).
* **Cycle noise.** Cycles of the new anet binary moved 911 G / 1 437 G / 1 303 G over three rounds at 391.078 G
  instructions in all of them (the neighbouring lanes load the memory system); base and Verilator moved less. Instructions
  are the stable column; the time ratios below are given per round.
* Only explicit-sensitivity `always` bodies are unrolled. `always_comb` loops (Implicit sensitivity) are not, and a loop
  with data-dependent control stays a loop (a body with an `if (data)` before the loop is not unrolled at all: the
  pass does not split paths).
* The unrolled body is one straight line of up to 2 000 ops; the trees are about 200-300. The build wall time did not grow
  (978 s for N against 1 242 s for B, on a differently loaded host).
* The `bitfold` destination rule relies on the module-variable kind; a variable aliased by an `inout`/`ref` hierarchy
  the elaborator did not mark `public` would be a hole. Nothing in the regress or the designs exercises one.

## 8. Files

`crates/carc-codegen-native/src/{traceunroll.rs (new), bitfold.rs, stat.rs (CARC_PROF_STEP)}`, `lib.rs`, `Cargo.toml`
(`carc-interp` moves from dev-dependencies to dependencies: `carc-opt` already links it), `tests/unroll.rs`;
`crates/carcilator/src/{rust_run.rs, libcreate.rs}` (call sites, `vars` in the bitfold config). Reducer sources and the
scripts as run (paths are those of the lane directory): `docs/spikes/v8-nvdla4/`.
