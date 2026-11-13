# v9-opx: OpenPiton 1x1 at the LRM default (four-state) against Verilator two-state

Base deb0015b (integ/v79 + v9-e902 + v9-chgst one-plane edge sampling + v9-xbfix OpenPiton build fix). OpenPiton 1x1, harness flags (`--legacy-change-init`), native-only. Counts are `instructions:u` and
`branch-misses:u` (exact; `perf stat` on CPU 5); cycles are `cycles:u`, min of 5 interleaved runs on CPU 5 (noisy: other lanes share the machine). dhry is run as `+iterations=60 / 120`
(the full test is 6200): the slope between the two is the steady state per iteration, the intercept is the boot (about 2.2 G instructions at the default).

## 1. Attribution (base deb0015b)

`dhry +iterations=60`: default 20.79 G instructions, `--two-state` 4.26 G, Verilator 5.26 G. Per dhry iteration (slope 60 -> 120): default 272 M, `--two-state` 48 M, Verilator 54 M. Boot (`hello`): default 2.03 G,
two-state 0.79 G, Verilator 0.99 G. So the default was **5.7x two-state per iteration and 3.9x Verilator**, and 15x Verilator's branch misses.

Method: `perf record --call-graph dwarf` (instructions:u, 20 iterations, 10 k samples) of the harness build; every sample is classified by its leaf symbol, by the generated function that owns it
(`tools` of this lane: `classify.py`, `rtentry.py`: the outermost runtime frame under a generated frame) and, with a line-tables rebuild of the same generated crates, by generated source line.

| class (leaf symbol, % of instructions) | base |
|---|---:|
| `BitVec`/`ops`/`SmallVec` code (`from_planes`, `resize`, `bin`, `and`, `mask`, `sel`, `ge`/`le`, `splat`, ...) | **45.9** |
| static_eval (trigger sampling, dirty-chunk calls) | 8.5 |
| event kernel (`Kernel::run`, `notify_now`, `check_waiter`, ...) | 8.9 |
| dirty walk `dw` (inlined fast clusters) | 6.3 |
| `Qn` (typed plane ops, inlined) | 3.4 |
| event-driven process bodies (`p<N>`) | 3.2 |
| `arr_sync` | 2.6 |
| `crun`/`ccm` (clocked units) | 2.5 |
| `_s` four-state bodies | 2.2 |
| `dc_x` slow sequences | 2.1 |
| `dc` / `_f` fast bodies | 2.4 |
| other (libc, runtime) | 11.6 |

The 46 % in `BitVec` code is not X cost. By the runtime entry point that reaches it:

| runtime entry (generated caller) | % of all instructions | what it is |
|---|---:|---|
| `Qn::bin_bv` (power) | **19.9** | `(2 ** l1) - 1` with `l1` a known `integer` loop counter, in the four-state bodies of the cva6 issue stage / LSU clusters |
| `Qn::case_range` / `ops::case_range` | **17.4** | the cva6 decoder's `case (x) inside [lo:hi]` over 3- and 8-bit fields |
| event kernel `run` (threads) + `notify_now` | 7.7 + 3.9 | event-driven processes and the static/dynamic boundary |
| `ops::extract`, `splat`, `to_bv`, `inside`, `case_match` of dynamic bodies | 8 | event-driven code |

