# v9-svast3: the static-assertion soundness rule without its approximations; `disable iff`

Base: `docs/spikes/v9-svast2.md` (lane v9-svast2, 5950b916). Rule of the project: exact or refuse (the instance keeps the
Preponed-shadow lowering), never silently wrong. v9-svast2 stated three approximations in `carc-analyze/src/svastatic.rs`; each
is now exact or refuses, with a reducer that is red on the old approximation. Also: the old lowering's latch-gated-clock bug,
and `disable iff` under the static lowering.

## 1. The rule now (`svastatic.rs`, `svaeval.rs`)

A static time step is a sequence of *rounds* (`carc_schedule::Schedule`): round 0 is what runs before the loop (delays,
`initial`); in round r the triggers are computed, the clocked groups that fired read the values left by round r - 1, their
non-blocking writes commit, the combinational logic settles. A group that fires in round r reads, of a cell written by a group of
round w, the new value iff w < r. Per cell the fixpoint computes

* **hi**, the latest round after which it may change (the old "rank", the longest derivation path);
* **lo**, the earliest round after which it may change (`INF`: never in the loop); a blocking write of an edge unit is round 0
  (when the scheduler leaves the unit event driven it runs as soon as its clock changes, which the analysis cannot tell);
* **domain**, the set of event signatures (cells + edges of the clocked units) that change it;
* **unstable** as before.

A family unit that fires in rounds up to g = 1 + max hi of its clock cells reads a data cell soundly iff `lo >= g`, or the cell
is in the domain of the unit's own event and every clock cell of that event changes at most twice in a step (`hi - lo <= 1`: no
second edge in the step), or the cell never changes. A port copy or `assign a = b` makes two cells one signal for events
(`copy_classes`).

### Approximation 1: "rank is the longest derivation path, equal estimates fire in the same round"

The longest path is an upper bound for a clock (when does it fire at the latest) and the wrong bound for data (when does it change
at the earliest): `d = xq ^ yq` with `xq` a flop of `clk` and `yq` three rounds deep had rank 3 and passed a checker on a round-2
clock although it changes after round 1. Data now uses `lo`; the E203 muxed clock that shares an event with the flops it clocks
stays static by the domain rule, not by the old accident. A clock that changes in three rounds can fire its event twice in a
step: the domain rule is off for it.

| reducer | what it proves |
|---|---|
| `the_earliest_change_not_the_longest_path_decides_the_data` | `25 A d=2` (live read at round 2 reports nothing); red with `CARC_SVA_UNSAFE_OLD_RANK` |
| `a_clock_that_changes_three_times_in_a_step_samples_the_start_of_step_value_at_every_edge` | `x = clk ^ div ^ div2` rises twice at 5; the live read at the second tick sees the flop of the first (`5 B d=2`); red with the same switch |
| `a_muxed_clock_checker_reading_its_own_domain_stays_static` | the exact proof that keeps real RTL static |

### Approximation 2: "a clock edge at time 0 may sample settled values"

16.5.1 / 4.4: the sampled value at time 0 is the Preponed value, the initial value of the variable. The rule (module `time0_facts`)
models the first step as: initial values; what event-driven code writes before it first suspends; the combinational settle
(`val0`, by the abstract four-state evaluator `svaeval.rs`: every LRM operation on the known bits, `Any` for a value the analysis
does not know); then the flops and processes that fire at time 0 change what they write after the settle (`late`) and the logic
downstream settles again. A family whose clock cell may rise / fall (per edge: `0 -> 1`, `x -> 1` ... `directions`) in that
step reads exactly the initial values: a data cell must have `val0 == initial` (the net `y = q + 1` over a declared `q = 5` does
not, the same net over an undeclared `q` computes x from x). Otherwise the assertion keeps the shadows.

The native shadow lowering was wrong at time 0 too (the generated `start` ran the first static settle before the Preponed
region; `carc-interp` runs it first): `hier.rs` now runs `run_preponed` before `static_settle` (the Preponed processes register in
`p0`, before it).

