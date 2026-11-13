# v9-svast: concurrent assertions as static clocked units (bench trick #2)

Lane `v9-svast` (2026-11-12), base 3545e8c0 (= integ/v81 candidate + v9-bench). Goal (user): the default single build (LRM four-state)
beats Verilator two-state on every design; `docs/spikes/v9-bench.md` section 5 item 2 found that at the LRM default every concurrent
assertion is a `Timed` event-kernel unit (HummingbirdV2-E203: 481 of them, `--two-state` 8.02e12 instructions = 15.7x Verilator) while
`--legacy-assertions` gets 1.13x. All numbers below are `instructions:u` (count based; the host was loaded, cycles are not used).

## 1. Why the LRM lowering is event driven

`crates/carc-elab/src/defs.rs` (`lower_proc`, the hoisted-assertion loop) and `sampled.rs` (`finish_samples`) emit three kinds of process
for assertions at the LRM default (`lrm_assertions`):

| process | kind | classified by `carc-analyze/units.rs:233` | cost |
|---|---|---|---|
| the assertion (attempt advance + action blocks) | `ProcKind::Reactive`, `Sensitivity::Explicit(clock)` | `UnitClass::Timed` (outside the static schedule) | one kernel waiter woken at every clock edge, 390 instructions per attempt four-state |
| `$sampled` shadow refresh (16.5.1: the Preponed value) | `ProcKind::Preponed`, one per instance holding every sampled variable | `UnitClass::Timed` | run by the kernel at the start of **every time step**, plus the dirty-scan/`sync_out` hand-off to the static units that read the shadow (150 instructions per refreshed variable) |
| `$past`/`$rose`/`$fell`/`$stable`/`$changed` chains | `ProcKind::Reactive` (their NBA must land after the assertion read the chain) | `Timed` | as the assertion |

The census of the probe `v9b_sva_xcheck.sv` (400 X checkers) at the LRM default is `{"Suspends": 1, "Timed": 801}`: 400 Reactive + 400
Preponed + the clock generator. `--legacy-assertions` makes the assertion `ProcKind::Always` (a static clocked unit) but **keeps the
shadows**: `{"Timed": 401}`, 24.95 G instructions (four-state), only 20% below the LRM default's 31.45 G. The 0.26 G the v9-bench note
quotes for `--two-state --legacy-assertions` is something else: an `assert property (@(posedge clk) (^d) !== 1'bx)` whose operand is
two-state is folded away (`never_x_check`), no shadow is made, and the empty clocked process is removed as dead code. At the LRM default
the same folded assertion still produced an *empty Reactive process* (kind decided before the body was built), woken at every edge:
that, not any real assertion work, is the whole `--two-state` E203 gap (61.55 G in the probe, 8.02e12 in E203).

### What `--legacy-assertions` (`lrm_assertions == false`) drops, and what the static lowering keeps

| LRM rule | LRM lowering (before) | `--legacy-assertions` | static lowering (this lane) |
|---|---|---|---|
| 16.5.1 sampled values are Preponed values | shadow variable per sampled variable, refreshed by a Preponed process every time step | the same shadows | the clocked unit reads the variable itself at the clock edge (the static schedule runs it before the NBA commit of that edge: the pre-edge value). Exception (kept on the shadow lowering): a variable that a procedural block of the definition writes with a blocking assignment (the race 16.5.1 exists for; `ch16 preponed` probe), `.triggered`/`.matched`, `$global_clock`, `$future_*`, `_gclk`, a sampled-value function with its own clocking event, `iff`-guarded clocking events |
| 4.4.2.5, 16.14.1 action blocks run in the Reactive region with current values | assertion process is Reactive | process is Active (`ProcKind::Always`): actions run at the edge, before the NBA commit, with pre-edge values | the clocked unit stores what failed (non-blocking) and bumps a counter; a Reactive process woken by the counter runs the fail action block with the Reactive-region (post-NBA) values |
| 16.14.1 every attempt evaluated and reported on its own | per-attempt counts (`count_req`, `bad_n`, `bad_mult`, `attempt_bads`, `scale_mult`) | attempts that end at one tick are merged | the same engine, unchanged: the counts are stored and the reporting process repeats the action per attempt (`report_failures`) |
| 16.12.3 `not p`, a vacuous success of `p` is a success | `vac = None` | vacuous kept | unchanged (engine) |
| 16.9.2.1 `empty ##0 s`, `s ##0 empty` do not match | `zero_empty_matches = false` | `true` (older rule) | unchanged (engine) |
| 16.12.14 asynchronous `accept_on`/`reject_on` leave a pending failure | `afail` state | none | unchanged (engine; the async-abort process is separate) |
| 16.14.6 clockless procedural assertions start at the next tick | hoisted process | not hoisted | unchanged (not a module-level assertion: keeps the Reactive process) |
| 16.13 multiclock hand-off counts attempts | popcount hand-off | single attempt | unchanged (multiclock keeps the Reactive process) |
| 16.14.3 `cover property` counts each attempt | `matched_vec` | once per tick | unchanged (covers keep the Reactive process) |
| 16.12 `disable iff` uses current values | evaluated at the Reactive evaluation, i.e. after the NBA commit of the edge | evaluated at the edge | **unchanged: assertions with `disable iff` keep the Reactive process** (see section 4: a pre-NBA read differs exactly on the reset assert/release edges) |

