// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Analysis units: processes and port connections with their classified footprints.

use crate::access::{AccessSet, SlotId};
use crate::footprint::{
    CombDeps, Env, Flags, Footprint, Summaries, Watch, WriteDep, event_watches, must_writes,
    private_temps, scan_body, value_cone_reads, write_deps,
};
use crate::slots::Ctx;
use carc_ir::*;

define_id!(
    /// A process or port connection of the Definition under analysis.
    UnitId,
    "u"
);

/// Where a unit comes from.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UnitOrigin {
    /// A process of the Definition.
    Proc(ProcId),
    /// The implicit continuous assignment of a port connection of a child instance.
    Conn {
        /// The connection body (in this Definition).
        body: BodyId,
        /// The child instance whose port is connected.
        child: InstId,
        /// The port.
        port: VarId,
    },
}

/// How a unit is scheduled.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum UnitClass {
    /// Runs once at time zero.
    Initial,
    /// Runs once at the end.
    Final,
    /// Combinational: re-evaluates when anything it reads changes (`assign`, `always_comb`,
    /// `always @*`, port connections).
    Comb,
    /// `always_latch`: like `Comb`, but not writing on every path is intended.
    Latch,
    /// Waits on level (`change`) terms only: `always @(a or b)`.
    Level,
    /// Waits on edges and `change` terms together.
    Hybrid,
    /// Waits on edges only: a clocked process.
    Clocked,
    /// Anything else: delays, named events, several waits. Not analysable statically.
    Timed,
}

impl UnitClass {
    /// Evaluates in the combinational network (writes propagate to readers).
    pub fn is_comb_like(self) -> bool {
        matches!(self, UnitClass::Comb | UnitClass::Latch | UnitClass::Level)
    }
    /// Holds state that updates on an edge.
    pub fn is_edge(self) -> bool {
        matches!(self, UnitClass::Clocked | UnitClass::Hybrid)
    }
}

/// One edge term attributed to a clock or reset role.
#[derive(Clone, Debug)]
pub struct EdgeRef {
    /// Position in the unit's `watches`.
    pub watch: usize,
    /// Edge kind.
    pub edge: Edge,
    /// The signal bits.
    pub acc: AccessSet,
}

/// A process or port connection, analysed.
#[derive(Clone, Debug)]
pub struct Unit {
    /// Where it comes from.
    pub origin: UnitOrigin,
    /// Process kind, for process units.
    pub kind: Option<ProcKind>,
    /// Scheduling class.
    pub class: UnitClass,
    /// Source location.
    pub loc: SrcLoc,
    /// Everything it may read (including inside called functions and tasks).
    pub reads: AccessSet,
    /// The bits whose change triggers it: the LRM sensitivity (9.2.2.2.1 for `always_comb`,
    /// 9.4.2.2 for `@*`, every read for continuous assignments, the event terms otherwise).
    pub trigger: AccessSet,
    /// Everything it writes procedurally or continuously (blocking and non-blocking).
    pub writes: AccessSet,
    /// The non-blocking subset.
    pub writes_nba: AccessSet,
    /// The bits a combinational process assigns (blocking) on every path of its body; empty for
    /// other units. A unit that writes more than this may keep state (a latch).
    pub must_writes: AccessSet,
    /// Bits the unit only uses as private temporaries (assigned before read on every path, no
    /// suspension): their value is never seen by another activation or another unit that also
    /// treats them as temporaries. See [`private_temps`].
    pub temps: AccessSet,
    /// Bits every read of which (if any) follows a blocking write of the same bits in the same
    /// activation: `temps` plus the bits only written, and bits the footprint reads only because it
    /// cannot tell which element of a counted loop reads them. Whether a bit is a signal others look
    /// at is not decided here, so use `temps` for that; use this one for "does the unit read what it
    /// writes".
    pub covered: AccessSet,
    /// Per store dependencies of a combinational unit made of plain bit-vector operations;
    /// `None` when only the unit-level sets are known (or the unit is not combinational).
    pub write_deps: Option<Vec<WriteDep>>,
    /// The storage that decides which stores of a combinational unit happen (see
    /// [`CombDeps::control`]); `None` when unknown (then every read may).
    pub control_reads: Option<AccessSet>,
    /// Targets of `force`/`release`/procedural `assign`; not counted as drivers.
    pub forced: AccessSet,
    /// Event terms awaiting (for `Level`/`Hybrid`/`Clocked`).
    pub watches: Vec<Watch>,
    /// Behavioural flags.
    pub flags: Flags,
    /// Cost proxy.
    pub cost: u32,
    /// Terms playing the clock role (edge-sensitive units).
    pub clocks: Vec<EdgeRef>,
    /// Edge terms playing the asynchronous-reset role.
    pub async_resets: Vec<EdgeRef>,
    /// Something in it could not be seen (opaque calls): sets above may be incomplete.
    pub incomplete: bool,
}

