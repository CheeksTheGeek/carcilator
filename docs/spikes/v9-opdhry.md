# v9-opdhry: OpenPiton 1x1 dhry at the LRM default

Base 125566ab (= integ/v86). OpenPiton 1x1, harness flags (`--legacy-change-init`), native only. Counts are `instructions:u` / `branch-misses:u` (`perf stat`, CPU 3); the dhry steady state is the slope between
`+iterations=60` and `120`, token / fib between 20 and 40. Cycles are `cycles:u`, min of 11 interleaved runs on CPU 3 (noisy). Sampled profiles: `perf record -c 500000 -e instructions:u`, slope between the same two runs, classified by leaf symbol
(`dw` dirty walk, `dc` / `dc_x` cluster bodies and their slow sequences, `u_s` / `u_f` unit bodies, `static_eval`, kernel, `crun`).

## 1. Attribution

### 1.1 Per iteration

| | default (base) | `--two-state` | Verilator 5.053 |
|---|---:|---:|---:|
| dhry instructions / iteration | 73.24 M | 53.45 M | 54.30 M |
| dhry branch misses / iteration | 0.156 M | 0.091 M | ~0 |
| token instructions / iteration | 325 M | | 304 M |
| fib instructions / iteration | 390 M | | 365 M |
| boot (hello) instructions | 0.810 G | | 0.991 G |
| dhry 120 `cycles:u` (min of 11) | 5.746 G | 2.801 G | 3.179 G |
| dhry 120 instructions / branch misses | 10.505 G / 29.9 M | 7.613 G / 4.8 M | 8.518 G / 3.4 M |

The time ratio (2.43x in the brief) is **not** the instruction ratio: dhry is 1.35x of Verilator per iteration, token and fib 1.07x, and dhry's cycles are 1.81x of Verilator at 1.23x of its instructions (IPC 1.83 against 2.68). A dhry iteration is 258 simulated
cycles (`_rtlmeter_cycles`: 1 609 277 cycles / 6200); the default costs 281 k instructions per simulated cycle on dhry against 211 k (token) and 206 k (fib), the two-state build 205 k and Verilator 209 k. So dhry is the test where the four-state
work per cycle is larger, and the gap on top of it is IPC (L1d / L1i misses and frontend stalls of the larger four-state text and state; the lanes v9-dlayout and v9-c906c own those).

### 1.2 Symbol classes, M instructions per dhry iteration

| class | default | two-state | final (this lane) |
|---|---:|---:|---:|
| dirty walk `dw` (inlined fast clusters) | 19.27 | 1.84 | 16.60 |
| fast cluster bodies `dc` | 8.26 | 30.44 (all `dc`) | 7.11 |
| slow sequences `dc_x` | 7.67 | 0 | 7.12 |
| four-state unit bodies `u_s` | 5.35 | 0 | 6.53 |
| fast unit bodies `u_f` / `u` | 2.94 / 0.51 | 2.83 | 2.88 / 0.79 |
| `static_eval` | 10.34 | 8.24 | 10.06 |
| event kernel | 4.76 | 2.79 | 4.91 |
| `crun` / `ccm` | 4.66 | 3.08 | 4.41 |
| other (libc memcpy of kernel items, rmv, ...) | 8.22 | 3.90 | 8.62 |
| `BitVec` / ops | 0.84 | -0.05 | 0.78 |
| total | 73.23 | 53.45 | 70.24 |

The fast path of the default (`dw` + `dc` + `u_f`) costs the same as the two-state build's cluster code (30.5 against 32.3 M): **the excess of 19.8 M per iteration is the slow path** (`dc_x` + `u_s` 13.0 M, about 11 M above what the same clusters cost fast), then
`static_eval` +2.1, kernel +2.0, `crun` +1.6, libc +1.6. Not a single symbol is above 6 % of the iteration except `static_eval` (14 %) and one cluster (section 2).

### 1.3 Which clusters run slow, and why (`CARC_PROF_CL`, `CARC_XCL_STATS=1`, `CARC_XCENSUS=1`, one build each; per iteration)

* 101 k cluster runs per iteration: 78.4 k take the fast branch, 15.6 k the slow sequence (`dc_x`), 7 k are clusters without a guarded fast branch. Per simulated cycle: dhry 60 slow + 301 fast runs, token 36 + 165, fib 36 + 155: dhry runs about 1.8x more
  clusters per cycle than token / fib (the data cache, the L1.5 and the MMU are busy every cycle).
