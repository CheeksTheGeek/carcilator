# v9-xconst: `@*` over whole arrays, then constant-X cone folding

Base f1e1c50b (= lane/v9-arrwk + lane/v9-bench). Counts are `instructions:u` / `branch-misses:u` from `perf stat` on one pinned CPU (count based, exact).

## 1. Part 1: `always @* rt = t[ri]` over a whole array

v9-arrwk reported 1002 native runs against the interpreter's 501. **Not reproducible on this base**: the three v9-arrwk rules that landed after the report (notify skip for held values, per-element report
`arr_sync_e<v>`, level guard) removed the over-wake. Reducer `xarrstar.sv` / `xspec.rs implicit_events_on_whole_arrays_wake_on_the_element_read` (event-driven `@*` over 8/32/64-bit two- and four-state
arrays, a run-time index, a constant index, an element of a packed array, stores of the held value; and `always_comb`):

| block | LRM 9.4.2.2 | interpreter | native |
|---|---|---|---|
| `@* rt = t[ri]` (run-time index) | any element of `t` or `ri` changes: identifiers are added, not index expressions | 102 | 102 |
| `@* rc = t[3]` | the identifier `t` | 102 (whole variable) | **16** (that element only, `term_nelem`) |
| `@* d = p8[ri]` fed by stores of the held value | no change, no event | 27 | 27 |

