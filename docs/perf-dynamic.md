# Native performance on real CPUs: where the time goes (lane v3-perf)

Designs: RTLMeter `XuanTie-E902:default` (hello, 5393 cycles) and `VeeR-EL2:default` (hello). Verilator
executes both in 0.02 s (`docs/bench/rtlmeter.tsv`). Carcilator native (integ-d binary) took 91 s for E902
(`rtlmeter_carc.py`, 218 s build, 6.8 GB) and 189 s for EL2.

**Result of the lane: the 10x target was not reached.** What was reached is a measured diagnosis, a set of
scheduler fixes that remove most false reasons for staying dynamic (checked by differential tests), and a list
of the remaining blockers, in the order they bite. Nothing in this lane made the E902 or EL2 run faster; the
numbers below are the evidence for that.

## 1. Measurement

Tooling added (all off by default):

* `CARC_NATIVE_LOG=1` (existing) prints why the static plan failed; now also names the unit that could not be
  emitted. `CARC_DYN_LOG=1` (existing) lists the dynamic processes with their schedule reasons.
* `CARC_SCHED_DEBUG=1` (new, `carc-schedule`): `SCHED-LATCH` / `SCHED-LOOP` / `SCHED-FALSELOOP` /
  `SCHED-CYCNODE` lines for the latch and loop rules, and `SCHED-SEED`: the units that are dynamic for an
  intrinsic reason, with how many units each one drags in through `ReadsDynamic` / `FeedsDynamic`.
* `CARC_RT_STATS=1` and `CARC_RT_PROF=1` (new, `carcilator-rt` kernel): counters, and a SIGPROF sampler
  attributing time to kernel phases and to generated process bodies (no `perf` here, gdb attach is not usable).

E902 hello, generated Rust is a 29 MB `main.rs` of 756 k lines with **no `static_eval`: 0 static units**
(EL2: 0 as well). Everything runs on the event kernel (20215 threads):

| counter | value |
|---|---|
| thread activations | 22.0 M (about 4000 per cycle) |
| `notify` calls | 21.2 M |
| waiters examined by `notify` | 570 M (27 per notify) |
| wall time (taskset 4 cores, noisy host) | 115 to 138 s |
| time in `notify` / waiter checks | 57 % (67 k of 119 k samples) |
| time in process bodies | 40 % |
| kernel scheduling | 1.5 %, NBA writes 1.5 % |

So the dynamic path costs about 5 us per activation, and more than half of it is not the process work but
waking and checking waiters (about 120 ns per waiter examined, a cache-missing walk over `Waiter`/`Term`
structs of 20 k threads). A micro-optimisation of that walk (cheaper duplicate test in `subscribe`,
lazily sorted waiter lists) did not move the wall time measurably and was dropped except for the counters. A
10x on the dynamic path needs fewer activations (static scheduling or activity-based skipping), not a faster
kernel.

## 2. Why nothing is static

The planner (`carc-codegen-native/src/stat.rs`) gives up for the whole design on the first problem. For both
designs it fell to the flat event-kernel emitter. Reasons found, in the order the planner meets them:

