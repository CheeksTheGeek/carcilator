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
  `qv66439 = qv405` copies. Classified from the generated source (`work/clsx.py`: the operations of each unit's four-state body, weighted by the samples of the `dc_x` that calls it):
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

## 2. Rule: plane-closed units run inline in the slow sequence (`xq.rs`)

(Result and table: sections 3 and 4.)