| reducer | what it proves |
|---|---|
| `a_clock_edge_at_time_zero_samples_the_initial_values` | `clk` x -> 1 at 0 and rises at 10; `y !== 6` holds at 0 (initial x), fails at 10: `10 T d=6`; the old rule also reports `0 T d=6` (`CARC_SVA_UNSAFE_OLD_T0`) |
| `a_clock_edge_at_time_zero_over_x_data_stays_static` | the same shape with `q` undeclared: x from x equals the initial value, stays static |

### Approximation 3: "a latch open while the clock is high is not modelled"

A latch followed its control cells only. Now it does when it is *proven*: one one-bit control, open at a level (found by running
the body with `c = 0` / `c = 1` in `svaeval`), and every reader of its output is a combinational unit whose results are known
values when `c` is at the open level whatever the output is (`clk & enb` is 0 while `clk` is 0). Then a change of the data while
the latch is open reaches nothing, and the output changes only when `c` does. A latch that is open while the clock is high feeds
`enb & clk` a value while `c` is 1: not proven, it follows its data as any logic does, the gated clock rises late, the family is
refused. (E203: the clock-gate latches of the `gfcm` glitch-free mux pass, 14 + 12 other latches of the design are not clock gates and
are left as logic.)

| reducer | what it proves |
|---|---|
| `a_latch_open_while_the_clock_is_high_makes_a_glitching_gate` | gate `enb & clk`, latch open while `clk` is high: the gated clock rises in round 2; `45 H d=5` (golden: Preponed `q` = 4); red with `CARC_SVA_UNSAFE_OLD_LATCH` |
| `latch_clock_gate_keeps_the_assertion_static` | the E203 ICG stays static, native equals the interpreter in both lowerings now |

## 2. The latch bug of the old lowering (`CARC_NO_SVA_STATIC=1`)

The native event-kernel lowering reported nothing for an assertion on a gated clock where the interpreter reported `75 G d=8`.
Cause: the Reactive assertion process wakes on its explicit event (`Sensitivity::Explicit(posedge gclk)`), which is not a wait of its
body, so the footprint did not list `gclk` as read and dead-logic elimination (`carc-schedule/src/dead.rs`) removed the
combinational step that drives it (any comb-derived clock: `assign gclk = clk & en` without a latch fails the same way). v8-calhang
fixed the same hole for waits in bodies; `analyze_proc` now adds the explicit event cells of Preponed/Observed/Reactive/Postponed
processes to the reads (`units.rs`; not to `reads_data`, so no rule changes). Reducer
`old_lowering_on_a_latch_gated_clock_native_equals_interpreter`.

## 3. `disable iff` (16.12, 16.15) under the static lowering

