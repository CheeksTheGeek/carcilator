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
| `always @(a or b) q <= f(a, b)` is a clocked process on value changes, firing once at time zero like the interpreter's `fires_at_time0` (`stat.rs` trigger `tz`) | `equiv.rs level_nba_is_change_triggered` |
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
