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
    /// `reads` with constant bit selects narrowed to the selected bits (only with
    /// the default, `CARC_NO_SLICE_MARKS` turns it off: `None`); the schedule never looks at it.
    pub reads_narrow: Option<AccessSet>,
    /// The bits whose change triggers it: the LRM sensitivity (9.2.2.2.1 for `always_comb`,
    /// 9.4.2.2 for `@*`, every read for continuous assignments, the event terms otherwise).
    pub trigger: AccessSet,
    /// Everything it writes procedurally or continuously (blocking and non-blocking).
    pub writes: AccessSet,
    /// The non-blocking subset.
    pub writes_nba: AccessSet,
    /// The blocking subset (`writes` minus `writes_nba` cannot tell bits written both ways apart).
    pub writes_blk: AccessSet,
    /// What the unit reads as data: `reads` without the cells it only waits on (the event
    /// controls and wait conditions of its body).
    pub reads_data: AccessSet,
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
            reads_narrow: self.reads_narrow.as_ref().map(|c| c.map_slots(f)),
            trigger: self.trigger.map_slots(f),
            writes: self.writes.map_slots(f),
            writes_nba: self.writes_nba.map_slots(f),
            writes_blk: self.writes_blk.map_slots(f),
            reads_data: self.reads_data.map_slots(f),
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
pub(crate) fn entry_wait(body: &Body) -> Option<(&EventExpr, BlockId)> {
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
    let mut fp = scan_body(env, Ctx::Def, body, sums);
    // A Preponed/Observed/Reactive/Postponed process wakes on its explicit event, which is not a
    // wait of its body: the footprint does not see it. It observes the event cells all the same
    // (dead-logic elimination must keep the combinational step that drives a gated clock a
    // Reactive assertion waits on; the old lowering of an assertion on a latch-gated clock
    // reported nothing natively, lane v9-svast3). Only `reads` grows: not the data reads.
    if matches!(
        p.kind,
        ProcKind::Preponed | ProcKind::Observed | ProcKind::Reactive | ProcKind::Postponed
    ) && let Sensitivity::Explicit(ev) = &p.sens
    {
        for w in event_watches(env, Ctx::Def, body, ev, sums) {
            fp.reads_direct = fp.reads_direct.union(&w.acc).union(&w.iff_reads);
            fp.reads_nd = fp.reads_nd.union(&w.acc).union(&w.iff_reads);
        }
    }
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
    // a forced variable is never a private temporary
    let (temps, covered) = if fp.forced.is_empty() {
        (temps, covered)
    } else {
        (temps.subtract(&fp.forced), covered.subtract(&fp.forced))
    };
    // `assert final (..) else $warning(..)` of an `always_comb` that the native generator rewrote
    // to `always_ff @(a or b)` (`carc-codegen-native` `nbalatch`): it writes nothing, only reports,
    // and is a clocked process triggered by value changes like the non-blocking form below.
    let observer = class == UnitClass::Level
        && p.kind == ProcKind::AlwaysFF
        && waits_only_at_entry
        && fp.writes_n.is_empty()
        && fp.writes_b.subtract(&temps).is_empty()
        && fp.flags.side_effects
        && fp.forced.is_empty();
    let class = if class == UnitClass::Level
        && waits_only_at_entry
        && ((!fp.writes_n.is_empty()
            && fp.writes_b.subtract(&temps).is_empty()
            && fp.forced.is_empty())
            || observer)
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
        reads_narrow: crate::footprint::slice_marks().then(|| fp.reads_narrow_all()),
        trigger,
        writes,
        writes_nba: fp.writes_n.clone(),
        writes_blk: fp.writes_b.clone(),
        reads_data: fp.reads_trig.union(&fp.reads_fn).union(&fp.reads_task),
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

/// The Level-sensitive latch of a clock gate (`always @(CK, en) if (!CK) en_ff = en;`) is a plain
/// latch unit (lane v8-veer).
///
/// A `Level` unit is wrapped in a memo of its event terms and called out of line: it runs its body
/// only when a term changed since its last call, and the static evaluation calls it whenever its
/// cluster ran. For a body that is a function of its event terms alone this is the cost of a
/// compare against the thing the dirty marks already know. Such a body can be a plain unit, run
/// whenever one of its reads moved.
///
/// Exact when all hold: the body does nothing but store (no call, no system task, no suspension,
/// no non-blocking write, no `force`), it reads only its event terms and no variable it writes, it
/// is a pure function of the terms (`carc_ir::runs_at_time0`: Verilator itself makes such a
/// process combinational, `V3Active` `m_canBeComb`, so it runs at time zero), and nothing else
/// writes what it writes (no other unit of the Definition, not a port or net, not `public`, not
/// written through a hierarchical reference anywhere). Then running the body again with unchanged
/// reads stores the same values (or nothing), so a run that the memo would have skipped changes
/// nothing, and a run is never missed: the reads are among the terms.
///
/// `CARC_NO_LATCH_GATE=1` keeps every such unit a `Level` unit (A/B). Returns the number promoted.
/// Size no longer decides (lane v8-memo): a body bigger than `CARC_LATCH_MAX=<n>` IR values stays a
/// memoised `Level` unit (set it to 32 for the v8-nvdla5 rule). The old cap (24, then 32) kept
/// XuanTie-E902's FSM blocks memoised because lifting it cost +42 % instructions, but the cost was
/// not the size: a few promoted blocks sat on a combinational loop, and the loop's settle passes
/// then ran their whole bodies every time (see `on_loop` below, `docs/spikes/v8-memo.md`).
fn latch_max_values() -> usize {
    std::env::var("CARC_LATCH_MAX")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX)
}