* **98 % of the guard failures are persistent X** (X census restricted to the 65 315 steady-state evaluations between iteration 60 and 120): 3 984 variables are X in every steady sample and never turn, 54 are mixed, 8 228 are never X. Of the 35 036
  guard tests that fire per iteration, 34 414 name a persistent-X variable. The leaders (fired / iteration): the `dcache_req_i_t [2:0]` port arrays between the cva6 LSU / MMU and the write-through D$ (`dcache_req_ports_ex_cache` 1 826,
  `i_load_unit.req_port_o` 1 527, `i_store_unit.req_port_o` 1 404, `req_port_i` 1 138, ...: `address_tag` / `data_wdata` fields X while `data_req` is known 0), the L1.5 `wmt_data_s3` (1 582: a never-written RAM element read every cycle),
  D$ / I$ data and tag SRAM read data (`gen_data_banks[1].i_data_sram...rdata_o` 748 each), the `rtap` test-access registers (518 each, run twice per cycle by a cluster that holds nothing else that changes), the L1.5 `mshr` / `wmc` address registers.
  The X is the LRM's (6.8; registers without reset, RAM elements never written) and the readers mask it: it is genuine data X behind a known valid. The guard is one bit per variable (limbs of wide variables), so a struct whose
  `address_tag` is X sends every reader of its `data_req` bit slow.
* The cost is diffuse: the 25 most expensive slow clusters are 6.2 M of the 13.0 M (cl1647 L1.5 pipeline 1.25 M at 2 400 instructions per slow run, cl1654 LSU / D$ ports 1.24 M, cl1853 0.88 M, ...), and the 338 `_s` symbols none above 1.4 %.
* **Clusters without a guarded fast branch** (`has no guarded fast branch: unit .. has only a four-state body`): 157 clusters, 7.78 M per iteration, and **one cluster, cl1851, is 4.22 M = 5.8 % of the iteration** (709 runs, 5 900 instructions per run, 21 % of the
  gap to two-state). It was the DTLB's `plru_replacement` (cva6 `tlb.sv`: `idx_base = (2**lvl) - 1` in a 16 x 4 loop) that
  the fast body refused because `xfast_check` treated every four-state `**` as creating X.

### 1.4 Why the X-free reference is not just "make X known"

`CARC_XSPEC_STATS=2` now also prints `XBIRTH <unit> <reason>` / `XFASTERR` (this lane): the reasons a unit has no fast body in OpenPiton 1x1 (304 units): `constant with X or Z bits` 828 sites, `part select of a four-state value that
may lie outside it` 44, `four-state local variable that may be read before it is assigned` 30. Their own-symbol cost is small (0.7 M per iteration, `u0_2434`), the rest is inline in clusters.

## 2. Changes

| # | change | where | off switch | reducer | dhry per iteration |
|---|---|---|---|---|---:|
| 1 | a power of known operands that cannot be `0 ** negative` (nonzero constant base, or an unsigned / nonnegative exponent) does not make its unit four-state-only; LRM 11.4.3, Table 11-4: the integral power is x only for a zero base with a negative exponent | `fast.rs xfast_check`, `pow_defined` | `CARC_NO_POW_DEFINED=1` | `xspec.rs powers_of_known_operands_have_fast_bodies` (`xpowdef.sv`: native == interpreter with `CARC_XB_CHECK=1`; `0 ** -1` is still x, fast bodies with the rule > without; red with `CARC_POW_DEFINED_UNSAFE=all`) | 73.24 -> 71.14 M |
| 2 | `powu` of a power-of-two base is one shift (`a ** b` wraps to 0 once `log2(a) * b >= width`) instead of the square-and-multiply loop over `u128` (25 instructions per `2 ** lvl`; rustc cannot fold the loop even for constant exponents) | `fast.rs powu` (prelude), `prelude_pure` | `CARC_NO_POW2=1` (generation time) | same reducer: `4 ** 16` wraps to 0 and `2 ** 31` at 32 bits; red with a mutation of the shift amount | 71.14 -> 70.25 M |
| 3 | (diagnostic) `XBIRTH` / `XFASTERR` lines with `CARC_XSPEC_STATS=2` | `stat.rs` | | | |

Both rules are exact: the fast body is entered only with known inputs, a defined power is computed the way the two-state path does (`powu`), and the only X-creating case (`0 ** negative`) keeps the guard.

### Negative experiment 1: an X constant in an arm no longer removes the fast body (reverted)

