// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The schedule as plain data. Nothing here refers to the interpreter or to a code generator.

use carc_analyze::drivers::ConflictKind;
use carc_analyze::{SlotId, UnitId};
use carc_ir::*;

define_id!(
    /// A trigger expression of one Definition's schedule.
    TrigId,
    "t"
);

/// How loops of combinational units are scheduled.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LoopPolicy {
    /// A settle loop iterating to no change, bounded by the converge limit (the default).
    #[default]
    Settle,
    /// Leave every unit of a loop to the event-driven partition.
    Dynamic,
}

/// Scheduler options.
#[derive(Clone, Copy, Debug)]
pub struct SchedOptions {
    /// `--converge-limit`: how many iterations a settle loop or a time step's NBA loop may take
    /// before `DIDNOTCONVERGE` (Verilator's default is 10000, `V3Options.h:363`).
    pub converge_limit: u32,
    /// What to do with combinational loops.
    pub loops: LoopPolicy,
}

impl Default for SchedOptions {
    fn default() -> Self {
        SchedOptions {
            converge_limit: 10_000,
            loops: LoopPolicy::Settle,
        }
    }
}

/// One edge/level term whose value is sampled once per evaluation.
///
/// `place` may index through values of `unit`'s body (for example `clk[i]`), so it is only
/// meaningful together with `unit`; a place made of plain variable/field steps is shared by every
/// unit waiting on it.
#[derive(Clone, PartialEq, Debug)]
pub struct Trigger {
    /// Edge kind (`Change` for a level term).
    pub edge: Edge,
    /// The watched place.
    pub place: Place,
    /// `iff` guard body, in the body table of the Definition.
    pub iff: Option<BodyId>,
    /// A unit that uses this trigger (the one whose body resolves `place`).
    pub unit: UnitId,
    /// Slots the place and its guard read.
    pub slots: Vec<SlotId>,
}

/// One step of a levelized combinational schedule.
#[derive(Clone, PartialEq, Debug)]
pub enum CombStep {
    /// An acyclic unit: evaluated once, after everything it reads is final.
    Unit(UnitId),
    /// A combinational loop: re-evaluate the members in order until nothing changes, at most
    /// `SchedOptions::converge_limit` times, then report `DIDNOTCONVERGE`.
    Loop(Vec<UnitId>),
}

impl CombStep {
    /// The units of the step.
    pub fn units(&self) -> &[UnitId] {
        match self {
            CombStep::Unit(u) => std::slice::from_ref(u),
            CombStep::Loop(us) => us,
        }
    }
}

/// Clocked bodies that run together: the same set of triggers, any of which fires them.
#[derive(Clone, PartialEq, Debug)]
pub struct ClockedGroup {
    /// The triggers, sorted. The group runs in an evaluation round if any of them fired.
    pub triggers: Vec<TrigId>,
    /// The bodies, in execution order. Their non-blocking writes are buffered in this order and
    /// committed together after the whole round (NBA region).
    pub units: Vec<UnitId>,
    /// Slots written non-blocking by the group (the storage that needs a shadow copy).
    pub nba_slots: Vec<SlotId>,
}

/// Why a unit is not statically scheduled.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum DynReason {
    /// Delays, named events or several waits (analysis class `Timed`).
    Timed,
    /// Edge and level terms in one event control.
    Hybrid,
    /// A body that can suspend (`#`, `@`, `wait`, blocking `fork`).
    Suspends,
    /// `fork`.
    Forks,
    /// `force`, `release`, procedural continuous assignment.
    Forces,
    /// A DPI import call.
    Dpi,
    /// The analysis could not see everything the unit touches.
    Incomplete,
    /// A side effect (`$display`, `$random`, files, `$finish`) in code that may re-run on glitches.
    SideEffectsInComb,
    /// A side-effecting clocked body and another side-effecting body exist: the interpreter's
    /// order between them is the order of event subscription.
    OrderedEffects,
    /// Several procedural writers of one variable, or an illegal driver mix.
    Conflict(ConflictKind),
    /// An input port also written inside its own Definition.
    PortConflict,
    /// Touches hierarchical, package or class storage: ordering against other Definitions is not
    /// analysed.
    NonLocalStorage,
    /// A clocked body writes a variable blocking that another unit reads or writes.
    BlockingRace,
    /// Clocked by a generated clock but reads something computed combinationally.
    GeneratedClockReadsComb,
    /// A latch or level-sensitive body fed combinationally: intermediate values can be latched.
    LatchGlitch,
    /// Part of a combinational loop and `LoopPolicy::Dynamic` was requested.
    LoopPolicy,
    /// The Definition is part of a hierarchy (port connections, hierarchical references): data
    /// crossing instances is ordered by event subscription, which the per-Definition analysis
    /// cannot see.
    Hierarchy,
    /// A non-blocking write in code that is meant to be combinational.
    NbaInComb,
    /// Reads what an event-driven (dynamic) reactive unit writes: the order between them is the
    /// event order.
    ReadsDynamic,
    /// Another dynamic unit waits on, or evaluates in step with, what this combinational unit
    /// computes.
    FeedsDynamic,
}