1. **E902: one tri-state pad turns every net four-state.** `gpio.v` (`assign pad = oe ? dr : 1'bz`) and
   `cpu_sub_system_ahb.v` (`inout i_pad_jtg_tms`) make `carc-elab`'s `elaborate` run the whole design again
   with `Mode::nets4`: all 2917 nets (2908 of them unrelated) become `bits<N,u,4s>`, and the static path only
   holds two-state values (`variable jtg_tdi is not a native field`). The fix is to keep four-state only for
   nets reachable from a Z source (declared `tri*`/`inout`, Z literal, strength, gate) through assigns and port
   bindings; it touches `carc-elab` (`Mode::keep4`) and was not done (not this lane's crate). With the
   switch bypassed locally the plan still fails for the reasons below.
2. **Rules of `carc-schedule` that were wrong or too coarse.** On the flat E902 (14721 dynamic units):

   | seed | units | what it is |
   |---|---|---|
   | `GeneratedClockReadsComb` | 678 | flops with an async reset or a gated clock whose cone contains a flop |
   | `LatchGlitch` | 488 | comb `always` blocks that "may keep state" and read comb values |
   | closure `ReadsDynamic` / `FeedsDynamic` | 13.5 k | everything that reads or feeds the above |

   EL2 (17576 dynamic): 2268 `GeneratedClockReadsComb`, 746 `LatchGlitch`, 16.6 k closure.
3. **After the rule fixes of this lane (section 3) the remaining seeds are testbench structure**, each of which
   drags thousands of units through the closure:
   * E902: `clk_en <= gen_clk_en` in a level-sensitive block (a NBA in comb; drags 14 k) -- now clocked on value
     changes; the `x_mnt` monitors share `integer i` (conflict, drags 14 k) -- now a private temporary; the
     watchdog `always @(posedge clk ...) ... #10; $finish` (a delay in a clocked block, drags 13 k through
     `FeedsDynamic`); monitors that read the core through hierarchical clocks (`Hier(Up(1), clk)`, the planner
     only samples whole local variables).
   * EL2: the AXI slave model `lmem` (`BlockingRace` on `read_address`, drags 42 k), stateful members in the
     comb loops of the ICCM/DCCM memory wrappers (drags 17 k), `Gen_*_enable` fault-injection blocks.
4. **Planner limits that are one design-wide veto instead of a per-unit fallback**: values wider than 128 bits
   (`kid_arb_int_all_vec`, `id_vec`: 225 units), event terms on selects, "a variable written by both dynamic and
   static code", "dynamic write to a net". `stat::plan` now replans with a unit the emitter cannot express made
   dynamic (`SchedOptions::dynamic`), but every dynamic unit still pulls its readers and writers in.

## 3. What was changed (all in `carc-schedule` / `carc-analyze` unless noted)

Each change was checked with the randomized differential of the crate (700 flat cases by default; run with
30000 flat and 6000 hierarchical cases while developing) and a targeted `shape.rs` / `equiv.rs` test.

| change | evidence |
|---|---|
| `GeneratedClockReadsComb` removed. The interpreter queues every combinational process (`ProcKindX::Comb`) before the active region where a clock-edge wake-up sits (`carc-interp/src/sched.rs` `wake`, `pop_active`), so a flop on a derived clock reads settled logic, as the schedule's commit/settle/re-sample does. | 30000 differential cases, 5692 unit instances of the shape |
| "stateful comb unit" uses an exact must-write dataflow (`carc_analyze::footprint::must_writes`) instead of "whole variable written"; `x = 0; x[7:0] = y;` and `x[c][r] = ...` are not latches. Verilator reports 3 `LATCH` on E902; the old rule flagged 162 units. | `shape.rs part_select_writes_...` |
| a latch is glitch-prone only through the reads that decide the path (conditions, store addresses), not through the data it stores (`if (!clk) en_l = en`) | differential 30000 cases; `shape.rs latch_with_glitch_free_condition...` |
| a comb loop made only of stateless units stays static when its dependency graph is acyclic at bit level (`write_deps`: per-store reads, `read v; extract v, c, w` narrowed to the bits it selects). E902: the 692, 320, 80 and 16 unit loops; EL2: 180 and 144 unit loops. A loop with real bit feedback (the monotone ring of the random test) stays dynamic. | `random.rs` ring cases |
| several side-effecting clocked units are static (`OrderedEffects` removed): a group runs its units in global unit order, which is the interpreter's subscription order | differential 36000 cases; `equiv.rs several_printing_ffs` |
| `always @(a or b) q <= f(a, b)` is a clocked process on value changes, firing only on a change like the interpreter (LRM 9.4.2; the time-zero fire and `stat.rs` trigger `tz` were removed) | `equiv.rs level_nba_is_change_triggered` |
| a variable several processes use only as a private temporary (assigned before read on every path, no suspension, really read back) is neither a driver conflict nor a blocking race (`private_temps`) | `shape.rs shared_temporary...`, `equiv.rs shared_temporary` |
| a clocked or level unit whose body suspends again after its entry wait is dynamic (`Suspends`); this was hidden behind `OrderedEffects` | found by the Delay-in-static-path emitter error |
| units whose event term is not a plain variable are dynamic (the emitter rejected the whole plan) | planner message |

`SchedOptions::strictness = Relaxed` (`CARC_RELAXED=1`, off by default) goes further, the way Verilator does:
glitchy latches and loops run once on settled values, a dynamic consumer only drags in the combinational logic
that can be stale for it (`Fresh`), and comb units that are dynamic only because the emitter cannot express them
are islands that the event kernel iterates to a fixed point with the static evaluation. It is not validated
against the interpreter (the random differential fails by design on glitchy latches) and is not used by the
native flow.

## 4. What remains between Carcilator and Verilator on these designs

In order of effect:

1. **A design-wide veto in the planner** instead of a unit-level boundary (wide values, selects as event terms,
   four-state nets, hierarchical clocks in monitors). Each of them puts a few units on the kernel and the
   closure rules then move 10 to 40 k units after them.
2. **The closure rules for dynamic consumers.** A testbench monitor that reads DUT state (a `$display`, a
   watchdog with `#10`) makes the writers of everything it reads dynamic (`FeedsDynamic`), and the writers of
   what a dynamic unit writes dynamic (`ReadsDynamic`). Verilator has no such closure: the monitor is one more
   clocked process of the schedule. A hybrid boundary that is sound (static evaluation at the end of the active
   region, dynamic code reads the values of the last evaluation) exists on paper (`Fresh` above) but needs the
   differential to grow reactive dynamic readers before it can be made the default.
3. **Four-state nets**, **values wider than 128 bits** and **associative arrays** in the static path.
4. **Activation count.** Even when everything is static the schedule runs every clocked unit of a fired group
   (ESSENT-style activity skipping is in `design-v2.md` but not generated).
5. **Dynamic kernel waiter walk** (57 % of the E902 run): a cache-friendlier waiter table (dense per-cell
   arrays of `(thread, epoch, edge, last)` for the `fast` terms, a cell-level previous value so that edge
   terms of a cell that did not change in bit 0 are skipped without touching the waiter).

Build time on E902 is unchanged by this lane (218 s, 6.8 GB for the 29 MB flat `main.rs`); a static plan would
split it into per-Definition crates.

---

# Lane v3-perf2: a static/dynamic boundary

The measured diagnosis above ends with the closure rules as the main obstacle. This lane replaces them,
for the native flow, by a boundary; selective four-state nets and per-unit fallbacks remove the two
design-wide vetoes in front of it.

## 6. What changed

**Selective four-state nets** (`carc-elab/src/zset.rs`). A tri-state construct used to elaborate the design a
second time with every net four-state. The first (two-state) pass now records the Z sources (`tri*`/`trireg`
nets, `inout` ports, nets or assigns with a drive strength, gates and UDPs with Z outputs or pulls, assigns
with a Z literal) and the net graph of its IR (continuous assigns, port connections, port aliases); the
reachable nets (a fixed point; aliased ends share a type) are the only four-state ones in the second pass, and
`expr4` (four-state expressions of continuous assigns, gate pins) is decided per process. E902: 22 of 6792
nets, instead of all of them (`CARC_ZSET_DEBUG=1` prints the count; test
`carc-elab/tests/elab.rs tristate_selective_nets`).

**Per-unit fallback.** `stat::plan` replans with the unit it cannot emit dynamic; the system-task, `always @*`
without reads, `iff` guard and named-event vetoes now do that too. A resolved net (not a plain wire, or with
several drivers) that dynamic code drives leaves the native fields (`fast::exclude_native`), the units that touch
it become dynamic; a net that only dynamic code uses no longer vetoes the plan. Arrays the event kernel reaches
leave the native fields the same way (`NATARR` markers, replanned in `design.rs`).

**The boundary** (`SchedOptions::boundary`, set by `stat.rs`; `Strictness::Exact` and the interpreter keep
the closure). Event-driven code reads and writes the native fields of the static state directly. The closure
(`ReadsDynamic`/`FeedsDynamic`) now only crosses *opaque* cells: variables without a native field (wider than
128 bits, aggregates, four-state), resolved nets with several drivers. Everything else is a boundary variable:
`B_in` (written by dynamic code, read by static: the store sets `k.dirty_in()`), `B_out` (written by static,
read or waited on by dynamic code: `static_eval` and `static_comb` notify the waiters of the changed ones).

The static schedule is a participant of the kernel's regions (`kernel.rs settle`, generated `static_eval`):

| region | what runs |
|---|---|
| active | `static_comb` before a woken thread runs when a store changed an input (combinational logic is ahead of the active region in the interpreter); the settle at the start of `static_eval` and, if it woke threads, a yield so that they run before the sampling |
| quiescence of active | triggers are sampled and the fired clocked groups run into shadows |
| NBA | the static commit, post-commit comb settle and notification, then the event-driven NBA items in the same region (`Kernel::static_nba`); the threads woken by either run after both |
| derived clock | a round that moved a trigger source returns to the kernel (`s.again`), so the next round samples after the event-driven NBAs, as the interpreter's next active iteration |

A dynamic `@(posedge clk)` thread beside a static flop on `clk` reads the old flop value (sampling precedes the
commit); the monitor on a static derived clock sees the state before the derived flops commit (tests
`monitor_reads_flop_and_comb_before_commit`, `dynamic_waiter_on_static_derived_clock`).

**Hierarchical emitter beside a plan** (`hier.rs emit_planned`). A flattened design the plain single-instance
emitter cannot take (package calls, resolved nets, classes) used to lose the whole static plan. The hierarchical
emitter now takes the same plan: native variables live in `w.sd`, the scheduled processes are not spawned, the
typed fast emitter takes the processes it can.

## 7. Divergences from the interpreter (race-free designs are unaffected)

* Order of the printing of a static clocked unit and a dynamic process woken by the same event: the static unit
  runs at quiescence of the active region, after the dynamic one.
* A glitch of a static combinational output is not visible to a dynamic waiter (it sees the settled value).
* A thread that writes a static input and reads a static combinational output of it without suspending in between sees the old output, as in the interpreter (the comb logic settles before the *next* thread runs).

## 8. Numbers (hello, CPUS 0-15, one build at a time; output identical to Verilator's expected stdout)

| design | before (integ-d, all event kernel) | after | static / dynamic units | threads | activations |
|---|---|---|---|---|---|
| XuanTie-E902:default | 91 to 138 s (22.0 M activations, 21.2 M notifies) | **5.2 s** (17x to 26x) | 7567 / 7246 of 14818 | 7251 | 1.11 M, 1.33 M notifies, 34 k static evaluations |
| VeeR-EL2:default | 189 s | **15.4 s** (12.3x) | 15450 / 3339 of 18793 | 3343 | 1.40 M, 0.64 M notifies, 8.9 k static evaluations |

Build: E902 145 s (3.6 GB), EL2 780 to 1100 s (7.6 GB; one 15 k-unit static crate). What still keeps units dynamic:
E902, values wider than 128 bits (`data_in_2d`, `id_vec`, `kid_*_vec`: about 570 units cannot be emitted and the
closure through those opaque variables takes about 6.7 k more); EL2, 256-bit memory rows and four-state `ic_tag`
values (about 2.8 k units). Wide values in `fast.rs` are the next step; the units in question are slice assigns
and concatenations. Three bugs this boundary exposed and fixed: `ub()` took the value plane of a stored Z bit
(a native field is two-state), the chunked settle-loop functions lacked the kernel argument, and a multi-driver
net in a native field lost its resolution.

---

# Lane v3-perf3: per-cycle speed on real cores

Start (integ/v5 `c8813ac`, v3-perf2's boundary): E902 hello 5.15 s, `cmark +iterations=1` 581 s (about 0.9 kcycles/s,
512 k cycles; Verilator 1.93 s, 265 kcycles/s), EL2 hello 12.7 s. Measured with `docs`-external harness scripts
(generate + build per design, `run.sh` compares stdout with Verilator's), CPUs 0-15, a loaded host (noise about 10 %).

## 9. What the profile said

`CARC_RT_PROF=1` now splits the static evaluation (`CARC_PROF_GEN=1` at generation time adds markers for
inputs / notify / sample / run / commit / post) and a gdb-based sampler (`thread 2` + `info symbol $pc`; attach works
here) names functions. On the start state E902 spent its time in 7246 dynamic units: 568 units the emitter refused
(values of 320, 960 and 2560 bits, arrays of 256-bit elements) and 6.7 k dragged in by the closure rules through those
wide variables; `x_clic`'s 8192 one-bit assigns of `data_in_2d_rev` were among them. After the wide support
the cost moved to the static part itself: the whole combinational list ran on every clocked round (`eval_post`:
13.4 k units), every flop unit of a fired group ran whether or not its inputs changed (424 M unit runs for 512 k
cycles), and each static evaluation scanned 2.4 k `k.watched()` checks and 481 input comparisons.

## 10. What changed

| step | change | where |
|---|---|---|
| 1 | **Values up to 8192 bits in the typed emitter** (`[u64; K]`, canonical top word). Fields, shadows, arrays of wide elements, constants, concatenation, replication, constant and dynamic part selects and inserts, bitwise ops, reductions, ==/!=, unsigned order, +/-, shifts by a narrow amount, multiplexers, resizing, sign extension. A wide variable is native only when no event-driven code touches it (`stat.rs wide_native_set`); it stays in the scheduler's `opaque` set, so a dynamic user still drags its other users dynamic as before. A wide value reaching an integer-only path makes the unit fail (marker `WIDE_MISUSE_TY`) instead of miscompiling, which makes the unit dynamic. | `fast/wide.rs`, `fast.rs`, `stat.rs` |
| 1 | **Level-sensitive units on constant selects** (`always @(a[3:0] or b[1] ...)`, the `&CombBeg` shape of every XuanTie module): the sampled expression is the select; constant indexes are folded (`6-0`). | `carc-schedule/build.rs`, `stat.rs level_terms`, `fast.rs seed_consts` |
| 1 | Settle-loop snapshots nest tuples (a 692-unit loop wrote more than 12 variables; tuples compare up to 12). | `stat.rs` |
| 2 | **Dirty-bit combinational evaluation** (flattened designs): each combinational step has a bit in `s.dm`; writers (comb steps, clocked units, the commit of non-blocking targets, input changes) compare an output with its previous value and set the bits of its readers; `run_dirty` walks the bits in topological order. Replaces `eval_post` and the per-input cone functions `ein<v>`. Departure from Verilator (`V3Sched.cpp createEval` runs the whole combinational region when a trigger fired): ESSENT-style skipping, design-v2.md 3.6. | `stat.rs` |
| 3 | **Clocked units run only when dirty** (`s.cm`): a unit is skipped when none of the variables it reads changed since it last ran. A unit with side effects, calls or `$` functions, one that writes a variable another unit or event-driven code writes, always runs (a re-run would restore its value). Inputs that event-driven code writes and clocked units read are watched too. | `stat.rs` |
| 3 | Per-cell waiter lists are kept sorted by notification order instead of cloning and sorting on every `notify` (the sort was 33 of 200 samples on EL2). | `carcilator-rt/native/kernel.rs` |
| 4 | Non-blocking writes in typed dynamic processes: `k.nba(closure)` storing straight into the field (the general emitter path with `BitVec` ops was 14 % of E902). | `fast.rs store` |
| 4 | False-loop proof: bits a unit assigns before it reads (`temps`) are not inputs of that unit (`any_bypass[k] = 0; ...; any_bypass[k] \|= x; use any_bypass[k]`). | `carc-schedule/build.rs false_loop` |
| 5 | Notification of static outputs that event-driven code watches: writers set a bit (`s.om`) when they change one; `sync_out` visits only those (was 2 x 1.2 k `watched` checks per evaluation). | `stat.rs` |

Tooling: `CARC_RT_PROF` phases `se-*`, `k.counts` (`comb_steps_run`, `run_dirty_passes`, `evals_with_fire` with
`CARC_PROF_GEN=1`), `SCHED-GROUP`, `SCHED-INCOMPLETE`, `SCHED-FALSELOOP ... no: unit N reads what it writes` lines with
`CARC_SCHED_DEBUG=1`. Off switches for A/B runs: `CARC_NO_WIDE`, `CARC_NO_DIRTY`, `CARC_NO_SKIP`.

## 11. Numbers

E902, `XuanTie-E902:default`. cmark `+iterations=1` is about 512 k cycles; stdout identical to Verilator's
(`+iterations=1` reference) at every step.

| state | hello | cmark x1 | static / dynamic units | activations (hello / cmark x1) |
|---|---|---|---|---|
| start (`c8813ac`) | 5.15 s | 581 s | 7567 / 7246 | 1.11 M / not measured |
| wide values + level selects | 1.38 s | 79 s | 14735 / 78 | 120 k / 10.9 M |
| dirty combinational | 0.89 s | 47.5 s | same | |
| clocked units skipped | 0.72 s | 28.2 s | same | |
| non-blocking in typed procs, temps | 0.62 s | 22.3 s | same | |
| output notification bits | 0.56 s | 21.1 s | same | |
| Verilator | 0.02 s | 1.93 s | | |

cmark x1: 2.56 M static evaluations (5 per cycle), 346 M combinational steps run (676 per cycle of 13.4 k), clocked
unit runs 424 M -> 40 M, 10.9 M thread activations (21 per cycle). Per cycle that is 41 us against Verilator's 3.8 us
(10.8x slower), i.e. 24 kcycles/s. A full cmark (120 iterations, 55.5 M cycles) is therefore about 40 min.

A full cmark (120 iterations, 55.5 M cycles) completes with stdout identical to Verilator's: 2312 s
(24 kcycles/s; the host was loaded with a regress, a test run and an EL2 build at the time; Verilator needs 167 s).
The unchanged start state needs 581 s for one iteration, i.e. about 17 hours for the whole run.

EL2, `VeeR-EL2:default`: hello 12.7 s -> 1.54 s (1.28 s with `CARC_RELAXED=1`), stdout identical; the full dhry (17500
iterations, 6.0 M cycles) completes with stdout identical to Verilator's in 4889 s (1.2 kcycles/s; Verilator 50 s; the start
state did not finish in 900 s); `dhry +iterations=100`
(49 176 cycles) 41 s on the loaded host (34 s relaxed), stdout identical, = 1.2 kcycles/s against Verilator's
100 kcycles/s (0.48 s). EL2 stays event-driven where E902 no longer is: 424 of 18793 units are dynamic (340 of them
`LatchGlitch`), 187 thread activations per cycle, and 5 comb threads of the instruction cache (`wb_dout_way_pre`,
`ic_rd_data`, `clkens`, ...) are a third of the samples, all in `BitVec` bit loops. The 10x target is met on neither
design: E902 is 10.8x slower than Verilator per cycle in the one-iteration run (41 us against 3.8 us per cycle) and 14x in
the full run under load; EL2 is about 85x slower.

## 12. What is left, in order of effect

1. **EL2: the 213-unit combinational loop and its 'stateful member'** (`ic_data_inst clkens`: `for (i..) x[i] = ...`
   assigns every element but the must-write analysis (`footprint::must_writes`) does not see through loops with a
   constant bound, so the unit counts as a latch and its loop as glitch-prone). A counted-loop rule (induction
   variable from a constant, constant limit, store `x[i]` on every path of the body) would make about 300 units static.
   `CARC_RELAXED=1` only reaches 302 dynamic units and 1.4x.
2. **Wide values in typed dynamic code**: 91 of the 137 EL2 processes the typed emitter refuses read a wide variable.
   They need the boundary for wide cells (`BitVec` conversion in `notify`/`sync_out`); today a wide variable that
   event-driven code touches is simply not native.
3. **Four-state values in the typed emitter**: 43 E902 units (the JTAG pad, `tms_i`, `tap2_*`, `sm2_*`) and the GPIO
   pads read four-state nets; about 20 % of the E902 thread time.
4. **A resolved net with several static drivers on disjoint bits** (`biu_pad_htrans`: two `assign`s) makes four
   units and the testbench monitors that read it dynamic; the conflict check could prove disjointness.
5. Unit granularity: 17 ns per combinational step (instruction-cache misses of 14 k separate functions); grouping
   steps that tend to run together would help.

---

# Lane v5-perf4: counted loops in the schedule analyses

## 13. What changed

EL2's ~300 `LatchGlitch` units (the 213-unit combinational SCC with `ic_data clkens`, `decode.cam`, `stbuf`) stayed
dynamic for two separate reasons, and both had to go.

| step | change | where |
|---|---|---|
| 1 | **Must-write through counted loops.** A loop `for (i = c0; i < N; i += s)` (header `iv <|<= bound`, one outside entry with a constant init, one latch whose only write to `iv` is `iv += const`, closed, no calls/`disable`) runs its body for the known counter values; the writes on every path of one iteration, with `iv` replaced by its value, are added to the header. `x[i] = ...` over all `i` now covers `x`. Bounded: 4096 trips per loop, 4 M block visits per body. | `carc-analyze footprint/must.rs` |
| 2 | **`private_temps` and `write_deps` run the loops** iteration by iteration, so `x[i] = a; y[i] = x[i];` makes `x` a temporary and `x[i] = f(y[i])` depends on `y[k]` only. A body-local loop counter (`Place::Local`) is accepted by `write_deps` when its loop can be run through. `read v; extract v, i, w` needs only those bits. | same |
| 2 | **Store inputs through temporaries** (`inputs_through_temps`): a store that reads a temporary depends on what the stores assigning it depend on. The previous `reads - temps` dropped such dependencies (a missed edge in the false-loop test); it is now closed first. | `footprint.rs`, `carc-schedule build.rs false_loop` |
| 3 | Native: non-blocking writes to arrays of elements wider than 128 bits (queue of limb arrays); a static function whose result is assigned through a full-width slice (`f[1:0] = ...`) has fresh locals. Both were hidden before because the units were dynamic anyway; once static, the 3 units they blocked dragged ~260 units back to dynamic through the closure. | `stat.rs`, `fast/wide.rs`, `fast.rs`, `footprint.rs static_locals_fresh` |

The first plan (before the emitter's replans) went from 424 to 158 dynamic units with step 1+2 alone; step 3 keeps
it at 166.

## 14. Numbers (CPUS 0-15, stdout identical to Verilator's)

| | before (main f71e181) | after |
|---|---|---|
| EL2 dynamic / total units | 424 / 18793 | 166 / 18793 |
| EL2 hello | 1.45 s | 0.46 s |
| EL2 `dhry +iterations=100` (49 176 cycles) | 41 s | 15.1 s (3.3 kcycles/s; Verilator 0.48 s: 31x) |
| E902 hello | 0.55 s | 0.57 s, 77 / 14818 dynamic |

EL2 build 500 s, 7.6 GB. Debug output: `CARC_SCHED_DEBUG=1` prints `SCHED-HAZARD` (what a unit does not write on every
path) and, for a failed false-loop proof, the exposed bits; `CARC_TEMPS_DEBUG=1` prints the `private_temps` sets.

## 15. Profile of the remaining EL2 dynamic work (dhry x100, `CARC_RT_STATS=1 CARC_RT_PROF=1`, 14 746 samples)

Totals for 49 176 cycles: 4.86 M thread activations (99 per cycle), 5.85 M notifies (119 per cycle), 88 M waiters
examined (15 per notify), 204 k static evaluations (4.1 per cycle).

| phase | samples | share |
|---|---|---|
| thread bodies | 6081 | 41 % |
| static evaluation | 5434 | 37 % |
| notify | 3006 | 20 % |
| nba-write, kernel | 225 | 2 % |

Thread bodies, top threads (thread index -> process by creation order in `main.rs`; about 3000 of the 6081 samples):

| threads | process | what | why not typed (`CARC_FAST_LOG`) | samples |
|---|---|---|---|---|
| 137 | p58 | testbench stimulus (`ext_int`, `cycleCnt`, ...) | `Suspends`; call of `f13` is a non-native value | 651 (4.4 %) |
| 157, 159, 138 | p18733, p18735, p59 | AXI ready/valid bridging in the testbench | the resolved nets `ifu_axi_arready`, `lmem_axi_arready`, `ifu_axi_rvalid` leave the native fields | ~800 (5.4 %) |
| 152-155 | p18134..p18152 | iccm/dccm RAM wrappers | read of a non-native variable (the wide `ram_core` / `fdata` cells) | ~700 (4.7 %) |
| 143, 144 | p65, p78 | dccm/iccm bitflip (`NbaInComb`, `LatchGlitch`, wide value) | wide value in a dynamic process | ~310 |
| 33, 146-149 | decode `cam`, lsu | `LatchGlitch` units of the real 9-, 109- and 212-unit combinational SCCs | typed already; dynamic because the false-loop proof fails ("nodes on a cycle") | ~900 |

Of the 55 processes the typed emitter still refuses, 29 are "not a native field" (resolved AXI nets and the
`ram_core` arrays of the testbench memories) and 22 read a non-native variable; only 2 are "wide value in a dynamic
process". The 91-of-137 figure of section 12 no longer holds: the units that read wide variables were the ones the
counted-loop analysis made static. A wide-cell kernel boundary therefore addresses the RAM wrappers (about 5 % of
the samples) and little else. The two large buckets are the static evaluation (37 %) and `notify` (20 %, 15 waiters per
notify), then the unit-level false-loop failures that keep ~100 `LatchGlitch` units dynamic.

## 16. Finer false-loop proof, notify index

The remaining `LatchGlitch` SCCs (9, 109, 212 units, the 3- and 4-unit `ifc` / `lsu` loops) were unit-level cycles
only. Three refinements of the proof, each checked on EL2 (dynamic units after the emitter's replans in brackets):

| change | effect |
|---|---|
| **Control dependences.** A store depends on the conditions that decide whether its block runs (post-dominator based, transitive), not on every condition of the body. `cam[i] = cam_raw[i]` no longer depends on the `if` chain below it. (`footprint/must.rs control_deps`) | 9-unit decode `cam` loop proven (166 -> 157) |
| **Bit-range split of stores.** A store whose value is built from `concat`, `extract`, `zext`/`trunc`, bitwise operators and `mux` becomes one entry per range of bits with that range's inputs (`{f+1, next_1}` -> bit 1 reads `next_1`, bits 2.. read `f`). (`Scan::segs`) | 3-unit `ifc` loop proven (157 -> 154) |
| **Bit-for-bit copies are cut at the bounds of the loop's intervals** (`false_loop`): a port connection or `a = b` of a 32-bit vector becomes one node per range that some other node reads or writes, so `end_addr_m[2]` and `end_addr_m[31:3]` are separate nodes. | 4-, 109-, 213-, 310-unit loops proven (154 -> 45) |

Crate tests: `store_depends_only_on_the_conditions_that_decide_it`, `concat_store_is_split_by_bit_range`
(`carc-analyze`), `unit_level_loop_that_is_acyclic_per_bit_range_stays_static` and its counterpart with a real bit cycle
`unit_level_loop_with_a_real_bit_cycle_stays_dynamic` (`carc-schedule`; both need a combinational driver outside the
loop, otherwise the loop is not "glitchy" and stays static either way). One SCC remains unproven (212 units in the
per-Definition schedule that is not used for the flattened EL2 design).

**Notify index (tried, not kept).** Keeping the edge and last value of single fast-term waiters inline in the cell's
waiter list (so a notification that does not fire never touches the waiter) measured 13.5 s against 13.3 s for the
x100 run: the cost of `notify` is not the per-waiter test (80 M tests, 19 % of the samples) but the number of
notifies (5.4 M) and multi-term waiters. Reverted. The effective lever was removing dynamic threads (activations and
notifies per cycle fall with them).

| EL2 | dynamic units | hello | dhry x100 (49 176 cycles) | vs Verilator (0.48 s) |
|---|---|---|---|---|
| main f71e181 | 424 | 1.45 s | 41 s | 85x |
| counted loops (section 13) | 166 | 0.46 s | 15.1 s | 31x |
| + control dependences, bit splits | 154 | 0.39 s | 13.3 s | 28x |
| + copy splitting in `false_loop` | 45 | 0.31 s | 7.4 s | 15x |

Full runs of the final state: EL2 `dhry` 17500 iterations 849 s, stdout identical to Verilator's (was 4889 s; Verilator
50 s: 17x); E902 hello 0.56 s identical; E902 `cmark +iterations=1` 23.7 s, finishes (unchanged within the noise of a
loaded host; E902 has 77 of 14818 units dynamic as before).

## 17. Not done

Steps 2 and 3 of the brief (wide values in typed dynamic processes; four-state pads and `biu_pad_htrans`), and the
full dhry run: EL2 is at 31x per cycle on the x100 proxy, not yet 10x. The remaining 166 dynamic units and their
activations per cycle have not been profiled yet.

---

# Lane v8-speed: per-cycle speed on the cores that timed out (2026-11-02)

Start: integ/v13 `84a5f65`. Host CPUs 16-31, one build at a time, stdout compared with Verilator's.

## 18. What the profile said

* **VeeR-EH1:default dhry is not a dynamic-set explosion.** It has 15 dynamic units of 13474, like EH1:asic. It
  runs 38000 iterations (13.1 M cycles); EH1:asic runs 22000 (7.6 M). Per cycle default was 35% slower (4.9 against
  7.6 kcycles/s) because the 15 dynamic units were wide or function-calling comb units on the BitVec path
  (`q0eff/q1eff` 256-bit lvalue concatenation 13% of all samples, nine functions "keeping a local between calls",
  a compilation-unit function `f_Enc8to3`, 14 memory-model arrays).
* **The dirty-bit combinational evaluation costs ~20 ns per executed step, a straight unconditional call ~3 ns.**
  Measured on EH1 with `CARC_PROF_GEN=1`: 130 M steps in 2.8 s of 5.2 s (se-post), 4000 steps per cycle (a third of
  all 11870). The cost is the per-step data-dependent branches (bit test, "changed?"), the mark stores and the
  indirect `match`, not the units. With `CARC_NO_DIRTY=1` the whole post list runs at ~3-4 ns/step and totals the same.
* **E203:default** (1885 dynamic units): 946 were `assert property (... (^i_dat) !== 1'bx)` of `sirv_gnrl_xchecker`
  (one per flop): a preponed sampling thread and a kill counter each. On two-state storage the property cannot fail
  (Verilator folds it to a constant).
* **EL2:asic** (969 dynamic units, 924 `LatchGlitch`): the clock gate `always @(CK,en) if (!CK) en_ff = en;
  Q = CK & en_ff` has a comb-written `CK` (the output of the previous gate), which the Exact rule treats as glitchy.

## 19. What changed

| change | where | effect |
|---|---|---|
| comb dirty bits per **cluster** of `CARC_CLUSTER` (default 8) consecutive steps: straight-line cluster function, outputs compared once per cluster, one `s.dm` bit per cluster, a reader before a later writer in its cluster re-marks it | `stat.rs` | EH1 dhry x100 5.4 -> 4.1 s; sweep 1/4/8/16/32/64: 6.3/4.4/4.1/4.6/4.2/4.3 s (cluster size flat above 8) |
| function locals built bit by bit (`e[0] = ..; e[1] = ..`, constant part/bit selects of a plain vector) count as assigned once they cover it | `carc-analyze footprint.rs static_locals_fresh` | removes "static function keeps a local between calls" (9 EH1, 30 EH2 units) |
| lvalue concatenation of wide values (`{q1eff, q0eff} = ...`) | `fast/wide.rs store_w` | q0eff/q1eff static |
| package / compilation-unit function calls in the static path (generic over the state type) | `fast.rs ensure_func`, `stat.rs` | `f_Enc8to3` static |
| a latch whose control is a **glitch-free clock** (not comb-driven, a copy of one, or `clk & en` with `en` a latch transparent only while the same clock is low) is not a LatchGlitch in Exact mode | `carc-schedule build.rs glitch_free_clock` | EL2:asic 969 -> 45 dynamic |
| concurrent `assert property (x !== 1'bx)` on a two-state operand without pass action is not built | `carc-elab assertion.rs` (outside the lane) | E203 1885 -> 318 dynamic |

## 20. Numbers (stdout identical to Verilator's unless stated)

| design | before | after |
|---|---|---|
| EH1:default dhry `+iterations=100` | 9.1 s | 4.1 s |
| EH1:default dhry `+iterations=1000` | | 27.9 s (11.8 kcycles/s steady) => full 38000 iterations about 1010 s (Verilator 75 s) |
| EL2:asic hello | 7.4 s | 0.75 s (relaxed was 0.92 s) |
| EL2:asic cmark | timeout 1800 s | 826 s (Verilator 37 s) |
| E203:nodelay hello | 3.6 s | 1.06 s, 318 of 25099 dynamic |
| E203:nodelay cmark `+iterations=1` | > 900 s | 416 s (2.7 kcycles/s; the 45-iteration run needs ~23 M cycles, about 8500 s: still timeout) |

## 21. What is left

* **E203** still spends 84% of its time in event-driven code (38 activations per cycle, 16 waiters per notify): the
  `sirv_gnrl_icb_arbt` arbiters (`LatchGlitch`, `for` loops writing `j`), the 32 `dout[i] = (dout_pre[i] === 1'bx) ? 0 : ..`
  units on the testbench RAM and the RAM arrays themselves (`mem_r`), which a one-shot `initial` block writes through
  a hierarchical name (`ITCM.mem_r[i] = ...`), so the array leaves the native fields and its clocked users go dynamic.
  The same shape keeps `imem/lmem` (EH1/EL2/EH2) and the `iccm/dccm` banks dynamic. Next step: let the general
  emitter reach native arrays (or run the one-shot initial before the static state exists).
* **Four-state values in the static path** (505 E203 units, 35 E902, 18 E906/C906, 1024 + a 10240-bit value in C906).
* Cluster formation is by position in the topological order only; clustering by instance/driver locality would
  cut the 213 M steps run (130 M strictly needed).
* EH2, E902, E906, C906 were not re-measured in this lane (EH2: 30 "keeps a local" and 17 "wide value reached an
  integer-only path" units remain to be looked at).

---

# Lane v8-speed2: testbench memories and four-state values on the static path (2026-11-02)

Start: lane/v8-speed 4a26875. Host CPUs 16-31, shared with other lanes (wall times below were measured while
other builds and simulations ran; treat them as +-15%). Stdout is compared with Verilator's (`-` lines removed).

## 22. What the profile said

* **E203 nodelay**: the TCM RAM models (`sirv_sim_ram`) are written by one clocked block **per byte lane**
  (`mem_r[addr][8*i+7:8*i] <= din[..]`, MW blocks) plus a one-shot testbench `initial` that loads the array
  through a hierarchical name. The schedule reported `Conflict(ProceduralShared)` for all the writers (a dynamic
  address widens each store to the whole array, so the lanes "overlap"); they went dynamic, and the closure took
  the ICB logic that reads the RAM output with them.
* After that the planner refused the design outright (`unpacked array moved by dynamic code and read by comb`):
  a native array the event-driven loader writes and static combinational logic reads had no change notification.
* The 32 `dout[i] = (dout_pre[i] === 1'bx) ? 0 : dout_pre[i]` units were "four-state value in the static path":
  the operand is two-state storage cast to four-state, compared against an X literal.

## 23. What changed

| change | where | effect |
|---|---|---|
| several clocked bodies of one instance with the same clock/reset edges, non-blocking writers of one array, whose stores are **constant part selects that are pairwise disjoint** (the byte-lane writers) are not a driver conflict (`element_ranges`: every store of the body must be `var[addr][const +: w]`, no calls or system tasks, no concat/hierarchical store) | `carc-schedule build.rs same_edge_nba_writers` | E203 ITCM/DTCM writers static |
| a native array that event-driven code stores to (testbench loader, `$readmem`) and static combinational logic reads is a *dirty input*: the store's `k.dirty_in` marks the readers (flattened designs; the array has no value to compare, so both entry points of the static evaluation consume the dirty list) | `stat.rs` (`arr_arms`, `arr_in`) | the plan no longer fails; EH2/EH1/E203 loaders keep the arrays native |
| `x === c` / `x !== c` where `c` has an X/Z bit and `x` is known binary folds to 0 / 1 (Verilator folds it for every `x`, `V3Unknown.cpp:207`) | `carc-opt fold.rs` (outside the lane) | 32 E203 units, 16 per fixture RAM, static |
| static values up to 16384 bits (was 8192): the 10240-bit `int_in_id` of the C906 PLIC arbiter | `fast.rs MAX_WIDE` | C906: 4319 -> 127 dynamic units |

## 24. Numbers (stdout identical to Verilator's unless stated)

| design / test | before | after |
|---|---|---|
| E203:nodelay hello | 1.06 s | 0.29-0.35 s |
| E203:nodelay cmark `+iterations=1` (541305 cycles) | 416 s (2.7 kcycles/s) | 82-86 s (6.5 kcycles/s); dynamic units 318 -> 273 of 25099 |
| EH2:default hello | 3.1 s | 0.42 s |
| EH2:default cmark_iccm_mt (Verilator 35 s) | timeout 1800 s | 303 s |
| EH1:default dhry (Verilator 75 s) | timeout 1800 s | 752 s |
| E906 cmark (Verilator 105 s) | 1590 s | 1262 s |
| C906 memcpy / cmark (Verilator 34 / 35 s) | 642 / 598 s | 614 / 608 s (4319 -> 127 dynamic units, no per-cycle gain) |
| EL2:default dhry (Verilator 50 s) | 850 s | 860 s (unchanged: nothing of this lane applies) |
| E902 cmark (Verilator 167 s) | 2199 s | 1547 s |

## 25. What is not done, with the measured reason

* **E203 full cmark (45 iterations, ~23 M cycles) is still about 3500 s.** The 273 dynamic units are 163 `LatchGlitch`
  (the ICB valid/ready handshake loop between `e203_lsu_ctrl` and the `sirv_gnrl_icb_arbt` instances: a 107-unit
  comb cycle at bit level, 113 nodes on a cycle, structurally cyclic but logically acyclic; the clock-gate latches
  of `e203_clkgate` read `hfclk`, an OR of two gated clocks of `e203_subsys_gfcm`, which the glitch-free-clock rule
  cannot prove), 85 `FeedsDynamic`, 17 `ReadsDynamic`, 33 `Incomplete` (`OneHot0` and the now-fixed `===` units).
  The hot threads (`sel_o_*` loops of the arbiters, 13-14% of all samples each) run through the general `BitVec`
  emitter: the arbiter wires (`i_icb_cmd_*[ARBT_NUM]`, per-bit `assign i_bus_icb_cmd_sel[i]` generate loops) are
  evicted from the native fields because several dynamic bodies drive disjoint bits of one net. An experiment that
  counted only overlapping drivers as a resolved net (`Drivers::conflicts`) kept the nets native, but then a
  dynamic implicit-sensitivity process reading a native array emitted `w.i0.s<N>` for a field that does not exist
  (`hier.rs read_terms` has no array check); the experiment was reverted. A sound fix needs array change
  notification for dynamic waiters, or a proof that the handshake loop has a unique fixed point.
* **Four-state values in the static path** are not implemented (E902: 35 units, E906: 18, C906: 20; the JTAG/TAP
  state machines and the gpio `inout` pads are genuinely four-state). Only the binary-operand `===` X fold above.
  A two-plane (value, unknown) native representation is the missing piece; E902's four-state threads are ~13% of its
  samples, the rest of its dynamic time is `LatchGlitch` in `x_ahb_fifo`/`x_pmu` (inferred latches).
* **EH2:asic cmark_iccm** was not measured (12.5 GB build, above this lane's 12 GB cap). E902 (1547 s) and E906
  (1262 s) now finish but only because of the generic changes above (E902's static-eval and `LatchGlitch`/four-state
  threads are untouched); the E906 and C906 rows were measured with the build before the lane-disjointness narrowing
  (same plans); EL2 dhry row likewise.
* **C906** went from 4319 to 127 dynamic units but not faster: the 1024 `[u64; 160]` wide static units now dominate;
  not profiled further.
* The per-Definition plan (`design.rs`, `stat.rs` array pre-check) builds its `Fast` emitter with an empty
  `ChildMap`, so a testbench `initial` writing a child's array by hierarchical name is only static after the design is
  flattened (the CLI flattens; `carc-codegen-native` unit tests of a two-module fixture do not reach the static plan).
  The new test therefore uses a one-module RAM model.

## 26. Divergence

Same-clock non-blocking writers of one array that may hit the same bits (two `always @(posedge clk) mem[a] <= x;`
/ `mem[b] <= y;`) stay dynamic, where the interpreter's write order applies. On a colliding address Verilator applies
the second block last, the interpreter the first (checked with a 20-line fixture: native == interpreter != Verilator,
unchanged by this lane). Race-free designs, including every lane-writer RAM model, are unaffected.

Verilator code read: `V3Delayed.cpp:53-96` (array element NBAs are applied after the clocked logic through
`__Vdly_Set__`/`__Vdly_Dim__`/`__Vdly_Val__` guards or a `__Vdly_Mask__` merge: each write keeps its own element and
mask, so disjoint lane writes compose in any order), `V3Unknown.cpp:207-231` (`visitEqNeqCase`: a case equality
against a constant with an X/Z bit is replaced by 0, `!==` by 1, for every operand, since Verilator has no X values;
the carc-opt fold here is the narrower, X-exact form: only when the other operand is known to have no X/Z bit).

---

# Lane v8-speed3: logically acyclic comb loops, the event kernel's comb threads (2026-11-02)

Start: lane/v8-speed2 `1a37258`. Host CPUs 16-31, shared with other lanes (wall times were measured while builds and
simulations ran beside them; treat them as +-15%). Stdout compared with Verilator's (`-` lines removed).

## 27. What the profile said

* **E203 nodelay (45-iteration cmark, ~23 M cycles)**: 273 dynamic units of 25099; 163 were `LatchGlitch` (a 107-unit and a
  209-unit ICB valid/ready cycle between `e203_lsu_ctrl`, the TCM controllers, the BIU and `sirv_gnrl_icb_arbt`, plus the
  QSPI/SPI FIFO loops) and the units they dragged in through the closure rules. The loop members are structurally cyclic at bit
  level (`false_loop` finds 113 nodes on a cycle), but every cycle is switched off by a condition (the FIFO's `vld_r`,
  the one-hot region compares): for each input the loop has one fixed point.
* **After the loops were static** (cmark `+iterations=1`, `CARC_RT_PROF=1`, 12 764 samples): 27 dynamic units took 68% of the time:
  thread bodies 40%, kernel 14%, notify 14%. The units are the `e203_clkgate` latches (`if (!clk_in) enb = ..` on
  `hfclk`) and 9 inferred latches of the UARTs; the latches alone are 15.2 M activations (28 per cycle). The thread bodies
  are typed and cheap; the cost was the re-subscription at the end of every run (`Terms::new()`, `bv(..)` per term, a sorted
  insert into each cell's waiter list, the lazy sweep of the vacated waiter).
* **E902 / E906 / C906** (+iterations=2 / 2 / 1, `CARC_RT_PROF=1`): E902 static-eval 47%, thread bodies 40% (the JTAG/TAP
  state machines and gpio pads, which are four-state because `tb.jtg_tms` and the pads are undriven/`inout` nets, and the
  `ahb_fifo`/`pmu` level-sensitive FSM blocks); E906 static-eval 93% (se-copyin+run 36%, se-post 30%, se-sample 7%,
  se-commit 7%; dynamic units are 45 gpio-pad and pmu units); C906 thread bodies 44%, 127 threads (the PLIC's APB matrix,
  12.5 M notifies, 60 M waiters walked).

## 28. What changed

| change | where | effect |
|---|---|---|
| A structurally cyclic comb loop that is fed by glitching logic stays static in Exact mode when three-valued simulation proves it has one fixed point for every input (`build/proof.rs`; module docs have the argument) | `carc-schedule build/proof.rs`, `carc-analyze footprint/sym.rs` | E203: 273 -> 27 dynamic units; cmark `+iterations=1` 77.8 s -> 13.2 s; full cmark ~3500 s -> 594 s |
| Loop bits are functions of outside bits that other combinational units compute: the units driving them join the proof as feeders (`o_vld = vld` stays correlated), and the case-split choice follows the unknown cone through loop bits | `proof.rs` | needed for the cross-module FIFO loops |
| A comb thread keeps one persistent waiter instead of re-subscribing each run (`subscribe_persistent`; the thread's own stores do not wake it, as the subscription made at the end of a run did not) | `carcilator-rt native/kernel.rs`, `design.rs`/`hier.rs` completion text | E203 cmark `+iterations=1` 13.2 -> 8.8 s; thread-body samples 5124 -> 1204; full cmark 594 -> 402 s; E902 -9% |
| A `case` whose labels name every value of a two-state selector (<= 16 bits) has no `default` path: a level-sensitive FSM block (`always @(cur_state or ..) case (cur_state) 1'b0: ..; 1'b1: ..; endcase`) is not a latch | `carc-analyze footprint.rs live_successors` | E902: `ahb_fifo` FSM and its `ReadsDynamic` consumers static; cmark `+iterations=2` 24.7 -> 19.8 s; E203 27 -> 21 dynamic units |

## 28b. Numbers (stdout identical to Verilator's, CPUs 16-31, other lanes running beside; +-15%)

| design / test | before (v8-speed2 1a37258) | after |
|---|---|---|
| E203:nodelay hello | 0.42 s | 0.29 s |
| E203:nodelay cmark `+iterations=1` (541305 cycles) | 77.8 s (7.0 kcycles/s) | 8.5 s (63 kcycles/s) |
| E203:nodelay cmark, 45 iterations (23.0 M cycles; Verilator 47 s) | ~3500 s (extrapolated) | 402 s (loop proof alone: 594 s) |
| E203 dynamic units | 273 of 25099 | 21 of 25099 |
| E902 cmark, 120 iterations (55.5 M cycles; Verilator 167 s) | 1547 s | 1288 s |
| E906 cmark (14.8 M cycles; Verilator 105 s) | 1262 s | 1071 s |
| C906 memcpy (Verilator 34 s) | 614 s | 613 s |
| EL2:default dhry (Verilator 50 s) | 860 s | 754 s |
| EH1:default dhry (Verilator 75 s) | 752 s | 737 s |
| EH2:default cmark_iccm_mt (Verilator 35 s) | 303 s | 304 s |
| EH1:hiperf cmark_iccm `+iterations=1` (229087 cycles) | not measured | 41.8 s with `CARC_RT_PROF` (5.5 kcycles/s; 24 iterations about 930 s) |

The unchanged rows (C906, EH1, EH2) have no loop, no inferred latch and no comb-thread cost in their dynamic set, so none of
the changes applies. Regress over the scheduling filter plus `t_(unopt|converge)` (414 tests) on the final binary: native
268 pass (baseline `docs/regress-status-native.tsv` 260 on the same tests, 8 `t_order_*` tests gained from earlier v8 lanes,
none lost), native-only identical, interpreter 258 pass = baseline 258, no pass -> fail in any of the three.

## 29. How the proof works, what it does not do

Verilator breaks combinational cycles at cut variables and evaluates the logic that reads them with hybrid sensitivities
until nothing changes (`V3SchedAcyclic.cpp:492-520` `breakCycles`, `:365-383` the `UNOPTFLAT` report and subgraph;
`verilated.h:411-453` `VerilatedEvalLoop` and `verilated.cpp:4154-4160` the `DIDNOTCONVERGE` limit). Carcilator's schedule
already has that settle loop (`CombStep::Loop`, emitted by `stat.rs`); what Exact mode lacked was a reason to believe the loop
holds no state, because a state-holding loop (an SR latch built from two assigns) keeps a glitch the settled evaluation never
shows. Verilator does not ask (it takes the settled value); here Exact stays the default and relaxing it is not offered.

The rule: write each member's stores as Boolean functions of the bits it reads (`footprint/sym.rs`: two-state
bit-vector ops over constant-select places, acyclic control flow merged by path conditions, `case`, lvalue
concatenations; anything else makes the unit opaque). Make the loop's own bits unknown (X) and iterate the functions from X
with the outside bits known (Eichelberger/Bryant ternary simulation); the least fixed point is below every Boolean fixed point, so
if every bit that lies on a cycle of the simplified bit graph resolves, that is the only fixed point and any evaluation
order from any start state reaches it. Outside bits are case-split (the one the unknown cone waits on most), up to 40 levels,
30 000 splits and 400 M node evaluations; a proof over budget keeps the loop dynamic. E203's loops (107, 209, 45, 35, 11, 4 units) turn out to be
acyclic once the Boolean identities (`x & ~x`, `c ? x : x`) are applied, so no split is needed there; the tests need splits.

Tests: `shape.rs` `logically_acyclic_handshake_loop_is_one_static_settle_loop` (red first: `LatchGlitch`),
`cross_coupled_nor_latch_stays_dynamic` (the proof must fail on a real latch), `equiv.rs` designs `ready_valid_loop` and
`nor_latch_loop` (scheduled == interpreter over every input combination), `static_path.rs`
`logically_acyclic_handshake_loop_runs_static` (hierarchy + concatenation lvalue port connection; native == interpreter;
red first: 11 static units, 29 with the proof) and `exhaustive_case_without_default_is_not_a_latch` (red first: 3 static
units, 4 with it).

## 30. Step 2, the `e203_clkgate` latches: no exact rule

`hfclk = test_mode ? hfextclk : (clk0_gated | clk1_gated)` (`e203_subsys_hclkgen`, `e203_subsys_gfcm`), each gated clock a
glitch-free `en & clk` by the 7391fd6 rule. The OR of two glitch-free clocks glitches only when both sources change in one
time step in opposite directions with both gates open; the design guarantees that by sequential invariants (the
`clk0_sync_r`/`clk1_sync_r` handshake, `pllbypass` decided by software), which no per-unit rule can see, and the testbench's two
clocks do coincide in time. So the latches stay event-driven; their cost was cut by the persistent subscription instead (section 28).
A static form would be exact only with a proof that `enb1` is constant 0 or that the two enables are never both 1.

## 31. Not done, with the measured reason

* **Four-state values on the static path (step 4).** E902's remaining dynamic work is the JTAG/TAP machines and gpio pads
  (~35 units, ~30% of cmark samples), E906/C906 the gpio pads and PLIC matrix. They are four-state because the testbench leaves
  `jtg_tms` undriven and the pads are `inout`. A two-plane representation touches every typed op of `fast.rs`; not started.
* **E906/C906 are static-eval bound** (E906 93% of samples: 1200 comb steps and 2.9 M evals-with-fire per 0.6 M cycles).
* The clock-gate wake cost (15.2 M activations on E203) remains; each latch runs on every `hfclk` change.
* **C906's 124 dynamic units** (of 47714; 20 forced) are the gpio pads (four-state) and a PLIC cascade: a clocked PLIC
  flop array written non-blocking by a process the fast emitter cannot take (`store_arr`: "non-blocking or child-instance
  write by a dynamic process") makes the arrays it touches leave the native fields, and the units reading them follow
  (`FAST-ARRAY-PROC` in `CARC_FAST_LOG`). Thread bodies are 44% of its samples. Not changed.
* Tried and dropped: a "changed?" guard around the notify/`dirty_in` of a dynamic store (E203 static evals stay at 2.23 M
  because the evaluation is due to the clock edge, not the unchanged enable) and a persistent subscription for explicit
  `always @(list)` threads (E902 thread bodies -2%: their cost is the four-state `BitVec` body, not the arming).

---

# Lane v8-speed4: edge events on selects, non-blocking array stores in dynamic processes (2026-11-02)

Start: lane/v8-speed3 `b0ac8e3`. Host CPUs 16-31, shared with other lanes (wall times +-15%). Stdout is compared with
Verilator's (`-` lines removed).

## 32. C906: what the schedule said

`CARC_FAST_LOG=1 CARC_SCHED_DEBUG=1` on the C906 build: 290 units were `Incomplete` with "event term is not a variable or
constant select": every PLIC / APB-matrix flop is `always @(posedge claim_clk[i] or negedge rst_b)` on one bit of a
comb-driven clock vector. `build.rs` only let a *level* unit wait on a constant select; the edge path wanted a whole
variable. Two of the units then also hit the second cause named in section 31: the typed emitter rejected a non-blocking
array store by a dynamic process (`store_arr`), which took `hart_mclaim_flop`/`hart_sclaim_flop` out of the native fields and
the rest of the cascade with them.

## 33. What changed

| change | where | effect |
|---|---|---|
| a Clocked unit may wait on a constant bit/part select of a variable (`posedge gclk[3]`): the trigger samples the select of the unit's own body (`trigger_expr` resolves the constant index with that body) | `carc-schedule build.rs`, `stat.rs trigger_expr` | C906: 290 `Incomplete` units static |
| a non-blocking store to an unpacked-array element by a dynamic process is queued in the kernel's NBA list (position and value captured, element merged by mask when the queue runs, `dirty_in` after) | `fast.rs store_arr` | arrays stay native fields |

Test (`static_path.rs clock_vector_bit_events_with_array_flops_run_static`, fixture `clk_select_array.sv`): red first (5 static
units of 21 before, 19 after), native == interpreter.

## 34. Numbers (CPUs 16-31, other lanes and a regress running beside; +-15%)

| design | before (v8-speed3) | after |
|---|---|---|
| C906 dynamic units | 124 of 47714 (20 forced) | 35 of 47714 (20 forced; the rest are the gpio pads) |
| C906 hello | | 0.13 s, stdout identical |
| C906 memcpy (Verilator 34 s) | 613 s | 297 s, stdout identical |
| C906 cmark (+iterations=9, Verilator 35 s) | 608 s | 259 s, stdout identical |
| E902 / E906 / E203 / EL2 plans | | identical to the base binary (same static/dynamic counts: 14752/53, 35936/36, 25075/21, 18744/45), so the generated code and the times are unchanged (E902 cmark 1350 s under load, stdout identical; v8-speed3 measured 1288 s) |

C906 is now 94% `static-eval` (`CARC_RT_PROF`: 12334 of 13132 samples on memcpy +iterations=300): the PLIC/APB-matrix thread
bodies (44% before) are gone. memcpy runs 27 M cycles at 90 kcycles/s (11 us per cycle) against Verilator's 1.3 us.

## 35. Step 3 (E906 static evaluation) and step 2 (four-state): what the profile says, what was tried

`CARC_RT_PROF=1 CARC_RT_PC=1` (new: a program-counter histogram in the SIGPROF sampler, `nm -n` to name the functions) and
`CARC_PROF_GEN=1` on E906 cmark `+iterations=1`:

* 0.31 M cycles took 21-25 s (70-80 us per cycle). The kernel runs **8 static evaluations per cycle** (2.49 M evals for 0.31 M
  cycles; 2.58 M thread activations, so about one evaluation per activation; not attributed further), 5.2 of them
  with a clocked group firing, 16 `run_dirty` passes, 6200 comb units run (18% of 33473) and 645 clocked group fires per cycle.
* By function: `static_eval` 42% (flat over its 356 KB: 613 trigger samples, 638 group flags, the three group sections),
  cluster functions `dcN` 22%, unit functions 19%, `dwN` dirty-word dispatch 8.5%. Phases: copy-in+run 37%, post 30%,
  sample 8%, commit 8%.
* Tried and measured, no gain (reverted): comb cluster size 2 (+20% slower) and 24 (flat) via `CARC_CLUSTER`; opt-level 3 for the
  generated crate (-8%, inside the noise); fired-group bitset (`fm`) with each group's copy-in/run/commit in its own function
  and a `match` jump table (+25% samples: indirect-branch mispredicts), then the same with branch-free trigger masks and
  per-word skipped tests (-15% samples in the profiled build, but 21.5 s vs 21.0 s in the plain build); dirty-word loops that
  keep the word in a register (flat). The cost is the straight-line work of the 645 group fires per cycle, not the guards.
* **E902 (cmark +iterations=2): thread bodies 32%, notify 7%, kernel+nba 4%, static-eval 57%.** The hot threads are the JTAG
  state machines, `always @(posedge tclk or negedge trst_b)` over four-state state registers, `cr_had_jtag2` (`sm2_*`) and the
  pmu `tap2_sm` (`tap2_cur_st`, `tap2_nxt_st`, `tap2_rst_cnt`, `sm2_rs`...): 12 threads x 160 k activations per iteration
  (one per `tclk` rising edge), 1.3-5 us each through the general `BitVec` emitter (`tms_i` comes from the undriven `tb.jtg_tms`,
  so the whole Definition is four-state). Moving them to the static path is the remaining lever for E902 (up to about 1.7x);
  it needs the two-plane (value, unknown) representation in `fast.rs`, which touches every typed op, the state
  fields, edge detection from X/Z, `tri` resolution of the gpio pads and the boundary to two-state Definitions. Not started: the
  work does not fit one lane step, and a partial version that falls back per unit would keep the same dynamic cost.

Regress over the scheduling filter plus `t_(x_|four|case|unopt)` (483 tests, `-j 2`, final binary): native (hybrid allowed) 319 pass,
native-only 319 pass, interpreter unchanged; no pass -> fail against `docs/regress-status-native.tsv` / `regress-status-v2.tsv` in any
of the three, 8 native tests gained since the baseline TSVs. E203 full cmark 391 s (402 s) and EL2 dhry 701 s (754 s)
with stdout identical to Verilator's (plans identical to the base binary; the differences are load noise).

---

# Lane v8-speed5: four-state values in typed processes, sampling rounds that can fire (2026-11-02)

Start: lane/v8-speed4 `4d36b28`. Host CPUs 16-31, shared with other lanes and with the two regress runs of this lane (wall
times +-15%). Stdout is compared with Verilator's (`-` lines removed); every row below is `identical`.

## 36. What the profile said

* **E902 thread bodies (33% of the +iterations=2 run) were not the static path's problem.** The 11 hot `always @(posedge tclk
  or negedge trst_b)` threads (JTAG `sm2_*`, pmu `tap2_sm`; 304 k activations each per iteration) write *native two-state*
  fields; what kept them off the typed emitter was that they read *kernel cells* of four-state nets (the undriven `jtg_tms`,
  the gpio pad `s2952`), so `proc_function` refused with "non-native value in a dynamic process" and the `BitVec` emitter ran
  them (1.3-5 us each). The ops they use, by count over the 46 `BitVec` processes of the design: `fit` 183, `index` 130,
  `extract` 45, `case_match` 18, `LogNot` 12, `Sub` 12, `mux` 9, `Eq` 8, `concat` 4, `LogAnd`/`Xor`/`Lt`/`Add` 2-3, `Ne`, `LogOr`,
  `Gt`, `Not` 1 each. Nothing wide, no real/string, no calls.
* **After they were typed the cost moved to the arming** (`CARC_RT_PC`): `BitVec::clone`, `SmallVec::drop`, `extend`,
  `from_u64`, `Kernel::subscribe` and the `t<N>` term builders were ~15% of all samples: every activation of a static
  `always @(list)` re-subscribes (`Terms::new()`, one `BitVec` per term, a sorted insert).
* **E906 runs 8 static evaluations per cycle (section 35); the cause, by `CARC_RT_WHY=1` / `CARC_PROF_GEN=1`** (E906 cmark
  `+iterations=1`, 0.31 M cycles): 2.49 M evaluations = 0.89 M started by a testbench store (`dirty_in`: 0.67 M on cell 0 =
  `clk`, 0.22 M on cell 1 = the second testbench clock) + 1.60 M "again" entries (the evaluation yields to the kernel after each
  round that wrote a trigger source, because event-driven code watches the static outputs). The rounds that fire are 1.60 M
  (5.2 per cycle, 1.8 per clock edge: the edge, then 0.8 derived-clock rounds per edge, which the event semantics require:
  a flop-driven clock changes after the NBA commit). The other 0.89 M evaluations are the last round of each edge, which
  samples all 613 triggers, finds none fired and ends: the loop re-sampled after every round whenever *any* static unit can
  write *some* trigger source (`retrig`, a constant), not when one did.

## 37. What changed

| change | where | effect |
|---|---|---|
| `Q`: a `Copy` two-plane (value, unknown) four-state value of up to 128 bits with `un`/`bin`/`mux`/`concat`/`replicate`/`sel`/`set_slice`/`index`/`case_match`/`fit`/`sext`; division, modulus and power go through `BitVec`, so they are exact too | `carcilator-rt native/quad.rs` | differential test against `ops::*` on `BitVec` (see below) |
| a dynamic process the plain typed emission refused is emitted again with four-state values as `Q`: reads of the kernel cells of its own instance (`Q::from_bv`, port views and aliases as the general emitter resolves them), stores to native two-state fields as the value plane (`Q::to_int`, equal to `ops::fit(.., false)`), branch with the `x_is` side, `Switch` with `Q::case_match`/`case_range`, spilled `Q` values in the frame. A store to a cell, a net or a four-state local, a system task, a call, `inside` still fall back to the `BitVec` emitter | `carc-codegen-native fast/quad.rs`, `fast.rs`, call sites in `design.rs`/`hier.rs` | E902: 11 of the 12 hot threads typed |
| a typed `always @(list)` of plain variables whose body never waits and cannot retrigger itself keeps one persistent waiter (`subscribe_persistent`) instead of re-arming after each run; `fire_initial_edges` keeps persistent waiters in place | `design.rs`, `hier.rs`, `kernel.rs` | thread-body samples 6235 -> 1677 on E902 (`+iterations=2`) |
| the sampling loop ends on "has a trigger source that static code writes changed since it was sampled" (`(<lsb of source> != s.tp<N>) || ..` over those sources) instead of the constant "some static unit can write one" | `stat.rs` | E906: 2.49 M -> 1.60 M evaluations per 0.31 M cycles, fired rounds and comb steps unchanged (1.60 M, 1.93 G) |
| `CARC_RT_WHY=1` (cause histogram of the static evaluations), `CARC_PROF_GEN=1` counters for re-entries and rounds; `CARC_NO_QUAD=1` / `CARC_OLD_ROUNDS=1` (generation-time switches for an A/B run of one binary) | `kernel.rs`, `stat.rs`, `fast/quad.rs` | |

Tests (all red first): `carcilator-rt/tests/quad_diff.rs` (4 tests, ~700 k random operands over widths 1..128, all of 0/1/X/Z,
both signednesses, every `Bop`/`Uop`, extract/set_slice/concat/replicate/mux/index/case modes; breaking `Q::not` to keep Z
fails two of them), `static_path.rs` `four_state_processes_run_as_two_plane_registers` (fixture `quad_tap.sv`: pads
and a partly-Z bus read by clocked and level blocks, native == interpreter and at least three processes on the `Q` path; with
`CARC_NO_QUAD=1` the second assertion fails), `derived_clock_chain_samples_again_only_when_a_source_moved` (fixture `clk_chain.sv`:
divider chain, gated and XOR clocks, native == interpreter; with `CARC_OLD_ROUNDS=1` the source assertion fails),
`always_that_waits_inside_its_body_keeps_its_own_arming` (fixture `suspending_always.sv`; the regress test
`t_timing_sched_nba` found the first version of the persistent waiter waking `always @(posedge a) @(posedge b)` on `a` while
it waited for `b`: `b1=4` against the interpreter's `b1=2`; red before the `may_suspend` guard).

## 38. Numbers (stdout identical to Verilator's; CPUs 16-31, other lanes and two regress runs beside, +-15%)

Same binary, the two generation-time switches off/on (`CARC_NO_QUAD=1 CARC_OLD_ROUNDS=1` against the default), two runs each,
wall seconds, shorter runs so that the pair is back to back:

| design / test | switches off (before) | default (after) | ratio |
|---|---|---|---|
| E902 cmark `+iterations=6` | 61.0, 57.1 | 35.5, 32.1 | 1.7x |
| E906 cmark `+iterations=3` | 70.1, 67.3 | 61.8, 62.0 | 1.11x |
| E203:nodelay cmark `+iterations=10` | 82.2, 81.7 | 77.3, 77.0 | 1.06x |

Full runs, final binary (the third column is the lane v8-speed4 number, measured with different load; Verilator in brackets):

| design / test | v8-speed4 | v8-speed5 |
|---|---|---|
| E902 cmark (167 s) | 1300 s (1288-1350) | 734 s |
| E906 cmark (105 s) | 1071 s | 990 s (908 s in an earlier run beside the regress) |
| C906 memcpy (34 s) | 297 s | 283 s (256 s earlier) |
| C906 cmark (35 s) | 259 s | 254 s (223 s earlier) |
| EL2:default dhry (50 s) | ~700 s | 701 s |
| E203:nodelay full cmark (47 s) | 391 s | 427 s beside the regress and the A/B runs; 6% faster in the A/B above |

E902 `+iterations=2` profile (`CARC_RT_PROF=1`, samples): thread bodies 6235 -> 1677, total 19002 -> 16544. E906 `+iterations=1`
(`CARC_PROF_GEN=1 CARC_RT_WHY=1`): static evaluations 2 494 938 -> 1 603 883 (re-entries 1 603 878 -> 712 823; started by the testbench
clocks 891 k, unchanged), rounds that fire 1 603 877 (unchanged), comb steps run 1 933 523 131 (unchanged), program output identical.
E902 gains 1.7x; the others 1.0-1.1x. On the full runs E902 is now 4.4x Verilator's time (734 s against 167 s) and E906 9.4x
(990 s against 105 s); what is left of both is the static schedule itself (section 39).

Regress (final binary, filter = the scheduling filter plus `t_(x_|four|case|unopt)`, 483 tests): native-only 319 pass against 311
in `docs/regress-status-native.tsv` (8 more from earlier lanes, none lost); interpreter 309 = 309 in `docs/regress-status-v2.tsv`.
The first native run had one pass -> fail, `t_timing_sched_nba` (the persistent waiter on a process that waits inside its body, fixed
and covered by a test above).

## 39. What is not done, with the measured reason

* **Four-state *storage* (native value/unknown field pairs) on the static path.** Not started, and the measurement no longer asks for it:
  after the typed processes E902's remaining dynamic work is the gpio pad driver processes (they write resolved nets: a kernel cell
  plus the driver list; threads 29/30 of the profile, 139 + 47 of 16544 samples). Thread bodies are 10% of the E902 samples now
  (1677 of 16544), mostly the testbench clock processes (threads 35/36, 609 + 849 samples); static evaluation is about 75%. A store to a cell from a typed process (net resolution) is the first thing a pad needs.
* **E902 settle loops.** `dc11288_loop0` (the 692-unit logically acyclic loop, section 29) is the largest single function in the E902
  profile (2009 of 20546 PC samples, 10%): each re-evaluation runs every member twice and compares a snapshot of ~800 variables. The
  dirty-bit machinery could run the members as ordinary steps (`run_dirty` already iterates to a fixed point) for loops *proved* to have a
  unique fixed point; `CombStep::Loop` does not record whether the proof ran, and an unproved loop must keep the `DIDNOTCONVERGE` limit.
* **E906/C906/EL2 static schedule.** The 8 evaluations per cycle were 5.2 rounds that fire + 2.8 re-entries; 0.9 of the re-entries were
  the no-fire verification round (removed), the 1.8 fire rounds per clock edge are the edge itself and 0.8 derived-clock rounds that the
  event semantics need (a flop-driven or gated clock changes after the NBA commit). The cost per round is the 125 group fires and 1200
  comb steps in it (13 us), not the count. Copy-in of the non-blocking shadows (`n = v`) is redundant for a variable that only clocked
  units write non-blockingly (`n == v` holds after every commit), which would remove one of the three passes over each group; not done
  (needs a proof that no blocking, initial or dynamic writer touches the variable) and not measured.
* **Typed processes that store to cells** (the 24 gpio pad processes, `p2706`, `p3008/3009`), `inside`, calls and system tasks with
  four-state operands stay on the `BitVec` emitter.
* Crate tests on the final binary: `tests/ops.rs` 17/17 (16 min), `static_path.rs` 29/29, the other `carc-codegen-native` and `carcilator-rt` test targets pass.

## 40. Divergence, Verilator code read

None of the changes alters a result: `Q` equals the `BitVec` operations bit for bit (differential test), a skipped sampling round is
one that cannot fire, a persistent waiter follows the same remembered values as a re-arm. No Verilator code was read in this lane
(Verilator has no four-state values; the semantics are those of `carc-interp`/`BitVec`, LRM clause 11).


---

# Lane v8-speed6: proven loops as dirty steps, unit-driven clocked rounds (2026-11-03)

Start: lane/v8-speed5 `27ad3e5`. Host CPUs 16-31, shared with other lanes, so every number below is the **CPU time**
(`getrusage` user+sys of the simulation process) of a back-to-back A/B on one binary, the generation-time switches off
against on (`CARC_NO_PROVEN_LOOPS=1 CARC_OLD_RUN=1 CARC_OLD_DW=1 CARC_OLD_COPYIN=1` = the v8-speed5 code paths). Wall times
were useless: another lane's regress and a stray 100 %-CPU simulation of mine (found and killed late) shared the cores. Stdout
is compared with the switches-off run and, for the full runs, with Verilator's (`-` lines removed).

## 41. What the profile said

* **E902** (`CARC_RT_PROF=1 CARC_RT_PC=1`, cmark `+iterations=2`, 12 843 samples): `dc11288_loop0`, the 692-unit logically
  acyclic loop, was 11.4 % (1467 samples) beside the 14 % `dcN` clusters and 20 % unit functions: every re-evaluation ran all
  692 members twice and compared ~800 variables.
* **E906** (cmark `+iterations=1`, 21 250 samples): `static_eval` itself 41.7 %, the `dcN` clusters 21.7 %, unit functions 18.8 %,
  `dwN` 9.1 %. A copy of the generated crate built with `debug = "line-tables-only"` and `addr2line` over the sampled addresses
  attributed the 13 982 samples inside `static_eval` to its sections: trigger sampling 6.8 % of all samples, group flags 0.6 %,
  the shadow copy-in 1.9 %, the **run section 31.9 %**, the **commit section 11.6 %**, 10.3 % without a line. The counters of
  `CARC_PROF_GEN=1` (new: units run/skipped, commit variables examined/changed) for the 1.6 M rounds that fire: 125 groups fire
  per round, only **50 units run and 350 are skipped** by their dirty bit, **62 commit variables are examined and 1.85 change**.
  The generated `static_eval` is 394 KB of machine code and each round walks all of it (`if g<n>` over 638 groups three times),
  to find ~50 units with work: about 15 000 instructions at an IPC near 0.4 (8.6 us), i.e. front-end bound, not compute.
* Verilator for the same design (`--Mdir` of the RTLMeter compile, `Vsim___024root__0.cpp`): **one 64-bit trigger word**
  (`__VactTriggered[0]`), `_act_comb__TOP__0` runs only when the `clk` bit is set. Ours had 614 triggers: the 3266 hierarchy
  copies of one clock (`gated_clk_cell`: `assign clk_out = clk_in;`, 3273 copy units in E906) were each their own trigger.

## 42. What changed

| change | where | effect |
|---|---|---|
| the schedule records on `CombStep::Loop` whether its loop is **proven**: members `Comb`, or level-sensitive without an exposed read of their own output (a first version admitted all level blocks and broke `t_order_multialways`; `Comb` only left E902's 692-unit loop unproved: 686 of its members are `Comb`), every member static, `false_loop` (bit-level acyclic) or `unique_fixpoint` (three-valued simulation) holds, for loops no glitch rule asked about too; members in a reverse post-order of the dependence graph inside the loop (`settle_order`) | `carc-schedule build.rs`, `model.rs` | |
| the activity-driven evaluation runs the members of a proven loop as **ordinary dirty-driven steps** (no snapshot comparison, no iteration limit); an unproved loop, a loop through an unpacked array (an array write marks no reader before the writer) and a non-flattened design keep the settle loop | `stat.rs dsteps` | E902 `dc_loop` 11.4 % -> 0 |
| a variable written in a cluster and read earlier in it (a backward edge, which only a loop run as separate steps has) is a cluster output even without an outside reader, so the pass repeats | `stat.rs self_remark` | found by C906 hello (below) |
| **unit-driven clocked rounds**: every clocked unit of a flattened design has a bit of `s.cm` (in the order of the merged groups); a round ORs each fired group's mask into `fw[w]` branch-free and visits the set bits of `cm & fw` in order through a `match` (`crun<w>`); the non-blocking targets are committed for the units that ran (`rn`, `ccm<w>`) | `stat.rs use_disp` | E906 -35 % |
| dirty words visited by their set bits (`trailing_zeros`, `match`) instead of a 64-bit test scan | `stat.rs dw<w>` | |
| partial-NBA copy-in of a variable with one static writer moves from the group (`if g { n = v }`) into that unit's arm | `stat.rs` | |
| continuous-assignment copies of a plain one-bit source (`assign clk_out = clk_in;`) are aliases like copy-only port connections: a trigger samples the source, equal triggers share one sample and merge their groups; the copy itself stays (its readers, dynamic code and the Rust API among them, still read it) | `stat.rs alias_cont` | E906 triggers 614 -> 22, groups 638 -> 21 (C906 748 -> 324, EL2 38 -> 10) |

Switches (generation time, for A/B runs): `CARC_NO_PROVEN_LOOPS`, `CARC_OLD_RUN`, `CARC_OLD_DW`, `CARC_OLD_COPYIN`,
`CARC_NO_CONT_ALIAS`; debugging: `CARC_PROVEN_MIN/MAX` (expand only loops of that size), `CARC_ALIAS_LIMIT` / `CARC_ALIAS_LOG`;
`CARC_PROF_GEN=1` now also counts clocked units run/skipped and commit variables examined/changed.

Tests (red first): `schedule shape.rs` (handshake loop recorded as `proven`), `static_path.rs`
`proven_acyclic_loop_runs_as_dirty_driven_steps` (fixture `handshake_flat.sv`; red with `CARC_NO_PROVEN_LOOPS=1`),
`state_holding_loop_stays_a_settle_loop` (`sr_nor_loop.sv`: a NOR latch fed by flops is not proven), `clocked_units_run_from_the_dirty_mask`
(`unit_rounds.sv`: gated clock, holding flop, two writers of one register, array flop, prints; red with `CARC_OLD_RUN=1`),
`backward_edge_inside_a_cluster_repeats_the_pass` (`split_vector_loop.sv`: two halves of a vector that read each other's
bit; red without the cluster self-mark, `y` kept a stale bit), `clock_copies_by_continuous_assignment_share_one_trigger`
(`cont_alias_clock.sv`, red with `CARC_NO_CONT_ALIAS=1`), `proven_loop_through_an_array_keeps_its_settle_loop` (guard; **it does
not fail without the guard**, the fixture's array elements are separate segments so the chain is no loop: the guard rests on
the argument that an array write marks no reader before the writer), and the existing `t_order_multialways` stand-in
(`hier.rs comb_blocks_with_read_before_write_order` went red with level-sensitive members and fixed the `Comb`-only rule).
`common/mod.rs last_source` now reads only the crates of its own design (the workspace is shared by every test of the binary).
Also: an `initial` that sets the clock plus `always #5 clk = ~clk;` (waits before its first write) are no driver conflict (`carc-schedule build.rs delays_first`, test `clock_generator_beside_an_initial_keeps_the_flops_static`, fixture `clkgen_initial.sv`, red with `CARC_NO_CLKGEN_RULE=1`): the micro below goes from 195 dynamic units to 1.

## 43. Numbers (stdout identical to Verilator's; CPU time, back-to-back A/B of one binary)

Short runs, CPU seconds, the three/two runs of each side (switches off = v8-speed5 code paths -> default):

| design / test | before | after | |
|---|---|---|---|
| E902 cmark `+iterations=6` | 38.0, 42.5, 37.1 | 32.1, 36.1, 32.9 | -14 % |
| E906 cmark `+iterations=1` | 22.0, 21.6 | 12.7, 12.6 | -42 % |
| C906 memcpy `+iterations=300` | 12.7, 11.9 | 9.1, 9.1 | -27 % |
| E203:nodelay cmark `+iterations=10` | 76.4 | 76.7 | 0 |

Full runs (Verilator in brackets; the v8-speed5 column is that lane's measurement, taken on a quieter machine; the last
column ran beside a regress and other lanes, E902 as an off/on pair at the same time: 856 s -> 729 s CPU):

| design / test | v8-speed5 | v8-speed6 | vs Verilator |
|---|---|---|---|
| E902 cmark (167 s) | 734 s | 730 s (switches off at the same time: 859 s) | 4.4x |
| E906 cmark (105 s) | 990 s | 628 s | 6.0x |
| C906 memcpy (34 s) | 283 s | 245 s | 7.2x |
| C906 cmark (35 s) | 254 s | 191 s | 5.5x |
| EL2:default dhry (50 s) | 701 s | 681 s | 13.6x |
| E203:nodelay cmark (47 s) | 427 s | 414 s | 8.8x |

Testbench micro `perf192_32.sv` (one module, `initial` sets the clock and 192 registers, `always #5 clk = ~clk`, 192 flops, 1 M cycles,
two-state native-only): before 59.3 s, after **1.98 s** (sum identical); Verilator 5.053 `-O3 --binary --timing` 0.61 s (3.2x; was 97x).
Cause (`CARC_SCHED_WHY=1`): `clk` has two writers, the `initial` (`clk = 0`) and the generator; the conflict rule exempts one
`initial`/timed writer beside a clocked one but not two, so both went dynamic and the `initial`, which also writes every register
the flops write, made `a variable written by both dynamic and static code` push the flops onto the kernel one by one (195
processes, 9.85 M activations per 50 k cycles).

E906 after the dispatch (`CARC_RT_PC`, 15 682 samples against 21 250): `dcN` clusters 26 %, unit functions 23.5 %, `static_eval` 14 %,
`dwN` 10.5 %, `crunN` 9.4 %, `ccmN` 5.6 %. Triggers sampled per round fell from 614 to 22.

Regress (final binary, scheduling filter plus `t_(x_|four|case|unopt)`, 483 tests, `-j 2`): native-only 319 pass (baseline `regress-status-native.tsv` 311, 8 gained from earlier lanes), hybrid (`CARCILATOR_CODEGEN=native`) 319, interpreter 309 (= `regress-status-v2.tsv`); no pass -> fail in any of the three.

## 44. What is not done, with the measured reason

* **Dropping the copy-in entirely (step 2).** On E906 the group-level copy-in was 1.9 % of the samples before the dispatch (15 partial
  variables, 750 generated lines scanned per round); the sole-writer case now copies inside the unit's arm. The remaining
  group-level copies are variables with several static writers, where `n == v` needs the proof the brief asks for (every writer
  kind: comb, dynamic process, force, API store, VPI/DPI) for a bound of about 1 % of E906's time.
* **The copies themselves.** After the trigger aliasing, E906 still evaluates its 3266 clock copies as comb steps on every edge. Dropping
  them (like the child-variable `dead`/`lazy` path) made the E906 plan fail: with a non-empty `lazy` map `design.rs` emits a net
  (`b_pad_gpio_porta`) it cannot hold and returns that error instead of planning again without lazy copies. Not in the owned area.
* **EL2** (13.6x): 44 % of its samples are event-driven thread bodies on the `BitVec` path (one thread 13 %, 13 us per activation): the
  testbench's `Gen_dccm_enable`/`Gen_iccm_enable` ECC bit-flip blocks (`NbaInComb`, `SideEffectsInComb`, `LatchGlitch`) and the
  `ReadsDynamic` memory comb units. Unchanged by this lane.
* **E902** is 40 % event-driven (JTAG/pad threads, kernel, smallvec), the static part is what the loop work removed.
* Sampling only the triggers whose source changed, and a per-step (not per-cluster) dirty bit, were not tried: the trigger count fell
  to 22 and the comb steps (1239 per round on E906, ~600 of them the clock copies) are now the largest block.
* A loop through an unpacked array stays a settle loop; its guard test does not fail without the guard (no fixture found).

## 45. Divergence, Verilator code read

No result changes: the dirty-driven loop reaches the unique fixed point the settle loop reaches (proof in section 29, plus the
`Comb`/level rule above), the dispatch visits the same units in the same order as the scan, trigger aliases sample the same value
(the copy is evaluated before every sampling point). Verilator read: the `--Mdir` output of the RTLMeter E906 compile
(`Vsim___024root__0.cpp`, `eval_act`, `eval_nba`: one 64-bit trigger vector, `_act_comb__TOP__0` only when the clock bit is set), which
showed the 614-against-1 trigger gap; `V3Inline.cpp` (cited in section 29) for the alias rule.

## 46. Lane v8-stateval: the static path's per-evaluation cost (perf192_32)

Instruction counts (`perf stat -e instructions,cycles`, pinned, one run each; `perf192_32.sv`, 1 M clock cycles, same output
`sum=76ff3c29` in every row). Each row is the same compiler binary with one generation-time switch, so the rows differ only in the
generated code. Verilator 5.053 `--binary -O3 --timing` measured in the same session.

| generated code | instructions | cycles | IPC | wall |
|---|---|---|---|---|
| speed6 behaviour (`CARC_OLD_STATEVAL=1 CARC_OLD_STRAIGHT=1 CARC_OLD_DIRECT=1`) | 12.03 G | 6.2-6.8 G | 1.8-1.9 | 1.58-1.86 s |
| + input changes by the dirty list only (step 1) | 8.93 G | 4.23 G | 2.11 | 1.15 s |
| + clocked groups straight-line (step 2a) | 3.84 G | 1.23 G | 3.11 | 0.34 s |
| + readers-first run order, in-place stores (step 2b) | **3.64 G** | 1.01 G | 3.61 | 0.28 s |
| Verilator 5.053 -O3 | 3.89 G | 1.59 G | 2.45 | 0.43 s |

Instructions per design cycle before: 12.0 k (`static_eval` 985 per evaluation of the `ip*` compares, dispatch `crun*` 4.1 k, commit
`ccm*` 2.8 k, `static_comb` 520 per call); after: 3.6 k, Verilator 3.9 k.

What changed (all in `carc-codegen-native` `stat.rs`, plus `Kernel::take_dirty`/`recycle_dirty` in `kernel.rs`):

1. **Input-change detection, one mechanism.** For a flat design (`dirty_ok`) every store the event-driven side makes to a variable the
   static part reads calls `k.dirty_in`. `static_eval`'s entry and `static_comb` now both call `dirty_scan`, which visits only the
   variables in the dirty list. The compare of all watched variables against their `ip*` shadows is gone, and so is the `resync` list
   (`s.ipN = s.vN` for every variable a static unit also writes, run at the end of every evaluation): a variable static units write
   too has no `ip` shadow, a store to it marks its readers unconditionally. Variables whose changes arrive without `dirty_in` (the
   input ports a model API stores into, `model.rs` `push_in`) keep the compare, and only those: `port_in`. `take_dirty` returned a
   fresh `Vec` per call (malloc and free on every evaluation); `recycle_dirty` hands the buffer back and `dirty_scan` returns at once
   on an empty list. `CARC_OLD_STATEVAL=1` keeps the old entry. Exactness: a write from any other writer is seen because every
   dynamic store path (`body.rs` `notify_code`, `fast.rs` `store_bits`/`store_arr`/`$readmem`) and VPI put emit `dirty_in` for the
   variables in `Plan::inputs`, which contain everything the static part reads; designs that are not `dirty_ok` keep the full compare.
2. **Straight-line clocked groups.** When no clocked unit is skippable (each writes something event-driven code also writes, or prints:
   `clk_always.len() == clk_bit.len()`), the per-unit `cm`/`rn` bitmask dispatch (`crunN`) and the second commit loop (`ccmN`) only
   cost. The groups are emitted as before the dispatch existed (`grpN` calls in order, one commit list), and the units inline into
   `static_eval`. A design with a skippable unit keeps the dispatch (the rule is per design, not per group, because the dispatch
   order is the group order and a straight group between two dispatched groups would reorder them). `CARC_OLD_STRAIGHT=1` keeps the
   dispatch.
3. **In-place stores.** The existing `direct` rule (no `n` shadow when no other clocked unit reads the variable) is extended: a
   writer may store in place when every other clocked reader of the variable runs earlier in the run order. The units of one group
   read pre-edge values, so inside a run of units that have no call and store only non-blocking (or blocking to a variable nobody else
   reads, such as the `sum` of the printing unit) the order is free; the run is sorted by reverse postorder of the reader-to-writer
   graph, with the printing/blocking units chained in their original order. A cycle of registers (192 flops reading each other in a
   ring plus random taps) leaves a feedback set that still uses `n`: 96 of 193 shadows remain on perf192. The mgroups and the direct
   decision moved before the comb-step closures so that the order the decision assumed is the order that is emitted. `CARC_OLD_DIRECT=1`
   keeps the schedule order and the old rule.

RTLMeter designs, same binary with the three switches (old) against the new default, and Verilator (`prof/vlt`, best of its two
builds), instructions only (stdout identical to Verilator's in every run):

| design (workload) | old | new | Verilator | new / Verilator |
|---|---|---|---|---|
| E902 cmark, +iterations=3 | 77.88 G | 76.17 G | 45.18 G | 1.69 |
| C906 memcpy, +iterations=100 | 11.06 G | 10.89 G | 5.89 G | 1.85 |
| EL2 dhry, +iterations=3 | 8.63 G | 8.59 G | 1.52 G | 5.7 |

These designs have skippable units and large event-driven parts, so steps 2 and 3 do not apply (the dispatch stays) and step 1 saves
under 2 %: their cost is the per-unit dirty bookkeeping and mispredicts that `docs/perf-profile.md` ranks first (coarse levelised
clusters, fewer functions), the false-loop snapshots and the thread bodies, none of which this lane owns.

What remains on perf192, from an IBS op profile (`perf record -a -C`, `ibs_op`): `static_eval` 59 % of ops (units plus the 96 remaining
shadow commits), the kernel's clock-generator path 35 % (settle 8 %, run_thread 7 %, VecDeque pop/push 6.8 %, the timed heap 3 %, then
`take_dirty`/`dirty_scan`/`recycle_dirty` 4.7 %, `take_warns` 1 %): about 1.1 k instructions per cycle against Verilator's 0.45 k for
its coroutine resume. Not done: a cheaper clock-generator path (kernel work, outside this lane's owned files) and a minimum
feedback-arc ordering instead of the DFS heuristic. `perf record -e instructions:u` misattributes samples to stalled stores
(`push_back_mut` showed 12 % at ~245 instructions per call, impossible for 30 instructions); the table above uses IBS.

Regress (final binary, scheduling filter plus `t_(x_|four|case|unopt)`, 484 tests, `-j 2`): native 339 pass in `regress-status-native.tsv`'s
rows, 339 now with one gain (`t_timing_osc`) and one loss (`t_timing_timescale`); interp 322 against 324, losses `t_scheduling_2` and
`t_timing_timescale`. Both losses reproduce on the unchanged base integ/v22 (d42a9c6: interp fails both, native fails
`t_timing_timescale`), so they come from earlier work on the integration branch, not from this lane (the interpreter does not run
any of the changed code).

# Lane v8-typed: integer values and typed NBA entries in event-driven process code (2026-11-03)

Start: integ/v22 `11c37b6`. Every number is a `perf stat` count of one binary, generation switch `CARC_TYPED=0` (the v22 code
paths: BitVec values, boxed NBAs, arrays that a process the typed emitter refuses take out of the native fields) against the
default. CPU 14, other lanes and a regress beside, so cycles and wall time move by +-20 %; instructions do not.
Generation of EL2 and E902 uses the RTLMeter `args.txt` of `/mnt/bulk/carc-tmp/v5-perf4/<design>`.

## 47. (v8-typed) What the profile said (v8-prof, repeated here for the files)

Two emitters write event-driven process bodies. `fast.rs proc_function` (integers, `Q` for four-state) takes a process when
every value it uses is native; when it refuses (`FAST-FALLBACK`: a call whose value is not native, a wide value, a variable
that is not a native field) `body.rs` writes the process over `BitVec`: every value a `SmallVec` field of the frame, every
operator `ops::bin(Bop::..)`, every branch `.truth()`, every non-blocking write a `Box<dyn FnOnce>`. EL2 `p58` (the testbench
monitor, 595 k activations) is such a process: it calls a function, so `fast.rs` refuses it. `FAST-ARRAY-PROC p58/p62` then
took the testbench-touched arrays out of the native fields, which made the ICCM/DCCM RAM units (18767-18781) dynamic.

## 48. (v8-typed) What changed

| change | where | effect |
|---|---|---|
| two-state SSA values of 1..=128 bits are `uN` fields of the frame / locals (`Em::tv`); `vn` stays the `BitVec` view (a temporary `bv(w, x as u128)`) so every unported op still works; `assign` converts a `BitVec` result with `ub` | `body.rs` | |
| typed `Const`, `Un`, `Bin`, `Concat`, `Replicate`, `Extract`, `ZExt/Trunc/Cast`, `SExt`, `Mux`; branch / assert on `x != 0`; `case` of integer items as `==`; indices as `Option<i64>` straight from the integer | `body.rs emit_typed`, `fast.rs bin_expr/un_expr` (the static emitter's operator code, now shared) | |
| a read of a native variable (whole or bit-selected) is `w.sd.v<i>` plus `selb`, not `bv(..).clone()` | `body.rs read_typed` | |
| a store of an integer into a native variable (whole, bit, element) is integer code; a **non-blocking** one is `k.nba_t(fn, value, lsb)`: a capture-free function pointer, the value and the offset in the queue entry, no allocation. Same queue as the boxed entries, so issue order (LRM 10.4.2) is kept, also across processes and for indexed targets | `body.rs emit_store_typed`, `kernel.rs Item::WriteT / nba_t` (the only kernel edit) | |
| the same typed entry in `fast.rs` processes (scalar field, bit select, array element) | `fast.rs store / store_arr` | |
| the frame is not rebuilt per activation: `F<n>::reset()` re-initialises the block and the locals; an integer value is always written before it is read | `design.rs` | `F583::new` 3.7 % and `SmallVec::drop` 16 % of p58 |
| element read / write of a **native unpacked array** by the general emitter (`PRes::narr`; one dimension, two-state elements of at most 128 bits; no event control on an element) | `body.rs native_elem / resolve` | the RAM arrays stay native |
| `FAST-ARRAY-PROC` no longer excludes the arrays of a process the typed emitter refuses when the general emitter can take them; a `NATARR:` failure still replans | `stat.rs` (3 lines) | RAM units static: 4 forced-dynamic -> 0 |
| `{N{b}}`: one bit is a select of all ones (wide: `w_mask`), narrow is a multiply by the repeating pattern, not N shifted terms or N `w_ins` calls (EL2 `u0_18448` `{142{b}}` was a 142-iteration `w_ins` loop) | `fast.rs rep_expr`, `fast/wide.rs` | |

Switch: `CARC_TYPED=0` (generation time). Enabled where the crate has `bv`/`ub` (single-instance emitter, hierarchical emitter
beside a static plan); the plain hierarchical emitter is unchanged.

Tests (`crates/carc-codegen-native/tests/typed.rs`, native == interpreter on each, and the generated source checked; red with
`CARC_TYPED=0`): `monitor_process_is_typed_and_equals_interpreter` (no `ops::bin` / boxed NBA in any `pN`, `k.nba_t` present),
`native_variables_typed_reads_and_nba` (static counter + delayed negedge monitor: native reads are `w.sd.v..`, no `bv(1, w.sd`),
`switch_off_keeps_the_bitvec_shapes` (the A/B switch discriminates), `replication_is_a_mask_or_multiply`,
`native_array_element_access_from_event_code` (a generate-block RAM, a delayed preload task through a hierarchical name, a
function call in the monitor; the array is one native field and its clocked readers are static; with `CARC_TYPED=0` the field is
gone).

## 49. (v8-typed) Numbers (stdout identical to the `CARC_TYPED=0` run and to Verilator's; the `$finish` path text differs only by directory)

| design | | instructions | cycles | wall s | branch-miss % |
|---|---|---|---|---|---|
| EL2 dhry x1700 | main b422d32 (v8-prof) | 377.2 G | 211.0 G | 58.5 | 4.6 |
| | `CARC_TYPED=0` (this binary) | 194.2 G | 149.9 G | 41.0 | 4.3 |
| | default | **107.9 G** | **72.9 G** | **19.9** | 4.9 |
| | Verilator 5.053 (v8-prof) | 50.2 G | 18.3 G | 5.1 | |
| E902 cmark x12 | `CARC_TYPED=0` | 256.6 G | 162.7 G (load) | 44.3 | 3.4 |
| | default | 252.2 G | 185.4 G (load) | 50.8 | 3.7 |
| | Verilator 5.053 -O3 (v8-prof) | 175.7 G | 61.0 G | 16.7 | |

EL2: 1.80x fewer instructions and 2.06x fewer cycles than the same binary's v22 shapes; cycles are now 72.9 / 18.3 = 4.0x
Verilator's (11.5x in v8-prof). E902: -1.7 % instructions (its threads are the clock
generators and the retire monitor, 12 % of cycles, mostly kernel); cycles in this row are not comparable (a regress and cargo
tests ran on the neighbouring cores during the default run).

EL2 schedule: `37 of 18793` dynamic units and `0 forced dynamic` (was `45` and `4 forced` with the RAM units 18775-18781 dynamic).
The attribution between the integer values, the typed entries and the arrays staying native is not separable with one switch;
the RAM units were about 6 % of cycles with their cascade (v8-static1), `p58` 9.7 %.

## 50. (v8-typed) What is not done, with the reason

* `Inside`, `case` ranges and four-state `case` items still go through `BitVec` (the integer value is converted on the way in and
  out); none is hot in the three designs.
* A native array of more than one dimension, or of elements wider than 128 bits, or an event control on an element, still fails
  with `NATARR:` and is replanned out of the native fields as before.
* Delayed non-blocking writes (`<= #d`) and writes to nets keep the boxed entry (they carry a driver id / inertial key).
* Values wider than 128 bits and four-state values in the general emitter stay `BitVec` (`fast.rs` handles four-state processes
  with `Q`; the general emitter is only the fallback).
* `p58`-like processes still pay the kernel's subscribe / notify per activation (`notify_now` 2.3 %, `subscribe` 1.1 % in the
  EL2 profile after the change); the process body itself is no longer a hot spot (`pN` below 0.5 % each).

## 51. (v8-cluster) Lane v8-cluster: per-group straight-line, cluster size curve, branch-free dirty marks

All numbers: `perf stat`, same compiler binary, generation-time env switches, runs interleaved (3 rounds, minimum cycles
reported; the host load average was 25-30, so cycles move by +-20 % between sessions while instructions do not; ratios inside
one table are comparable, tables are not). stdout of the A/B variants identical to the base run. Verilator 5.053 is the better
of `-O3 --threads 1` and the default (`-Os`) build per design (E906 built here).

### What changed (all `carc-codegen-native/src/stat.rs`)

1. **Straight-line per group.** A clocked group whose units all run when it fires (side effects, several writers) no longer
   follows the per-design rule: it is an `if g<N> { ... }` block at its place in the run order while other groups keep the
   `crun`/`ccm` dispatch. Dispatching groups are numbered per segment of consecutive dispatching groups, each segment on a fresh
   `cm` word, so a `crun` word never spans a straight group and the run and commit order stay the group order. `CARC_OLD_GROUPS=1`
   keeps the per-design rule. Test `a_group_without_skippable_units_is_straight_beside_dispatched_groups` (`unit_rounds.sv`; red
   with `CARC_OLD_GROUPS=1`). Real designs have almost no such group, so no measured effect there (perf192-like designs keep their
   3.64 G).
2. **Branch-free dirty marks.** The comb cluster's output compare `if s.vK != oJ { s.dm[..] |= ..; s.dm[..] |= .. }` became
   `let cG = ((s.vK != oJ) | ..) as u64).wrapping_neg(); s.dm[w] |= cG & MASK | ..` one OR per dirty word, outputs with equal
   mark sets share one flag; the same for the clocked commit (`ccm`) and the blocking-store wrapper of clocked units.
   `CARC_OLD_MARKS=1` keeps the branches. Test `dirty_marks_are_branch_free` (red with `CARC_OLD_MARKS=1`).
3. **Cluster size 8 -> 32** (`CARC_CLUSTER`, existing switch) with 2.

### The curve (E902 cmark, +iterations=3 unless noted; cycles G, min of interleaved runs)

| variant | instr G | cycles G | branch miss G | L1i miss G |
|---|---|---|---|---|
| cluster 8, branches (v8-stateval) | 76.1 | 50.7 | 0.42 | 0.25 |
| 32, branches | 85.6 | 50.4 | 0.38 | 0.19 |
| 128, branches (quiet run) | 110.7 | 53.0 | 0.33 | 0.34 |
| 512, branches (quiet run) | 163.2 | 82.8 | 0.51 | 0.29 |
| 8, branch-free cluster marks | 79.2 | 44.4 | 0.24 | 0.17 |
| 32, branch-free cluster marks | 92.4 | 40.2 | 0.14 | 0.15 |
| 16 / 32 / 64, all marks branch-free | 84.6 / 92.9 / 102.3 | 41.7 / **36.1** / 45.6 | 0.18 / 0.11 / 0.10 | |
| **32, all branch-free, equal marks merged (default)** | 91.5 | **39.7** (same session as 36.1) | 0.13 | 0.16 |
| `+iterations=1`: 32 / 128 / 1024 / one cluster for the whole region | 32.7 / 43.0 / 76.4 / **459** | 18.2 / 21.2 / 38.3 / **245** | .06/.05/.06/.15 | |

Reading: per-unit gating (8) and coarse gating (32) cost the same cycles with branches, because bigger clusters run units
whose inputs did not change (instructions +12 % at 32, +45 % at 128, 2x at 512) while saving dispatch; the mispredicts of the
per-output compare branch are what branch-free removes (-35 % to -60 % misses) and that is worth 20-30 % of cycles at 16-32.
Whole-region straight-line (no gating, `CARC_CLUSTER=100000`) is 13x worse than 32: E902 evaluates 2.8 fire rounds per design
cycle and the cone of 14.8 k units is far more than the 17 % that change; it only pays once the units are fewer and cheaper
(the wire-substitution lane). A "mark without compare" variant (outputs mark their readers whenever the cluster runs) was tried
and is a dead end: E902 cluster 8 ran 6x more work (killed after 129 s against 12 s; 458 G instructions in a third of the run).
The optimum for this unit mix is 16-32; per-cluster choice by measured activity (profile-guided) was not tried.

### Four designs, base (v8-stateval) against the new default, against Verilator

| design / run | | instr G | cycles G | branch miss G |
|---|---|---|---|---|
| E902 cmark x3 | base | 76.1 | 58.0 | 0.49 |
| | new | 91.5 | **51.9** (quiet host: 36-40) | 0.17 |
| | Verilator -O3 / -Os | 45.2 / 45.4 | 21.7 / 24.0 | 0.03 |
| C906 memcpy x100 | base | 10.86 | 14.03 | 0.19 |
| | new | 12.69 | **11.30** | 0.09 |
| | Verilator -O3 / -Os | 5.89 / 6.28 | 8.5 / 3.6 | 0.14 / 0.01 |
| EL2 dhry x3 | base | 8.60 | 5.56 | 0.046 |
| | new | 9.90 | **5.05** | 0.020 |
| | Verilator -O3 / -Os | 1.51 / 1.50 | 0.95 / 0.82 | 0.01 |
| E906 cmark x1 | base | 37.4 | 54.0 | 0.79 |
| | new | 70.0 | **38.0** | 0.24 |
| | Verilator -O3 / -Os | 21.9 / 22.6 | 11.6 / 10.8 | 0.08 / 0.02 |

Cycle ratios to the better Verilator build, new (base): E902 2.4x (2.7x), C906 3.1x (3.9x), EL2 6.2x (6.8x), E906 3.5x (5.0x).
Text: E902 4.59 -> 4.80 MB, C906 10.56 -> 10.15 MB (cluster 32; the 10 MB vs Verilator's 2.4 MB is not addressed).

### Profile after (E902, cluster 32 branch-free, cycles / IBS ops / branch misses)

Dirty-word dispatch `dw` fell 19.5 % -> 4.5 % of cycles. Now: cluster functions `dc` 30 % of cycles (33 % of ops), out-of-line
units 19 % (22 % of ops, 33 % of branch misses: data-dependent branches inside unit bodies), event kernel/BitVec/threads 29 %,
clocked dispatch `crun` 9.5 % (21 % of misses; 34 clocked units run per fire round of 1.28 M rounds per iteration), `ccm` 2 %.
The cluster compare itself stores ~25 snapshots per cluster on the stack (register pressure). Next cause by share: the `dc`
bodies (snapshot/compare/mark, 30 %), then the event-driven clock generators/monitors (v8-static2/v8-typed).

### Not done
* Clustering the clocked units under one `cm` bit (only 34 units run per round on E902; C906's `crun` 14 % of misses is the
  candidate) and the 400-term trigger OR in C906 `static_eval`.
* Profile-guided per-cluster gating choice; code-size work (fewer larger functions, INLINE_OPS) was not measured.
* No Verilator source was read for this lane (the design follows the reference's straight-line `nba_sequent` only by the
  measurements above).

## 52. (v8-cluster2) Lane v8-cluster2: structured control flow in units, clocked clusters, trigger marks

All numbers: `perf stat` on CPU 16, same compiler binary, generation-time env switches, runs interleaved (3 rounds, minimum
cycles; the host load average was 9-20 because regress runs shared the machine, so only ratios inside one table mean
anything). Verilator 5.053 is the better of `-O3 --threads 1` and the default build per design (minimum of 3 runs of each,
same session). Base = integ/v23 (`75aceba`).

### 52.1 The result that mattered: a unit's CFG as labelled blocks instead of `loop { match blk }` (`fast.rs`)

Not on the brief's list; found while reading why `crun` and the unit bodies carry 21 % and 33 % of the branch misses. A unit
with control flow was `let mut blk = 0; 'run: loop { match blk { 0 => {..; blk = if c { 1 } else { 2 }; continue 'run;} .. } }`;
LLVM leaves a jump table (an indirect branch per block transition) wherever the next block is a runtime value. E902's generated
crate has 1 043 units emitted this way below and 70 `'run: loop` left (units with loops, functions, processes). `Fast::dag_order` orders the blocks of such a unit topologically (entry
first, lowest index first among the ready ones; any cycle keeps the old form), and the unit is emitted as nested labelled
blocks: `'l3: { 'l2: { 'l1: { <block 0> } <block 1> } <block 2> } <block 3>`, a jump to the block at position `q` is
`break 'lq` (`jleaf`/`jstmt` replace the `blk = N; continue 'run;` the three terminator emitters and `quad.rs::branch_q`
wrote). Only `FMode::Unit`; functions, values and processes keep the dispatch. Exactness: nothing but the order of the
blocks' text changes, every block is the same text, every jump goes to the same block, no loop exists; stdout identical
(below). A unit that now has no dispatch loop and at most `INLINE_OPS` ops is `#[inline]` like a single-block one (the
threshold itself, `CARC_INLINE_OPS` 15 / 40 / 100 / 300, changes nothing: E902 16.86 / 16.09 / 16.14 / 16.44 G cycles).
`CARC_OLD_CFG=1` (generation time) keeps the dispatch. Test `acyclic_units_are_labelled_blocks` (`cfg_blocks.sv`: a case
with default, an else-if chain, nested ifs writing different registers per path, comb and clocked; native equals the
interpreter; red with `CARC_OLD_CFG=1`: no label in the source); every other `static_path.rs`, `split.rs` and `boundary.rs`
test with a branching unit runs the new form too.

| design / run | variant | instr G | cycles G | branch miss G | text MB | Verilator best (cycles, instr) |
|---|---|---|---|---|---|---|
| E902 cmark x2 | dispatch (base) | 49.40 | 22.20 | 0.073 | 4.56 | |
| | **structured** | 44.96 | **17.77** | 0.037 | 4.39 | 11.19 G, 30.7 G: **1.59x** (was 2.0x in the same table) |
| C906 memcpy x30 | dispatch (base) | 3.81 | 3.23 | 0.029 | 9.59 | |
| | **structured** | 3.46 | **2.18** | 0.015 | 8.91 | 1.66 G (default build), 3.23 G instr: **1.32x** |
| EL2 dhry x3 | dispatch | 4.54 | 1.63 | 0.004 | 5.07 | |
| | **structured** | 4.44 | **1.54** | 0.003 | 4.94 | 0.65 G, 1.51 G: **2.37x** |
| E906 cmark x1 | dispatch | 45.79 | 26.86 | 0.192 | 9.68 | |
| | **structured** | 42.34 | **18.70** | 0.082 | 9.17 | 9.22 G, 21.9 G: **2.03x** |

(The cycle ratios of section 51 were 2.4x / 3.1x / 6.2x / 3.5x; EL2's and E906's other improvements came from the lanes
merged into integ/v23 since, E902 and C906's from this change: E902 -20 %, C906 -33 %, E906 -30 %, EL2 -5 %.)

Full runs, stdout against Verilator's `_execute/stdout.log` (timestamps stripped, `- ` lines dropped, `bench.py`):
EL2 dhry `identical True` (114 s wall, 1 190 G instructions, 415 G cycles, loaded host; Verilator 50 s), E902 cmark
`identical True` (304 s wall, 2 549 G instructions; Verilator 167 s). **C906 memcpy is not identical, and was not before
this lane**: the console unit prints the three banner lines once more after `$finish` (`*** simulation finished
successfully ***` at the end, `identical False`); the `base` binary of this table prints the same extra lines
(`+iterations=1`), so it is in integ/v23 (a split unit's continuation: banner, `#10`, `$finish`, and a second activation in
the step of the `$finish`), a small `always @(posedge clk) if (c == 5) begin $display; #10; $display; $finish; end`
does not reproduce it and matches Verilator. Not investigated further here.

### 52.2 Clocked clusters under one `cm` bit (item 1): implemented, measured, off (`CARC_CLCLK=<n>`)

Consecutive units of one group with the same kind (skippable, or always) share a bit of `cm`; `crun` runs the cluster when any
member is dirty (a clean skippable unit re-run is a no-op: it is skippable because nothing it reads moved), `ccm` commits
the targets of all of them (`merge_arms`). A split unit, a unit in several groups and the plain unit after a split unit in
the group's order (`barrier`) start a new cluster. The barrier was found by the first measurement: with 4 units per bit E902
cmark printed `0xff` bytes, because the group's bits are renumbered in group order and a cluster spanning a split unit ran
its second half before the coroutine prefix. Test `clocked_units_of_a_group_share_a_dispatch_bit` (re-runs itself with
`CARC_CLCLK=8`; red with 1).

| E902 cmark x2 | base | 2 | 4 | 8 | 16 | 32 |
|---|---|---|---|---|---|---|
| instr G | 49.39 | 49.33 | 49.55 | 50.86 | 51.98 | 55.00 |
| cycles G (min of 3) | 20.62 | 21.21 | 20.29 | 21.25 | 22.73 | 25.82 |
| branch miss G | 0.072 | 0.071 | 0.063 | 0.065 | 0.072 | 0.105 |

No cluster size wins beyond noise (4: -1.6 %, within the 3 % spread of the medians) and instructions grow with the size: the 34
units that run per round are spread over the groups' words, a cluster adds the units that did not need to run, and the
indirect branch of `crun` is paid once per cluster instead of once per unit but the cluster's own body is longer. Default 1.

### 52.3 Trigger sampling from marks (item 2): implemented, measured, off (`CARC_TG=1`)

`tg` is a third mark array (beside `dm`, `cm`, `om`): every store that changes a trigger source (comb cluster outputs, clocked
commits, blocking stores of units, event-driven stores through `dirty_scan`) sets the source's bit with the same
branch-free `ch & mask`; `trig_sample` visits the marked sources (`ctz` + `match`) and fills the fired-trigger bits `tf`;
group flags are `(tf[w] & m) != 0`; the "another round" check `trig_moved` looks at the marked sources that static code
can move. `dfr` (deferred first edges) re-marks everything for the second evaluation, `xie` finds every source marked
(`tg` starts all ones). `CARC_TG_CHECK=1` makes `trig_sample` panic when an unmarked source disagrees with its recorded
sample: it ran clean over the test and over E902 cmark and C906 memcpy (no missed mark). Test
`triggers_are_sampled_from_the_marks` (child process with `CARC_TG=1 CARC_TG_CHECK=1`, `trig_marks.sv`: divider, gated and
XOR clocks, a source with both edges, an asynchronous reset driven by an `initial`).

| | instr G | cycles G | branch miss G |
|---|---|---|---|
| E902 cmark x2 base / tg | 49.41 / 49.55 | 21.40 / 21.90 | 0.076 / 0.075 |
| C906 memcpy x30 base / tg | 3.81 / 3.97 | 3.34 / 3.87 | 0.031 / 0.038 |

A loss on C906 (+16 % cycles). Profile (C906): `static_eval` 12.96 % -> 7.89 % of the cycles, but the new `trig_sample` is in
"other" (10.5 % -> 18.2 %): almost every one of the 400 sources is a gated clock that follows the clock, so every source is
marked in every round and the marks (the compares and ORs in the writers, the per-source `match`) are pure extra work. The
samples inside `static_eval` are spread evenly over its 55 KB (a histogram of the instruction addresses), i.e. the cost is the
straight-line O(groups) code of a round, not one expression. The 400-term OR is not the cost. What would help C906 is not
skipping triggers but rounds: the falling-edge round samples all sources and fires nothing. Verilator also evaluates every
trigger per `eval` iteration (`_eval_triggers__act`), so there is no per-trigger-word saving to copy. Left off; useful only
for designs whose clocks are mostly quiet.

### 52.4 Cluster snapshots (item 3): measured upper bound, not implemented

The `dc` function of E902 cluster 433 (32 units, 10 output snapshots) disassembled: the units are inlined, the snapshots are
byte loads held in registers or stack slots, the marks are 15 read-modify-writes. Over all 435 `dc` functions (197 294
instructions): 11 745 (6.0 %) address a stack slot, 10 869 are calls of units that are not inlined. So avoiding every
snapshot spill is worth at most 6 % of `dc` code = about 2 % of the cycles (dc is 30-40 % of the run); a store-path
comparison (the unit returns whether it changed the output) moves the same load and compare, saves the spill and costs a
change of every unit emitter. Not done.

### 52.5 Eval-loop NBA order (item 4): not done; two obstacles that are not the kernel's

The exactness argument (a continuation's earlier-queued NBAs apply before the static commit of the same step: a unit
that fires in the step in which its continuation completed was re-armed after the continuation's last statement, so in
the interpreter's issue order (LRM 10.4.2: NBA updates apply in the order the assignments were executed) the
continuation's NBA precedes the prefix's) holds only if the commit knows which bits the prefix wrote: a path-dependent
(partial) prefix store commits `n` copied before the run, which would overwrite the continuation's bits applied in between.
That needs a written-bit mask per overlapping variable (two shadows, `n` and `!v`, give `!(n ^ m)` for free) in the
NBA store emitter of `fast.rs`, a `Kernel::apply_nba` call before the commit with the borrow of `s` released, and a
kind-aware (NBA only) scan of the continuation for the refusal rule. And EL2 unit 58 is not reached: with
`CARC_NATIVE_LOG=1` the plan says `static unit u0_58 ... cannot be emitted: static function keeps a local between calls`
(`dump_signature`, section 4 of static-coverage.md, obstacle 1) and `u0_18735 ... variable lmem.mem is not a native
field`, so the overlap rule is never consulted for it. Without the call emitted the -14.5 % measured by v8-static2 cannot
appear, and the NBA change alone would be unmeasurable on EL2. Not implemented; not measured.

### 52.6 Code size (item 5)

Text: E902 4.56 -> 4.39 MB, C906 9.59 -> 8.91, E906 9.68 -> 9.17, EL2 5.07 -> 4.94 (structured units; Verilator E902: 0.58 MB).
Most of E902's text is cold: 2.0 MB in 385 functions of start-up code (`wi0_init_*`, `icochunk_*`, `setchunk_*`). The hot text
is small: the functions with samples (99 % of the samples) total 0.34 MB (0.36 MB with all sampled functions), against
Verilator's 0.58 MB for everything, so the "target ~1 MB hot text" is already met; L1i misses 0.12-0.15 G vs Verilator's 0.04 G
(+4 % of cycles at 10 cycles per miss). INLINE_OPS is not a lever (above). Larger `dc` clusters: section 51 (32 is best).

### 52.7 Where the cycles go now (E902 cmark, quiet CPU, structured)

`dc` (cluster functions with the units inlined) 41.7 %, event kernel + BitVec + threads 19.9 %, `crun` 9.7 %, out-of-line
units 8.7 %, other 7.7 %, `dw` 3.5 %, `static_eval` 3.1 %, `ccm` 3.0 %, `sync_out`/`dirty_scan` 2.1 %. EL2 dhry: out-of-line
unit bodies 33 % (two units, `u0_896` 7.2 % and `u0_1957` 4.8 %, are the largest), `dc` 29 %, event kernel + BitVec 23 %.
**Next cause by share: the event-driven testbench code (BitVec/kernel 20-23 % on E902 and EL2: the clock generators'
neighbours and the monitors, v8-typed's and v8-static2's area), then the `dc` bodies themselves (the comb logic of 14.8 k
units; fewer, cheaper units needs the wire-substitution lane), then `crun` dispatch (9.7 %, 34 units per round)** .

### 52.8 Not done
* Item 4 (above). Item 3 (bounded above). The Verilator source was not read for this lane.
* C906 memcpy stdout differs from Verilator's by a repeated banner after `$finish` (pre-existing, 52.1).

### 52.9 Cluster fusion (integrator's added item): not done in this lane

Requested: inside a comb cluster keep the intermediate values in locals and store/compare/mark only values that leave the
cluster. What it needs, read from the code: units are emitted as separate functions (`u0_N(s)`, `fast.rs`) that read and write
`s.vK` and are inlined into `dcN` by LLVM only afterwards, so a value that never leaves the cluster is still stored (LLVM cannot
drop a store into `s`). Fusion therefore needs (a) the unit bodies available as text/IR at cluster emission, (b) a per-variable
"leaves the cluster" set (readers in other clusters, clocked units, triggers, `om` outputs, model/trace/VPI visibility, arrays,
several writers, backward edges) and (c) a unit emitter mode that names those variables as locals. That is a change of the unit
emitter and of `stat.rs` cluster emission together, with an exactness rule on every visibility class; it was not attempted
here and nothing was measured for it. Instructions per evaluated unit are not measured by this lane (no unit counter in the
binary); derived only from the integrator's v23 figure of 14.4 instructions per evaluated unit (7.6 body + 6.8 tracking): the
structured-CFG change lowers total instructions by 9 % on E902 (49.40 -> 44.96 G), i.e. about 13.1 per unit if the evaluated-unit
count is unchanged (it is: the schedule did not change).

## 53. (v8-fuse) Lane v8-fuse: cluster fusion (locals inside a comb cluster)

All numbers: `perf stat` instructions (load independent; the host ran other lanes, so cycles moved by +-30 % between runs and
are not used), same compiler binary, generation-time switches (`CARC_NO_FUSE=1` = base). Counters: `CARC_PROF_GEN=1` (comb
steps run, as in `prof2/inst-e902`) and `perf record -e instructions:u` over the generated binary. Verilator code read: none
(V3Gate substitutes wires design-wide; this keeps the value-change cutoff at the cluster boundary).

### 53.1 What was built (`fuse.rs`, `stat.rs` cluster emission, `fast.rs` one-bit logic)

1. **Unit bodies inline in the cluster function.** The text of each plain comb unit (`pub fn u0_N(s: &mut D0)`, at most
   `CARC_FUSE_OPS`=40 ops, not Level, not sys/split, no call that takes `s`, only `s.v<N>` accesses: `fuse::state_vars`) is
   placed into `dc<c>` as a labelled block `'u<i>: { .. }` (`return;` becomes `break 'u<i>;`). The standalone `u0_N` stay for
   `static_settle`/`eval_ico`.
2. **Cluster-local variables.** A top variable becomes a Rust local `fv<N>` (no store, no reload through the state, no
   snapshot, compare or mark) when ALL hold (`stat.rs`, "cluster fusion"): exactly one static writer, an inlined unit of this
   cluster, that defines it on every path before any read or partial write (`fuse::defined_vars`, a must-analysis over the
   unit's CFG; a latch-like block that keeps the old value on some path is not a local: test `fuse_internal.sv`, `lat`); every
   static reader (comb or clocked, from `fn_io`, callee reads included) is an inlined unit of the same cluster at or after the
   writer; no mark would be set (no reader in another cluster, clocked unit, `om`, `tg`); not a port or `public`, not in
   `dyn_refs`/`dyn_writes`/`init_refs`/`dyn_evt`/`watch`/`np_vars`/`ipvars`/`lazy`, not named by any trigger expression; at most
   128 bits, not an array. Off for a model with `--trace`/`--vpi` (`fuse::set_observed`; today those use the hierarchical
   emitter anyway) and when the design has DPI exports or `context` imports.
3. **Late snapshots.** An output that leaves the cluster is snapshotted right before its first writer (the value there is the
   value at cluster entry: only this cluster's steps write it in between) and compared right after its last writer into the
   `f<g>` flag of its mark group, instead of one snapshot per output at entry kept (and spilled) across the cluster. An output
   read before a later writer (`self_remark`) keeps the entry snapshot.
4. **One-bit logic is bitwise** (`fast.rs::bin_expr/un_expr`, `CARC_OLD_BOOL=1` keeps the old form): canonical one-bit
   operands are 0 or 1, so `a && b` is `a & b`, `!a` is `a ^ 1` (was two compares, two flag reads and a combine).
5. `CARC_FUSE_ORDER=2`: cone order of the steps (`fuse::cone_order`, DFS over producers, every conflicting pair keeps its
   order: RAW/WAR/WAW), to make more wires cluster-internal. Off: measured worse (below). `CARC_FUSE_LOG=1` prints the census.

Tests (`static_path.rs`, red with `CARC_NO_FUSE=1`: 0 locals): `cluster_internal_wires_are_locals` (chain of wires, an
if/else `always_comb`, a latch-like block; exactly the 3 pure wires are locals, native = interpreter),
`a_wire_read_by_display_stays_stored` (a wire printed by a clocked process keeps its storage: 2 locals, not 3);
`trace.rs::a_traced_model_keeps_every_wire_stored` (guards the `set_observed` switch; a traced model has no `dc` today, so
this cannot be red yet); `fuse.rs` unit tests (state-variable scan, rewrite, unit-body extraction, cone order keeps
conflicting pairs).

### 53.2 Census (how much is internal), E902, 32 units per cluster

13 894 steps, 13 678 inlined; 7 724 variables written by the clusters; 4 963 of them are defined-before-read by a single
unit; **1 580 become locals (20 %)**, 3 224 are rejected because a reader sits in another cluster, 124 because a reader is
not inlinable (Level wrappers). Cone order raises it to 2 070 (27 %); cluster 64 / 128 / 256 to 1 676 / 1 746 / 1 814
(order 0). Most wires are cross-cluster: the levelised order puts a producer and its fan-out far apart.

### 53.3 Measured (instructions, G; E902 cmark x1, C906 memcpy x30, EL2 dhry x3, E906 cmark x1)

| E902 cmark x1 | instr G | vs base |
|---|---|---|
| base (`CARC_NO_FUSE=1`) | 23.66 | |
| + inline, locals | 22.98 | -2.9 % |
| + bitwise one-bit logic | 22.22 | -6.1 % |
| + late snapshots (**default**) | **21.28** | **-10.1 %** |
| cone order (`CARC_FUSE_ORDER=2`, before late snapshots) | 24.60 | +4.0 % |
| cluster 64 / 128 / 256 (before late snapshots) | 24.4 / 30.3 / 38.1 | +3 / +28 / +61 % |
| `CARC_FUSE_OPS` 150 / 100000 | 21.24 / 21.22 | 0 (what stays out of line is Level wrappers, below) |

| design | base | fused | |
|---|---|---|---|
| E902 cmark x1 | 23.66 | 21.28 | -10.1 % |
| C906 memcpy x30 | 3.437 | 3.279 | -4.6 % |
| EL2 dhry x3 | 4.446 | 4.277 | -3.8 % |
| E906 cmark x1 | 41.54 | 37.67 | -9.3 % |

Instructions per evaluated comb step (E902 x1: 1.309 G steps run, `comb_steps_run`): all-in 18.1 -> 16.3; comb side (`dc` +
`dw` + out-of-line units, from the instruction profile) 10.9 -> 9.1. **The brief's target (well under 7) is not met**: the
estimate of 4 instructions per unit assumed the stores/reloads/tracking were most of the 14 per unit; the measurement shows
LLVM already forwarded the loads inside `dc` and dropped little, so inlining + locals alone is -3 %.

### 53.4 Profile after (E902 cmark, instructions): the next cause

| share | where |
|---|---|
| 39.4 % | `dc` cluster functions (alu 36 %, stores to state 14 % = marks and cross-cluster values, loads 14 %, setcc 10 %, spill/reload 5.8 % (was 12 %)) |
| 21.3 % | event kernel, std collections, BitVec (testbench clock generators and monitors: v8-static2/typed) |
| **10.9 %** | **209 Level-sensitive `always @(a or b ...)` wrappers (`u0_13774`, `u0_14202`, ... 17-term compare of every input against its `lp` copy on every cluster run), not inlined** |
| 8.4 % | `crun` clocked dispatch |
| 6.2 % | `static_eval` and trigger code |
| 5.4 % | `dw` dirty-word dispatch |
| 2.5 % | `ccm` |

**Next cause by share: after the event machinery (another lane), the Level wrappers (10.9 %): one wrapper costs ~60
instructions because it compares all its terms although the cluster only ran because some input changed; the exact
alternative is a per-term change mark (the term's writer already compares), i.e. wrapper = `if mark_bits {body}`.** Then the
`dc` boundary stores (marks).

### 53.5 Not done
* Level wrappers are neither inlined nor made mark-driven (above); loops (`dc*_loop*`) are not inlined.
* Cross-cluster wires (80 % of the written variables) still go through the state: only a better partition (fan-out cones
  without lengthening dependence chains) or per-cluster measured activity would change that; cone order and larger clusters
  were measured and lose.
* Wide (> 128 bit) variables and arrays are never locals.

## 54. (v8-track) Lane v8-track: change tracking by contiguous blocks, Level memo gate, cluster size

All numbers: `perf stat` instructions (cycles are +-30 % between runs on the shared host; min and median of interleaved runs
are given where they matter), same compiler binary, generation-time switches. Verilator code read: none.

### 54.1 Where the instructions were (E902 cmark x1, base = lane/v8-fuse head, `CARC_NO_REGION=1`)
21.27 G instructions, 1.309 G evaluated comb steps (`CARC_PROF_GEN` `comb_steps_run`) = 16.2 per evaluated unit. A
line-table profile (instruction event, sampled by frequency; fixed-count sampling aliases with the cycle loop and mis-places
samples around the `dw` jump table) classified by source statement:
dc logic 4.55 G (3.5 / unit), dc snapshot/compare 2.03 G (1.55), dc mark masks 1.35 G (1.03), Level memo (`lp*`) 1.63 G
(1.25), dw dispatch 1.45 G (1.1), crun 1.1 G, static_eval 0.7 G, ccm 0.35 G. So change tracking inside the cluster and the
Level wrappers was 5.0 G = 3.8 per unit (not 7; the 7 of the brief counted dispatch and events too).

### 54.2 T1 built: cluster outputs in contiguous blocks, vector snapshot and compare (`region.rs`, `carcilator-rt/native/track.rs`)
* The outputs of a cluster (non-array variables of at most 128 bits it writes that something reads elsewhere, or itself earlier)
  are moved to the front of the state struct in blocks of at most 64 bytes, sorted by descending size (no padding inside) and
  padded to a multiple of 16 bytes with an explicit array; the struct is `#[repr(C)]` (`region::reorder`; `tidy::split_state`
  keeps a block `rs<k>`..`re<k>` inside one group and gives group structs `repr(C)`). A variable that is an output of several
  clusters lives in the block of the first one; the others compare it as a scalar (late snapshot) as before.
* The cluster function copies each block at entry (`track::snap`, an unaligned read of the bytes from its first field) and
  compares at the end with SSE2 (`track::diff`: `pcmpeqb` + `pmovmskb` per 16 bytes, one u64 byte mask per block); a mark group
  whose outputs sit in the block gets its flag from `mask & group-bytes != 0`, and the existing branch-free mask arithmetic
  follows. No per-output snapshot lives (spilled) across the cluster. Exact: byte equality of the stored value.
* Test `static_path.rs::cluster_outputs_are_compared_as_blocks` (`tests/sv/region_blocks.sv`: wires of 1/3/9/17/33/65/100 bits
  read by clocked units across two clusters; native = interpreter; block code and `repr(C)` markers in the source); red with
  `CARC_NO_REGION=1`. `track.rs` and `region.rs` have unit tests.

### 54.3 Measured (instructions G, same binary, `CARC_NO_REGION=1` = base; output identical to base in every run)
| design | base | blocks (cluster 32, default) | + `CARC_CLUSTER=16` |
|---|---|---|---|
| E902 cmark x1 | 21.28 | 19.79 (-7.0 %) | 18.50 (-13.1 %) |
| C906 memcpy x30 | 3.29 | 3.12 (-5.2 %) | 3.02 (-8.2 %) |
| EL2 dhry x3 | 4.29 | 4.17 (-2.8 %) | 3.76 (-12.4 %) |
| E906 cmark x1 | 37.66 | 33.89 (-10.0 %) | 30.45 (-19.1 %) |
Cycles (min of interleaved runs): E902 9.41 -> 9.29 -> 8.36; C906 2.94 -> 3.07 -> 3.21 (noise: min 2.72 in an earlier round);
EL2 1.72 -> 2.01 -> 2.23 (medians 2.38 / 2.27 / 2.26); E906 median 28.6 -> 27.2. Branch misses are unchanged at cluster 16
(0.020 G on E902); at cluster 8 they rise (0.030 G) and cycles worsen (min 11.7 G), as v8-skip also found: the block compare and
the branch-free marks make finer clusters cheap in instructions, the dispatch (`dw` indirect jump) makes them dear in
mispredicts, so 16 is the knee for E902. Cluster 4/8/12/16/24 on E902: 19.44 / 18.24 / 18.49 / 18.53 / 19.15 G.
**Cluster 16 is not the default**: on E906 it cuts instructions 19 % but raises branch misses 0.098 -> 0.159 G and cycles 20.3 -> 24.2 G (min of 3, order-reversed run; base 20.8), so the default stays 32 (`CARC_CLUSTER` selects).

### 54.4 T2 tried and rejected: mark-driven Level memo (`CARC_LM=1`)
A Level unit (`always @(a or b ...)`, 209 on E902, 57 M calls) compares every term against its `lp` copy on each call (~28
instructions, 1.63 G). Built: one `s.lm` bit per cluster set by the writers' marks of the unit's term variables (clocked
commits and dirty scan included), the unit called through `lg<i>(s, flag)` which compares only when the bit was up or a term
is written inside the cluster. Exact (clear bit = no term changed since the unit last compared). Measured: the Level memo
cost fell 1.63 -> 0.98 G but the extra mark terms split the mark groups (a variable's mark set gains a bit), which cost
more: total +0.1 G (21.27 -> 21.40). Off by default, kept behind `CARC_LM=1`. A vector compare of the memo needs the term
variables contiguous, which conflicts with their writers' output blocks (a variable has one place).

### 54.5 T6 (cone partitioning) measured, not adopted
`CARC_FUSE_ORDER=2` (cone order) with blocks: 21.6 G vs 19.8 G and 1.649 G evaluated steps vs 1.309 G: grouping a producer
with its consumer puts steps of different activity into one cluster, so 26 % more steps run; locals rise (1580 -> 2070) but
that does not pay. A useful partition has to group by co-activity (profile-guided), not by fan-out.

### 54.6 Mark arithmetic skipped when nothing changed (default; `CARC_NO_ANY_SKIP=1` keeps it)
When every block compare of a cluster finds no changed byte (and no scalar-compared group flag is up), the cluster skips the
mask arithmetic (`neg`/`and`/`or` per group and word); 35 % of cluster runs change nothing on E902. E902 cmark x1 19.78 ->
18.99 G (-4.0 %), branch misses 0.023 -> 0.022 G; E906 33.86 -> 29.94 G (-11.6 %), branch misses 0.087 -> 0.106 G, cycles
min 18.07 -> 17.68 G, median 20.4 -> 18.1 G. Default cluster size stays 32. Output identical to base on E902/E906/C906/EL2.

### 54.7 Instructions per evaluated unit, E902 cmark x1 (`comb_steps_run` = 1.309 G, unchanged by this lane)
| | base (v8-fuse) | now |
|---|---|---|
| total instructions | 21.27 G | 19.01 G (-10.6 %) |
| per evaluated unit, all-in | 16.2 | 14.5 |
| change tracking inside `dc` (snapshot, compare, marks) | ~3.4 G = 2.6 | ~1.1 G = ~0.85 (derived: the total fell 2.26 G and nothing else changed) |
| Level memo `lp*` | 1.63 G = 1.25 | unchanged (1.25) |
| `dw` dispatch | ~1.3 G = ~1.0 | unchanged (~1.0; see below) |
The target of at most 1.5 instructions of tracking per unit is met for the cluster tracking (0.85) and not for the sum with the
Level memo (2.1). The "after" split is derived, not profiled: after the change the instruction-event samples no longer map to
source lines cleanly (the compare is inlined runtime code, and fixed-count sampling shows `dw` at 5 % or 0.4 % depending on
the sampling period), so only totals were trusted.

### 54.8 Not done, with the reason
* **Level memo** (1.6 G, the largest remaining tracking item): per-term / per-cluster change marks (54.4) lose to the cost of
  the extra mark terms; a vector compare needs the term variables contiguous and a variable has only one place in the layout
  (its writer's output block). Making a Level unit a plain unit when it is a pure function of its event terms was tried
  (needs Verilator's time-0 run, whole-variable terms, reads within the terms, every write defined on every path): 1 of 209
  E902 units qualified (the rest are `case`/`if` without a default path, i.e. real latches in the analysis), reverted.
* **`dw` replacement**: the jump-table dispatch is ~15 instructions per cluster run (about 1 per evaluated unit); a function
  pointer table saves ~5 of them (1 %); not built.
* **T6 cone partitioning**: 54.5, a loss.
* Copies as zero-cost aliases: v8-skip's copy forwarding (not merged into this branch).

### 54.9 Final default build vs base (same compiler binary, `CARC_NO_REGION=1 CARC_NO_ANY_SKIP=1` = base; instructions G)
| design | base | final | |
|---|---|---|---|
| E902 cmark x1 | 21.28 | 19.01 | -10.7 % (cycles min of interleaved runs 9.41 -> 7.34 .. 9.3, host noise) |
| C906 memcpy x30 | 3.29 | 3.06 | -7.0 % (cycles min 2.78 -> 2.37, median 3.52 -> 3.08) |
| EL2 dhry x3 | 4.29 | 4.11 | -4.2 % (cycles 1.50 -> 1.55 min, 1.51 -> 1.85 median: not better) |
| E906 cmark x1 | 37.67 | 29.95 | -20.5 % (cycles min 18.2 -> 17.0, median 34 -> 20.9 in a noisy round) |
Outputs identical to base in all four (stdout compared); full-length runs against the recorded Verilator stdout: see the
hand-back.
