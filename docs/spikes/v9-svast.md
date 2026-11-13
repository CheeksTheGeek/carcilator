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

HummingbirdV2-E203 `nodelay` `cmark` at the LRM default (stdout identical to Verilator; before: killed by the 30x bound, truncated at 2.28e12):
see section 5.

## 4. Why `disable iff` is not in this change (analysis, for the next lane)

Today `dis` is read in the Reactive process, after the NBA commit of the clock edge (16.12: current values). A clocked unit sees the
pre-edge value. The two differ exactly where it matters: a reset released by an NBA at edge k (`dis` 1 before, 0 after) starts attempts at tick
k at the LRM default, but a static unit would skip them; a reset asserted at edge k drops a failure the static unit would report. An exact
static form exists: run the engine unconditionally on the pre-edge values (the state is zero whenever `dis` held, because the attempts were
dropped), commit the state non-blocking, and let the Reactive process re-evaluate `dis` and clear the state/suppress the report when it
differs; it has to wake only when `dis_pre` held and the candidate state is non-zero, or a failure was found. The existing `dis_clears`
comb process writes the state variables the unit writes blockingly, which the static scheduler's check C (blocking race) turns into two
dynamic units, so the clear must move into the Reactive process. Not done here: every E203 X checker and almost every assertion of the
other benches has no `disable iff` (E203: 481 of 485).

## 5. Results

(filled in below from the measured runs)
