# v9-svast2: the static SVA lowering made sound across the design, then extended

Base: `docs/spikes/v9-svast.md` (lane v9-svast, 9da37630). That lane made a single-clock concurrent assertion a static clocked unit
that reads the variables of the property itself at the clock edge. The read is the LRM sampled value (16.5.1: the value in the
Preponed region, i.e. at the start of the time step) only if nothing changes the variable in the time step before the clocked group
of the edge runs. v9-svast checked blocking writes of the *same definition* only; a writer in another definition that reaches the
assertion through a port was not seen, and the unit read what the static schedule had (silently wrong: reducer
`cross_module_blocking_write_keeps_the_preponed_value` reported at 45 instead of 55 on the base).

## 1. The soundness rule (as implemented)

`crates/carc-analyze/src/svastatic.rs`, run by `carc-elab` (`defs.rs` `sva_whole_design_check`) on the elaborated design, over the
`GlobalView` (every instance's units in one storage space). Elaboration records every static assertion as a *site* (definition, module
item, family processes = the clocked unit and the clocked units of its `$past`/`$rose`/... chains). If some instance of a site fails,
the design is elaborated again: that instance gets a Definition of its own (same body, `DefInfo::sva_deny` lists the refused items, the
bucket key of `visit` carries the list) whose refused assertions are lowered with the Preponed shadows; the other instances keep the
static unit. Cost: one `analyze_design` (no arcs) when a design has a static assertion (E203: under 1 s), a second elaboration only
when something is refused. `--vpi` turns the static lowering off (VPI can write any variable in any region); a design with two-state
tri-state nets keeps no static assertion when something is refused (the Z sets are keyed by definition numbers).

Two properties are computed per cell:

* **unstable**: the cell can change in the Active/Inactive region before a clocked group of the time step runs. Seeds: blocking writes
  of `initial`/delay-timed/edge-triggered processes (not of Preponed/Reactive/Observed/Postponed/final processes, which run outside
  that window), delayed non-blocking assignments (they land in the Active region of a later step), `force`/procedural `assign`, units
  that wait on a named event. Propagated through every combinational unit (continuous assignment, `always_comb`/`@*`, port connection)
  that reads an unstable cell.
* **rank**: the round of the static time step after which the cell can change. A time step is a sequence of rounds (`carc_schedule::
  Schedule`: triggers, the fired clocked groups read, non-blocking writes commit, comb settles). A clocked unit runs in round
  `1 + max rank of its clock cells`; its non-blocking writes get that rank; combinational logic passes the largest input rank on; a
  cell nothing changes after the start of the step has rank 0. Cells written by Reactive/Observed/Postponed processes, by delayed
  assignments or by event-waiting units have the cap.

A family is sound iff every unit has (1) a clock below the cap (round `g`), and (2) only data cells (reads other than the family's own
cells; the clock a unit only *waits* on is not data, `Unit::reads_data`) that are plain variables, not unstable, and rank 0 or at
least `g`: no commit of the step has landed when the group runs, so the value is the start-of-step value. Anything not visible (a unit with
an incomplete footprint or an unbounded DPI call anywhere, package/class/unresolved/variant storage, no clock cells) refuses.

Two refinements that real RTL needs (both in the module docs): a latch (`always @(*) if (!clk) en = x;`, the clock gate of E203) follows
its control cells only when ranks are computed, so a gated clock keeps the rank of its clock; and `initial` blocks that never suspend
(the firmware preload of the E203 testbench) are not unstable, but when the clock of a family is set by such a block (or computed from
what it sets) the data it sets is.

Approximations, stated: (a) the rank is the longest derivation path, so two clocks with the same estimate are taken to fire in the same
round (E203's hclk is a mux whose divided-clock input is a flop: estimated at rank 1 together with every flop it clocks; a checker on
that clock reading flops of the raw-clock domain is refused, one reading flops of its own domain is not); (b) a clock edge at time 0 may
sample settled combinational values where the shadow lowering sampled the initial ones (the LRM itself assumes in 16.5.1's example that
`posedge clk` does not occur at time 0); (c) a latch open while the clock is high is not modelled.

The definition-level prefilter of v9-svast (a variable of the definition that a block writes blockingly) stays, and no longer counts the
signal of the clocking event (it made every assertion whose own module generated the clock refuse).

### Reducers (`crates/carc-codegen-native/tests/svastatic.rs`)

Each has an LRM-derived golden, native == interpreter, equal to the Preponed-shadow lowering (`CARC_NO_SVA_STATIC=1`), and is red with
`CARC_SVA_UNSAFE_NO_CHECK=1` (the whole-design check skipped):

