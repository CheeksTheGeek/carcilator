# v9-heldwk: non-idempotent comb units on held-value stores, and the per-instance constant fold

Base f4c41294 (= lane/v9-xconst). Counts are `instructions:u` / `branch-misses:u`.

## 1. Part 1: a static comb unit that counts its runs re-ran on stores of the held value

### Reproduction

`xarrstar.sv` (v9-xconst) and `xheldwk.sv` (new, 12 counters over scalar, vector-bit, array and two-state-array inputs, a function with a `static` variable, a counting unit feeding a plain comb chain and a clocked reader).
LRM 9.4.2: an event control resumes on a *value change* of an event expression; 9.4.2.2 adds the identifiers the statement reads. A store of the value a variable already holds is no change, so a process that counts its runs
must not run. Interpreter and native, before the fix (`CARC_NO_NONIDEM=1`):

| process | interpreter | native, before | native, now |
|---|---:|---:|---:|
| `always @* begin rs = s; ns = ns + 1; end`, `s <= s` every clock | 1 | **102** | 1 |
| same over `v[3] <= v[3]`, over a wire `m = a & 0` that never changes | 1, 1 | **102**, **102** | 1, 1 |
| `@* ... t[j]`, `u[j]` (held stores into an unpacked array; `bit` array too) | 27 / 26 | 102 / **101 -> 102** | 27 / 26 |
| `always_comb` and `@*` with a call of a function with a `static` counter | 1 | **102** | 1 |
| a plain comb chain fed by a counting unit (`fed2 == 2` seen by a clocked reader) | `seen 100` | `seen 0` | `seen 100` |
| xarrstar static section (`always @* nsame = nsame + 1; rsame = p8[ri]`) | 27 | **102** | 27 |

### Root cause

The static schedule runs a unit when a mark of something it reads is set, and the marks are only as exact as the writers' compares:

1. the members of a cluster run together (`stat.rs`: "running a clean unit again is a no-op, so the cluster runs whenever any member is dirty"); with `ns = ns + 1` and an index `i` that changes every clock in another member of the cluster, every
   member ran once per clock;
2. an array store cannot tell which element changed and always marks its readers (`marks_parts`: "An array write cannot tell which element changed and always marks its readers"), so a store of the held value runs a reader.