impl Unit {
    /// The unit with every slot renamed by `f` (the design view moves a Definition's units into
    /// the design-wide storage space with it).
    pub fn remap(&self, f: &dyn Fn(SlotId) -> SlotId) -> Unit {
        let edge = |e: &EdgeRef| EdgeRef {
            acc: e.acc.map_slots(f),
            ..e.clone()
        };
        Unit {
            reads: self.reads.map_slots(f),
            trigger: self.trigger.map_slots(f),
            writes: self.writes.map_slots(f),
            writes_nba: self.writes_nba.map_slots(f),
            must_writes: self.must_writes.map_slots(f),
            temps: self.temps.map_slots(f),
            covered: self.covered.map_slots(f),
            control_reads: self.control_reads.as_ref().map(|c| c.map_slots(f)),
            write_deps: self.write_deps.as_ref().map(|v| {
                v.iter()
                    .map(|d| WriteDep {
                        writes: d.writes.map_slots(f),
                        reads: d.reads.map_slots(f),
                        aligned: d.aligned.iter().map(|(s, o)| (f(*s), *o)).collect(),
                        rest: d.rest.map_slots(f),
                    })
                    .collect()
            }),
            forced: self.forced.map_slots(f),
            watches: self
                .watches
                .iter()
                .map(|w| Watch {
                    acc: w.acc.map_slots(f),
                    iff_reads: w.iff_reads.map_slots(f),
                    ..w.clone()
                })
                .collect(),
            clocks: self.clocks.iter().map(edge).collect(),
            async_resets: self.async_resets.iter().map(edge).collect(),
            ..self.clone()
        }
    }
}

/// `CARC_NO_HYBRID_CLOCKED=1` keeps edge-plus-level processes in the `Hybrid` class (A/B runs).
fn hybrid_clocked_enabled() -> bool {
    std::env::var_os("CARC_NO_HYBRID_CLOCKED").is_none()
}

fn classify_event(ws: &[Watch]) -> UnitClass {
    if ws.is_empty() || ws.iter().any(|w| w.edge == Edge::Event) {
        return UnitClass::Timed;
    }
    let edges = ws
        .iter()
        .filter(|w| matches!(w.edge, Edge::Pos | Edge::Neg))
        .count();
    if edges == ws.len() {
        UnitClass::Clocked
    } else if edges == 0 {
        UnitClass::Level
    } else {
        UnitClass::Hybrid
    }
}

/// The event control at the head of a body: an entry block that does nothing but evaluate pure
/// values and then waits, with no other suspension anywhere.
fn entry_wait(body: &Body) -> Option<(&EventExpr, BlockId)> {
    let b = &body.blocks[body.entry];
    if b.ops.iter().any(|v| body.values[*v].op.has_effect()) {
        return None;
    }
    let Terminator::Wait { event, resume } = &b.term else {
        return None;
    };
    let suspending = body
        .blocks
        .iter()
        .filter(|x| x.term.is_suspending())
        .count();
    (suspending == 1).then_some((event, *resume))
}

