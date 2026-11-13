// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Static scheduling of CIR: triggers, clocked bodies, levelized combinational settle, and the
//! explicit `Dynamic` partition.
//!
//! `schedule(design, analysis, options)` returns plain data ([`Schedule`]), independent of any
//! executor. The interpreter runs it (`carc_interp::Interp::with_schedule`); a code generator can
//! emit it.
//!
//! # Verilator code read
//!
//! * `include/verilated.cpp:4175-4245` (`VerilatedEvalLoop::evalImpl`) and
//!   `include/verilated.h:411-453` (`checkConvergence`): the ico / act / nba loop with a per-loop
//!   iteration counter; `include/verilated.cpp:4154-4160` is the `DIDNOTCONVERGE` message.
//! * `src/V3Options.h:363`, `V3Options.cpp:1374`, `V3EmitCModel.cpp:337-338`: `--converge-limit`
//!   (default 10000).
//! * `src/V3Sched.cpp` (~507/527 ico, ~897/942 act, ~958-964 nba): the three regions; logic
//!   whose inputs are top-level ports goes to `ico`, clocked logic to `act`/`nba`, the rest of the
//!   combinational logic is levelized into the settle.
//! * `src/V3SchedAcyclic.cpp:100-165, 365-383`: cycles are broken by feedback-variable
//!   selection; here a comb SCC is instead a bounded settle loop (members in unit order,
//!   iterate to no change), the same observable fixed point.
//!
//! # Deliberate departures from Verilator
//!
//! * Verilator is a two-state, one-region-per-trigger design; this schedule keeps the interpreter's
//!   four-state, active/inactive/NBA semantics for everything it does not prove safe (the
//!   `Dynamic` partition) instead of rejecting or approximating it.
//! * Trigger sampling is by `Trigger` identity per Definition (shared when the place is free of
//!   run-time values), not Verilator's per-`AstSenTree` global dedupe.
//! * Hierarchical designs are scheduled over a *whole-design view* ([`carc_analyze::global`]), not
//!   by flattening the IR. Verilator inlines a cell's module into its parent (`V3Inline.cpp:16-26`,
//!   decided at `:691-738`, `INLINE_MODS_SMALLER = 100` at `:41-42`) and so orders one flat
//!   netlist; here the Definition's bodies and units stay shared and only the access sets are
//!   renamed into per-instance storage cells, so the ordering problem is the same without the code
//!   duplication. There is no inlining decision: every instance is always visible, and the
//!   schedule is per `(instance, unit)` (`Schedule::insts`, `UnitRef`).
//!
//! # Hierarchy
//!
//! * The comb graph, the driver graph, trigger sharing and the closure checks run over every
//!   instance's units, so a combinational path through a child is levelized in dependency order,
//!   a loop that exists only across instances becomes one settle loop whose members belong to
//!   several instances, and one Definition's unit gets its own place in the order in each
//!   instance (`InstSchedule::{placement, comb_rank}`).
//! * Port connections are units like any other (`Unit::origin == Conn`): they are static when
//!   their body is, and the interpreter finds them by `(parent instance, process count + body
//!   index)` (`DefInfo::conn_unit`).
//! * Hierarchical places resolve per instance (aliases, `Up(n)`, child paths). A reference that
//!   does not resolve, or that reaches differently typed storage in different instances, is
//!   `NonLocalStorage` for the units touching it, as is package storage.
//! * A `program` Definition keeps its units dynamic
//!   (`DynReason::Program`, at any depth): program processes run in the Reactive region, which the static
//!   regions do not model.
//! * Still opaque: callees of hierarchical calls and method calls (the unit is `Incomplete`),
//!   port-to-port summaries (every instance contributes its full nodes), and trigger sharing is
//!   per `(edge, place, instance)` even when two instances alias one clock.
//!
//!
//! # Walking the schedule (for a code generator)
//!
//! [`Schedule`] is plain data; one evaluation of a time step walks it as follows. A unit is always
//! a [`UnitRef`] `(inst, unit)`: its body is `design.defs[inst's def]` (shared by all instances;
//! `DefInfo::proc_unit` / `conn_unit` map processes and port-connection bodies to units), its
//! storage is that instance's.
//!
//! * `pkg_inits`, `DefInfo::var_inits`: initial values, before anything runs.
//! * `initial`: static `initial` bodies, in order, once.
//! * `ico`: input-combo steps (logic fed by top-level inputs), in order, at the start of each
//!   evaluation and after external input changes.
//! * `triggers` sample edge/level conditions; `clocked[g]` is the group of `units` that run when
//!   its triggers fire, in order, followed by committing `nba_slots`.
//! * `comb`: levelized settle after the NBA commit; each [`CombStep`] is one unit or a `Loop`
//!   (members iterated until no change, at most `converge_limit` rounds, then `DIDNOTCONVERGE`).
//!   `InstSchedule::{placement, comb_rank}` give each unit's place per instance.
//! * `finals`: static `final` bodies at the end.
//! * `dynamic`: everything else (`DynamicUnit` with reasons) stays event driven.
//!
//! # The equivalence rule (design-v2 section 6, "provably equivalent")
//!
//! A unit is placed in the static part only if the executor running the static part, in schedule
//! order, produces the same observable behaviour (values of storage, output of side effects) as
//! the event-driven interpreter does for that unit. This is established, not tested, by:
//!
//! *Preconditions on the whole design* (documented, not checkable per unit):
//! 1. Dynamic code (testbench stimulus: delays, event controls) does not race the static readers:
//!    it changes inputs away from the instants the static clocked bodies sample, so no
//!    Active-region order dependence exists between a dynamic writer and a static reader inside
//!    one time step.
//! 2. Combinational logic has a unique fixed point independent of evaluation order. A true
//!    oscillation reports `DIDNOTCONVERGE` when scheduled, an activation-limit error when
//!    event-driven.
//! 3. A static `initial` body with side effects does not observe a combinationally derived value
//!    at time zero.
//!
//! *Per-unit checks* (every one must pass; otherwise `Dynamic`, "when unsure, Dynamic"):
//! * **A intrinsic**: the unit is a process or port connection, not `Timed`/`Hybrid`, does not suspend (except the single entry wait of a clocked
//!   unit), fork, force, call a DPI import the analysis cannot see through
//!   (task, unsupported types, exports with effects), or have an incomplete analysis; touches only storage that
//!   resolves in its instance (plain variables, resolved hierarchical places; no package,
//!   class or heap storage, no variant resolution); a combinational unit
//!   has no non-blocking writes and no side effects (they would repeat on glitches).
//! * **B drivers**: the unit is in no driver conflict other than resolved nets, and in no port
//!   conflict.
//! * **C blocking race**: a clocked unit's blocking write to bits that any other unit reads or
//!   writes makes both units dynamic (the order between them is the event order). Stimulus-like
//!   code (delays/waits only, no reactive logic) is exempt by precondition 1, and so is a unit that
//!   waits on the opposite edge of the same bits (a posedge and a negedge body never run in one
//!   time step) and a `final` body (it runs once, after the last step).
//!   The same exemption covers `ProceduralShared`/`SingleWriterVsInitial` conflicts: exactly one
//!   non-suspending `initial` body or stimulus-like unit plus exactly one clocked body writing a
//!   variable is not a conflict (the initial body runs once before any edge, stimulus writes
//!   away from the static instants); any other mix, including two clocked writers or a
//!   combinational writer, keeps every writer dynamic.
//! * **D latches**: a combinational unit that may retain state (not every bit it writes is
//!   assigned on every path; constant part selects count, so `x = 0; x[7:0] = y;` is not
//!   stateful) must not read combinationally computed values (it would latch a glitch the
//!   levelized order never produces). A clocked unit on a clock that is itself driven by clocked
//!   logic *may* read combinational values: the interpreter runs every combinational process
//!   before any active-region process (`carc-interp` `sched.rs`, `regions.comb` drained first in
//!   `pop_active`), so the unit sees settled logic, as it does after the schedule's commit and
//!   settle (this was a dynamic reason, `GeneratedClockReadsComb`, until the v3-perf lane; the
//!   randomized differential passed 30000 cases without it).
//! * **E loops**: with `LoopPolicy::Dynamic` every loop member is dynamic.
//! * **F closure**: a combinational unit that computes something a dynamic unit waits on (for
//!   timed code only what it waits on, otherwise everything it reads) and every member of a loop
//!   containing a dynamic unit are dynamic, so that dynamic code never sees a value the
//!   event-driven run would not produce.
//! * **F' reads of dynamic**: a static comb or clocked unit that reads (or is triggered by)
//!   something an event-driven reactive dynamic unit writes is dynamic (`ReadsDynamic`): a
//!   static unit runs when the active region has drained, the event-driven order is subscription
//!   order. Writes by stimulus-like code are exempt (precondition 1).
//! * **Effects**: several side-effecting clocked units are static (until the v3-perf lane this
//!   was the dynamic reason `OrderedEffects`): a clocked group runs its units in global unit
//!   order, instance by instance and process by process, which is the order the interpreter
//!   subscribes them in and keeps (a waiter list is re-entered in the order it ran). The
//!   randomized differentials (30000 flat, 6000 hierarchical cases) and `equiv.rs`
//!   `several_printing_ffs` check it.
//!
//! # Known residual unsoundness
//!
//! * A blocking and a non-blocking write to the same bits cancel in check C's write set.
//! * Checks C and D are slot-granular (bit ranges are used only for C's overlap test).
//! * Callees of method calls and hierarchical calls are opaque beyond what the analysis records.
//! * Runs of pure combinational logic are coalesced: an intermediate glitch visible only to
//!   event-driven code is not produced (precondition 2 and check F cover observers).
#![forbid(unsafe_code)]

pub mod bitfwd;
mod build;
pub mod dead;
pub mod flatten;
pub mod fwd;
mod model;
pub mod xfree;
pub mod zfree;
pub use model::*;

use carc_analyze::Analysis;
use carc_ir::*;

/// Compute the schedule of a design.
pub fn schedule(d: &Design, a: &Analysis, o: &SchedOptions) -> Schedule {
    build::schedule_design(d, a, o)
}
