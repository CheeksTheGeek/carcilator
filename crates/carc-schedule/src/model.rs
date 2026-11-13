// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The schedule as plain data. Nothing here refers to the interpreter or to a code generator.

use carc_analyze::UnitId;
use carc_analyze::drivers::ConflictKind;
use carc_analyze::global::CellId;
pub use carc_analyze::global::UnitRef;
use carc_ir::*;

define_id!(
    /// A trigger expression of the design's schedule.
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
#[derive(Clone, Debug)]
pub struct SchedOptions {
    /// `--converge-limit`: how many iterations a settle loop or a time step's NBA loop may take
    /// before `DIDNOTCONVERGE` (Verilator's default is 10000, `V3Options.h:363`).
    pub converge_limit: u32,
    /// What to do with combinational loops.
    pub loops: LoopPolicy,
    /// Static scheduling of what the event-driven order decides (see [`Strictness`]).
    pub strictness: Strictness,
    /// `(Definition, unit)` pairs the code generator cannot emit statically: they stay
    /// event-driven (reason `Incomplete`) whatever the analysis says.
    pub dynamic: std::collections::HashSet<(usize, usize)>,
    /// The executor runs the static schedule beside event-driven code through a *boundary*
    /// (`docs/perf-dynamic.md`): event-driven code reads and writes the variables the static code
    /// uses directly, the static evaluation runs when the active region has drained and tells the
    /// waiters of the variables it changed. Then the closure rules (`ReadsDynamic`,
    /// `FeedsDynamic`) only apply through variables that cannot cross the boundary (`opaque`, and
    /// resolved nets with several drivers). Off for an executor without a boundary (the
    /// interpreter running a schedule).
    pub boundary: bool,
    /// `(Definition, variable)` pairs the event-driven side cannot see natively (values wider than
    /// the static path holds, aggregates): a unit on the other side of one stays event-driven
    /// with the unit that touches it, as without a boundary.
    pub opaque: std::collections::HashSet<(usize, usize)>,
    /// `(Definition, variable)` pairs the code generator holds as native fields with a force
    /// mask: a clocked unit whose every `force`/`release` names one of them is emitted statically
    /// (lane v8-cal5) instead of staying event-driven for reason `Forces`.
    pub static_force: std::collections::HashSet<(usize, usize)>,
}

/// How closely the static schedule follows the event-driven order where the LRM leaves it open.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Strictness {
    /// Only what is provably equivalent to the event-driven run is static: a latch or loop whose
    /// control can glitch, and side-effecting clocked bodies that share a design, stay dynamic.
    Exact,
    /// As Verilator: a latch (or loop) is evaluated once on the settled control, and
    /// side-effecting clocked bodies run in the schedule's order (instance and process order,
    /// which is the order the interpreter subscribes them in).
    Relaxed,
}

impl Default for SchedOptions {
    fn default() -> Self {
        SchedOptions {
            converge_limit: 10_000,
            loops: LoopPolicy::Settle,
            dynamic: Default::default(),
            boundary: false,
            opaque: Default::default(),
            static_force: Default::default(),
            strictness: if std::env::var_os("CARC_RELAXED").is_some() {
                Strictness::Relaxed
            } else {
                Strictness::Exact
            },
        }
    }
}

/// One edge/level term whose value is sampled once per evaluation.
///
/// `place` may index through values of `unit`'s body (for example `clk[i]`), so it is only
/// meaningful together with `unit`; a place made of plain variable/field steps is shared by the
/// units of one instance waiting on it.
#[derive(Clone, PartialEq, Debug)]
pub struct Trigger {
    /// Edge kind (`Change` for a level term).
    pub edge: Edge,
    /// The watched place.
    pub place: Place,
    /// `iff` guard body, in the body table of the Definition of `unit`.
    pub iff: Option<BodyId>,
    /// A unit that uses this trigger (the one whose body resolves `place`).
    pub unit: UnitRef,
    /// Cells the place and its guard read.
    pub slots: Vec<CellId>,
}