/// Analyse one process.
pub fn analyze_proc(env: Env<'_>, sums: &Summaries, p: &Process, id: ProcId) -> Unit {
    let body = &env.d.defs[env.def].bodies[p.body];
    let fp = scan_body(env, Ctx::Def, body, sums);
    let mut watches: Vec<Watch> = Vec::new();
    let class = match p.kind {
        ProcKind::ContAssign => UnitClass::Comb,
        ProcKind::Initial => UnitClass::Initial,
        ProcKind::Final => UnitClass::Final,
        ProcKind::AlwaysComb => UnitClass::Comb,
        ProcKind::AlwaysLatch => UnitClass::Latch,
        // Runs in the Preponed region, outside any static schedule.
        ProcKind::Preponed | ProcKind::Observed | ProcKind::Reactive | ProcKind::Postponed => {
            UnitClass::Timed
        }
        ProcKind::Always | ProcKind::AlwaysFF => match &p.sens {
            Sensitivity::Explicit(ev) => {
                watches = event_watches(env, Ctx::Def, body, ev, sums);
                classify_event(&watches)
            }
            Sensitivity::Implicit => {
                if body.may_suspend() {
                    UnitClass::Timed
                } else {
                    UnitClass::Comb
                }
            }
            Sensitivity::None => match entry_wait(body) {
                Some((ev, _)) => {
                    watches = event_watches(env, Ctx::Def, body, ev, sums);
                    classify_event(&watches)
                }
                None => UnitClass::Timed,
            },
        },
    };
    // `always @(a or b) q <= f(a, b);` -- a level-sensitive process that only writes non-blocking
    // is not combinational logic: its writes land in the NBA region, one delta after the
    // change. It is a clocked process triggered by value changes (and, like any `always @(x)` that
    // Verilator cannot make combinational, it does not run at time zero without a change).
    let waits_only_at_entry = match &p.sens {
        Sensitivity::Explicit(_) => !body.may_suspend(),
        Sensitivity::None => entry_wait(body).is_some(),
        Sensitivity::Implicit => false,
    };
    // Bits the body only uses as private temporaries (a loop counter `for (ii = 0; ..)`): its
    // blocking writes to them are not observable, so they do not make the block combinational.
    let (temps, covered) = private_temps(
        env,
        Ctx::Def,
        body,
        &fp.reads_fn.union(&fp.reads_task).union(&fp.writes_callee),
        !fp.flags.opaque_calls,
    );
    let class = if class == UnitClass::Level
        && waits_only_at_entry
        && !fp.writes_n.is_empty()
        && fp.writes_b.subtract(&temps).is_empty()
        && fp.forced.is_empty()
    {
        UnitClass::Clocked
    } else if class == UnitClass::Hybrid
        && hybrid_clocked_enabled()
        && !fp.writes_n.is_empty()
        && fp.writes_b.subtract(&temps).is_empty()
        && fp.forced.is_empty()
    {
        // `always @(negedge clk or a or b)` that only writes non-blocking: edges and value changes
        // are all triggers of one clocked process (LRM 9.4.2: the event expression is an `or` of
        // its terms), as for the level-only form above. Its suspensions, if any, are judged by
        // the scheduler (`carc-schedule` `def_facts`): the same prefix-plus-continuation split as
        // an edge-only body, in which the level terms re-trigger the process only while it is at
        // its top wait.
        UnitClass::Clocked
    } else {
        class
    };
    let must = if class.is_comb_like() && p.kind != ProcKind::ContAssign {
        let callee = fp.reads_fn.union(&fp.reads_task).union(&fp.writes_callee);
        must_writes(
            env,
            Ctx::Def,
            body,
            (!fp.flags.opaque_calls).then_some(&callee),
        )
    } else {
        AccessSet::new()
    };
    let mut unit = finish_unit(
        env,
        UnitOrigin::Proc(id),
        Some(p.kind),
        class,
        p.loc,
        fp,
        watches,
        Some(&p.sens),
    );
    unit.must_writes = must;
    unit.temps = temps;
    unit.covered = covered;
    if class.is_comb_like() {
        set_deps(&mut unit, write_deps(env, Ctx::Def, body));
    }
    unit
}