/// Only with a `CARC_LATCH_MAX` below the body size: such a body is still promoted when it has
/// many event terms (terms >= values / ratio), the shape of NVDLA's CMAC
/// `always @(x0 or x1 .. or x128)` blocks. `CARC_LATCH_TERMS=<n>` sets the ratio (default 2; 0
/// turns the rule off).
fn latch_term_ratio() -> usize {
    std::env::var("CARC_LATCH_TERMS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2)
}

fn body_size(env: Env<'_>, u: &Unit) -> usize {
    match u.origin {
        UnitOrigin::Proc(p) => {
            let df = &env.d.defs[env.def];
            df.bodies[df.procs[p].body].values.len()
        }
        _ => 0,
    }
}

pub fn promote_level_latches(env: Env<'_>, units: &mut IndexVec<UnitId, Unit>) -> usize {
    if std::env::var_os("CARC_NO_LATCH_GATE").is_some() {
        return 0;
    }
    let df = &env.d.defs[env.def];
    let mut cand: Vec<UnitId> = Vec::new();
    for (id, u) in units.iter_enumerated() {
        let UnitOrigin::Proc(p) = u.origin else {
            continue;
        };
        let pr = &df.procs[p];
        let Sensitivity::Explicit(ev) = &pr.sens else {
            continue;
        };
        let reject = if u.class != UnitClass::Level {
            Some("not a Level unit")
        } else if pr.kind != ProcKind::Always {
            Some("not an `always`")
        } else if u.watches.is_empty()
            || !u
                .watches
                .iter()
                .all(|w| w.edge == Edge::Change && w.iff_reads.is_empty())
        {
            Some("an edge or `iff` term")
        } else if u.flags.suspends
            || u.flags.side_effects
            || u.flags.opaque_calls
            || u.flags.dpi
            || u.flags.dpi_call
            || u.flags.forces
            || u.flags.forks
            || u.flags.finishes
        {
            Some("calls, system tasks or suspends")
        } else if !u.writes_nba.is_empty() || !u.forced.is_empty() {
            Some("non-blocking write or force")
        } else if u.writes.is_empty() {
            Some("writes nothing")
        } else if u.reads.overlaps(&u.writes) {
            Some("reads what it writes")
        } else if !u.reads.subtract(&u.trigger).is_empty() {
            Some("reads outside its event terms")
        } else {
            None
        };
        if let Some(why) = reject {
            if why != "not a Level unit" && std::env::var_os("CARC_LATCH_LOG").is_some() {
                eprintln!("LATCH reject {id:?}: {why}");
            }
            continue;
        }
        let body = &df.bodies[pr.body];
        if body.values.len() > latch_max_values()
            && u.watches.len() * latch_term_ratio() < body.values.len()
        {
            if std::env::var_os("CARC_LATCH_LOG").is_some() {
                eprintln!(
                    "LATCH big {id:?}: {} values, {} terms",
                    body.values.len(),
                    u.watches.len()
                );
            }
            continue;
        }
        let time0 = carc_ir::runs_at_time0(df, body, ev, |c| match c {
            Callee::Func(f) => df.funcs[*f].kind == FuncKind::Task,
            _ => true,
        });
        if !time0 {
            continue;
        }
        // what it writes: plain variables of the Definition
        // (an `output` port and a plain `wire` count when nothing else drives them: the parent only
        // reads a port, and the one-writer rule below covers the other units of the Definition and
        // every hierarchical write. Flattening makes NVDLA's booth encoders write `output reg`
        // ports and the `wire` they connect to; `CARC_NO_LATCH_PORTS=1` keeps them Level units.)
        let ports = std::env::var_os("CARC_NO_LATCH_PORTS").is_none();
        let plain = u.writes.iter().all(|a| {
            let info = &env.slots.slots[a.slot];
            matches!(
                (&info.kind, &info.var_kind),
                (
                    crate::slots::SlotKind::Var(v),
                    Some(VarKind::Variable { .. })
                ) if !df.vars[*v].attrs.public
            ) && !info.constant
                || ports
                    && matches!(
                        (&info.kind, &info.var_kind),
                        (
                            crate::slots::SlotKind::Var(v),
                            Some(VarKind::Net {
                                kind: NetKind::Wire | NetKind::Uwire,
                                resolution: Resolution::Wire
                            })
                        ) if !df.vars[*v].attrs.public && !df.vars[*v].attrs.proc_tri
                    )
                    && !info.constant
                || ports
                    && matches!(
                        (&info.kind, &info.var_kind),
                        (
                            crate::slots::SlotKind::Var(v),
                            Some(VarKind::Port {
                                dir: carc_ir::PortDir::Output
                            })
                        ) if !df.vars[*v].attrs.public && !df.vars[*v].attrs.proc_tri
                    )
                    && !info.constant
        });
        if plain {
            cand.push(id);
        } else if std::env::var_os("CARC_LATCH_LOG").is_some() {
            let w: Vec<String> = u
                .writes
                .iter()
                .map(|a| {
                    let i = &env.slots.slots[a.slot];
                    format!(
                        "{}:{:?}",
                        env.slots.name(env.d, env.def, a.slot),
                        i.var_kind.as_ref().map(|k| match k {
                            VarKind::Port { dir } => format!("port {dir:?}"),
                            VarKind::Net { .. } => "net".to_string(),
                            VarKind::Variable { .. } => "var".to_string(),
                            VarKind::Param { .. } => "param".to_string(),
                        })
                    )
                })
                .collect();
            eprintln!("LATCH notplain {id:?} {w:?}");
        }
    }
    if cand.is_empty() {
        return 0;
    }
    // one writer per slot among the units of the Definition
    let mut writers: std::collections::HashMap<SlotId, u32> = std::collections::HashMap::new();
    for u in units.iter() {
        let mut slots: Vec<SlotId> = u
            .writes
            .iter()
            .chain(u.forced.iter())
            .chain(u.writes_nba.iter())
            .map(|a| a.slot)
            .collect();
        slots.sort_unstable();
        slots.dedup();
        for s in slots {
            *writers.entry(s).or_default() += 1;
        }
    }
    // variables any body writes through a hierarchical reference (by index: conservative)
    let mut hier: std::collections::HashSet<VarId> = std::collections::HashSet::new();
    for def in env.d.defs.iter() {
        for body in def.bodies.iter() {
            for v in body.values.iter() {
                if let Op::Write { place, .. } = &v.op {
                    let mut roots: Vec<&Place> = Vec::new();
                    match place {
                        Place::Concat(ps) => roots.extend(ps.iter().filter_map(|p| p.root())),
                        p => roots.extend(p.root()),
                    }
                    for r in roots {
                        if let Place::Hier(_, var) = r {
                            hier.insert(*var);
                        }
                    }
                }
            }
        }
    }
    // A unit on a combinational loop stays a memoised Level unit: the loop is settled by running
    // its members until nothing moves, and a promoted member runs its whole body on every pass
    // where the memo lets only a changed pass through (XuanTie-E902: promoting the register-file
    // and clock-aligner blocks that sit on a loop made one settle loop 39 % of all instructions).
    // `CARC_LATCH_ON_LOOPS=1` promotes them anyway (A/B).
    let on_loop: std::collections::HashSet<UnitId> =
        if std::env::var_os("CARC_LATCH_ON_LOOPS").is_some() {
            Default::default()
        } else {
            crate::comb::CombGraph::build(units)
                .cycles
                .iter()
                .flat_map(|c| c.units.iter().copied())
                .collect()
        };
    let mut n = 0;
    for id in cand {
        if on_loop.contains(&id) {
            if std::env::var_os("CARC_LATCH_LOG").is_some() {
                eprintln!("LATCH loop {id:?}: on a combinational loop, stays a Level unit");
            }
            continue;
        }
        let u = &units[id];
        let single = u
            .writes
            .iter()
            .all(|a| writers.get(&a.slot).copied() == Some(1));
        let hier_free = u
            .writes
            .iter()
            .all(|a| match &env.slots.slots[a.slot].kind {
                crate::slots::SlotKind::Var(v) => !hier.contains(v),
                _ => false,
            });
        if std::env::var_os("CARC_LATCH_LOG").is_some() {
            eprintln!(
                "LATCH cand def {} {id:?} single {single} hier_free {hier_free} body {} terms {} writes {:?}",
                env.def.index(),
                body_size(env, &units[id]),
                u.watches.len(),
                u.writes
                    .iter()
                    .map(|a| (a.slot, writers.get(&a.slot).copied()))
                    .collect::<Vec<_>>()
            );
        }
        if single && hier_free {
            units[id].class = UnitClass::Latch;
            n += 1;
        }
    }
    n
}
