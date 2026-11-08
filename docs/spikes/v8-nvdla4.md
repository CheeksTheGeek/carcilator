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
  those of its cluster (`CARC_PROF_CL`). `tools/steps.py`-style joins are not committed.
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