/// Analyse a port-connection body of this Definition.
pub fn analyze_conn(env: Env<'_>, sums: &Summaries, origin: UnitOrigin, body: &Body) -> Unit {
    let fp = scan_body(env, Ctx::Def, body, sums);
    let mut unit = finish_unit(
        env,
        origin,
        None,
        UnitClass::Comb,
        SrcLoc::NONE,
        fp,
        vec![],
        None,
    );
    set_deps(&mut unit, write_deps(env, Ctx::Def, body));
    unit
}

fn set_deps(unit: &mut Unit, d: Option<CombDeps>) {
    if let Some(d) = d {
        unit.write_deps = Some(d.stores);
        unit.control_reads = Some(d.control);
    }
}

#[allow(clippy::too_many_arguments)]
fn finish_unit(
    _env: Env<'_>,
    origin: UnitOrigin,
    kind: Option<ProcKind>,
    class: UnitClass,
    loc: SrcLoc,
    fp: Footprint,
    watches: Vec<Watch>,
    sens: Option<&Sensitivity>,
) -> Unit {
    let reads = fp.reads_all();
    let writes = fp.writes_all();
    let trigger = match class {
        UnitClass::Comb | UnitClass::Latch => match (kind, sens) {
            (Some(ProcKind::AlwaysComb | ProcKind::AlwaysLatch), _) => fp
                .reads_trig
                .union(&fp.reads_fn)
                .subtract(&writes)
                .subtract(&fp.forced),
            // `@*`: direct reads only; written-and-read variables stay in (LRM 9.4.2.2).
            (Some(ProcKind::Always | ProcKind::AlwaysFF), _) => fp.reads_trig.clone(),
            _ => reads.clone(),
        },
        UnitClass::Level | UnitClass::Hybrid | UnitClass::Clocked => {
            let mut b = crate::access::AccessBuf::default();
            for w in &watches {
                b.extend_set(&w.acc);
            }
            b.finish()
        }
        _ => AccessSet::new(),
    };
    let incomplete = fp.flags.opaque_calls;
    Unit {
        origin,
        kind,
        class,
        loc,
        reads,
        trigger,
        writes,
        writes_nba: fp.writes_n.clone(),
        must_writes: AccessSet::new(),
        temps: AccessSet::new(),
        covered: AccessSet::new(),
        write_deps: None,
        control_reads: None,
        forced: fp.forced.clone(),
        watches,
        flags: fp.flags,
        cost: fp.cost,
        clocks: Vec::new(),
        async_resets: Vec::new(),
        incomplete,
    }
}

/// For an edge-sensitive process: the reads that decide its first branch after the wake-up,
/// used to recognise asynchronous resets.
pub fn first_branch_reads(env: Env<'_>, sums: &Summaries, body: &Body) -> AccessSet {
    // Start after the entry wait if there is one.
    let mut cur = match entry_wait(body) {
        Some((_, resume)) => resume,
        None => body.entry,
    };
    for _ in 0..16 {
        let b = &body.blocks[cur];
        match &b.term {
            Terminator::Jump(n) => cur = *n,
            Terminator::Branch { cond, .. } => {
                return value_cone_reads(env, Ctx::Def, body, *cond, sums);
            }
            Terminator::Switch { value, .. } => {
                return value_cone_reads(env, Ctx::Def, body, *value, sums);
            }
            _ => break,
        }
    }
    AccessSet::new()
}