The brief's reading ("sensitive to `t[ri]` and `ri`") is not the 1800-2023 text: 9.4.2.2 says "All net and variable identifiers that appear in the statement will be automatically added", and its
Example 6 (`state[IDLE]` -> `@(state or go or ws)`) shows the whole variable. So a run-time index waking on any element store is the specified behaviour, and the interpreter is the oracle for it. Native is more
precise than the interpreter for a constant index (16 against 102: fewer wakes, not more; a block whose body is a function of its reads cannot tell). The xarrsync.sv `reads` counter (101) is equal in both.
What remains and is **not** fixed: static *combinational* units (`always @*` classified Comb, whose body is not idempotent, e.g. `n = n + 1`) still re-run when a store of the held value marks the array dirty
(102 against 27 in the reducer's static section); only a non-idempotent body can see it.

## 2. Part 2: constant-X cone folding

### What exists, what changed

`carc_opt::seqconst` (lane v8-seqconst; runs after the planner flattens, for a single-instance design) already proves *sequential constants* (F: a variable all of whose writes store the value it starts with;
K: a settled combinational value), substitutes them into the readers, deletes the writes and the processes only they fed. It refused every constant with an X/Z bit, so no variable of a four-state design
that starts at X ever qualified: its fold was inert at the LRM default. This lane lets it use them (`CARC_NO_XCONST=1` restores the old rule):

* **F facts with an X initial value** (LRM 6.8, Table 6-7). The assumed value is the storage initial value; the induction is unchanged: every write stores what the variable already holds, evaluated under the current
  assumptions by the interpreter's own operator evaluation (`x & 0 = 0`, `x | 1 = 1`, `z` into a logic operator is `x`, an `if` on an X condition takes the else arm, `c ? x : x` is `x`: LRM 11.4, 12.4). A flop
  `q <= q + w` with `w` constant X, a shift register fed by X, a `clk ^ 1` toggle of an X clock, all fold.
* **Undriven nets are z** (LRM 6.6): a four-state `wire` with no write at all is the constant z (the interpreter's cell value); every four-state net starts at z, so a driven net is F only if it is driven z.
* **Arrays of four-state elements written only X** (one dimension, no initialiser): the array is the constant X (an out-of-range read of a four-state array is X too, LRM 7.4.6, so the constant is only
  all-X). Reads `v[i]` become the constant, writes `v[i] <= ...` go.
* **K facts may start at X/z**: the settle of a K variable from X/z to its known value is an event for a watcher. `edge_fires` now implements the four-state edge table (LRM 9.4.2, Table 9-2: `posedge` 0 -> 1/x/z and
  x/z -> 1; `negedge` 1 -> 0/x/z and x/z -> 0): `negedge` of a `wire` that settles z -> 0 keeps its variable out of the fold, `posedge` does not.

### When a variable is not constant (the documented rule)

The pass is skipped for a design with a testbench file, a C++ main, VPI (`--vpi`/`--public`), a trace, or any `force`/`release` (`design_has_force`), exactly as before. Inside it a variable is never folded if it is
`public`/`public_rd`/`forceable`/`proc_tri`, is written by a procedural assign, force or release, by a hierarchical path (`Place::Hier`, `bad`), through an output argument (`Arg::Place`: `$value$plusargs`,
`$sscanf`, DPI), by a part select with a run-time position, or by a bit select of a packed vector. A write that stores anything but the assumed constant refutes it, so a variable the testbench writes once is not
constant. The IR has no `$deposit`; `vpi_put_value` is the VPI case above. A top-level input is written from outside the IR (no write in the design) and is never a candidate.

### Census (generation only, `CARC_SEQCONST_LOG=1`, harness flags, LRM default)

| design | variables | constants old rule | constants now (F / K) |
|---|---:|---:|---:|
| E902 default | 14 827 | 0 | 732 (7 / 725) |
| C906 default | 44 401 | 0 | 1 480 (46 / 1 434) |
| EH1 default | 16 723 | 2 | 1 105 (922 / 183) |
| BlackParrot 1x1 | 129 814 | 148 | 1 041 (587 / 454) |
| OpenPiton 1x1 | multi-instance: the pass does not apply (not done) | | |

The v9-bench census counted 1 908 (E902) / 7 199 (C906) persistent-X variables; most of those are **not constants**: they are X until a reset or an event writes a known value (E902's TAP / debug unit: the
`had` registers are written 0 by the reset, `reset-valued but not constant`), and persist for >= 95 % of the samples without being provable constants. Only variables whose *every* write is X (or which are never
written) fold. `x_cr_had_top.jtag2_pin_tms_o` (an alias of the TAP's `tdo`) is the typical survivor of the census: its cone contains a reset.

### Measurements

All `instructions:u` / `branch-misses:u`, one pinned CPU, same binary, A/B by `CARC_NO_XCONST=1` (the old rule) at generation time, stdout identical (md5 of the lines not starting with `- `) in every pair. Harness flags, LRM default
(no `--two-state`), Verilator is the reference `Vsim` of RTLMeter's `work/` run in the same way.

| run | old rule | **final (F facts)** | change | Verilator | final / Verilator |
|---|---:|---:|---:|---:|---:|
| probe `v9b_xconst_cone.sv` | 3.636 G | **2.583 G** | -29 % | (two-state 1.497 G) | |
| E902 cmark `+iterations=20` | 1 899.80 G (1.206 G br-miss) | **1 899.13 G** (1.097 G) | -0.04 % (br-miss -9 %) | 1 713.26 G | 1.109x |
| C906 memcpy | 454.511 G (6.661 G) | **454.511 G** (6.282 G) | 0.00 % (br-miss -5.7 %) | 280.64 G | 1.62x |
| EL2 dhry (TRST-fixed testbench, `+iterations=60`) | 500.81 G (520 M) | **491.09 G** (554 M) | **-1.9 %** | 498.06 G | **0.986x** |
| OpenPiton 1x1 dhry | not applicable (the pass needs a single-instance design; OpenPiton keeps its instances) | | | | |

### Negative experiments (kept as switches, default off)

1. **K (settled) facts for variables that start at X/z** (`CARC_XCONST_K=1`): 732 constants on E902 (725 K), 1 480 on C906, but E902 cmark **+1.1 %** (1 920.76 G), C906 memcpy -0.7 % (451.35 G), EL2 dhry **+2.1 %**
   (511.35 G). Removing the K processes changes the cluster partition and the four-state units that remain run more. Not default.
2. **Keep the reads as reads** (`CARC_XCONST_KEEP_READS=1`: only delete the writes and the processes, no X literals in the readers): E902 +1.0 % (1 919.12 G), so the regression is not the X literal.
3. Probe `sh` array: `sh[0] <= tdi` stores z, the loop stores X: the array holds two constants (z and x), so no single-constant fold exists; a z-or-x abstraction would differ from the interpreter on a direct read
   (`q = sh[63]` prints z or x). Only `tdi`, `tms` and `st` fold; the 64x32-bit shift register still runs the four-state slow path (2.58 G against 1.50 G two-state).

### What is not done
* K facts and X-literal readers (above) need a cluster-level fix before they pay.
* Multi-instance designs (OpenPiton 1x1, `system.sw`): `seqconst` runs on the flattened single instance only. A per-instance fold would have to unify the instances of a definition (a variable is constant only if it is
  constant in every instance) or uniquify them; not attempted.
* Per-element array facts (constant-index writes next to a loop store), z-or-x sets.
* The v9-bench estimate (~400 G, 40 % of the xslow excess) assumed the 1 900 persistent-X variables are constants: they are not (reset), so the available constant-X population is 7 / 46 / 922 / 587 F variables on E902 /
  C906 / EH1 / BlackParrot.

### Switches
`CARC_NO_XCONST=1` (the previous rule), `CARC_XCONST_K=1`, `CARC_XCONST_KEEP_READS=1`, `CARC_XCONST_UNSAFE=1` (reducer only: folds a variable that is written; must go red), `CARC_SEQCONST_LOG=1`,
`CARC_SEQCONST_WHY=<name substring>` (+ `CARC_SEQCONST_WHY_BODY=1`: why a candidate was refuted, with its writer body).

## Part 3 (lane v9-xconst, round v9 four-state gap, 2026-11-16): units with X/Z constants keep a fast body

Base 89328291. Counts are `perf stat` `instructions:u` / `cycles:u` / `branch-misses:u` on one pinned CPU (14, sibling 30 idle), interleaved base/new, min and median of >= 6 runs. Base = `CARC_NO_XCONST_FAST=1` at
generation time (same binary). stdout (lines not starting `- `) is identical in every pair and equals the reference Verilator's on BlackParrot.

### 3.1 Where the units are (BlackParrot 1x1 cmark, `CARC_XSPEC_STATS=2`, `+iterations=2`, generation log of the base)

| | units | what |
|---|---:|---|
| "constant with X or Z bits" | 1267 | 580 used by a `Write` (`x <= 'x`), 552 by a `Bin` (`===`/`!==` against `'x`), 124 by `Inside`, 9 other |
| "system function with a four-state result" | 278 | all `$time` (the render of an assertion message), known by construction |

Run counts of the units that had **no** fast body: 625 units, **172 M runs** (of them 276 clocked units with a `Bin` on an X constant: 120.9 M runs, all the `bsg_mem_1rw_sync_synth` assertion
units, 785 142 runs each, no state written; 63 comb `Inside` units 19.8 M; 136 comb `Write` units 10.8 M; 139 clocked `$time` units 20 M). Dual units that did have a fast body ran 345 M fast and
153 M four-state (X present in an input) in the same run: the "persistent-X" cost is mostly *those* 153 M runs (lane v9-xdom), not the units without a fast body.

The "cannot leave" counts (1118 "may read ...", 356 "writes a place that is not a variable or a local") are units whose fast body has no X-birth; they have a fast body already and only lack the leave.
After this lane the BlackParrot generation has **19** units without a fast body (wide X constants, 130/220-bit values, two dynamic indexes), 11 of which run (0.78 M runs).

### 3.2 What changed (`fast.rs`, `stat.rs`, `fast/defn.rs`)

* **Leave at the use** (`xconst_leave_at_use`, `emit_op_inner`): an X/Z constant that is not only a `?:` arm (`xarm`) or a case label no longer makes the unit have no fast body when the unit can leave
  (`bail`). Every operation that uses it emits `if !(false) { <unit>_s(s); return; }` first, so reaching it hands the unit to the four-state body (restart from the inputs, as the other `xguard`s do);
  a run that does not reach it never sees X. A use that every run reaches (its block post-dominates the entry, `block_always_reached`) gives no fast body: the fast prefix would be wasted.
* **Exact uses, no leave** (`xconst_exact`): with all operands known (the fast body's inputs are) `a === c` is 0 and `a !== c` is 1 for a constant `c` with X/Z bits (LRM 11.4.6); `a ==? c`/`a !=? c` take the
  X/Z bits of `c` as wildcards; `a inside {.., c, ..}` is the same (`case_cond` already did that). A constant that is the label of a `switch` next to other uses is handled the same way.
* **Four-state-result system functions**: `$time`/`$stime` have a four-state type but are always known: no X-birth.
* **Clocked units** (`unit_redo_why(.., clocked)`, opt in): a non-blocking store (no delay) does not change what the run reads (the commit pass applies it), so a clocked unit with such stores can be
  redone by its four-state body; `vars_stored_before_read` no longer counts non-blocking stores as stores. Pure two-state system functions (`$countones` ...) no longer block the redo.
* Unit log: `CARC_NATIVE_LOG` prints why a unit cannot leave also for the class/sys/split exclusions; the X-birth reason names the kinds of operation that use the constant.

Switches (generation time): `CARC_NO_XCONST_FAST=1` (everything off: the base), `CARC_XCLOCKED_BAIL=1` (clocked units can leave, **off by default**), `CARC_XCONST_SYS=1` (units that need the system context,
which cannot leave, get a fast body when every use of the constant is exact, **off by default**). `CARC_NO_XLABEL=1` keeps its meaning.

### 3.3 Measurements (default build, LRM four-state, new = this lane's default)

| fixture | base | new | change | stdout |
|---|---:|---:|---:|---|
| BlackParrot 1x1 cmark `+iterations=2` (6 pairs) | 97.855 G instr, 67.75 G cycles (min), 0.350 G br-miss | **95.967 G**, **66.58 G**, 0.355 G | **-1.93 % instr, -1.7 % cycles**, br-miss +1.4 % | = base = Verilator |
| E902 cmark `+iterations=3` | 40.922 G | 40.922 G | identical (same code) | = base |
| EL2 dhry (TRST-fixed tb) `+iterations=30` | 2.128 G | 2.128 G | identical | = base |
| EH1 dhry (TRST-fixed tb) `+iterations=30` | 2.026 G | 2.024 G | -0.1 % | = base |
| Servant qerv dhry `+iterations=300` | 45.488 G | 45.488 G | identical | = base |

#### Negative experiments (kept as switches, default off)

1. **Units that need the system context (no leave), `CARC_XCONST_SYS=1`**: with the exact `===`/`!==` and the `$time` rule the 276 BlackParrot assertion units get a fast body. They are tiny
   and their X-present inputs toggle, so the dual guard is the cost: instructions 95.967 G -> 96.889 G (**+0.96 %**), branch misses 0.364 G -> 0.391 G. The 120 M slow runs they had were cheaper than the
   guarded pair. Off by default.
2. **Clocked units can leave (`CARC_XCLOCKED_BAIL=1`)**: sound (reducer with `CARC_XB_CHECK=1`, equal to the interpreter), but BlackParrot (identical instructions with and without it: the clocked
   X-constant units that are not assertions never run in cmark), Servant (the RF RAM unit gets a fast body, instructions identical: its `memory` array has X elements, so its guard always says
   "four-state"), E902, EL2, EH1 do not change. Off by default; there is no unit in the fixtures it pays for.
3. Servant qerv: nothing in this lane's area. Its X comes from the RF RAM read (`i_ren ? memory[..] : 'x`), a *legitimate* X that every reader sees: the cost is the four-state runs of the readers
   (lane v9-xdom / v9-xclus), not a unit without a fast body.

### 3.4 Tests

`tests/sv/xspec_xconst.sv` + `xspec.rs::constants_with_x_and_z_leave_the_fast_body_at_their_use`: case default `'x`, `? :` with an `'x` / `'z` arm (taken and not taken), an `if` storing `z`, `==`, `===`, `&`,
`|`, a concatenation, `inside`, `==?`, `!=?`, `!==` with X constants, an always-reached X use (no fast body), a unit with a system task whose condition compares with an X constant, `$time`, a RAM read port
with an X default, X and Z inputs at every position; native == interpreter with `CARC_XB_CHECK=1` by default and with `CARC_XCLOCKED_BAIL=1`, `CARC_XCONST_SYS=1`, `CARC_NO_XCONST_FAST=1`, and the
default has more fast bodies than `CARC_NO_XCONST_FAST=1`. `case_wildcard_items_do_not_cost_the_unit_its_fast_body` keeps its meaning (`CARC_NO_XLABEL=1`).
