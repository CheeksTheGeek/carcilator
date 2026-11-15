# Static coverage: what is still event-driven, why, and the exact static form per reason (lane v8-static1)

Base: integ/v22 `d42a9c6`. Plans taken with `CARC_SCHED_WHY=1 CARC_NATIVE_LOG=1 CARCILATOR_NATIVE_CHECK=<file>`
(generator only, final plan of the replan loop), RTLMeter configs `default` (E203: `nodelay`, BlackParrot: `1x1`).
`first reason` = the first entry of `DynamicUnit::reasons`.

## 1. Census (final plan, units dynamic / total)

| design | dynamic / total | ReadsDynamic | FeedsDynamic | Incomplete (forced) | Suspends | Timed+Hybrid | LatchGlitch | NbaInComb | SideEffectsInComb | BlockingRace |
|---|---|---|---|---|---|---|---|---|---|---|
| EL2 (base) | 45 / 18793 | 28 | 6 | 4 | 3 | 2 | 0 (+2 hidden behind NbaInComb) | 2 | 0 (+2 hidden) | 0 |
| EL2 (this lane) | 27 / 18793 | 12 | 6 | 4 | 3 | 2 | 0 | 0 | 0 | 0 |
| E902 | 53 / 14810 | 0 | 8 | 35 | 5 | 2 | 3 | 0 | 0 | 0 |
| E906 | 36 / 35977 | 0 | 8 | 18 | 6 | 2 | 2 | 0 | 0 | 0 |
| C906 | 35 / 47714 | 0 | 8 | 20 | 5 | 2 | 0 | 0 | 0 | 0 |
| E203 nodelay | 21 / 25099 | 0 | 0 | 1 | 1 | 4 | 15 | 0 | 0 | 0 |
| BlackParrot 1x1 | 3723 / 63425 | 3149 | 333 | 58 | 1 | 1 | 159 | 2 | 18 | 2 |
| OpenTitan | no flattened plan (`DPI export outside the top definition`); the per-Definition plan has 58006 dynamic units, not meaningful |
| Caliptra | the native generator prints no schedule (does not reach `stat::plan`); not analysed |

(`Incomplete` here is "forced dynamic" by the emitter, E902/E906/C906: four-state gpio/JTAG values; EL2: the ICCM
RAM arrays, section 3.)

Share of run time (perf, `-C force-frame-pointers=yes`, EL2 `dhry +iterations=100`, 49 176 cycles, base binary):
static_eval 55.5 %, event-driven thread bodies 37.9 %, notify 1.0 %. Thread bodies by process (`p<N>` = unit N):

| root reason | units | samples |
|---|---|---|
| Suspends + BlockingRace (`always @(negedge core_clk)` monitor, `#15000; $finish`) | p58 | 10.2 % (12.5 % once the others are static) |
| FeedsDynamic cascade of p58 (AXI slave/bridge units) | p18733, p18735, ... | 5.3 % |
| Hybrid (`@` inside the body) | p59 | 3.4 % |
| NbaInComb + SideEffectsInComb + LatchGlitch (ECC bit-flip injectors) | p65, p78 | 4.1 % |
| ReadsDynamic cascade of p65/p78 and Incomplete ICCM/DCCM RAMs | p66.., p187.., p1877x | ~6 % |
| Suspends (`initial` stimulus) | p62 | 2.0 % |

The other designs were not re-profiled in this lane. From `docs/perf-dynamic.md` (v8-speed3..6): E902 40 % event-driven
(JTAG/pad four-state threads, the units counted as `Incomplete` above); E203 the `e203_clkgate` latches (`LatchGlitch`,
section 30 there: no exact rule); C906 and E906 are static-evaluation bound.

## 2. Exact static form per reason

Notation: the interpreter (`carc-interp`) is the oracle; "round" is one iteration of the static evaluation loop
(`model.rs`: sample triggers, run fired clocked groups, commit NBAs, re-settle comb).

### NbaInComb

* **Case A (done): a change-triggered block (`always @(a or b)` / `always_ff @(clk)`) that writes non-blocking and
  blocking only private temporaries.** The analysis already turned `always @(a or b) q <= f(a,b)` into a `Clocked`
  unit with `Change` triggers (class change in `carc-analyze units.rs`, rule and tests of v3-perf). The condition was
  "no blocking writes at all", which `for (ii = 0; ...)` with a module-scope `ii` violated (EL2 ECC injectors,
  `tb_top.sv:1749,1923`). Now: the blocking writes must lie inside `private_temps` (assigned before read on every
  path, bits really read back, no other unit reads or writes them as anything but a private temporary, no
  suspension, no by-reference call arguments). Calls were excluded from `private_temps`; they are allowed when the
  callee footprint (`reads_fn | reads_task | writes_callee`) does not touch the candidate bits.
  *Exactness*: (1) trigger: unchanged class, so the unit fires once per round in which a watched value differs from the
  previous sample, exactly as the already accepted pure-NBA form; (2) a temporary nobody else reads and that is written
  before it is read in every activation cannot be observed whatever its write order, so the blocking writes need no
  ordering against other units (this is the same predicate the conflict and blocking-race rules already use); (3) the
  NBAs commit in the NBA region in unit order like every clocked group; (4) side effects (`$urandom`, `$display`): a
  clocked group runs its units in global unit order = the interpreter's subscription order (v3-perf rule), and the
  unit takes the context.
  *Emitter parts*: `$urandom`/`$random` in a static unit draw `c.random_i()` in program order (was refused);
  a static function that needs the context (`$display`/`$random`, directly or through callees; `fast.rs needs_ctx`)
  takes `c: &mut Context` and callers pass it; a package function may do so only when all its system tasks are random
  draws (no time scale/scope baked in).