`default: q = 'x` inside a case / if arm: reaching the arm bails to the four-state body (`xguard(false)` at the constant's definition, only when the block is reached through a single branch or case arm). 20 more OpenPiton clusters got a guarded fast branch
(222 -> 202 without), reducer `xarmbail.sv` green and red with the unsafe variant, but dhry 10.1119 G -> 10.1091 G (-0.03 %), E902 / EL2 generated code unchanged: the clusters it freed are cold. Reverted (commit ec3bf218).

## 3. Measurements (OpenPiton 1x1, final = changes 1 and 2)

| step | dhry 60 | dhry 120 | per iteration | hello | branch misses 60 / 120 |
|---|---:|---:|---:|---:|---|
| base 125566ab | 6.1106 G | 10.5049 G | 73.24 M | 0.810 G | 21.3 M / 30.7 M |
| + 1 power defined | 5.9613 G | 10.2297 G | 71.14 M | | 15.7 M / 28.3 M |
| + 2 power-of-two shift (= final) | **5.8971 G** | **10.1119 G** | **70.25 M** | **0.799 G** | 16.0 M / 30.3 M |
| (+ X-arm bail, reverted) | 5.8955 G | 10.1091 G | 70.22 M | 0.799 G | |
| `--two-state` | 4.4063 G | 7.6132 G | 53.45 M | | 5.8 M / 11.3 M |
| Verilator | 5.2604 G | 8.5184 G | 54.30 M | 0.991 G | 3.2 M / 2.9 M |

Cycles (`cycles:u`, dhry 120, min / median of 11 interleaved on CPU 3, noisy): base 5.769 / 5.844 G, final 5.686 / 5.939 G (min -1.4 %, median +1.6 %: **no cycle gain that the noise lets me claim**), Verilator 3.185 / 3.217 G. The full-test CPU seconds
below say the same (dhry +1.4 %, token -1.6 %, fib -3.9 %, one run each). The change removes instructions; where it removes them (the PLRU loop's 5 900-instruction runs, which are well predicted straight-line code at IPC above the average) the time follows less than the count.

Branch misses are not an exact count run to run (layout and predictor state: 15.7-16.8 M at 60 iterations for builds that differ by a few instructions); no change moves them beyond that.

Cluster 1851 went from 4.22 M to about 1.7-2.2 M per iteration (sampling noise 0.5 M); the rest of its cost is the per-run machinery of an output set that holds persistent X (`xld` / `xne` of 21 outputs).

E902 `cmark` and EL2 `dhry` (default): `CARC_GEN_ONLY` generator output of both designs with all three switches off and on differs only in the one line `const POW2: bool` of the pure prelude (neither design takes a power of two through `powu`): identical code, so identical
instructions by construction (no build).

Full tests, native user+sys CPU seconds on CPU 3 beside the reference Verilator's own run (`execute-0/<t>/_execute/time.json`); stdout identical to Verilator's on all four (timestamps and the `$finish` path line stripped):

| test | base native | final native | Verilator | final / Verilator |
|---|---:|---:|---:|---:|
| hello | 0.13 | 0.11 | 0.11 | 1.0x |
| dhry (6200 it) | 70.40 | 71.39 | 34.49 | 2.07x |
| token (1100 it) | 49.64 | 48.86 | 35.81 | 1.36x |
| fib (900 it) | 49.70 | 47.81 | 36.42 | 1.31x |

## 4. What is left, and why it is not a rule

* The target (default below Verilator two-state) is not met: dhry 70.25 M against 54.3 M instructions per iteration, and the cycle gap is larger than the instruction gap (IPC 1.83 against 2.68).
* The X slow path is 13 M per iteration of persistent, masked X: no static rule separates "X behind a known valid" from X that matters; the dynamic ones are the barred ones (unit marks, per-unit memo, smaller clusters).
  A finer guard (X bits per field of a struct variable, not per variable) would let the `data_req` readers of the D$ port arrays stay fast while `address_tag` is X: that needs a per-field X-present bitmap, a change of the state layout shared with v9-dlayout.
* `static_eval` 10.1 M, kernel 4.9 M, `crun` 4.4 M, libc 2.8 M (`VecDeque::pop_front` of kernel items is half of the libc leaf samples) are within 2 M each of the two-state build and were left to their lanes.

## 5. Gates

`cargo fmt --all` clean; `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit --exclude carc-sched --all-targets --release -- -D warnings` clean after the last edit; `CARC_XB_CHECK=1 cargo test --release --no-fail-fast -p carc-codegen-native`:
every binary ok except three tests that fail identically with `CARC_NO_POW_DEFINED=1 CARC_NO_POW2=1` (so not caused by this lane; the base generator output is otherwise unchanged): `lazyread.rs assertion_selects_of_a_wide_native_field_read_the_words`
(two simultaneous `%Warning` lines in the other order than the interpreter's), `xspec.rs an_empty_compare_range_fails_the_wide_split_reducer` (the mutation changes nothing) and `xspec.rs readers_of_four_state_copies_read_the_source_and_the_copies_leave_the_schedule`.
`xspec.rs`: 174 passed, those 2 failed, 2 ignored; the new `powers_of_known_operands_have_fast_bodies` is among the passing.