| test | what it proves |
|---|---|
| `cross_module_blocking_write_keeps_the_preponed_value` | blocking write in another definition through a port; `55 A d=6` (base: `45`) |
| `comb_logic_through_a_port_keeps_the_preponed_value` | blocking write in `t`, `assign` in a third definition, assertion in a fourth |
| `force_at_the_edge_keeps_the_preponed_value` | a `force` executed at the edge (base: an extra `35 C d=99`) |
| `clock_and_data_written_in_one_initial_sample_the_old_data` | the LRM race of 16.5.1: `#5 d = 1; clk = 1;` and the other order; the edge at 5 samples 0 (base: an extra `5 D d=1`) |
| `derived_clock_samples_the_start_of_step_values` | a divided clock fires in round 2, after the commit of the data flop: refused, reports `45` where a live read never fails |
| `latch_clock_gate_keeps_the_assertion_static` | the E203 clock gate stays static and reports as the shadow lowering |

## 2. `disable iff`: not done (analysis for the next lane)

The sketch of v9-svast section 4 (run the engine on pre-edge values, commit candidate state, re-evaluate `dis` in the Reactive process
and clear/suppress there) cannot be built on the present schedule rules, and the exact condition has three parts that interact:

* `dis` is a current value, read in the Reactive region (after the NBA commit of the edge). The static unit sees `dis_pre`. They differ on
  the edge that asserts or releases the condition, and a pulse between two ticks (an asynchronous reset) must still drop the attempts.
* The attempts' state must be cleared when `D` (the Reactive-region value) held, but the only process that knows `D` is the Reactive one,
  and the static unit that reads what it writes becomes dynamic (check F', `ReadsDynamic`); the existing `dis_clears` comb process
  writes the state the unit writes, a driver conflict and a blocking race (check C).
* A counting scheme (a clocked unit on `posedge dis_v` incrementing an epoch the unit compares) covers the assertion edge and the pulse,
  but not "attempts started at tick j while `D_j` held, then the condition fell before tick j+1" (no rise to count), and counting falls
  clears legitimate attempts after a release edge. Closing that needs either P2 to feed back into the unit (refine F' for Reactive-region
  writers, which never race a group of an early clock: the analysis of section 1 already uses that fact) or the engine split into the part
  that depends on sampled data (static) and the part that depends on `dis` (Reactive).

## 3. Pass actions and `cover property` / `cover sequence`

Done. `emit_actions` (assertion.rs) is the one lowering of the pass and fail actions of a tick from the engine's outcome (`Actions`):
inline in the Reactive lowering, and in the reporting process of a static assertion, which now reads back `matched`, `vacuous`,
`matched_vec`, the pass/matched counts and the failures. The clocked unit wakes the reporting process at every tick whose outcome has an
action to run (a failing attempt; with a pass action or an effective cover also a pass or a vacuous pass), so the report is the old
lowering's by construction (the same code reads the same values after the NBA commit); assertion control, `--coverage-user` points and
`cover` counting are unchanged. Test `pass_actions_and_covers_report_like_the_event_kernel_lowering`: two pass+fail assertions, a pass-only
one, an implication with vacuous passes, `cover property` (single and `##` sequence), `cover sequence`, a cover that never hits; reports
equal (as a set, below) with and without `CARC_NO_SVA_STATIC`, native equals the interpreter.

Order of reports: the Reactive reporting processes of different assertions at one time step run in an order the LRM leaves open (4.4.2.5).
The interpreter wakes them in Verilator's order, the native code in the order of the design, so these tests compare the lines as a set
(v9-svast could compare exactly because its failures were at distinct ticks; with a pass action every tick reports).

## 4. Not done

Sampled-value functions with their own clocking event, `iff`-guarded clocks, multiclock, procedural, `.matched`/`.triggered` keep the old
lowering. A latent native/interpreter difference of the *old* lowering exists for an assertion on a latch-gated clock (the interpreter
reports `75 G d=8` where the native event-kernel code reports nothing, with `CARC_NO_SVA_STATIC=1`); the static lowering is equal in both
engines (test `latch_clock_gate_keeps_the_assertion_static` checks only the static run natively).

## 5. Measurements (instructions:u, taskset 24-27, count based)

| bench | before (v9-svast tip) | after | Verilator | after / Verilator |
|---|---|---|---|---|
| HummingbirdV2-E203 nodelay `cmark` (45 iterations) | 7.86398e11 | 7.86398e11, the whole-design check accepts all 472 instances of the one static definition | 5.101e11 | 1.54x; stdout identical to Verilator |
| VeeR-EL2 default `dhry` | 4.97795e11 | unchanged: no static assertion in the design (census 4 of 18799 dynamic, no `sva:` line) | 4.98057e11 | 1.00x |
| `v9b_sva_xcheck.sv` (400 X checkers) | 1.653234e9 | 1.653235e9 | | |

E203 needed three refinements before the check accepted its checkers (a first, flag-based "late clock" refused 454 of 472 because the clock
passes a divided-clock mux; the memory-preload `initial` poisoned 169 through the instruction fetch cone; the ICG latch put the enable flops
on the clock path): see the module docs of `svastatic.rs`. `CARC_SVA_DEBUG=1` prints, per site, how many instances were refused and
why (with the derivation chain).