/// One step of a levelized combinational schedule.
#[derive(Clone, PartialEq, Debug)]
pub enum CombStep {
    /// An acyclic unit: evaluated once, after everything it reads is final.
    Unit(UnitRef),
    /// A combinational loop: re-evaluate the members in order until nothing changes, at most
    /// `SchedOptions::converge_limit` times, then report `DIDNOTCONVERGE`.
    Loop {
        /// The members. For a proven loop, in the order that needs the fewest passes (a reverse
        /// post-order of the dependence graph inside the loop).
        units: Vec<UnitRef>,
        /// The loop is stateless and has exactly one fixed point for every value of its inputs
        /// (bit-level acyclic, or three-valued simulation with case splits, `build/proof.rs`):
        /// any activity-driven evaluation order reaches it, so the members may run as ordinary
        /// dirty-driven steps with no iteration limit and no snapshot comparison.
        proven: bool,
        /// Not proven, but static because a legal event-driven execution evaluates it this way
        /// (`docs/spikes/v8-settle.md`): every member is stateless or an idempotent latch, so
        /// evaluating a member only when something it reads changed (own writes do not retrigger
        /// it), in the listed order, repeating while any member has work, is a sequence of
        /// triggered evaluations that IEEE 1800-2023 4.7 allows. The members may run as
        /// dirty-driven steps, but the repetition must be bounded by
        /// `SchedOptions::converge_limit` (`DIDNOTCONVERGE`): without a uniqueness proof the loop
        /// can oscillate, and which of several fixed points it reaches is not decided by the
        /// schedule. Never set together with `proven`.
        settled: bool,
    },
}

