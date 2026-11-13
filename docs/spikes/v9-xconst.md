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