* **Case B (not done): `always_latch` / `always_comb` / `always @*` with an NBA** (BlackParrot `core_lite posedge_latch`
  and `negedge_latch`: `always_latch if (clk) data_r <= data_i`). Static form: a clocked unit whose `Change` triggers
  are all trigger reads, plus one run at time zero for `always_comb`/`always_latch` (LRM 9.2.2.2.2). It is exact when no
  trigger source can glitch inside a settle (flop outputs, boundary inputs, glitch-free clocks): the interpreter wakes the
  process at every change, the round form once per round. When a source is comb-driven there is no exact static form
  without the glitch proof (same obstruction as LatchGlitch below), so the unit stays dynamic. Only 2 BlackParrot units.

### SideEffectsInComb

Exact semantics: the interpreter runs the process once per wake, and it is woken by every change of an input,
coalesced while it sits in the queue. A topologically ordered comb pass runs it once per settle; the interpreter runs it
once per *distinct queue position at which an input changed after the process last ran*, so it can print more often
(a comb unit that is popped before another comb unit that later changes its input prints twice).
* If every input of the sink is written only by flop commits and boundary writes (no comb unit between), all changes land
  in one NBA/boundary batch, the process is queued once and runs once per round: the round-triggered `Clocked`/`Change`
  form above is exact, with the sink's reads as triggers.
* If an input is comb-driven, the count depends on the queue order of the comb units, which the levelized schedule does
  not reproduce; no exact static form exists short of simulating that queue. Keep dynamic.
BlackParrot: 18 units, all `always_comb`/`@*` blocks without writes (checkers/prints); not implemented, not measured
(the printing units are not hot; they matter only through the closure when they sit in `FeedsDynamic` chains: they write
nothing, so they drag nothing).

### LatchGlitch

The latch retains a value from a transient path; the exact static form must visit every transient. A comb pass sees only
the settled values, so a static form is exact only with a proof that the control inputs cannot glitch. Existing proofs:
glitch-free clock (`glitch_free_clock`), `false_loop`, `unique_fixpoint`. The round form (trigger on the control reads)
does not help: it also samples settled values. Remaining units are the designs' real hazards: E203 `e203_clkgate` on
`hfclk` (OR of two gated clocks; perf-dynamic.md section 30), E902 `x_ahb_fifo`/`x_pmu` inferred latches, BlackParrot's
1657-unit seed (a comb block that may keep state, fed by comb values). No new exact rule found; not implemented.

### ReadsDynamic / FeedsDynamic

Pure cascade. With `boundary` on (native flow) they cross only opaque cells (resolved nets with several drivers, wide
values the emitter cannot hold, arrays). Measured on EL2: roots p65/p78 dragged 16 units; making them static removed
18 dynamic units (45 -> 27), more than 90 % of EL2's cascade that came from them. The 12 ReadsDynamic that remain hang off
p58 (13 dragged) and the Incomplete ICCM RAMs.

### Suspends (EL2 p58, 12.5 % + 5 % cascade; not implemented)

`always @(negedge clk) begin A; if (c) begin B; #15000; $finish; end C; end`. Exact form: split at the suspension:
the prefix runs as a static clocked unit; reaching the delay sets a per-unit `busy` flag (the process is not waiting on
the edge during the delay, so later edges must not run it: static dispatch skips a busy unit) and registers a kernel
timed callback at `now + 15000` that runs the continuation (here `$finish`, then re-arms the edge wait: clears `busy`).
Equivalence: the continuation is queued in the same time slot at the same point of the time wheel as the interpreter's
`#` (both are created while the process runs), and the code after the `if` (`C`) does not run in the suspended activation
in either. Needs (1) a new unit kind in `stat.rs` (static dispatch with `busy`), (2) a timed-callback API reachable from
static units (they receive only `s` and `c`; the kernel handle lives in `static_eval`), (3) emission of the continuation
(a terminal `$finish` is trivial; a general continuation needs the dynamic emitter entered at a resume block, which
`body.rs` does not offer). Cost: touches `stat.rs` dispatch (v8-stateval) and `kernel.rs`.

### Hybrid, Timed (p59, clocks, stimulus)

`@` in the middle of a body or `always #5 clk = ~clk`: processes with several waits are state machines; a static form is a
unit with an explicit resume state and per-state triggers. Only worth it for p59 (3.4 % of EL2, 5 dragged units). No
exactness obstacle, but it needs the same resume mechanism as Suspends. Not implemented.

### Incomplete: the ICCM/DCCM RAM arrays (EL2 p1877x/p1876x, ~6 % with the cascade)

