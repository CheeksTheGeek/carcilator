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
//! * Hierarchical designs: a Definition that is instantiated under, or instantiates, another is
//!   left entirely `Dynamic` (reason `Hierarchy`). The analysis is per Definition; data crossing
//!   instances is ordered by subscription. Flatten first to gain from the schedule.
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
//! * **A intrinsic**: the unit is a plain process of its Definition (not a port-connection
//!   unit), not `Timed`/`Hybrid`, does not suspend (except the single entry wait of a clocked
//!   unit), fork, force, call DPI, or have an incomplete analysis; touches only plain variables
//!   of its own Definition (no hierarchical/package/class/heap storage); a combinational unit
//!   has no non-blocking writes and no side effects (they would repeat on glitches).
//! * **B drivers**: the unit is in no driver conflict other than resolved nets, and in no port
//!   conflict.
//! * **C blocking race**: a clocked unit's blocking write to bits that any other unit reads or
//!   writes makes both units dynamic (the order between them is the event order). Stimulus-like
//!   code (delays/waits only, no reactive logic) is exempt by precondition 1.
//! * **D clocks and latches**: a clocked unit on a clock that is itself driven by clocked logic
//!   must not read combinationally computed values (their settle time relative to the generated
//!   edge differs); a combinational unit that may retain state (not every written variable is
//!   assigned on every path) must not read combinationally computed values (it would latch a
//!   glitch the levelized order never produces).
//! * **E loops**: with `LoopPolicy::Dynamic` every loop member is dynamic.
//! * **F closure**: a combinational unit that computes something a dynamic unit waits on (for
//!   timed code only what it waits on, otherwise everything it reads) and every member of a loop
//!   containing a dynamic unit are dynamic, so that dynamic code never sees a value the
//!   event-driven run would not produce.
//! * **F' reads of dynamic**: a static comb or clocked unit that reads (or is triggered by)
//!   something an event-driven reactive dynamic unit writes is dynamic (`ReadsDynamic`): a
//!   static unit runs when the active region has drained, the event-driven order is subscription
//!   order. Writes by stimulus-like code are exempt (precondition 1).
//! * **Ordered effects**: a side-effecting clocked unit is static only if it is the only
//!   side-effecting unit in the design (apart from non-suspending `initial`/`final`).
//!
//! # Known residual unsoundness
//!
//! * A blocking and a non-blocking write to the same bits cancel in check C's write set.
//! * Checks C and D are slot-granular (bit ranges are used only for C's overlap test).
//! * Callees of method calls and hierarchical calls are opaque beyond what the analysis records.
//! * Runs of pure combinational logic are coalesced: an intermediate glitch visible only to
//!   event-driven code is not produced (precondition 2 and check F cover observers).
#![forbid(unsafe_code)]

mod build;
mod model;
pub use model::*;

use carc_analyze::Analysis;
use carc_ir::*;

/// Compute the schedule of a design.
pub fn schedule(d: &Design, a: &Analysis, o: &SchedOptions) -> Schedule {
    build::schedule_design(d, a, o)
}