## 2. The lowering

`concurrent_assert` (`crates/carc-elab/src/assertion.rs`) decides per assertion (`static_sva_ok`, `CARC_NO_SVA_STATIC=1` forces the old
lowering) and, when the assertion is static, emits two processes from one statement:

* **P1, `ProcKind::Always`, `Sensitivity::Explicit(clock)`**: the unchanged attempt engine (`Eng`), with sampled reads going to the variable
  (`Lower::live_sampled`), so the static scheduler sees an ordinary clocked unit that reads and writes only its own state. At the end,
  `reject` (some attempt fails at this tick) guards `sva_handoff`: the failing attempts' values (`bads`, `fail_vec`, `bad_n`, `bad_mult`, `replay`) go to
  hand-off variables by non-blocking assignment, and `wake <= wake + 1`. In the common clean tick nothing is written.
* **P2, `ProcKind::Reactive`, `Sensitivity::Explicit(change of wake)`**: built by lowering the same statement again in phase-2 mode
  (`Cx::sva_phase2`), so the named-block scope (`%m`, the assertion label) is the original's. It reads the hand-off variables (committed by
  the NBA region of the same time step), the assertion-control state (`$assertoff` etc., read in the Reactive region as before) and runs the fail
  action once per failing attempt with `report_failures`, the function the inline lowering now shares. The deferred-assertion process
  (`lower_deferred_report`) is the precedent for a Reactive process woken by a counter.
* The chains of `$past`/`$rose`/... requested by a static assertion are static clocked units too (`PastReq::live`): they read their source
  at the edge and advance by NBA, so P1 reads the previous value.
* An assertion that built nothing (`restrict`, an X check on two-state storage, `never_x_check`) is `ProcKind::Always`: an empty clocked
  process, dropped by the dead-logic pass, instead of an empty Reactive process.

Static shape (all must hold): module-level assert/assume (`lower_proc`, not hoisted, not in a checker or class), single clock, no
`disable iff` (explicit or default), no pass action, not `cover`, no variable written by a blocking assignment of the definition, none of
the exclusions of section 1. Everything else keeps the Reactive lowering, so the output is unchanged by construction.

## 3. Measurements (instructions:u, taskset 24-27, SMT-sibling host: counts only)

Probe `crates/carc-codegen-native/tests/sv/v9b_sva_xcheck.sv` (400 X checkers, 200 k clocks):

| build | before | after |
|---|---|---|
| LRM default (four-state) | 31.45 G | 1.653 G (19x) |
| `--legacy-assertions` four-state | 24.95 G | (not changed) |
| `--two-state` | 61.56 G | 0.261 G (= `--two-state --legacy-assertions`) |
| `--two-state --legacy-assertions` | 0.261 G | 0.261 G |

Benches (harness builds, LRM default four-state, no flag; `perf stat -e instructions:u`, ours and the reference Verilator `Vsim` of
`/mnt/bulk/carc-bench/rtlmeter/work` run in the same directory):