The condition reads current values: the old lowering looked at it in the Reactive region of the tick (after the NBA region of the
edge) and a comb process cleared the attempts whenever it rose. A clocked unit sees the pre-edge value, which differs exactly on the
edges that assert or release it. v9-svast2 listed an epoch counter (misses "attempts started while the condition held, then it falls
before the next tick") and a split engine. The split that works:

* the clocked unit (P1) runs the engine without the condition (still with `$assertkill`), exactly as for an assertion without it;
  when attempts are live after the tick (`any state != 0`) it also wakes the reporting process, in addition to the existing wake for
  a failure/pass; the hand-off values are stored at every wake (they were stored only on a failure, so a wake without a report
  would have reported the previous tick again);
* the reporting process (P2, Reactive) reads the current condition (a hidden variable `__Vsvadis<n>` that a combinational process
  keeps equal to it): if it holds, the attempt state is cleared (blocking, after the NBA region) and nothing is reported; otherwise
  a *fresh* wake (`wake != seen`, `seen` written only by P2) reports as before. P2 also waits on `posedge` of the hidden variable,
  which is the clear between ticks (16.12.14) of the old comb process; a wake by the condition alone never reports;
* P2 is the only other writer of the state: "exactly one stimulus-like unit plus one clocked body" is not a driver conflict
  (`carc-schedule` check B/C), so P1 stays static (test `disable_iff_assert_release_and_pulse_between_ticks` also checks the static
  unit count).

Soundness (whole-design check, `StaticSite::dis`): the hidden variable must change in one round of a step (`lo == hi`) and not at
the cap. A condition that rises in the Active region and falls through an NBA in the same step aborts the attempts in the event-kernel
lowering (its comb process ran between), and the Reactive region of a static assertion would see it low again: refused.

| reducer | what it proves |
|---|---|
| `disable_iff_assert_release_and_pulse_between_ticks` | seven assertions: failure at the edge that asserts the condition is dropped (A1), failure at the edge that releases it is reported (A2), failure while it is high before and after is dropped (A3), attempts that start while it holds do not survive its fall (B1), a pulse between two ticks aborts a live attempt (B2), a real failure after the pulse is reported (B3); LRM golden worked out in the comment; default native == interpreter == shadow lowering; red with `CARC_SVA_UNSAFE_DIS_PRE` (the unit reads the condition itself) |
| `a_disable_condition_that_pulses_within_a_step_keeps_the_event_kernel_lowering` | the rise/fall in one step: refused, reports as the event-kernel lowering; red with `CARC_SVA_UNSAFE_DIS_ROUNDS` |

## 4. Not done / limits

* Report order: a static assertion with `disable iff` reports from its own Reactive process, so the order against other assertions of
  one tick is the LRM-open one (4.4.2.5) and can differ from the batch order of the event-kernel lowering. `assertbatch.rs` and
  `lazyread.rs` test that lowering and now set `CARC_NO_SVA_STATIC`; an assertion with `disable iff` whose action contains
  `$finish/$stop/$fatal` keeps the event-kernel lowering. The assertion regress filter (211 tests) has no pass->fail vs the baseline
  TSVs in either engine (interp 122, native 123 pass); `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native` passes except these
  two order tests, fixed as above.

* A blocking write of an edge unit is round 0 for `lo`: more cells are refused when a clocked unit writes a clock path blockingly.
* The time-0 evaluator models up to 64-bit values, whole-variable reads/writes and straight bodies/branches on known conditions; a
  unit outside it is "unproven" (refuse when the clock can edge at time 0).
* An E203 assertion with `disable iff` whose condition is written after the first round (5 of 6 sites) keeps the Reactive lowering.

## 5. Measurements (instructions:u, taskset 24-27, count based; the host runs an integration gate on the sibling threads)

| bench | v9-svast2 | v9-svast3 | Verilator | after / Verilator |
|---|---|---|---|---|
| HummingbirdV2-E203 nodelay `cmark` (45 iterations) | 7.86398e11 | 7.88246e11 (+0.23 %) | 5.10088e11 | 1.545x; program output identical to Verilator |

* E203: the whole-design check refuses **0 of 472** instances of the `sirv_gnrl_xchecker` definition (`CARC_SVA_DEBUG=1`), so all 472
  stay static; the census is unchanged (22064 static units, 483 of 25372 dynamic). Before the latch proof and the time-0 evaluator
  the exact rule refused 463 (454: the gated clock of the `gfcm` glitch-free mux looked as if it could rise late, 10 the time-0 rule
  seeing a possible edge): the two proofs of sections 1 (latch: readers masked by `clk`; time 0: abstract evaluation of the clock cone
  to a fall only, the data cone equal to its initial values) are what keep them static, not a loosening.
* E203's other assertions with `disable iff` (6 definitions): one is static now, five keep the Reactive lowering because their
  condition is written after the first round (a reset derived through event-driven code).
* Caliptra (gen only, 133 s, 3.6 GB): 466 static assertions, all refused because the design has DPI imports (unchanged from v9-svast).
* Verification: `ch16` probes (23 files, 902 verdict lines, both engines, `tests/lrm/lrmB/run.sh`): the v9-svast2 base binary, the new
  default and the new binary with `CARC_NO_SVA_STATIC=1` print the same 902 lines.
