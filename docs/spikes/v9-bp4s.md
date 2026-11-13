# v9-bp4s: BlackParrot 1x1 at the LRM default (four-state)

Lane v9-bp4s (2026-11-13), branch `lane/v9-bp4s` from 8c9953dd (= lane/v9-widet: integ/v81 + bench fixes + ranged wide snapshots/compares). CPUs 2-3,18-19, scratch
`/mnt/ssd/carc-lanes/v9-bp4s`. The host ran at load 17-27 all lane, so **every figure below is a count** (`instructions:u`, `branch-misses:u`); no cycle figure is a claim.
Workload: RTLMeter BlackParrot 1x1 `cmark` shortened to `+iterations=1` (`+verilator+quiet +init_mem=prog.mem`, run in a directory holding the test's `prog.mem`), Verilator =
RTLMeter's `Vsim`. stdout of every variant equals the two-state build's (lines starting `- ` dropped).

## 1. Attribution

### 1.1 Variants (cmark +iterations=1)

| variant | instructions:u | / Verilator | branch misses | / Verilator |
|---|---:|---:|---:|---:|
| Verilator 5.053 two-state | 40.586 G | 1.00 | 19.5 M | 1.0 |
| ours `--two-state` (v9-bench build) | 42.878 G | 1.06 | 81.3 M | 4.2 |
| ours `--x-initial 0` (four-state values, variables start at 0) | 78.518 G | 1.93 | 478.7 M | 24.5 |
| ours LRM default (`--x-initial` unset; `/mnt/bulk/carc-bench/v9-widet/n2`) | 106.125 G | 2.61 | 2 105.6 M | 108 |

The four-state tax is 2.47x instructions and **26x branch misses** (the brief's 2.77x is the whole 8-iteration test; the shortened test is 2.61x). The tax splits in two:
x0 over two-state is +35.6 G (X that the design makes itself: `'x` literals such as `BSG_UNDEFINED_IN_SIM`, X from arithmetic and selects), the initial X on top is +27.6 G and +1.63 G of
the 1.63 G extra branch misses (the persistent X: every cluster that reads a variable that holds X for the run takes its guarded slow sequence).

### 1.2 Symbol classes (perf record -F 999 -e instructions:u; G instructions)

| class | LRM default | x0 | two-state |
|---|---:|---:|---:|
| `dc<N>` cluster functions (fast branch, guard, marks, snapshots; inlined `dw` included) | 38.5 | 41.9 | 29.3 |
| `dc<N>_x` guarded slow sequences | 20.3 | 5.6 | - |
| `u<d>_<u>_s` four-state bodies | 15.9 | 7.0 | 2.1 (plain units) |
| `crun`/`ccm` clocked arms | 7.3 | 7.5 | 4.5 |
| other generated code | 6.9 | 3.3 | 1.3 |
| `rt` helpers (BitVec, set_slice, from_planes) | 3.8 | 1.1 | 1.1 |
| event kernel | 3.4 | 3.2 | 1.8 |
| `dw` dirty walk | 2.7 | 2.1 | 1.4 |
| `_f` fast bodies not inlined | 2.4 | 3.1 | - |
| libc, dirty_scan, static_eval, std, xl/xflip | 4.9 | 3.8 | 1.5 |

Branch misses of the LRM default (perf record -c 20000 -e branch-misses:u): `dc_x` 29.4 %, `dc` 24.2 %, `crun`/`ccm` 16.4 %, `_s` 15.2 %, other 6.6 %, everything else under 2 % each.
The X slow path (`dc_x` + `_s` + `xl`/`xflip`) is 36.6 G of 106.1 G instructions and 45 % of the mispredicted branches (the per-unit entry test of a slow sequence is a branch whose outcome depends on
its neighbours' X state).

The profile is flat over 1 483 distinct `_s` functions and 358 distinct `dc_x` functions; the largest single `_s` is 0.9 % of the run.

### 1.3 What the slow path holds (the finding the rule rests on)

`CARC_XCL_STATS=1`, `CARC_XCENSUS=1` of a census build (`/mnt/bulk/carc-bench/v9-bench/cen`, +iterations=1; the census output is in the lane's scratch):

* 280.3 M cluster runs, **89.1 M slow (31.8 %)**; 4 224 clusters. The slow runs are concentrated: the 40 clusters with the most slow runs have 0.58-1.04 M slow runs each and **zero fast
  runs**; the guard fires on one variable per cluster, and 25 variables account for 61 M of the 89.7 M firings. The five largest are
  `pipe_aux.i2f.iNToRawFN.clz.pe0.b.v` (11.9 M), `pipe_int_early.bclzl.pe0.b.v` (7.7 M), `pipe_fma.fma.mulAddToRaw_postMul.clz.pe0.b.v` (7.2 M), `pipe_aux.fp_box.in64_rec.clz.pe0.b.v` (6.8 M),
  `catchup.pipe_int_catchup.bclzl.pe0.b.v` (6.8 M): the `v` wire array of a `bsg_encode_one_hot` (the priority encoder of a count-leading-zeros) in the FP and integer pipes of the core.
* The clusters that fire on them are **bit plumbing**: `dc3113` is 40 single-bit selects of one 55-bit vector stored into the bits of another (`v[level][segment*slot] = v[level-1][..] | ..`), `dc4209` a fan-out of
  `qv66439 = qv405` copies. Classified from the generated source (`tools/bench/v9/xq_clsx.py`: the operations of each unit's four-state body, weighted by the samples of the `dc_x` that calls it):
  **9.5 % of all instructions run in `dc_x` clusters whose units are pure data movement (select, concatenation, place), 10.3 % more in units of bitwise operators and reductions (`and`, `or`, `not`, `xor`, `red_*`),
  0.7 % in wide (> 128 bit) bodies and 0.7 % in anything else**: 95 % of `dc_x` is plane-closed. By the same classification of the `_s` samples (16.8 % of the run), 3.2 % is pure movement and 8.4 % is concatenations
  (`put`) and bitwise operators over a few operands.
* 89 % of the generated four-state bodies (46 926 of 52 822 units) are straight lines of plane-closed operations.

### 1.4 Where the 9 124 persistent X variables come from, and whether the X is LRM behaviour

The census (316 005 evaluations, +iterations=1): 9 124 variables hold X in at least 95 % of the evaluations with at most two turns; **9 120 of them have X from the first evaluation** (never in a turn): the
persistent set is the initial X of unreset state and of unwritten memories, propagated by the logic. By name: 6 794 sit in `tile` (core 4 686 of which `core_minimal` 2 908 / `be.calculator` 2 028; L2 slices 1 354;
`cce` 296; LCE 307+297), 747 in `core_coh_socket`, 700 in the on-chip network routers and I/O tiles; by kind: connection wires 4 311, other wires and struct fields 3 401, flops never reset (`*_r`) 716,
`unused*` outputs 432 (nothing reads them), memory arrays never written 181, priority-encode wires 83. Three source mechanisms are visible in the RTL:

1. flops and memories that BlackParrot does not reset (`bsg_dff`, `bsg_mem_*`, the register files): the core's FP and integer pipes read the unwritten register file entries every cycle (an idle pipe still evaluates
   its operands, and the cmark never writes an FP register), LRM 6.8 / Table 6-7: a `logic` variable is X until written;
2. deliberate `'x` in non-synthesis code: `bsg_encode_one_hot` assigns `addr[0] = BSG_UNDEFINED_IN_SIM('0)` (= `'x` for width > 1) and `addr_o = (((i-1) & i) == 0) ? addr : {1'bx}` (LRM 11.4.8 / 5.7.1);
3. undriven ports and nets (`wrapper.clk_i`-style connections of the standalone wrapper), LRM 6.6: z, and X inside the logic.

All three are **genuine LRM behaviour**: Verilator's two-state model replaces them by 0, the LRM-default simulation must not. 432 of the 9 124 are read by nothing. No persistent X was found that is an artefact of
the model (the planes are exact; `CARC_XB_CHECK=1` verifies the X-present bitmap against the planes after every evaluation in the reducers).

## 2. The rule: runs of plane-closed units in a slow sequence (`crates/carc-codegen-native/src/xq.rs`)

**What.** A dual unit (`u<d>_<u>`: test the unknown planes of what it reads, then the four-state body `_s` out of line or the fast body `_f`) whose four-state body is a straight line of
plane-closed operations (select, place, replicate, extend, `& | ^ ~`, reductions; no loop, no call outside `Qn`/`qsel_pl`/`qput_pl`, no X-birth) gets inline copies of the body: `_qn` (the planes only), `_qx` (the
X-present bitmap maintenance, split off the body's final `xbp`) and `_q` (both). In the guarded slow sequence `dc<N>_x` of a cluster (and in the inline slow branch of a dual-only cluster) a **run** of consecutive such
units becomes one test of the unknown planes of everything the run reads (the union of the units' entry tests, bitmap bits merged by word) and two arms:

```
if (xb word tests of the run's inputs) != 0 { u_a_qn(s); u_b_qn(s); ... u_a_qx(s); u_c_qx(s); }   // planes in registers, one bitmap maintenance per variable
else                                    { u_a_f(s);  u_b_f(s);  ... }                               // the fast bodies the entries would have chosen
```

LRM: every operator of the class is the 11.4 table evaluated per bit (and/or/xor/not: 11.4.8, reductions 11.4.9) or a copy of bits with their unknown and high-impedance values (selects 11.5.1, concatenation and
replication 11.4.12); no operation of the class creates an unknown bit from known ones, so the fast body (the dual-unit contract) is exact on known inputs, and the four-state body is the general one. The choice of
arm is a cost decision only. A run of units is the same set of statements in the same order as the unit entries ran; the bitmap bits are read only by entry tests and guards, which all sit outside the run (the
maintenance is done at its end, before the next statement), and the `_qn` bodies read planes, not bits.
Static (the form of the generated body, no profile). Default on. `CARC_NO_XQ=1` (generation time) leaves it out, `CARC_NO_XQ_RUNS=1` keeps a bitmap maintenance in every unit (no `_qn`/`_qx` split).

**Two design points that cost a measurement each** (section 4): (1) the run must not be broken by a test or a call per unit, or the compiler cannot keep a variable's planes in registers across the units (the 40 selects of
`dc3113` read the planes of one variable and store into the planes of another; with `xbp` calls between them every unit reloads and stores); (2) the entry test of every unit must survive in some form, because an unconditional
`_q` costs 2-3 times `_f` on an X-free unit and E902 and EL2 are full of X-free units inside slow sequences (one X input makes the cluster slow, the other units read known variables).

**Also in this lane** (`carcilator-rt/src/native/qp.rs`): `qsel_pl` took the limbs of a one- or two-limb plane through two nested closures; once a slow sequence held two copies of each unit LLVM left the closure
out of line and it cost **25.7 % of the instructions** of BlackParrot (a first build of the guarded runs: 146.6 G against 98.8 G). `qsel_pl` now reads the limbs by an `#[inline(always)]` function (`qsel_limb`), and
`Pl::from_two` (new) builds an integer plane from two limbs without a closure (`cvt` uses it); instruction counts of the baseline fell 0.3 % with it.

**Tests** (`crates/carc-codegen-native/tests/xspec.rs`, reducer `tests/sv/xspec_plane_units.sv`: a generate loop of one-bit selects, reverses, concatenations, bitwise operators and reductions over a vector that holds
X and Z in some phases of the run and is known in others, a LFSR moving the known bits every cycle):
* `plane_closed_units_run_inline_in_the_slow_sequence`: native equals the interpreter with `CARC_XB_CHECK=1` (the X-present bitmap is checked against the planes after every evaluation), the generated source holds the
  guarded runs (`_qn(s);`, `_qx(s);`), and it holds none with `CARC_NO_XQ=1` (so this test is **red under `CARC_NO_XQ=1 cargo test`**) and no `_qn` with `CARC_NO_XQ_RUNS=1`;
* `the_unsound_variants_fail_the_plane_closed_reducer`: `CARC_XQ_UNSAFE=1` (the fast body in the slow arm) differs from the interpreter, `CARC_XQ_UNSAFE=notail` (no bitmap maintenance at the end of a run) is stopped by the
  bitmap check (the printed values come from the planes, so only the check sees a stale bit: the first version of this test ran without the check and could not fail);
* `xq::tests` (unit): a plain store and a `qput_pl` store split into body and tail, arithmetic and loops are not eligible, a run keeps one maintenance per bitmap bit.

## 3. Measurements

BlackParrot 1x1, `+iterations=1` cmark / `+iterations=200` dhry, LRM default, free rebuilds of one generator output with the flags of a real split-crate build (`work/gen/<tag>`, `RUSTFLAGS` = relro partial +
ext-tsp; a rebuild of the base with `CARC_NO_XQ=1` is the baseline, same runtime), stdout identical to the base and to Verilator (cmark: the two-state run; dhry: Verilator), counts of `instructions:u` (one run,
deterministic to 5 digits) and `branch-misses:u` (min of the runs taken; **noisy by up to 2x between repeats on this host**: 1.65-2.1 G for the base, so only the direction is a claim).

| design / test | base (`CARC_NO_XQ=1`) | this lane | change | Verilator two-state | ratio to Verilator, base -> lane |
|---|---:|---:|---:|---:|---|
| BlackParrot cmark 1 it., instructions | 105.789 G | **98.379 G** | -7.0 % | 40.586 G | 2.607x -> **2.424x** |
| BlackParrot cmark, branch misses | 1.65-1.81 G | 0.75-0.79 G | -55 % (direction only) | 19.5 M | |
| BlackParrot dhry 200 it., instructions | 41.505 G | **38.982 G** | -6.1 % | 17.268 G | 2.403x -> **2.257x** |
| BlackParrot dhry, branch misses | 777 M | 425 M | -45 % (single runs) | 10.2 M | |
| BlackParrot cmark `--x-initial 0` | 78.518 G (v9-bench-era runtime, harness build) | 76.969 G | -2.0 % (0.3 % of it the runtime change) | | 1.93x -> 1.90x |
| BlackParrot cmark `--two-state` | generated source byte-identical (`--two-state`, rule on and off, `diff -r` of the crates: only the package-name hash of `Cargo.toml`) | | 0 | | 1.06x |
| XuanTie-E902 cmark 2 it., LRM default | 33.397 G | 33.329 G | -0.20 % | | |
| VeeR-EL2 dhry 30 it., LRM default, TRST testbench | 2.5028 G | 2.4781 G | -0.99 % | | |

The BlackParrot default is at 2.42x Verilator's instructions on cmark (2.26x on dhry), from 2.61x (2.40x): **the target (below 1.0x) is not met**, and the lane did not reach it by a wide margin; the remaining gap is
`dc` (below). E902 and EL2 gain a little (the units of their slow sequences that read known variables run their fast bodies behind one test instead of one test each).

By symbol class (G instructions, fixed-period `perf record -c 4000000 -e instructions:u`, cmark 1 it., so every sample is 4 M instructions):

| class | base | this lane | two-state | x0 |
|---|---:|---:|---:|---:|
| `dc<N>` | 39.9 | 44.8 | 29.3 | 41.9 |
| `dc<N>_x` (now holding the inline bodies of the runs) | 23.3 | 17.8 | - | 5.6 |
| `u_s` | 14.8 | 5.6 | 2.1 | 7.0 |
| crun/ccm | 6.8 | 7.3 | 4.5 | 7.5 |
| other, rt, kernel, dw, _f, libc, static_eval, std | 21.0 | 23.3 | 7.0 | 16.5 |
| total | 105.8 | 98.8 | 42.9 | 78.5 |

(The `dc` row grows by 4.9 G because the profile is by symbol and LLVM now places the guard and both arms of some runs in the cluster functions; `dc_x` + `_s` + `dc` together are -7.0 G.) 4 276 clusters have an out-of-line
slow sequence, none has it inline.

## 4. Experiments of this lane (every one measured on BlackParrot cmark 1 it., instructions)

| variant | BlackParrot | E902 / EL2 | verdict |
|---|---:|---|---|
| base | 105.8-106.1 G | | |
| `_q` per unit, unconditional, bitmap maintenance in each unit (no runs) | 103.49 G (-2.5 %) | not measured | the inline body alone removes the entry test and the call, not the loads and stores between units |
| `_q` per unit, unconditional, bitmap maintenance once per run (`all`) | 98.64 G (-7.0 %) | E902 **+0.34 %**, EL2 **+0.71 %** | regression on X-free units (`_q` is 2-3x `_f`); replaced |
| only pure-movement units unconditional (`move`) | 100.30 G (-5.5 %) | not measured | the non-movement units keep the entry and call |
| movement units unconditional, the others test then run `_q` or `_f` (`movecond`) | 115.15 G (**+8.5 %**) | not measured | **negative**: the tests break the runs, the planes no longer stay in registers |
| **one test per run, guarded arms (this lane)** | 98.80 G, then 98.38 G unhinted | E902 -0.20 %, EL2 -0.99 % | lands |
| the same with `qsel_pl` left with its closures | 146.62 G (**+38 %**) | | **trap**: an out-of-line closure was 25.7 % of the run |
| run guard with the `xl` (rare) hint | 98.80 G | | the unhinted guard is 0.4 % fewer instructions, fewer branch misses |

`movecond` and the first guarded-run build are the two experiments that went the wrong way; neither is committed as a mode.

## 5. What is left on BlackParrot (for the next lane)

At 98.4 G against Verilator's 40.6 G and the two-state build's 42.9 G (this lane's profile, G instructions):
* **`dc<N>` 44.8 G (two-state 29.3 G, x0 41.9 G).** The fast branch of the four-state cluster function costs 1.5x the two-state function at the same steps even with no unknown value around (x0 over two-state is +12.6 G in
  `dc`): guards, epilogue clears and X-present counters, store checks, 12-step clusters (4 224 of them) at the LRM default. Not decomposed here (an IBS profile with line tables, `tools/bench/perf_symb.py`, would do it; the
  v9-xdcx account for EL2 found nothing above 3 % per item); this is now the largest item and the next lane's.
* `dc<N>_x` 17.8 G for 89 M slow cluster runs (200 instructions per run: the run bodies are about half, the rest the function frame, the `ox` snapshots and the output compares).
* `u_s` 5.6 G: the units that are not plane-closed (wide accumulators over `Qn<L<K>>`, array index selects, arithmetic).
* Initial X is **genuine** (section 1.4): no static rule removes it; a rule that folds a constant X (v9-xconst) or proves a unit X-free (v9-xfree) does not apply to the 9 124 persistent variables, which are data flowing
  from unwritten register files and `bsg_*` memories, not constants.

## 6. Gates

`cargo fmt --all` clean; `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit --exclude carc-sched --all-targets --release -- -D warnings` clean; `CARC_XB_CHECK=1 cargo test --release
-p carc-codegen-native` and `-p carcilator-rt` (see the hand-back). Builds: 2 harness builds of BlackParrot were allowed and 1 was used (the x0 model, for the attribution); every other BlackParrot model is a free rebuild of a
generator output (`CARC_GEN_ONLY=1`, then `cargo build` of the generated workspace). E902 and EL2: 5 harness builds each (rule off before and after the runtime change, rule on at three stages).