| bench / test | before (v9-bench) | after | Verilator | after / Verilator |
|---|---|---|---|---|
| HummingbirdV2-E203 nodelay `cmark` | did not finish (killed by the 30x bound at 2.28e12; two-state 8.02e12) | **7.864e11**, stdout identical to Verilator | 5.101e11 | **1.54x** |
| VeeR-EL2 default `dhry` (TRST-fixed testbench `v8-xlive/work2`) | 4.97796e11 | 4.97795e11 (identical: EL2's census is 4 dynamic units before and after, nothing static to gain, nothing lost) | 4.98057e11 | 1.00x, stdout identical |
| HammerBlade 2x1 `amoadd` | 7.4746e11 (v9-bench build) | 7.3741e11 (the design has no concurrent assertion; census `Timed: 25` unchanged, the 1.3% is the other commits of the base) | 4.098e11 (v9-bench) | 1.80x |
| Caliptra default `hmac` | did not finish (killed by the bound) | 4.324e12 (finishes in 942 s cpu against 96 s; stdout differs from Verilator at the known `$urandom` line, as in both modes before) | 2.769e11 | 15.6x (not assertion bound, see below) |

E203 census after: `483 of 25372 dynamic` (before: 481 `Timed` assertion units plus the clock generators and the two `Suspends`): the 481 X checkers are
481 static clocked units each with one dormant Reactive reporting process; the profile has no `Kernel::run`/`check_waiter` left among the top
symbols (kernel 5% of instructions against 85% in the two-state profile of v9-bench section 1.2). What remains of E203's 1.54x is the four-state
cluster code (body, `crun`, `static_eval`), v9-bench tricks 3-5.

Caliptra's census is `Timed: 549, Forces: 2425, LatchGlitch: 744` before and after: its dynamic units are not assertions (the 13 files that
hold `assert property` contribute static units now), so the change is not what limits it.

Regress (the brief's filter `t_(prop|assert|sequence|cover_seq|cover_prop|past|iff|clk_gate|sva)`, 211 tests, once, after the last elaboration
change but one): native 123 pass (the baseline TSV's 123), no pass->fail, 8 baseline non-passes pass; interp 121 against 122: the single
difference `t_assert_seq_event_overflow` passes when run alone with the base and the new binary (a timeout under the 3-job load). All ch16 probes
(`tests/lrm/ch16`, 145 probes, 902 verdict lines, both engines): identical rule verdicts for the base binary, the new default and
`CARC_NO_SVA_STATIC=1`.

## 4. Why `disable iff` is not in this change (analysis, for the next lane)

Today `dis` is read in the Reactive process, after the NBA commit of the clock edge (16.12: current values). A clocked unit sees the
pre-edge value. The two differ exactly where it matters: a reset released by an NBA at edge k (`dis` 1 before, 0 after) starts attempts at tick
k at the LRM default, but a static unit would skip them; a reset asserted at edge k drops a failure the static unit would report. An exact
static form exists: run the engine unconditionally on the pre-edge values (the state is zero whenever `dis` held, because the attempts were
dropped), commit the state non-blocking, and let the Reactive process re-evaluate `dis` and clear the state/suppress the report when it
differs; it has to wake only when `dis_pre` held and the candidate state is non-zero, or a failure was found. The existing `dis_clears`
comb process writes the state variables the unit writes blockingly, which the static scheduler's check C (blocking race) turns into two
dynamic units, so the clear must move into the Reactive process. Not done here: the 481 E203 X checkers have no `disable iff`; its few other
assertions (the mul/div and flush checks) have one and keep the Reactive lowering.

## 5. What is left

* `disable iff` (section 4), pass actions, `cover`, multiclock, clockless procedural assertions, `.triggered`/`.matched`: still Reactive. A pass
  action wakes the reporting process at every passing tick, so it would gain nothing without a quieter hand-off.
* A variable written with a blocking assignment by a procedural block of the *definition* (or computed from one by a continuous assignment
  or `always_comb` of it) keeps the shadow; a blocking write from another definition that reaches the assertion through a port is not seen
  at elaboration time. There the static unit reads what the static schedule has at the edge (check C of the scheduler makes a clocked
  unit that races a blocking write dynamic, so the event order decides, as it does with `--legacy-assertions` and in Verilator).
* The order of the reports of *different* assertions in one time step: the reporting processes are woken by the NBA commit of their
  counters, so they run in the order the kernel wakes them (the interpreter's order, now also native's: `svastatic.rs` compares both). The
  event-kernel lowering's native order was different from the interpreter's (older tests normalise it away); the LRM leaves it open (4.4).