impl CombStep {
    /// The units of the step.
    pub fn units(&self) -> &[UnitRef] {
        match self {
            CombStep::Unit(u) => std::slice::from_ref(u),
            CombStep::Loop { units, .. } => units,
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
    pub units: Vec<UnitRef>,
    /// Cells written non-blocking by the group (the storage that needs a shadow copy).
    pub nba_slots: Vec<CellId>,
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
    /// A DPI import call the static code cannot carry: a task, a type outside two-state vectors of
    /// at most 128 bits, an export with effects, or an export outside the top definition. Other
    /// calls are plain calls (see `docs/dpi.md`).
    Dpi,
    /// The analysis could not see everything the unit touches.
    Incomplete,
    /// A side effect (`$display`, `$random`, files, `$finish`) in code that may re-run on glitches.
    SideEffectsInComb,
    /// Several procedural writers of one variable, or an illegal driver mix.
    Conflict(ConflictKind),
    /// An input port also written inside its own Definition (the conflict is found by the
    /// design-wide driver graph; kept for reports).
    PortConflict,
    /// Touches package or class storage, a hierarchical place that does not resolve in this
    /// instance, or one whose target has a different type than the Definition's analysis assumed
    /// (`Up(n)` paths reaching differently typed variables).
    NonLocalStorage,
    /// A clocked body writes a variable blocking that another unit reads or writes.
    BlockingRace,
    /// A latch or level-sensitive body fed combinationally: intermediate values can be latched.
    LatchGlitch,
    /// Part of a combinational loop and `LoopPolicy::Dynamic` was requested.
    LoopPolicy,
    /// An instance of a program block below the top: program processes run in the reactive
    /// region, which the schedule does not model for nested instances.
    Program,
    /// A non-blocking write in code that is meant to be combinational.
    NbaInComb,
    /// A combinational process that reads what it writes (a counter, an accumulator, static state): a
    /// run the value-change rule (LRM 9.4.2) does not call for changes its result.
    NonIdempotent,
    /// Reads what an event-driven (dynamic) reactive unit writes: the order between them is the
    /// event order.
    ReadsDynamic,
    /// Another writer of a variable it writes is dynamic and the code generator keeps all writers
    /// of one variable on the same side (`Strictness::Relaxed`).
    SharedVariable,
    /// Another dynamic unit waits on, or evaluates in step with, what this combinational unit
    /// computes.
    FeedsDynamic,
}

/// A unit left to the event-driven partition.
#[derive(Clone, PartialEq, Debug)]
pub struct DynamicUnit {
    /// The instance.
    pub inst: InstId,
    /// The unit in its Definition's analysis.
    pub unit: UnitId,
    /// The first reason it was classified, then the others that also applied.
    pub reasons: Vec<DynReason>,
}

/// Where a unit ended up.
#[derive(Clone, PartialEq, Debug)]
pub enum Placement {
    /// In `Schedule::initial`.
    Initial,
    /// In `Schedule::finals`.
    Final,
    /// In `Schedule::ico`.
    Ico,
    /// In `Schedule::comb`.
    Comb,
    /// In `Schedule::clocked[group]`.
    Clocked(usize),
    /// In `Schedule::dynamic`.
    Dynamic,
}

/// What is per Definition in the schedule: the unit tables of its bodies.
#[derive(Clone, Debug)]
pub struct DefInfo {
    /// The Definition.
    pub def: DefId,
    /// Variables with an initialiser, in declaration order (static-init ordering).
    pub var_inits: Vec<VarId>,
    /// The unit of each process of the Definition, by process index (`None` when the analysis has
    /// no unit for it).
    pub proc_unit: Vec<Option<UnitId>>,
    /// The unit of each port-connection body of the Definition.
    pub conn_unit: Vec<(BodyId, UnitId)>,
}

/// What is per instance: where each of the Definition's units ended up in this instance.
#[derive(Clone, Debug)]
pub struct InstSchedule {
    /// Placement of every unit of the Definition's analysis.
    pub placement: IndexVec<UnitId, Placement>,
    /// Position of a combinational unit in `ico` then `comb` (design wide, the same for loop
    /// members); `u32::MAX` for other units.
    pub comb_rank: IndexVec<UnitId, u32>,
}

/// The schedule of a design.
///
/// Bodies stay per Definition; ordering is per `(instance, unit)` ([`UnitRef`]), because the same
/// body sits at different places in the design-wide order in different instances (see
/// `carc_analyze::global`).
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
    pub defs: IndexVec<DefId, DefInfo>,
    /// Per instance.
    pub insts: IndexVec<InstId, InstSchedule>,
    /// Trigger expressions computed once per evaluation.
    pub triggers: Vec<Trigger>,
    /// One-shot `initial` bodies that never suspend, in instance then process order.
    pub initial: Vec<UnitRef>,
    /// `final` bodies, in instance then process order.
    pub finals: Vec<UnitRef>,
    /// Input-combinational stage: units whose cone contains a port that nothing in the design
    /// drives. Levelized.
    pub ico: Vec<CombStep>,
    /// All other combinational units, levelized. They settle at time zero and again after every
    /// commit of non-blocking writes.
    pub comb: Vec<CombStep>,
    /// Clocked bodies by trigger combination, in first-appearance order.
    pub clocked: Vec<ClockedGroup>,
    /// What stays event-driven.
    pub dynamic: Vec<DynamicUnit>,
    /// Combinational units removed from `ico`/`comb` because nothing observes them
    /// ([`crate::dead::prune_dead`]; empty until the pass runs). Their placement is unchanged.
    pub dead: Vec<UnitRef>,
    /// Units that are static only because of the settle rule (`docs/spikes/v8-settle.md`): a
    /// latch, or a member of a loop that can keep state, fed by combinational logic whose
    /// transient values the event-driven order could latch (and the static order never
    /// produces). Differential tests against the event-ordered interpreter skip designs that
    /// have one: both outcomes are legal executions.
    pub settled: Vec<UnitRef>,
}

impl Schedule {
    /// Where the unit of an instance ended up.
    pub fn placement(&self, inst: InstId, u: UnitId) -> &Placement {
        &self.insts[inst].placement[u]
    }

    /// Design-wide position of a combinational unit (`u32::MAX` for other units).
    pub fn comb_rank(&self, inst: InstId, u: UnitId) -> u32 {
        self.insts[inst].comb_rank[u]
    }

    /// Is the unit statically scheduled?
    pub fn is_static(&self, inst: InstId, u: UnitId) -> bool {
        *self.placement(inst, u) != Placement::Dynamic
    }

    /// The reasons a unit is dynamic.
    pub fn reasons(&self, inst: InstId, u: UnitId) -> Option<&[DynReason]> {
        self.dynamic
            .iter()
            .find(|d| d.inst == inst && d.unit == u)
            .map(|d| d.reasons.as_slice())
    }

    /// Number of units left dynamic and in total, over all instances.
    pub fn counts(&self) -> (usize, usize) {
        let total = self.insts.iter().map(|i| i.placement.len()).sum();
        (self.dynamic.len(), total)
    }
}