`stat.rs:929` / `body.rs resolve` (`NATARR`): the testbench preload task `slam_iccm_ram` writes
`Gen_iccm_enable.iccm_loop[bk].iccm.iccm_bank.ram_core[idx] = data` hierarchically from event-driven code; the general
(`BitVec`) emitter has no access path to a native array field, so the array leaves the native fields and the RAM's
clocked unit cannot be emitted (`variable ... ram_core is not a native field`), and everything that reads the RAM output
follows (`ReadsDynamic`). Fix (outside this lane's files: `body.rs` expression emission): give `resolve` an element
read/write path for native arrays (element load/store on `w.<def>.v<N>` plus the `dirty_in` notification v8-speed2
added for typed dynamic stores). Not done.

## 3. Measurements of what this lane changed

EL2 `dhry +iterations=100`, same generated crate settings, back-to-back, stdout identical (md5 of the filtered output):

| | base (integ/v22) | this lane |
|---|---|---|
| dynamic units | 45 / 18793 | 27 / 18793 |
| instructions (perf stat) | 24.55 G, 24.56 G | 22.27 G, 22.26 G (-9.3 %) |
| cycles | 16.56 G, 17.32 G | 14.39 G, 14.07 G |
| wall | 4.54 s, 4.45 s, 4.77 s | 4.04 s, 3.87 s |

Other designs: plans unchanged (E902 53, E906 36, C906 35, E203 21, BlackParrot 3723 dynamic): none contains a
change-triggered NBA block with private-temp blocking writes.

Tests: `carc-codegen-native/tests/static_path.rs change_triggered_nba_block_with_random_runs_static` (fixture
`tests/sv/level_nba_temp.sv`: both clock edges, loop counter, function drawing `$urandom`, native == interpreter and
at least three static units; red before: 2 static units).

## 4. Static units that suspend (lane v8-static2): the exactness argument

Form: `always @(negedge clk) begin A; if (c) begin B; #d; D; end C; end` (or `@(x)` instead of `#d`) is split at its
suspensions. The **prefix** (entry to the first `#`/`@`, along every path) runs as an ordinary static clocked unit.
Reaching a suspension the unit stores a request (`s.sp<N>`, `s.spt<N>` ticks or the event terms), sets `s.busy<N>`, and
returns. Right after the unit call, in the dispatch (which owns `k`), the request becomes a kernel action: `k.delay`
or `k.subscribe` of the **continuation thread**, the process's ordinary event-driven function (`Fast::proc_function`)
entered at the resume block. The continuation runs to the end of the activation (further suspensions are the thread's
own) and then clears `busy`; it does not re-arm: the static trigger takes over again.

Why this equals the interpreter (`carc-interp`) and the LRM:

1. **Busy skip (LRM 9.2.2.1, 9.4.2).** An `always` is a loop `forever begin @(ev); body end`. While the body is suspended
   in `#d`/`@x` the process is not waiting on `ev`: an edge of `ev` in that interval starts nothing and is not remembered.
   The static trigger sampling still sees the edge (the group flag is raised), so the dispatch skips a unit whose
   `busy` is set. No catch-up run happens on completion.
2. **Re-arm baseline (LRM 9.4.2: an edge needs the previous value as seen by the armed wait).** Verilator arms the
   wait when the body completes, taking the value of `ev` at that instant as the previous value (measured with
   5.053; `carc-interp` compares against the value at the start of the activation and runs the body once more
   in the step of the event, so the tests below use Verilator's output). The static trigger compares against the
   previous round's sample. The two differ only if `ev` changes between the last sample and the completion in the
   same time step (a clock generator that ran before the continuation). The continuation therefore records the current
   value of each term (`s.rb<N>_<k>`) and raises `s.rf<N>`; the first round whose sampling follows (`s.rv<N>` = the flag
   at the start of that round, `rf` is cleared by every round, also one in which no group fired) fires the unit only
   if some term has an edge from the recorded value to the sampled one. Removing the check fails
   `split_unit_is_armed_again_with_the_value_of_that_instant`; judging the flag only in rounds where a group fired
   (first version) failed `boundary::monitor_reads_flop_and_comb_before_commit`: a body that always ends in `#1` ran
   on every second edge.
3. **Time-wheel position.** The interpreter's `#d` is pushed to the timed queue when the process runs, in the active
   region; the static prefix runs inside `static_eval`, after the active region drained, and pushes right after the unit
   call. Between the two points only other static units of the same round run: they push nothing to the timed queue
   of this unit (a unit does at most one suspension per activation), and threads woken by the same edge ran before (the
   event kernel wakes `static_always` threads last, `wake_verilator_order`). The queue order against other delays
   of the same absolute time is therefore the order of the activations, as in the interpreter.
4. **Event continuation (`@x`).** The terms are built in the dispatch immediately after the unit returned, from the
   current values: nothing ran in between, so the subscription sees the values the interpreter's `subscribe` sees.
5. **Writes of the continuation.** The continuation is event-driven code: its blocking writes land in the active
   region, its NBAs in the kernel NBA queue, applied after the static commit. A static unit writing the same bits in the
   same step would be ordered the other way round by the interpreter (activation order). So a variable the
   continuation (the blocks reachable from a resume block) writes must not be written by any static unit, the prefix
   included; otherwise the unit stays dynamic (the existing "written by both dynamic and static code" replan).
   Variables only the continuation writes behave as the stimulus processes' writes (precondition 1 of the equivalence
   rule): they land between static evaluations and tell the static readers (`dirty_in`).
6. **Shadow commit.** A skipped (busy) unit must not commit a stale NBA shadow `n` over a value written since. The
   unit is multi-block, so every store of it is "partial" and `n = v` is copied in before the unit is considered
   (`ucopy`/`gcopy`): the commit of a skipped unit is `v = v`.
7. **Order of the activations of one trigger.** A body with timing controls is a coroutine in Verilator's active
   region: on one edge the coroutines run before the clocked logic of the NBA region, in reverse process order
   (the event kernel's `static_always` order). Measured (`ord2.sv`: A plain, B and C with `#2`, D plain, all printing on
   the same edge): Verilator prints C, B, A, D. The prefixes therefore take the lowest bits of the unit dispatch (`cm`
   word order) in descending unit order, the plain clocked units follow in their usual order, and the continuations
   are resumed in timed-queue order (the order the prefixes ran in), which is Verilator's reverse order again
   (`split_units_run_their_prefixes_in_coroutine_order`, `d1`/`d2` of `split_units.sv`). `carc-interp` orders even
   plain units in reverse; the tests keep prints of plain and split units apart for that reason.
   A split unit never skips on unchanged inputs (`skip_rd`): the run that starts a delay is state.
8. **Prefix effects.** The prefix is the same CFG the interpreter runs up to the suspension; its blocking/NBA writes, system
   tasks and `$finish` behave as in any static clocked unit (section 2, NbaInComb case A).

### 4.1 What was built

| piece | where |
|---|---|
| a clocked body whose extra suspensions are only `#d` and `@(..)` is no longer `Suspends` (only for an executor with a boundary; `CARC_NO_SPLIT=1` restores the old rule) | `carc-schedule/build.rs def_facts` |
| `Kernel::delay_cont / subscribe_cont / take_cont`: a thread resumed at a block chosen by the static part | `carcilator-rt/native/kernel.rs` (3 small methods, one field) |
| prefix emission: blocks reachable without crossing a suspension; `#d` stores the ticks, `@(..)` checks the terms are buildable; both set `s.sp<n>` (resume block + 1) and `s.busy<n>`, write back and return | `fast.rs` (`SplitCfg`, `prefix_blocks`, `split_epilogue`) |
| continuation: `proc_function` over the blocks reachable from a resume block only; starts at `k.take_cont`, re-creates the constants the prefix had (anything else live across the suspension, or any local, keeps the unit event-driven) | `fast.rs proc_function` (`ProcCfg::split`) |
| dispatch: `if !busy && (!rv || edge(rb -> tp)) { unit; start the continuation }`, bits in coroutine order, no `skip_rd`; per-round `rv = rf; rf = false`; thread completion records `rb`, sets `rf`, clears `busy` | `stat.rs` (4 places in the group loop and the sampling prelude; no change to the eval loop) |
| the continuation thread is created and never armed | `design.rs`, `hier.rs` (the flattened-plan emitter used by every RTLMeter design: without this the body ran twice, once static and once armed) |
| scan of the continuation's references (only the blocks after a suspension, plus the event terms) for `dyn_refs/dyn_writes/dyn_evt`, so the both-sides rule applies to the continuation only | `stat.rs scan_refs(live)` |

Refused (the unit stays event-driven, replanned): a continuation that writes a variable a static unit also writes (the
prefix included), locals or non-constant values live across a suspension, a trigger that is not a plain variable
of at most 128 bits, a unit of a child instance, a non-flattened (`use_disp` off) evaluation, a unit that calls
something the static emitter cannot take or whose continuation needs a call (the typed process emitter has none).

### 4.2 Result

Tests (`carc-codegen-native/tests/static_path.rs`, fixtures `tests/sv/split_*.sv`; each was red with
`CARC_NO_SPLIT=1` and is green): parity with the interpreter for delays ending between edges and in the step of an edge,
equal delays on one edge, an event control on event-driven data; Verilator's coroutine order; the re-arm baseline against
Verilator's output (`split_rearm.expected`); the overlap case staying dynamic; the same inside a hierarchy (`hier.rs`).
`boundary.rs` (a body ending in `#1`) caught the first version of the re-arm flag.

Designs (RTLMeter, base = this lane's parent binary, same crate settings; stdout identical):

| design | change | instructions |
|---|---|---|
| E902 / E906 / C906 | the console unit (`$write("%c")` ... `#10; $display("TEST PASSED"); $finish`) is a split unit: dynamic 53 -> 52 / 36 -> 35 / 35 -> 34; `retire_inst_in_period` (`#10` in the middle of a body that writes the same register) is refused | E902 hello 0.4173 G -> 0.4069 G |
| EL2 | units 58 and 59 stay event-driven, see below | 22.26 G (unchanged), stdout md5 identical |

EL2 unit 58 (`always @(negedge core_clk)` monitor, 12.5 % + 5 % cascade). Two obstacles, neither in the split itself:

1. the prefix calls `dump_signature()` (`mem_signature_begin < mem_signature_end`), a task with static locals that reads
   `lmem.mem` and the DCCM RAM arrays; those arrays are not native fields (the testbench loaders write them from
   event-driven code, section 3 "Incomplete"), so no static code can contain the call;
2. after `#15000; $finish;` the body continues into its common tail (`nmi_assert_int <= ...; soft_int <= 0; timer_int <= 0`),
   so the continuation writes variables the prefix writes. Event-driven NBAs apply after the static commit; the
   interpreter applies them in activation order. They differ exactly when the unit fires again in the time step in
   which its continuation completes (an edge after the re-arm), so the rule of point 5 refuses it. An exact form needs
   the kernel to apply earlier-queued event-driven NBAs before the static commit of the same step (a change of the
   eval loop, v8-stateval's), or a per-variable "pending" cell.

Upper bound, measured by removing both obstacles by hand (call commented out in a copy of `tb_top.sv`, overlap rule
bypassed in a local build, not committed): unit 58 becomes static, the 13 units it dragged leave the dynamic set, stdout
identical, EL2 dhry x100 **22.26 G -> 19.04 G instructions (-14.5 %)**, cycles 13.5 G -> 11.3 G.

EL2 unit 59 (`always @(negedge core_clk or lsu_axi_bvalid or lsu_axi_rvalid or ifu_axi_rvalid or ifu_axi_rid)`) is `Hybrid`
(edge and level terms), independent of the suspension. The static form fires it once per round in which a term moved;
the interpreter wakes it at every change of a level term. That is exact only when no level term can move twice in a
settle (flop outputs, boundary inputs); here they are `assign` chains from the AXI bridge's multiplexers
(`mux_axi_bvalid` and others), which have no such proof, so the unit stays dynamic. The same obstruction as NbaInComb case B.

## 5. SideEffectsInComb and the always_latch NbaInComb case (BlackParrot): measured, not implemented

`CARC_SCHED_DEBUG=1` now prints, for every combinational unit that is `SideEffectsInComb` or `NbaInComb`, how many inputs
it has and whether each has a comb writer (`SCHED-SIDEEFFECT`, `build.rs`). BlackParrot 1x1, final plan:

| units | inputs | comb-driven inputs | what they are |
|---|---|---|---|
| 10 `SideEffectsInComb` | 0 | none | `bsg_mem_1rw_sync_mask_write_byte`: `always_comb assert (data_width_p % 8 == 0) else $error(...)`, a condition of parameters only (the block runs once at time zero and never again) |
| 8 `SideEffectsInComb` | 5 | all | `bsg_circular_ptr`: `always_comb assert final (ptr_n < slots_p || ...) else $warning(...)`, `ptr_n` and `ptr_wrap` are comb nets of a flop and `add_i` |
| 2 `NbaInComb` (`always_latch`) | 2 | both | `core_lite posedge_latch/negedge_latch`: `if (clk) data_r <= data_i`, `clk` and `data_i` behind gates |

The exact forms of section 2 need every input to be a flop output or an input nothing in the design writes (no comb
writer, `Sched::glitch_free_clock(a, 0)`). That holds for the ten input-less units only. Their exact static form is a
single run at time zero of an immediate assertion on parameters, which never fails in the RTLMeter runs. For the other ten the count of runs depends on the order of the comb units in the interpreter's queue
(section 2), so they stay dynamic; they write nothing (`SideEffectsInComb`) or only a latch whose reader is dynamic
anyway, so they drag no other unit.

Not implemented, and why: (1) no design in the set has a unit with inputs that meets the premise, so the code would
have no real beneficiary and could be tested only on a hand-made fixture; (2) it is not a small change. A clocked
unit needs `Change` triggers the schedule would have to synthesise for a body that has no event control (the trigger
list is built from the body's `Wait`/sensitivity), the unit would have to leave the comb steps, `always_comb` and
`always_latch` need their time-zero run (`group` flags are judged on changes), and the print of a comb sink belongs to
the comb region right after the NBA commit, before the active-region threads of the same step, which a clocked round
that runs one sampling later cannot reproduce for prints; keeping the sink in a comb step would instead need the
context in the comb clusters (`stat.rs` comb part, v8-stateval's). The census lines stay, so a design that does meet
the premise shows up.

## 6. Census after v8-static1 and v8-static2

Same method as section 1 (`CARC_SCHED_WHY=1 CARC_NATIVE_LOG=1 CARCILATOR_NATIVE_CHECK=<file>`, final plan of the replan loop,
first reason of each dynamic unit). Base = v8-static1 (`5af2b47`), this lane = HEAD.

| design | dynamic / total | ReadsDynamic | FeedsDynamic | Incomplete (forced) | Suspends | Timed | Hybrid | LatchGlitch | NbaInComb | SideEffectsInComb | BlockingRace |
|---|---|---|---|---|---|---|---|---|---|---|---|
| EL2 base | 27 / 18793 | 12 | 6 | 4 | 3 | 1 | 1 | 0 | 0 | 0 | 0 |
| EL2 | 27 / 18793 | 12 | 5 | 6 | 2 | 1 | 1 | 0 | 0 | 0 | 0 |
| E902 base | 53 / 14810 | 0 | 8 | 35 | 5 | 2 | 0 | 3 | 0 | 0 | 0 |
| E902 | 52 / 14810 | 0 | 8 | 36 | 3 | 2 | 0 | 3 | 0 | 0 | 0 |
| E906 base | 36 / 35977 | 0 | 8 | 18 | 6 | 2 | 0 | 2 | 0 | 0 | 0 |
| E906 | 35 / 35977 | 0 | 8 | 19 | 4 | 2 | 0 | 2 | 0 | 0 | 0 |
| C906 base | 35 / 47714 | 0 | 8 | 20 | 5 | 2 | 0 | 0 | 0 | 0 | 0 |
| C906 | 34 / 47714 | 0 | 8 | 21 | 3 | 2 | 0 | 0 | 0 | 0 | 0 |
| E203 nodelay | 21 / 25099 | 0 | 0 | 1 | 1 | 4 | 0 | 15 | 0 | 0 | 0 |
| BlackParrot 1x1 | 3723 / 63425 | 3149 | 333 | 58 | 1 | 1 | 0 | 159 | 2 | 18 | 2 |

(`Incomplete (forced)` counts units the emitter sent back: in this lane's rows it includes the split units it refused,
EL2 unit 58 and the `retire_inst_in_period` unit of the XuanTie benches, see section 4. The EL2 `Incomplete` line of
the table in section 1 was 4 there; unit 59 is `Hybrid`, the dynamic `Timed` units are the clock generators.)
OpenTitan and Caliptra are unchanged from section 1 (no flattened plan / no schedule).

## 7. Free-running clock generators as kernel ticks (integrator's added item)

`always #d c = ~c;` (a body of two blocks: constants and `#d`, then straight-line reads/operations, one blocking write,
return; `d` an integer or a real constant such as `#16.5`) no longer runs as a thread. `Fast::clock_gen` emits `tkp<pid>()`
(the period in ticks, `(d * ticks per unit).round()` for a real) and `tk<pid>(w, k)` (the same statements the thread
ran in its second block: store, `k.notify` when watched, `k.dirty_in` when the static part reads it);
`Kernel::new_tick` registers them. Disable with `CARC_NO_TICK=1` (generation time) for an A/B run.

Exactness: the thread is created at spawn and woken into the active region at time zero; there it runs `#d`, which queues a
timed entry `(now + d, seq)`; when that entry is released the thread is queued in the active region (`push_run`) and, once run,
toggles and queues the next `#d` before anything else of this activation. The tick is queued in the active region at the same
spawn position, its first run only queues the timer, each timed entry is released into the active region at the same
point of `eval_timed`/`run`, and its run is "static_comb if dirty, toggle, queue the next entry" (no `$finish` re-arm after
`k.finishing()`, as the thread's completion). The sequence numbers of the timed queue are consumed in the same order, so
ties with other delays of the same time break as before. What disappears is the frame, the `blk` dispatch, the
`queued`/epoch bookkeeping and the thread-function call. No condition on other writers of `c` is needed: the writes are the
thread's own statements at the same instants (an `initial` that also writes `c` is another thread, ordered as before).

Test: `free_running_clock_generators_are_kernel_ticks` (integer and real delays, three generators, coinciding edges).
Measured (same crate settings, stdout identical; instructions are load independent):

| | before | after |
|---|---|---|
| perf192 micro (192 flops, `always #5 clk`) | 12.11 G | 9.97 G (-17.7 %) |
| E902 memcpy | 1.522 G (1.475 G with section 4) | 1.443 G |
| E902 hello | 0.4173 G (0.4069 G) | 0.3996 G |

## 7. Event machinery for clocked testbenches (v8-evt)

E902 cmark x1, instructions (same binary, switch-free A/B by generated-crate rebuild; stdout identical):

| step | instructions | where |
|---|---|---|
| base (integ/v23 + v8-ot) | 26.04 G | |
| persistent waiter for a body that suspends only on `#d` | 25.25 G | `hier.rs delay_only`, `design.rs` |
| split unit whose continuation always ends the run may overlap its own prefix's writes | 24.68 G | `stat.rs continuation_always_finishes` (`CARC_NO_FIN_SPLIT=1` restores the old refusal) |
| clock-generator toggles beside the timed heap | 24.60 G | `kernel.rs tick_min/pop_timed` |

* Persistent waiter: a `#d` leaves the thread queued (`Kernel::delay` sets `queued`, `wake` ignores a queued thread), so
  an edge that arrives while the body sleeps only updates the term's remembered value, which is what the
  subscription made at completion read. `@(..)`, `wait`, `join` re-subscribe (epoch bump), so they keep the old path.
* Overlap rule: the event-driven NBA of a continuation lands after a later static commit only if the unit runs again
  or another static unit writes the variable after the continuation. The unit is `busy` until the continuation
  completes, `static_eval` starts no round once the run is finishing, and the writers are checked to be only the
  unit itself. RTLMeter `retire_inst_in_period` (E902/E906/C906 tb.v) is now static.
* Not done: the TAP/JTAG state machines (`tap2_sm`, `cr_had_jtag2`: 12 threads x 160 k activations each) fail with
  "four-state value in the static path" (they are `reg`s without reset, X until `trst_b`); the static path takes
  two-state values only. That is lane v8-4state's (two-plane static values). Sync_out already notifies only variables with
  a live waiter (`k.watched`), and a tick with no waiter on its clock runs no notify.

## 8. Four-state values on the static path (v8-q4static)

A four-state variable of 1..=64 bits is a native two-plane field when only static units touch it
(`stat.rs quad_native_set`, `fast.rs nat_width/quad_w`): one integer of twice the width, the value plane
in the low half and the unknown plane above it (`(v,u)` per bit as `carcilator_rt::native::quad::Q`: 0 is
(0,0), 1 is (1,0), X is (0,1), Z is (1,1)). Because it is one field, the generic machinery of `stat.rs`
(dirty marks, output compares, shadows and commit, `lp`/`tp` previous-value fields, aliases, the settle
loops) needs no second plane: a change of either plane is a change, which is the LRM rule for a value
change. The field starts as X when `Design::x_initial` says four-state variables start as X (LRM 6.8),
else 0, as the `BitVec` cell would (`ty::storage`).

* Units that read or write such a field are emitted by the typed emitter in its `Q` mode (`fast/quad.rs`,
  the mode of the thread emitter, now also for single-block unit bodies: `let vN: Q`): a read is
  `Q::new(w, f, f >> w)`, a whole-variable store is `(q.v | q.u << w)`, blocking or non-blocking (into the
  shadow `n<var>`). The two-state emitter refuses them ("four-state value in the static path") and the unit
  is emitted again in `Q` mode, so units without four-state values keep their code.
* Level terms (`always @(a or tms)`) sample the whole packed field.
* Refused (the variable then leaves the native fields and the plan is made again, its users run
  event-driven as before): any reference by event-driven code (processes, initialisers, DPI exports,
  `Conn` units that stay dynamic), declaration initialisers, `public`/`forceable`/`proc_tri` variables,
  nets or ports with more than one writer unit (the kernel resolves drivers), partial or concatenation
  stores, edge triggers (`0 -> X` and `X -> 1` are edges; the sampler is two-state), parts of a variable
  as a level term, four-state locals, direct/sunk non-blocking targets, four-state arguments of calls and
  system tasks. Only designs flattened into one instance take them (as the wide natives), and not with
  waves, VPI, a C++/Rust testbench model (`design.rs emit`). `CARC_NO_Q4STATIC=1` (generation time) turns
  the feature off for same-binary A/B runs; `CARC_NATIVE_LOG=1` prints the native two-plane variables.

Test: `four_state_nets_read_by_static_units_are_native_two_plane_fields` (`tests/sv/quad_static.sv`: Z pad,
partly-Z bus, continuous-assign copies, level and clocked readers with `if`/`case`/`casez`/`===`/`?:`/
reductions/dynamic selects; native equals the interpreter and 14 of 16 units are static, 2 without).

E902 cmark x1, same binary, `CARC_NO_Q4STATIC=1` versus default, interleaved x3, stdout identical to
Verilator's (cmark, hello, memcpy full runs):

| | off | on |
|---|---|---|
| instructions | 24.588 G | 21.690 G (-11.8 %) |
| cycles (machine loaded) | 10.46 / 10.87 / 10.74 G | 8.81 / 8.70 / 8.84 G |
| dynamic units (final plan) | 51 | 34 (8 before the GPIO cascade) |
| threads / thread activations | 56 / 3.10 M | 39 / 1.34 M |
| kernel notifies | 1.38 M | 40 |

The 12 `tap2_sm`/`cr_had_jtag2` threads and their `tms`/`tdi` copy chain (`tb.jtg_tms` is an undriven net
carrying Z) are static. What remains dynamic on E902/C906 is the GPIO pad (`b_pad_gpio_porta`, an `inout`
resolved by the kernel from several drivers, and the units reading it): a multi-driver net in the static
path is not done. EL2 and C906 dhry/memcpy: instructions unchanged (4.531 G vs 4.531 G; 3.717 G vs 3.715 G)
because neither has a TAP-like reader of a four-state net.

Item 2 of the brief (drop the unknown plane where a variable is provably never X/Z): not done, with the
reason measured here. The planes of the E902 variables are sources of Z (an undriven net), so the proof
fails exactly where the planes matter; `xfree` already covers designs with no X source at all.

## 5. Delayed non-blocking writes in static clocked units (lane v8-slow)

RTLMeter HummingbirdV2-E203 `default` writes every flop `q <= #1 d` (`RTLMETER_FF_DELAY`). The schedule marked each such
unit `Suspends` (a delayed NBA is "timing"), so 521 of 22 000 units ran as event-driven threads: 25 M activations per
40 Dhrystone iterations, 61 G instructions where Verilator needs 15 G. Measured on integ/v38, dhry: 170 s against
Verilator's 74 s (cmark 143 s against 60 s).

**Form.** A clocked unit (top Definition, flattened design) whose delayed `q <= #d v` writes only a native scalar
(two-state, at most 128 bits, constant bit offset) is emitted statically. The unit evaluates `v` and `d` where the statement
is, and pushes `(site, ticks, value)` on `s.dq` (`fast.rs emit_delayed_nba`). At the end of the round, after the commit,
`static_eval` hands the queue to the kernel (`Kernel::nba_dly`): one timed entry per distinct delay, holding the writes
in issue order. In the NBA region of `now + ticks` the entry calls `dly_dispatch(site, ..)` which runs the site's function
(`stat.rs`, `dly_<n>`): store the bits, and when the value changed tell the waiters (`k.notify_u`) and the static part
(`k.dirty_in`, when static code reads the variable). It is exactly what an event-driven `q <= #d v` does, minus the thread.

**Why it equals the interpreter.**
1. *Sampling.* The right-hand side and the delay are evaluated when the statement runs, as in LRM 10.4.2; the static unit
   runs in the same instant of the same step as the thread would (after the active region has drained, in unit order).
2. *Landing.* A delayed NBA is an NBA event of the time step `now + d`; the kernel's `nba_after` is the same call the
   thread made (`body.rs`), so the entry takes the same place in the timed queue. A batch lands its writes in issue order;
   writes of one round with different delays are separate entries, in first-seen order.
3. *Same-step order against undelayed NBAs of the same variable.* The commit pass of a static unit lands before the
   kernel's NBA queue, which would invert "older delayed landing, then newer reset NBA" when a landing coincides with an
   async reset (`q <= #1 d` queued at `t`, `rst_n` falls at `t+1`: the reset must win). Therefore every non-blocking write
   of such a variable inside the unit (the reset branch included) goes through the same queue, with delay 0
   (`nba_after(0)` is a plain kernel NBA, in creation order). A variable has no static write at all then: no shadow, no
   commit, no `written` entry; the planner counts the landing as a stimulus-like dynamic writer (`dyn_writes`, not
   `dyn_writes_excl`), so the variable is notified, not rejected.
4. *Other writers.* A second static unit that writes the variable (any kind) is sent back to the event kernel (replan);
   a blocking write of the variable in the same unit, a dynamic part select, a wider-than-128-bit target, a
   write in a called function or to a child instance's variable keep the unit event-driven as before. A whole narrow
   (<= 64 bit) two-plane (four-state) variable is queued with both planes (`dq` entries `(site, ticks, value, unknown)`; the
   landing stores the packed field, `qsplit` rewrites it to the planes) since v9-e203d: every flop of an X-live cone
   (HummingbirdV2-E203 `default`). `CARC_NO_DLY_QUAD=1` (generation time) keeps them event-driven.
5. *Skipping.* A unit whose inputs did not change may be skipped by the dirty dispatch. For a delayed flop that is
   unobservable: the last run's request has landed (one period later) and q already holds the value a re-run would queue;
   a reset changes `rst_n`, which dirties the unit (fixture: `h`, a load-enabled delayed flop held for several edges).

`CARC_NO_DLY_STATIC=1` (generation time; also in `carc-schedule`) restores the old rule for an A/B run.

Tests (`carc-codegen-native/tests/delay_nba.rs`, fixture `tests/sv/delayed_nba_flops.sv`): flops with async reset and load
enable, no reset, 1 bit, a part select, delays of 1, 2 and 5 against a period of 4 (pending updates overlap), a reset that
coincides with a landing, a delayed counter that reads itself, a variable with a second (undelayed) writer, a 130-bit flop
(stays event-driven); native equals the interpreter, and at most 6 units are dynamic (12 with the switch). Verilator
differs from the interpreter on the reset-coincidence window of that fixture (it was so before this change too).

### 5.1 `always #d clk <= !clk;`

Servant's testbench generates its clock with a non-blocking toggle. `clock_gen` (`fast.rs`) only took blocking writes, so
the generator was an event-driven thread: 2 activations per static evaluation, and the kernel (settle, run_thread, the NBA
deque, the timed heap) took about a quarter of the run. A non-blocking toggle is now a kernel tick too: `tk<n>` runs at the
tick instant, where the thread would run, and queues the toggle with `k.nba_t` for the NBA region of that step.
`CARC_NO_NBA_TICK=1` keeps the thread. Test: `nba_clock_generator_is_a_kernel_tick` (fixture `nba_clkgen.sv`, two
generators ticking at the same instants; red with the switch: no `k.new_tick`).

### 5.2 Measured (RTLMeter, `NATIVE_ONLY=1`, CPUs 18-23, stdout identical, ratio = ours / Verilator CPU s)

Machine shared with other lanes: Verilator's own time moves by up to 20 % between runs (EH1 default dhry 76.5 s and 61.1 s), so
only the back-to-back ratio of one run means anything; ratios within 0.15 of each other are noise.

| config, test | before: ours / Verilator = ratio | after: ours / Verilator = ratio |
|---|---|---|
| E203 default, dhry | 170.3 / 73.7 = 2.31 | 3.42 / 62.0 = 0.055 |
| E203 default, cmark | 142.8 / 59.8 = 2.39 (docs/bench) | 3.05 / 59.1 = 0.052 |
| Servant serv, dhry | 48.6 / 46.6 = 1.04 | 39.7 / 43.6 = 0.91 |
| Servant serv, cmark | 43.5 / 39.4 = 1.10 (docs/bench) | 35.6 / 39.6 = 0.90 |
| Servant qerv, dhry | 47.4 / 42.0 = 1.13 (docs/bench) | 39.9 / 42.5 = 0.94 |
| Servant qerv, cmark | 46.9 / 41.7 = 1.12 (docs/bench) | 39.6 / 41.6 = 0.95 |

E203 default `+iterations=40`: 61.3 G instructions, 8.6 s before; 1.83 G instructions, 0.19 s after (Verilator: 15.0 G, 3.3 s;
Verilator turns every delayed NBA into a coroutine).

### 5.3 Configs still slower than Verilator: what was measured (no change made)

Back-to-back with Verilator, same run (dhry): EL2 asic 76.3 / 44.6 = 1.71, EH1 asic 89.1 / 55.4 = 1.61, EH1 hiperf 75.6 / 60.9 = 1.24,
E203 nodelay 56.6 / 48.0 = 1.18, EH1 default 84.1 / 76.5 = 1.10 (1.22 in a later run), EH2 default 38.5 / 36.5 = 1.05.

* **asic is not a different kind of work.** The only difference to `default` is `RV_FPGA_OPTIMIZE` off: every `rvclkhdr` is the
  real latch + AND (`always @(CK, en) if (!CK) en_ff = en; Q = CK & en_ff`), 1 777 (EL2) / 872 (EH1) gated clocks, each a
  trigger and a clocked group. EH1 instructions per simulated cycle: asic/default 1.53 (Verilator 1.46), so the gating costs
  both simulators about the same; what is ours alone is a 35-41 % higher instruction count per cycle in every VeeR config
  (EH1 default 79 k vs 59 k, asic 120 k vs 85 k, hiperf +30 %) and, for EL2/EH1 asic, a lower IPC (EL2 asic 1.39 vs 2.45: L1i
  misses 3.5x, L1d misses 5.7x, branch misses 3.6x; EH1 asic L1d misses 8x). EH2 (fixed cost spread over 3x the logic) is
  faster than Verilator in all its configs.
* Per static evaluation (EH1 asic, `CARC_PROF_GEN=1`): 1 round, 2 `run_dirty` passes, 3 874 comb steps, 163 clocked units, 0.23
  groups fired: no wasted rounds and no dynamic units; the cost is the straight-line sampling of 872-1 777 triggers
  (`static_eval` = 14 % of instructions on EH1, 22 % on EL2, spread evenly over its 55-122 KB, so L1i misses) and 400-480
  `dc<N>` cluster functions (61 % of EH1 asic instructions). Marks-driven trigger sampling (`CARC_TG`, section 52.3 of
  `perf-dynamic.md`) does not help: every gated clock follows the clock and is marked in every round.
* The hottest L1i-missing `dc` functions in EL2 asic are the ECC encoders/decoders (`rvecc_*`: chains of 90-410 single-bit
  selects xor-ed, 30 k instructions in one function). Folding `x[a]^x[b]^..` into a masked parity would shrink them ~10x; the
  L1i share is 20 % of the misses, the instruction share below 1 % each: not done.
* E203 nodelay, EH1 default, EH2 default: same shape (instructions +13 % / +35 %, IPC equal; EH2 not profiled), no dynamic unit left
  worth a rule (5 / 1 / 1 dynamic units, clock generators or `$finish` monitors).