Both are operators without a plane formula, which the typed four-state body sent through `BitVec` (`to_bv` -> `ops::bin`'s own machine-word path -> `from_bv`): the machine-word path exists, the conversions around it
cost more than the operation, and **every operand was known**. Nothing about X.

X census (`CARC_XCENSUS`, `CARC_XSPEC_STATS=2`, `CARC_XUNIT`; one stats build, `dhry +iterations=20`, 65 300 evaluations):

* 12 304 variables are X at some evaluation; mean population 3 850 per evaluation; **no evaluation has an empty bitmap**.
* 3 702 are X in at least 99 % of the evaluations (never reset and never written: cva6 core 1 447, the NoC routers of the tile and the chipset I/O crossbars 1 100, L1.5 157, L2 144, debug module 67...),
  171 more are X between 10 % and 99 %, 6 082 only while reset settles (< 1 %).
* This is LRM 6.8 behaviour (registers without reset start as X; OpenPiton's testbench only resets part of the design) and it must stay. The `chipset` routers and the UDN/DDN nodes that the program never uses are
  X for the whole run but their clusters never run.
* Of the 12.4 M dual-unit runs in 20 iterations, 3.0 M (24 %) took the four-state body; the causes by class (the variable sets that sent the run slow): 3.36 M (c) unknown again after a known value, 0.64 M (a) unknown
  whenever observed, 24 k (b) unknown only before the first known value. The leaders are datapath registers that are X between valid operations (`i_scoreboard.rs_data`, `resolved_branch`, `dmbr_replenish_cycles`,
  FIFO pointers of the chip-to-FPGA bridge). Cost of that class (`_s` + `dc_x` after the rules below): about 12 % of the instructions: the genuine X tax.

The other part of the gap is a **schedule difference**, not X: at the LRM default 71 of 26 892 units were event-kernel processes (two-state: 22). 8 units were refused by the emitter ("four-state parameter or result wider than
the typed limit"): `is_inside_execute_regions(ArianeCfg, addr)` and its relatives take cva6's 6 434-bit `ariane_cfg_t` constant as a parameter; each forced its readers and feeders (cva6's whole commit/issue control, 25 more units)
onto the kernel as `FeedsDynamic`. Those threads were 29 % of the instructions plus the boundary (`sync_out`/`notify_now`/`arr_sync`) cost.

## 2. Changes (all default-on, each with an off switch and a reducer)

| # | change | where | off switch | reducer |
|---|---|---|---|---|
| 1 | **Known operands of power / case ranges in machine words.** `Qn::bin_bv` (power), `un_bv` and `Qn::case_range` compute operands that are fully known at run time (and at most 128 bits) with `ops::bin_known_fit` / `range_known`, never through `BitVec`; an X or Z operand of a range is never a match (a comparison with X is X, never 1: LRM 11.4.4, 12.5.4), a power of an X operand goes to the vector path as before | `carcilator-rt` `qp.rs`, `ops.rs`; the generator names the forms (`fast/quad.rs bin_bv_fn/case_range_fn`) | `CARC_NO_QKNOWN=1` (generation time: emits `bin_bv_general` / `case_range_general`) | `tests/xspec.rs powers_and_case_ranges_of_known_operands_skip_the_bitvec_path` (`tests/sv/xqknown.sv`: signed and unsigned ranges, 0, 1, X, Z operands, negative exponents, `0**0`, `0**-3`, native == interpreter, the switch gives the same output); `carcilator-rt/tests/qp_diff.rs known_operands_of_the_bitvec_operators_take_the_machine_word_path` (random 0/1/X/Z operands of widths 3..130 against `ops::bin`/`un`/`case_range`; red with `lo <= v` changed to `lo < v`) |
| 2 | **Wide literal arguments bound into a copy of the function** (`carc_opt::cargs`, run first in `optimize`): a call `f(<literal of >= 1024 four-state bits>, ..)` of an `automatic` function whose parameter local is only read whole gets a copy of `f` without that parameter, the reads being the literal (`fold` then folds the constant selects). One copy per (function, parameter, literal); nested calls are handled in later rounds (at most 256 copies) | `crates/carc-opt/src/cargs.rs` | `CARC_NO_CONSTARG=1` | `tests/xspec.rs wide_constant_arguments_are_bound_into_a_copy_of_the_function` (`tests/sv/xconstarg.sv`: a 3104-bit configuration struct, two constants, a nested call that passes the parameter on, X/Z addresses; native == interpreter; **with the pass 4 static / 1 dynamic units, without it 1 static / 4 dynamic**) |
| 3 | **`arr_sync` compares eight elements at a time** (arrays of at least 16 elements: a store marks the array, the scan finds the one changed element of 256 without visiting the others) | `stat.rs` | `CARC_NO_ARRSYNC_CHUNK=1` | `tests/xspec.rs array_reports_compare_eight_elements_at_a_time` (`tests/sv/xarrsync.sv`: 37 elements, waits on elements in a chunk and in the tail; **red with the first tail element skipped**, `mem[32] >= 2` resumes a clock late) |
| 4 | (diagnostic) `CARC_NATIVE_LOG_DYN=1` lists the unit numbers (`u<N>`, the number of the `p<N>` thread function and the `u0_<N>` of the generated code) of the schedule's dynamic units | `stat.rs` | | |

### Why the structure of change 2 and not a wider emitter

The refused function was `ariane_pkg::is_inside_execute_regions(ariane_cfg_t Cfg, address)` and 7 relatives. `ariane_cfg_t` is 6 434 bits; the four-state body holds values of at most `QMAX` = 1 024 bits as typed planes and
`max_wide` for the static path is a separate limit; raising `QMAX` to 8 192 only moved the refusal to "four-state value in the static path (6434 bits)". The argument is an elaboration constant, every read of the parameter is a whole
read followed by an `extract` at a constant offset (`Cfg.NrExecuteRegionRules`, `Cfg.ExecuteRegionAddrBase` as a 1 024-bit array indexed by the loop counter): after the copy the 6 434-bit value disappears from the body and
the array select is over a 1 024-bit literal that fits. The same constants (CVA6, Ariane, Cheshire configurations) occur wherever a package function takes a configuration struct.

## 3. Measurements

Per-step table (dhry `+iterations=60` / `120`, `instructions:u`; steady state per iteration = slope; boot = hello):

| step | dhry 60 | dhry 120 | per iteration | hello (boot) | br-misses 60 / 120 |
|---|---:|---:|---:|---:|---|
| base deb0015b | 20.793 G | 37.088 G | 271.6 M | 2.033 G | 58.7 M / 110.6 M |
| + 1 known power/range | 12.908 G | 22.562 G | 160.9 M | 1.645 G | 55.3 M / 106.2 M |
| + 2 wide literal arguments | 6.578 G | 10.988 G | 73.5 M | 1.236 G | 32.1 M / 58.4 M |
| + 3 arr_sync chunks (= final, harness build) | **6.423 G** | **10.833 G** | **73.5 M** | **1.081 G** | 26.3 M / 48.7 M |
| `--two-state` (same binary base) | 4.262 G | 7.153 G | 48.2 M | 0.787 G | 5.5 M / 6.4 M |
| Verilator 5.053 two-state | 5.260 G | 8.518 G | 54.3 M | 0.991 G | 6.9 M / 9.3 M |

Cycles (`cycles:u`, dhry 120, min of 5 interleaved on CPU 5, load from other lanes: noisy): base 18.49 G, final 6.76-6.93 G, `--two-state` 2.76 G, Verilator 3.17 G.

Harness runs (`NATIVE_ONLY=1`, full tests, CPU seconds user+sys beside the reference Verilator in the same run; stdout identical to Verilator's in all four, native not hybrid):

| test | base (v9-xbfix) native / Verilator | **final** native / Verilator | ratio base -> final |
|---|---:|---:|---:|
| hello | 0.23 / 0.10 | 0.14 / 0.10 | 2.3x -> 1.4x |
| dhry (6200 it) | 239.1 / 34.3 | 85.2 / 34.0 | 7.0x -> 2.5x |
| token (1100 it) | 169.1 / 39.0 | 54.1 / 35.2 | 4.3x -> 1.54x |
| fib (900 it) | 170.5 / 35.6 | 53.8 / 35.6 | 4.8x -> 1.51x |

Build: 102 s wall / 303 s user (base 102 s / 328 s): unchanged.

**The target (below 1.0x of Verilator two-state) is not met.** What is left, per dhry iteration (instructions 73.5 M against 48 M two-state and 54 M Verilator; but cycles 2.1x of Verilator because of IPC 1.6 against 2.7):

* steady-state profile (300 iterations, 24 G instructions): dirty walk `dw` 28 %, static_eval 14.5 %, `dc_x` slow sequences 9.6 %, event kernel 8.4 %, fast bodies `dc`/`_f` 10.6 %, `_s` four-state bodies 7.5 %, `crun` 5.8 %, `BitVec` 1.1 % (was 46 %); the two-state build at 300 iterations (15.8 G): `dc` 50 %, static_eval 19 %, kernel 6 %, crun 6.5 %. **The X work (`dc_x` + `_s`) is 4.1 G of the 8.2 G gap, the kernel/boundary 1.1 G,
  the rest is the four-state machinery of the fast path (entry/guard tests, bitmaps).**
* IPC: dhry 120 `perf stat`: final 6.89 G cycles, frontend-stalled 2.98 G (43 %), branch misses 46.6 M, L1i misses 25.3 M, **L1d load misses 163 M**; two-state 2.77 G cycles, 6.1 M branch misses, 5.1 M L1i, 58 M L1d; Verilator 3.65 G cycles, 5.2 M, 5.1 M, 28 M. The four-state model's state is
  larger (two planes, the X-present bitmap, shadows) and its text is 29.7 MB against 22.4 MB; `static_eval` alone takes 19 % of the L1d misses.

## 4. Experiments that did not land (all free rebuilds of the one generator output, instructions at dhry 60 / 120)

| experiment | result |
|---|---|
| cluster size (`CARC_CLUSTER`): 3 / 4 / 6 / 12 (default) / 24 / 40 | 5.94 / 6.00 / 6.07 / **6.42** / 7.18 / 8.09 G at 60; 9.99 / 10.12 / 10.22 / 10.83 / 12.25 / 13.85 G at 120. Cycles (min of 5): 7.66 / 7.23 / **6.59** / 6.76 G for 3 / 4 / 6 / 12: the instruction gain of small clusters (-5.8 % at 6) turns into -2.6 % cycles at 6 and a loss below it (branch misses 21.8 M at 6, 31.6 M at 3). EL2 and E902 are fastest at 12 (v8-xpers) and no static property separates OpenPiton, so the rule stays |
| writer-set unit marks (`CARC_UMARK=1`, v9-xram) | 6.4226 G / 10.828 G against 6.4229 G / 10.833 G: no cluster qualifies / no effect |
| `arr_sync` as the OR of eight differences instead of a slice compare | 6.583 G against 6.423 G (bounds checks); the slice compare landed |
| raising `QMAX` to 8 192 for the wide parameter | the refusal moves to "four-state value in the static path (6434 bits)": not a path |

## 5. Not done, found on the way

* Native `@(mem[k])` over-wakes when the array has an event-driven reader (every store to the array wakes the waiters of every element: 101 wakes where the interpreter and the LRM give 5-6; `tests/sv/xarrsync.sv`, also in the base). The interpreter is right.
* `always @(mem[k])` on an array of 32-bit or four-state 64-bit elements built at the LRM default fails `rustc` (E0308, `lp4_0 = c0` with `u32`/`u64`/`u128` mixed) in the base.
* The four cache RAM arrays (`l15.dtag/dcache`, `l2_tag/l2_data`, 104-144-bit elements, zeroed by an `initial` loop) stay event-kernel processes: wide-element arrays that event-driven code touches are not native fields; their cost is now small (0.1 % each) next to the boundary they cause.
* The remaining dynamic units are the testbench/monitor ones (`pc_cmp`, `ciop_fake_iob`, `fake_mem_ctrl` DPI): 27 against two-state's 22.
* E902 and EL2: the generated crates of the LRM-default builds are byte-identical to the base's (`diff -rq` of the generated trees, only the build-hash name in `Cargo.toml` differs), so their instructions are unchanged by construction.