/// A unit left to the event-driven partition.
#[derive(Clone, PartialEq, Debug)]
pub struct DynamicUnit {
    /// The unit.
    pub unit: UnitId,
    /// The first reason it was classified, then the others that also applied.
    pub reasons: Vec<DynReason>,
}

/// Where a unit ended up.
#[derive(Clone, PartialEq, Debug)]
pub enum Placement {
    /// In `DefSchedule::initial`.
    Initial,
    /// In `DefSchedule::finals`.
    Final,
    /// In `DefSchedule::ico`.
    Ico,
    /// In `DefSchedule::comb`.
    Comb,
    /// In `DefSchedule::clocked[group]`.
    Clocked(usize),
    /// In `DefSchedule::dynamic`.
    Dynamic,
}

/// The schedule of one Definition (shared by all its instances).
#[derive(Clone, Debug)]
pub struct DefSchedule {
    /// The Definition.
    pub def: DefId,
    /// Variables with an initialiser, in declaration order (static-init ordering).
    pub var_inits: Vec<VarId>,
    /// Trigger expressions computed once per evaluation.
    pub triggers: Vec<Trigger>,
    /// One-shot `initial` bodies that never suspend, in process order.
    pub initial: Vec<UnitId>,
    /// `final` bodies, in process order.
    pub finals: Vec<UnitId>,
    /// Input-combinational stage: units whose cone contains a port that this Definition does not
    /// drive. Levelized.
    pub ico: Vec<CombStep>,
    /// All other combinational units, levelized. They settle at time zero and again after every
    /// commit of non-blocking writes.
    pub comb: Vec<CombStep>,
    /// Clocked bodies by trigger combination, in first-appearance order.
    pub clocked: Vec<ClockedGroup>,
    /// What stays event-driven.
    pub dynamic: Vec<DynamicUnit>,
    /// Placement of every unit of the Definition's analysis.
    pub placement: IndexVec<UnitId, Placement>,
    /// Position of a combinational unit in `ico` then `comb` (the same for loop members);
    /// `u32::MAX` for other units.
    pub comb_rank: IndexVec<UnitId, u32>,
    /// The unit of each process of the Definition, by process index (`None` when the analysis has
    /// no unit for it).
    pub proc_unit: Vec<Option<UnitId>>,
}

impl DefSchedule {
    /// Is the unit statically scheduled?
    pub fn is_static(&self, u: UnitId) -> bool {
        self.placement[u] != Placement::Dynamic
    }

    /// The reasons a unit is dynamic.
    pub fn reasons(&self, u: UnitId) -> Option<&[DynReason]> {
        self.dynamic
            .iter()
            .find(|d| d.unit == u)
            .map(|d| d.reasons.as_slice())
    }
}

/// The schedule of a design.
///
/// An evaluation of one time step is (Verilator's `VerilatedEvalLoop::evalImpl`,
/// `include/verilated.cpp:4175-4245`, flattened to what this IR needs):
///
/// 1. **settle** (first evaluation only): every `comb`/`ico` step in order;
/// 2. **ico**: the `ico` steps whose inputs changed;
/// 3. repeat, at most `converge_limit` times (`DIDNOTCONVERGE` otherwise):
///    1. compute every trigger once (edge against the value sampled at the previous round);
///    2. run the `clocked` groups with a fired trigger, in order; their non-blocking writes are
///       buffered;
///    3. commit the buffered writes (NBA) and re-settle the `comb` steps whose inputs changed;
///    4. stop when no trigger fired in step 3.1;
/// 4. the `dynamic` units run event-driven (the interpreter's active/inactive/NBA regions)
///    between and around these steps, exactly as they would without a schedule.
#[derive(Clone, Debug)]
pub struct Schedule {
    /// The options it was built with.
    pub options: SchedOptions,
    /// Package variable initialisers, in package then declaration order.
    pub pkg_inits: Vec<(PkgId, VarId)>,
    /// Per Definition.
    pub defs: IndexVec<DefId, DefSchedule>,
}

impl Schedule {
    /// Number of units left dynamic and in total, over all Definitions.
    pub fn counts(&self) -> (usize, usize) {
        let dynamic = self.defs.iter().map(|d| d.dynamic.len()).sum();
        let total = self.defs.iter().map(|d| d.placement.len()).sum();
        (dynamic, total)
    }
}
