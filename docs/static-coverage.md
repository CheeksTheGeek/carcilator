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
2. **Re-arm baseline (LRM 9.4.2: an edge needs the previous value as seen by the armed wait).** The interpreter arms
   the wait when the body completes, taking the value of `ev` at that instant as the previous value. The static
   trigger compares against the previous round's sample. The two differ only if `ev` changes between the last sample and
   the completion in the same time step (a clock generator that ran before the continuation). The continuation therefore
   records the current value of each term (`s.rb<N>_<k>`) and raises `s.rf<N>`; the first dispatch afterwards fires the
   unit only if some term has an edge from the recorded value to the sampled one, and clears `rf`.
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
6. **Shadow commit.** A skipped (busy) unit must not commit its NBA shadow: `n` is stale and would overwrite a value
   written since. The dispatch clears the unit's `rn` bit when it skips.
7. **Prefix effects.** The prefix is the same CFG the interpreter runs up to the suspension; its blocking/NBA writes, system
   tasks and `$finish` behave as in any static clocked unit (section 2, NbaInComb case A).