Both are harmless for a body that is a function of what it reads (the same stores again), and wrong for a body that keeps state. An exact guard per unit would cost every cluster; the event kernel is exact already (it compares the old and the new value at each store; the
v9-arrwk notify skip and element report). So such a unit is event-driven, like a combinational process with a side effect (`DynReason::SideEffectsInComb`) or a latch that reads what it writes (`LatchGlitch`, the existing precedent: "a unit whose result depends on when it ran
(it reads what it writes) stays event-driven").

### The idempotence rule (`carc-schedule` `build.rs counts_its_runs`, `DynReason::NonIdempotent`, off switch `CARC_NO_NONIDEM=1`)

A combinational process (`always @*`, `always_comb`, `always_latch`, `always_ff` that the analysis classed Comb/Latch; not a continuous assignment, whose self-dependence is a loop the loop machinery already judges) is **not idempotent** when it
reads, before writing it in the same activation, a variable it writes: `reads - covered` overlaps `writes` (and the per-store `write_deps` shortcut cannot prove the stores closed). That covers `n = n + 1`, accumulators, `x = x | ...`, the static variables of a called function
(they are reads and writes of the unit), and anything else that carries state between activations. Side effects (`$display`, `$random`/`$urandom`, files, `$finish`) were already `SideEffectsInComb` (checked: `$urandom` in `@*` matches the interpreter's draw order). The one exemption:
variables named `__V*`, the elaborator's own bookkeeping (the epoch and pending counters of a deferred assertion in an `always_comb`: BlackParrot's 32 fifo trackers), whose extra activations only flush the queue earlier. Not covered, known: a DPI import without `pure` called from a static comb unit (it stays a plain call).

### The analysis false positive that had to go first

Run on the benchmarks, the rule moved 1 unit of EL2 and 3 of EH1 (`el2_lsu_stbuf` `GenLdFwd`: `fh[i][j] = ..; ph[j] |= fh[i][j]` over a 2-D packed vector) to the event kernel: the footprint saw the read `fh[i][j]` as the whole row `fh[i]`
(`read f; extract f, 4*i, 4; extract that, j, 1`: `needed_bits` followed one constant extract only), the row was not yet written for j > 0, and `Unit::covered` lacked the bits. `needed_bits_deep` follows chains of constant extracts, and only `covered` (the idempotence question)
uses it; the read sets the native generator marks by are unchanged (`CARC_NO_DEEP_NEEDED=1` restores the single level). Reducer `xidem2d.sv` (the shape, plus a read-before-write unit that must stay event-driven): the single-level rule moves one more unit to the kernel. Soundness probes:
`g[1][j]` read before written, `f[1][j+1]` read before written: both still flagged.

### Census and no-regression evidence

Units newly event-driven by the rule (`CARC_SCHED_DEBUG=1`, `SCHED-NONIDEM`, harness flags, LRM default): E902 0, C906 0, EL2 0, EH1 default 0, EH1 asic 0, BlackParrot 1x1 0, OpenPiton 1x1 0 (OpenPiton's 9 `fake_mem_ctrl` units were already `SideEffectsInComb`).
**The generated crates of E902, EL2, EH1 default, EH1 asic, C906, BlackParrot 1x1 and OpenPiton 1x1 are byte-identical with and without the lane's changes** (`CARC_NO_NONIDEM=1 CARC_NO_DEEP_NEEDED=1` against the defaults: md5 of every generated `.rs`), so instruction counts, branch misses and
stdout of the E902 cmark, EL2 dhry and EH1 asic dhry runs are the base's by construction; they were not re-run.

### Reducers

`tests/sv/xheldwk.sv` / `xspec.rs non_idempotent_comb_units_do_not_see_held_value_stores`: native == interpreter (`CARC_XB_CHECK=1`, two- and four-state), the exact counts above, and **red with `CARC_NO_NONIDEM=1`** (`runs 102 102 101 102 102 102 102 102 102`, `seen 0`).
`implicit_events_on_whole_arrays_wake_on_the_element_read` now also checks the static `runs` line (native: 102 102 101 16 102 27 102; interpreter 102 102 101 102 102 27 102). `tests/sv/xidem2d.sv` / `two_dimensional_packed_reads_after_writes_stay_static`.

### Found, not changed

`always @* rc = t[3]` (a constant index): native wakes on that element only (16), the interpreter on the variable (102), as 9.4.2.2's wording ("all net and variable identifiers") reads; for a body that counts its runs the two now differ visibly (`nc`: 16 against 102).
The previous lane accepted it (native is the more precise; Verilator treats `@*` like `always_comb`, whose 9.2.2.2.1 uses the longest static prefix, i.e. the element). Left as is, asserted in `xspec.rs`.

## 2. Part 2: per-instance constant folding

### The premise does not hold for the designs that matter

`carc_opt::seqconst::run` refuses `d.insts.len() != 1`, and the v9-xconst note read that as "multi-instance designs get no fold". But the planner takes a hierarchy per Definition only when it has no aliased port (and no child `initial`/`final`...); **every benchmark design is
flattened first** (`design.rs emit_planned_in2`: "no per-Definition static schedule (aliased port in the static path); flatten: N static units", present in the build log of all 27 v9-bench models that have one) and `emit_planned(&flat.design)` runs `seqconst_apply` on the flat design, where
each instance's variables are separate flat variables. So the fold is **already per instance**, with the uniquification applied to every Definition, which is what the brief's "fold only what needs it" would converge to. The v9-xconst census line for OpenPiton 1x1 ("not done") was read off the first
call (the hierarchical design, which returns `None` at once); the second call, on the flat design, logs:

| design | variables | constants (F / K) | writes removed | processes removed |
|---|---:|---:|---:|---:|
| OpenPiton 1x1 | 31 832 | 1 130 (1 130 / 0) | 63 | 47 |

Per instance, demonstrated by `tests/sv/xinstconst.sv` / `constants_are_proved_per_instance_on_the_flattened_design`: two instances of one module, the enable of `a` tied off; in the flat design `a.q`, `a.en`, `a.hist` fold and every `b.*` stays (two-state model).
At the LRM default a tie-off reaches the child through a port connection, a settled value of a variable that is X until the settle: a K fact that starts at X (`CARC_XCONST_K=1`), which v9-xconst measured slower, so four-state tie-offs do not fold (`system.sw`, an 8-bit net the
elaborator drives with a constant z through a Connect unit, is such a case: X -> z at the settle, no reader, 0 runs after time 0).

What the per-Definition path (the only one that keeps `insts.len() > 1`) lacks is a fold; no benchmark design takes it (small hierarchies of the regress suite do). Making it fold would mean flattening a design the planner takes per Definition (which duplicates the shared code of repeated
modules and moves it to the flat route that is the fallback) for no measured benchmark gain, so it was **not** done.

### OpenPiton 1x1: the constant-X fold from v9-xconst costs instructions here (finding, not fixed)

v9-xconst did not measure OpenPiton ("not applicable", wrongly). Two harness builds of the same binary (`NATIVE_ONLY=1 RTLMETER_COMPAT=0`), dhry `+iterations=60`, `perf stat` on CPU 5, stdout md5 identical (`60b8b49b...`):

| build | instructions:u | branch-misses:u | constants |
|---|---:|---:|---:|
| `CARC_NO_XCONST=1` (the pre-v9-xconst rule) | **5.9731 G** | 28.04 M | 43 |
| default (v9-xconst F facts with X/z initial values) | 6.1223 G (**+2.5 %**) | 25.76 M (-8 %) | 1 130 (720 of them 1-bit X variables) |
| v9-arrwk final (its doc) | 5.9729 G | 23.2 M | |

`perf record` of both: `static_eval` 18.9 % in both; the growth is the dirty-walk words `dw30` (2.60 % -> 4.23 % of the run: +104 M) and `dw27` (1.81 % -> 2.60 %: +48 M), i.e. clusters that run more often once their X inputs became literals and 47 processes disappeared
(the explanation v9-xconst gave for its K experiment: "removing the K processes changes the cluster partition and the four-state units that remain run more"). The same fold gains -1.9 % on EL2 and is neutral on E902, C906; it is a per-design trade. Not chased here: a third OpenPiton build
would break the no-repeated-big-builds rule and the v9-xconst data (KEEP_READS: E902 +1.0 %) argue the literal is not the cause. Candidate for the integrator: `CARC_NO_XCONST=1` is the switch; a per-design rule would need the cluster-level fix v9-xconst names.

### Not done, and why

* A fold for hierarchies the planner keeps per Definition (no benchmark design takes that path; see above).
* K facts that start at X (four-state tie-offs through port connections): measured slower by v9-xconst on E902/EL2 and, with the OpenPiton number above, no reason to retry them.
