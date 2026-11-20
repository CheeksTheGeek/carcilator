// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Schedule construction. See the crate documentation for the rule it implements.
//!
//! Everything below runs over the design-wide view ([`carc_analyze::global`]): a node is an
//! `(instance, unit)` pair and storage is a cell. What depends only on a Definition's body
//! (the intrinsic reasons, the clock event, the latch hazard) is computed once per Definition and
//! copied to its instances; what depends on the instance (which cell a variable is, who else
//! drives it, where it sits in the order) is computed on the design-wide graphs.

use crate::model::*;
use carc_analyze::comb::consumed;
use carc_analyze::drivers::ConflictKind;
use carc_analyze::global::{CellId, CellKind, GlobalView};
use carc_analyze::slots::Ctx;
use carc_analyze::{
    Access, AccessSet, Analysis, DefAnalysis, SlotId, Unit, UnitClass, UnitId, UnitOrigin,
};
use carc_ir::*;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

mod proof;

/// What is decided by a Definition's bodies alone, per unit.
struct DefFacts<'d> {
    /// Intrinsic reasons.
    why: Vec<Vec<DynReason>>,
    /// The event control of a clocked unit, when its watches line up with it.
    events: Vec<Option<&'d EventExpr>>,
    /// A combinational process that may keep state (does not assign everything on every path).
    hazard: Vec<bool>,
}

/// Does a clocked unit only `force`/`release` variables the code generator holds as native fields
/// with a force mask (`SchedOptions::static_force`)? Then it runs statically. A `force` of
/// anything else, a procedural `assign`, or a force in a callee keeps the unit event-driven.
/// `CARC_NO_FORCE_UNITS=1` switches the rule off.
fn forces_are_static(
    d: &Design,
    da: &DefAnalysis,
    u: &carc_analyze::Unit,
    static_force: &HashSet<(usize, usize)>,
) -> bool {
    // (The follower of a `force`/`assign` site, a combinational `always @*` that re-applies the
    // expression, stays event-driven: a static comb unit that force-writes part of a variable
    // another comb unit drives is one dirty-driven step with that driver, which then runs again
    // at a `release` and overwrites the released value.)
    if static_force.is_empty()
        || u.class != UnitClass::Clocked
        || std::env::var_os("CARC_NO_FORCE_UNITS").is_some()
    {
        return false;
    }
    let Some((_, body)) = proc_body(d, da.def, u) else {
        return false;
    };
    let mut any = false;
    let dbg = |why: &str| {
        if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
            eprintln!("SCHED-FORCES not static: {why} (unit {:?})", u.loc);
        }
    };
    for vd in body.values.iter() {
        match &vd.op {
            Op::Write {
                place,
                kind: WriteKind::Force | WriteKind::Release,
                ..
            } => {
                any = true;
                let Some(Place::Var(v)) = place.root() else {
                    dbg("force of a place that is not a plain variable");
                    return false;
                };
                if !static_force.contains(&(da.def.index(), v.index())) {
                    dbg(&format!(
                        "forced variable {:?} is not a native field with a force mask",
                        d.defs[da.def].vars[*v].name
                    ));
                    return false;
                }
            }
            Op::Write {
                kind: WriteKind::ProcAssign | WriteKind::ProcDeassign,
                ..
            } => {
                dbg("procedural assign");
                return false;
            }
            Op::Call { .. } => {
                dbg("call");
                return false;
            }
            _ => {}
        }
    }
    any
}

fn def_facts<'d>(
    d: &'d Design,
    da: &DefAnalysis,
    split: bool,
    static_force: &HashSet<(usize, usize)>,
) -> DefFacts<'d> {
    let n = da.units.len();
    let mut why: Vec<Vec<DynReason>> = vec![Vec::new(); n];
    let mut events: Vec<Option<&EventExpr>> = vec![None; n];
    let mut hazard = vec![false; n];
    let mut add = |i: usize, r: DynReason| {
        if !why[i].contains(&r) {
            why[i].push(r);
        }
    };
    for (uid, u) in da.units.iter_enumerated() {
        let i = uid.index();
        match u.class {
            UnitClass::Timed => {
                if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                    eprintln!(
                        "SCHED-TIMED unit {i} kind={:?} origin={:?} nwrites={}",
                        u.kind,
                        u.origin,
                        !u.writes.is_empty()
                    );
                }
                add(i, DynReason::Timed)
            }
            UnitClass::Hybrid => add(i, DynReason::Hybrid),
            UnitClass::Clocked | UnitClass::Level => {
                // the entry wait is the only suspension a clocked or level unit may have
                if let Some((pr, body)) = proc_body(d, da.def, u) {
                    let extra = match &pr.sens {
                        // A clocked body whose only extra suspensions are `#d` and `@(..)` is
                        // split by the code generator into a static prefix and an event-driven
                        // continuation (`docs/static-coverage.md` section 4); the generator
                        // sends the unit back to the event kernel when it cannot. Only an
                        // executor with a boundary (the native one) can resume a continuation.
                        Sensitivity::Explicit(_) => {
                            body.may_suspend()
                                && !(u.class == UnitClass::Clocked
                                    && split
                                    && body.blocks.iter().all(|b| {
                                        !b.term.is_suspending()
                                            || matches!(
                                                b.term,
                                                Terminator::Delay { .. } | Terminator::Wait { .. }
                                            )
                                    }))
                        }
                        _ => {
                            body.blocks
                                .iter()
                                .filter(|b| b.term.is_suspending())
                                .count()
                                > 1
                        }
                    };
                    if extra {
                        add(i, DynReason::Suspends);
                    }
                }
            }
            _ => {
                if u.flags.suspends {
                    add(i, DynReason::Suspends);
                }
            }
        }
        if u.flags.forks {
            add(i, DynReason::Forks);
        }
        if u.flags.forces && !forces_are_static(d, da, u, static_force) {
            add(i, DynReason::Forces);
        }
        if u.flags.dpi {
            add(i, DynReason::Dpi);
        }
        if u.incomplete {
            if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                eprintln!("SCHED-INCOMPLETE unit {i} (analysis: callee or access not modelled)");
            }
            add(i, DynReason::Incomplete);
        }
        if let Some((pr, body)) = proc_body(d, da.def, u) {
            let delayed_nba = body.values.iter().any(|v| {
                matches!(
                    v.op,
                    Op::Write {
                        kind: WriteKind::NonBlocking { delay: Some(_) },
                        ..
                    }
                )
            });
            // A clocked body whose delayed non-blocking writes (`q <= #1 d`) only queue an update for
            // later does not suspend: an executor with a boundary (the native one) samples the value
            // in the static unit and lands the update through the kernel's timed queue
            // (`docs/static-coverage.md` section 5). `CARC_NO_DLY_STATIC=1` keeps such a unit
            // event-driven.
            let static_dly = split
                && matches!(u.class, UnitClass::Clocked)
                && std::env::var_os("CARC_NO_DLY_STATIC").is_none();
            if delayed_nba && !static_dly {
                add(i, DynReason::Suspends);
            }
            // The native generator samples a variable or a constant select of one (`stat.rs`
            // `trigger_expr`, `level_terms`): an event term on anything else keeps the unit dynamic.
            if matches!(u.class, UnitClass::Clocked | UnitClass::Level) {
                let ev = match &pr.sens {
                    Sensitivity::Explicit(ev) => Some(ev),
                    _ => match &body.blocks[body.entry].term {
                        Terminator::Wait { event, .. } => Some(event),
                        _ => None,
                    },
                };
                // A unit may wait on constant selects of a variable (`@(posedge clk[3])`,
                // `@(a[1:0])`): its sampling expression is the select.
                fn konst(body: &carc_ir::Body, v: carc_ir::ValueId) -> bool {
                    match &body.values[v].op {
                        Op::Const(carc_ir::Const::Bits(b)) => b.unknown.iter().all(|u| *u == 0),
                        Op::Bin(
                            carc_ir::BinOp::Add | carc_ir::BinOp::Sub | carc_ir::BinOp::Mul,
                            a,
                            b,
                        ) => konst(body, *a) && konst(body, *b),
                        Op::ZExt(a) | Op::SExt(a) | Op::Trunc(a) | Op::Cast(a) => konst(body, *a),
                        _ => false,
                    }
                }
                fn plain_sel(pl: &Place, body: &carc_ir::Body) -> bool {
                    match pl {
                        Place::Var(_) => true,
                        Place::Hier(h, _) => matches!(h.root, HierRoot::Up(0)),
                        Place::Index(b, i) | Place::Slice(b, i, _, _) => {
                            konst(body, *i) && plain_sel(b, body)
                        }
                        _ => false,
                    }
                }
                let plain = |pl: &Place| plain_sel(pl, body);
                if ev.is_some_and(|ev| ev.terms.iter().any(|t| !plain(&t.place))) {
                    if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                        eprintln!(
                            "SCHED-INCOMPLETE unit {i} (event term is not a variable or constant select)"
                        );
                    }
                    add(i, DynReason::Incomplete);
                }
            }
            if u.class == UnitClass::Clocked {
                let ev = match &pr.sens {
                    Sensitivity::Explicit(ev) => Some(ev),
                    _ => match &body.blocks[body.entry].term {
                        Terminator::Wait { event, .. } => Some(event),
                        _ => None,
                    },
                };
                match ev {
                    Some(ev) if ev.terms.len() == u.watches.len() => events[i] = Some(ev),
                    _ => {
                        if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                            eprintln!(
                                "SCHED-INCOMPLETE unit {i} (event terms differ from the watched cells)"
                            );
                        }
                        add(i, DynReason::Incomplete)
                    }
                }
            }
            let proc_comb =
                u.class.is_comb_like() && u.kind.is_some_and(|k| k != ProcKind::ContAssign);
            if proc_comb {
                let left = u.writes.subtract(&u.must_writes);
                hazard[i] = !left.is_empty();
                if hazard[i] && std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                    let l: Vec<String> = left
                        .iter()
                        .take(4)
                        .map(|a| {
                            format!(
                                "{}[{}..{}{}]",
                                da.slots.name(d, da.def, a.slot),
                                a.lo,
                                a.hi,
                                if a.exact { "" } else { "~" }
                            )
                        })
                        .collect();
                    eprintln!("SCHED-HAZARD unit {i} not written on every path: {l:?}");
                }
            }
        }
        if u.class.is_comb_like() {
            if !u.writes_nba.is_empty() {
                add(i, DynReason::NbaInComb);
            }
            if u.flags.side_effects {
                add(i, DynReason::SideEffectsInComb);
            }
        }
    }
    DefFacts {
        why,
        events,
        hazard,
    }
}

/// The dependence nodes of a loop (writes, reads) and the index in the member list of each node's unit.
type LoopNodes = (Vec<(AccessSet, AccessSet)>, Vec<usize>);

/// `CARC_NO_LATCH_RULE=1` (experiment, `docs/spikes/v8-settle.md`): no latch or loop is made
/// dynamic by `LatchGlitch`; every one is placed statically.
fn latch_rule_off() -> bool {
    std::env::var_os("CARC_NO_LATCH_RULE").is_some()
}

/// `CARC_NO_SETTLE=1` (A/B switch): a latch or loop that can keep state and is fed by combinational
/// logic is event-driven, as before the settle rule (`docs/spikes/v8-settle.md`).
fn settle_enabled() -> bool {
    std::env::var_os("CARC_NO_SETTLE").is_none()
}

/// `CARC_NO_LOOP_SPLIT=1` makes a glitching loop that cannot be proven dynamic as a whole (A/B runs).
/// `CARC_ARRAY_LOOP_SETTLE=1` (generation time): a loop through an unpacked array is kept dynamic
/// as a whole, as before the dirty-driven loop steps of the code generator (`stat.rs`).
fn array_loop_settle() -> bool {
    std::env::var_os("CARC_ARRAY_LOOP_SETTLE").is_some()
}

fn loop_split_enabled() -> bool {
    std::env::var_os("CARC_NO_LOOP_SPLIT").is_none()
}

/// `CARC_NO_FOLLOWER_PRIVATE=1`: the reads of a force follower make the operands observable again.
fn follower_reads_counted() -> bool {
    std::env::var_os("CARC_NO_FOLLOWER_PRIVATE").is_some()
}

/// A loop cut down to the units on bit-level feedback paths (`Sched::loop_groups`).
struct CycleSplit {
    /// Group of each unit (by global unit index) that lies on a feedback path.
    group_of: HashMap<usize, usize>,
    /// The group is stateless with one fixed point (`unique_fixpoint`): its members may run as
    /// ordinary dirty-driven steps.
    proved: Vec<bool>,
    /// The group is static (proved, settled, or it sees no glitching input).
    ok: Vec<bool>,
    /// Every member of the group is stateless or an idempotent latch (`Sched::idempotent`): the
    /// group may run as triggered, dirty-driven steps with no uniqueness proof.
    idem: Vec<bool>,
}

/// `CARC_NO_SPLIT=1` keeps clocked bodies that suspend on the event kernel (A/B runs).
fn split_units_enabled() -> bool {
    std::env::var_os("CARC_NO_SPLIT").is_none()
}

fn proc_body<'d>(d: &'d Design, def: DefId, u: &Unit) -> Option<(&'d Process, &'d Body)> {
    let UnitOrigin::Proc(p) = u.origin else {
        return None;
    };
    let def = &d.defs[def];
    let pr = &def.procs[p];
    Some((pr, &def.bodies[pr.body]))
}

pub(crate) fn schedule_design(d: &Design, a: &Analysis, o: &SchedOptions) -> Schedule {
    let g = &a.global;
    let facts: Vec<DefFacts> = a
        .defs
        .iter()
        .collect::<Vec<_>>()
        .par_iter()
        .map(|da| def_facts(d, da, o.boundary && split_units_enabled(), &o.static_force))
        .collect();
    let mut pkg_inits = Vec::new();
    for (pid, p) in d.packages.iter_enumerated() {
        for (vid, v) in p.vars.iter_enumerated() {
            if v.init.is_some() {
                pkg_inits.push((pid, vid));
            }
        }
    }
    let mut sb = Sched {
        d,
        a,
        g,
        o,
        facts: &facts,
        why: Vec::new(),
        settled: Vec::new(),
        sym: Default::default(),
        layout: Default::default(),
    };
    sb.run(pkg_inits)
}

fn roots<'p>(p: &'p Place, out: &mut Vec<&'p Place>) {
    match p {
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => roots(b, out),
        Place::Concat(ps) => ps.iter().for_each(|q| roots(q, out)),
        Place::Var(_) | Place::Hier(..) | Place::Pkg(..) | Place::ClassField(..) => out.push(p),
        _ => {}
    }
}

fn value_free(p: &Place) -> bool {
    match p {
        Place::Var(_) | Place::Hier(..) | Place::Pkg(..) => true,
        Place::Field(b, _) => value_free(b),
        _ => false,
    }
}

fn overlaps(a: &Access, b: &Access) -> bool {
    a.slot == b.slot && a.lo < b.hi && b.lo < a.hi
}

fn all_accesses(u: &Unit) -> impl Iterator<Item = &Access> {
    u.reads
        .iter()
        .chain(u.writes.iter())
        .chain(u.trigger.iter())
        .chain(u.forced.iter())
        .chain(u.watches.iter().flat_map(|w| w.iff_reads.iter()))
}

struct Sched<'a> {
    d: &'a Design,
    a: &'a Analysis,
    g: &'a GlobalView,
    o: &'a SchedOptions,
    facts: &'a [DefFacts<'a>],
    /// Reasons per global unit.
    why: Vec<Vec<DynReason>>,
    /// Units that the old latch/loop rule kept dynamic and the settle rule makes static.
    settled: Vec<bool>,
    /// Symbolic forms of units, per `(Definition, unit)` (see `proof.rs`).
    sym: proof::SymCache,
    /// Type sizes, computed on first use (`proof.rs`).
    layout: std::cell::OnceCell<carc_analyze::layout::Layout>,
}

/// Which cells and combinational units may be stale for event-driven code (see `Sched::run`).
struct Fresh {
    cell: Vec<bool>,
    unit: Vec<bool>,
    /// Units that became fresh since the caller last looked.
    newly: Vec<usize>,
}

impl Fresh {
    fn new(ncells: usize, nunits: usize) -> Fresh {
        Fresh {
            cell: vec![false; ncells],
            unit: vec![false; nunits],
            newly: Vec::new(),
        }
    }

    /// `c` changes while event-driven code runs: the combinational units reading it, and what
    /// they write, are stale until the next evaluation.
    fn cell(
        &mut self,
        c: CellId,
        units: &carc_ir::IndexVec<UnitId, Unit>,
        readers: &HashMap<CellId, Vec<(usize, Access)>>,
    ) {
        let mut work = vec![c];
        while let Some(c) = work.pop() {
            if std::mem::replace(&mut self.cell[c.index()], true) {
                continue;
            }
            for (r, _) in readers.get(&c).into_iter().flatten() {
                let u = &units[UnitId::new(*r)];
                if u.class.is_comb_like() && !std::mem::replace(&mut self.unit[*r], true) {
                    self.newly.push(*r);
                    work.extend(u.writes.iter().map(|a| a.slot));
                }
            }
        }
    }
}

impl<'a> Sched<'a> {
    fn add(&mut self, u: usize, r: DynReason) {
        if !self.why[u].contains(&r) {
            self.why[u].push(r);
        }
    }

    /// May event-driven code and the static schedule share this cell through the boundary?
    fn crosses(&self, c: CellId) -> bool {
        if !self.o.boundary {
            return false;
        }
        let info = &self.g.cells[c];
        let CellKind::Var(inst, v) = info.kind else {
            return false;
        };
        let def = self.d.insts[inst].def;
        if self.o.opaque.contains(&(def.index(), v.index())) {
            return false;
        }
        // a resolved net keeps its drivers in the kernel
        if let Some(VarKind::Net { resolution, .. }) = &info.var_kind
            && (*resolution != Resolution::Wire || self.g.drivers.of_slot(c).len() > 1)
        {
            return false;
        }
        true
    }

    fn unit(&self, i: usize) -> &'a Unit {
        &self.g.units[UnitId::new(i)]
    }

    fn uref(&self, i: usize) -> UnitRef {
        self.g.unit_ref(UnitId::new(i))
    }

    fn gid(&self, r: UnitRef) -> usize {
        self.g.gid(r).index()
    }

    /// The Definition's analysis of an instance's unit and the local unit.
    fn local(&self, i: usize) -> (&'a DefAnalysis, UnitRef) {
        let r = self.uref(i);
        (&self.a.defs[self.d.insts[r.inst].def], r)
    }

    /// The body of a unit (a process or a port connection).
    fn unit_body(&self, i: usize) -> Option<&'a Body> {
        let (da, r) = self.local(i);
        let u = &da.units[r.unit];
        let def = &self.d.defs[da.def];
        Some(match u.origin {
            UnitOrigin::Proc(p) => &def.bodies[def.procs[p].body],
            UnitOrigin::Conn { body, .. } => &def.bodies[body],
        })
    }

    /// Is the unit a plain copy (`Copy`) or a two-input AND (`And`) of one-bit variables?
    fn gate_shape(&self, i: usize) -> Option<bool> {
        let u = self.unit(i);
        if !u.class.is_comb_like() || u.writes.iter().count() != 1 {
            return None;
        }
        let one_bit = |a: &Access| a.hi - a.lo == 1;
        if !u.writes.iter().all(one_bit) || !u.reads.iter().all(one_bit) {
            return None;
        }
        let body = self.unit_body(i)?;
        let (mut reads, mut ands, mut writes) = (0, 0, 0);
        for v in body.values.iter() {
            match &v.op {
                Op::Read(Place::Var(_)) => reads += 1,
                Op::Write {
                    place: Place::Var(_),
                    kind: WriteKind::Blocking,
                    ..
                } => writes += 1,
                Op::Bin(BinOp::And | BinOp::LogAnd, ..) => ands += 1,
                _ => return None,
            }
        }
        match (reads, ands, writes, u.reads.iter().count()) {
            (1, 0, 1, 1) => Some(false),
            (2, 1, 1, 2) => Some(true),
            _ => None,
        }
    }

    /// The combinational writers of a cell (none: it is moved by event-driven or clocked code).
    fn comb_writers(&self, a: &Access) -> Vec<usize> {
        self.g
            .drivers
            .writers(a)
            .filter(|e| self.unit(e.unit.index()).class.is_comb_like())
            .map(|e| e.unit.index())
            .collect()
    }

    /// The bit a chain of plain one-bit copies starts from (a port connection or `assign a = b;`
    /// between two cells; the copy is exact: LRM 10.3 continuous assignment, 23.3.3 port
    /// connection with matching one-bit nets/variables). A bit with no single plain-copy driver
    /// is its own root.
    fn copy_root_bit(&self, a: &Access) -> Access {
        let mut a = *a;
        for _ in 0..32 {
            if a.hi - a.lo != 1 {
                break;
            }
            let step = {
                let mut ws = self.g.drivers.writers(&a);
                match (ws.next(), ws.next()) {
                    (Some(w), None) if w.acc.lo <= a.lo && a.hi <= w.acc.hi => {
                        self.plain_copy_source(w.unit.index())
                    }
                    _ => None,
                }
            };
            match step {
                Some(src) => a = src,
                None => break,
            }
        }
        a
    }

    /// The source bit of a unit that is exactly `dst = src` on one bit each (a variable or a
    /// hierarchical reference on either side), with nothing else in its body.
    fn plain_copy_source(&self, i: usize) -> Option<Access> {
        let u = self.unit(i);
        if !u.class.is_comb_like() || u.writes.iter().count() != 1 || u.reads.iter().count() != 1 {
            return None;
        }
        let (src, dst) = (u.reads.iter().next()?, u.writes.iter().next()?);
        if src.hi - src.lo != 1 || dst.hi - dst.lo != 1 || !src.exact || !dst.exact {
            return None;
        }
        let body = self.unit_body(i)?;
        let (mut reads, mut writes) = (0, 0);
        for v in body.values.iter() {
            match &v.op {
                Op::Read(Place::Var(_) | Place::Hier(..)) => reads += 1,
                // both ends are whole one-bit footprints, so a width change is the identity
                Op::ZExt(_) | Op::SExt(_) | Op::Trunc(_) | Op::Cast(_) => {}
                Op::Write {
                    place: Place::Var(_) | Place::Hier(..),
                    kind: WriteKind::Blocking,
                    ..
                } => writes += 1,
                _ => return None,
            }
        }
        (reads == 1 && writes == 1).then_some(*src)
    }

    /// Two clocked bodies that wait on the opposite edges of the same bits: they never run in the
    /// same time step, so neither the order of their side effects nor a blocking write one makes
    /// and the other reads is observable (Verilator orders `act`-region triggers by edge, never
    /// both at once). "The same bits" is decided on the roots of the plain-copy chains the
    /// watched bits are driven through: a clock passed down a port is a different cell with
    /// exactly the root's edges.
    fn opposite_edges(&self, a: &Unit, b: &Unit) -> bool {
        if a.class != UnitClass::Clocked || b.class != UnitClass::Clocked {
            return false;
        }
        let ([wa], [wb]) = (a.watches.as_slice(), b.watches.as_slice()) else {
            return false;
        };
        if !matches!(
            (wa.edge, wb.edge),
            (Edge::Pos, Edge::Neg) | (Edge::Neg, Edge::Pos)
        ) {
            return false;
        }
        if wa.acc == wb.acc {
            return true;
        }
        // A/B switch: the previous rule compared the cells themselves
        if std::env::var_os("CARC_NO_EDGE_ROOTS").is_some() {
            return false;
        }
        let root = |s: &AccessSet| {
            let mut v: Vec<(usize, u64, u64)> = s
                .iter()
                .map(|x| {
                    let r = self.copy_root_bit(x);
                    (r.slot.index(), r.lo, r.hi)
                })
                .collect();
            v.sort_unstable();
            v
        };
        root(&wa.acc) == root(&wb.acc)
    }

    /// The cell a chain of plain copies starts from.
    fn copy_root(&self, a: &Access) -> CellId {
        let mut a = *a;
        for _ in 0..32 {
            let ws = self.comb_writers(&a);
            if ws.len() == 1
                && self.gate_shape(ws[0]) == Some(false)
                && let Some(src) = self.unit(ws[0]).reads.iter().next()
            {
                a = *src;
            } else {
                break;
            }
        }
        a.slot
    }

    /// Does the unit keep state a re-run on unchanged inputs would change, state a user can see
    /// (`n = n + 1`, an accumulator, a static variable of a called function)? Not
    /// [`Self::idempotent`], and what it reads before writing is not only the elaborator's own
    /// bookkeeping (`__V*`: the epoch and pending counters of a deferred assertion in a
    /// combinational process, whose extra activations only flush the queue earlier).
    fn counts_its_runs(&self, i: usize) -> bool {
        if self.idempotent(i) {
            return false;
        }
        let u = self.unit(i);
        let exposed = u.reads.subtract(&u.covered);
        exposed
            .iter()
            .filter(|a| u.writes.overlaps_access(a))
            .any(|a| {
                let n = self.cell_name(a.slot);
                !n.rsplit('.').next().is_some_and(|l| l.starts_with("__V"))
            })
    }

    /// Does evaluating the unit again on the inputs it last saw leave its outputs as they are?
    /// A unit whose stores are functions of what it reads (its temporaries aside) does, whether
    /// or not it keeps state on some path: a latch `if (en) q = d` stores `d` again, or nothing.
    /// A unit that reads what it writes (`acc = acc ^ d`, a counter in `always_comb`) may not, and
    /// an evaluation nothing triggered would change its result.
    fn idempotent(&self, i: usize) -> bool {
        let u = self.unit(i);
        // per store: what decides it (through the unit's temporaries) is not something the unit
        // writes, so two evaluations on the same inputs store the same bits (a unit that writes
        // `v[1]` from `v[0]` of the same variable does not read what it writes)
        let closed = u
            .write_deps
            .as_ref()
            .and_then(|v| carc_analyze::footprint::inputs_through_temps(v, &u.covered));
        if closed.is_some_and(|v| v.iter().all(|(_, r, _)| !r.overlaps(&u.writes))) {
            return true;
        }
        let r = !u.reads.subtract(&u.covered).overlaps(&u.writes);
        if !r && std::env::var_os("CARC_IDEM_DEBUG").is_some() {
            let exposed = u.reads.subtract(&u.covered);
            let names: Vec<String> = exposed
                .iter()
                .filter(|a| u.writes.overlaps_access(a))
                .take(4)
                .map(|a| {
                    format!(
                        "{}[{}..{}{}]",
                        self.cell_name(a.slot),
                        a.lo,
                        a.hi,
                        if a.exact { "" } else { "~" }
                    )
                })
                .collect();
            let tn: Vec<String> = u
                .temps
                .iter()
                .take(6)
                .map(|a| format!("{}[{}..{}]", self.cell_name(a.slot), a.lo, a.hi))
                .collect();
            eprintln!(
                "IDEM-NO unit {i} {:?} reads-own {names:?} temps {tn:?} wd {}",
                u.origin,
                u.write_deps.is_some()
            );
        }
        r
    }

    /// Does `a` only change when its clock source changes, never glitch on the way to its settled
    /// value? True for a cell nothing combinational drives, a copy of such a cell, and the clock
    /// gate `q = clk & en` whose `en` is a latch that is transparent only while `clk` is low
    /// (`always @(clk or en) if (!clk) en = d`): `en` moves only while `q` is held low, so `q` has
    /// exactly the edges of `clk`.
    fn glitch_free_clock(&self, a: &Access, depth: u32) -> bool {
        if depth > 32 {
            return false;
        }
        let ws = self.comb_writers(a);
        match ws.len() {
            0 => true,
            1 => {
                let u = self.unit(ws[0]);
                match self.gate_shape(ws[0]) {
                    Some(false) => u
                        .reads
                        .iter()
                        .next()
                        .is_some_and(|src| self.glitch_free_clock(src, depth + 1)),
                    Some(true) => {
                        let r: Vec<Access> = u.reads.iter().copied().collect();
                        [(0, 1), (1, 0)].iter().any(|&(c, e)| {
                            self.glitch_free_clock(&r[c], depth + 1)
                                && self.is_latch_of(&r[e], self.copy_root(&r[c]))
                        })
                    }
                    None => false,
                }
            }
            _ => false,
        }
    }

    /// Is `a` written only by one level-sensitive latch whose path is decided by `clock` alone?
    fn is_latch_of(&self, a: &Access, clock: CellId) -> bool {
        let ws = self.comb_writers(a);
        if ws.len() != 1 {
            return false;
        }
        let u = self.unit(ws[0]);
        let r = self.uref(ws[0]);
        if !self.facts[self.d.insts[r.inst].def.index()].hazard[r.unit.index()]
            || u.writes.iter().count() != 1
        {
            return false;
        }
        let Some(ctl) = u.control_reads.as_ref() else {
            return false;
        };
        let ctl = ctl.subtract(&u.writes);
        ctl.iter().count() == 1 && ctl.iter().all(|c| self.copy_root(c) == clock)
    }

    /// `CARC_SCHED_DEBUG`: one line per latch or feedback group the settle rule made static
    /// (`docs/spikes/v8-settle.md` section 3): its size, members that keep state / read what they
    /// write, and the leaves of the combinational cone that feeds it by kind of source: an input
    /// (nothing writes it), a variable written non-blocking by a clocked body (`nba`), one a
    /// clocked body also writes blocking (`blk`), one that event-driven code writes (`dyn`), and
    /// how many of the leaves are event sources of some clocked body (`clk`).
    fn settled_census(&self, what: &str, members: &[usize]) {
        let mem: HashSet<usize> = members.iter().copied().collect();
        let clock_slots: HashSet<CellId> = self
            .g
            .units
            .iter()
            .filter(|u| u.class == UnitClass::Clocked)
            .flat_map(|u| u.trigger.iter().map(|t| t.slot))
            .collect();
        let mut seen_unit: HashSet<usize> = mem.clone();
        let mut seen_cell: HashSet<(CellId, u64, u64)> = HashSet::new();
        let mut work: Vec<Access> = Vec::new();
        for m in members {
            work.extend(self.unit(*m).reads.iter().copied());
        }
        let (mut input, mut nba, mut blk, mut dynw, mut clk) = (0, 0, 0, 0, 0);
        let mut leaves = 0usize;
        while let Some(a) = work.pop() {
            if !seen_cell.insert((a.slot, a.lo, a.hi)) {
                continue;
            }
            let ws: Vec<_> = self.g.drivers.writers(&a).collect();
            let mut leaf = ws.is_empty();
            let (mut hnba, mut hblk, mut hdyn) = (false, false, false);
            for e in &ws {
                let u = self.unit(e.unit.index());
                if u.class.is_comb_like() {
                    if seen_unit.insert(e.unit.index()) {
                        work.extend(u.reads.iter().copied());
                    }
                } else {
                    leaf = true;
                    if u.class == UnitClass::Clocked {
                        if u.writes.subtract(&u.writes_nba).overlaps_access(&a) {
                            hblk = true;
                        } else {
                            hnba = true;
                        }
                    } else {
                        hdyn = true;
                    }
                }
            }
            if leaf {
                leaves += 1;
                input += usize::from(ws.is_empty());
                nba += usize::from(hnba);
                blk += usize::from(hblk);
                dynw += usize::from(hdyn);
                clk += usize::from(clock_slots.contains(&a.slot));
            }
        }
        let hazard = members
            .iter()
            .filter(|m| {
                let r = self.uref(**m);
                self.facts[self.d.insts[r.inst].def.index()].hazard[r.unit.index()]
            })
            .count();
        let selfread = members.iter().filter(|m| !self.idempotent(**m)).count();
        for m in members.iter().filter(|m| !self.idempotent(**m)).take(3) {
            let u = self.unit(*m);
            let exposed = u.reads.subtract(&u.covered);
            let names: Vec<String> = exposed
                .iter()
                .filter(|a| u.writes.overlaps_access(a))
                .take(3)
                .map(|a| {
                    format!(
                        "{}[{}..{}{}]",
                        self.cell_name(a.slot),
                        a.lo,
                        a.hi,
                        if a.exact { "" } else { "~" }
                    )
                })
                .collect();
            eprintln!(
                "SCHED-SELFREAD {what} unit {m} kind {:?} class {:?} write_deps {} reads-own {names:?}",
                u.kind,
                u.class,
                u.write_deps.is_some()
            );
        }
        let w: Vec<String> = members
            .iter()
            .take(2)
            .filter_map(|m| {
                self.unit(*m)
                    .writes
                    .iter()
                    .next()
                    .map(|a| self.cell_name(a.slot))
            })
            .collect();
        eprintln!(
            "SCHED-SETTLED {what} size {} hazard {hazard} selfread {selfread} cone-units {} leaves {leaves} input {input} nba {nba} blk {blk} dyn {dynw} clk {clk} e.g. {w:?}",
            members.len(),
            seen_unit.len() - mem.len()
        );
    }

    /// `CARC_SCHED_DEBUG`: why a combinational loop that glitches stays dynamic. One line per
    /// distinct member kind (definition and source line), by instances in the loop:
    /// hazard (keeps state on a path), reads what it writes, or other.
    fn loop_census(&self, members: &[UnitId], what: &str) {
        let mut by: HashMap<(usize, u32, &'static str), (usize, String)> = HashMap::new();
        for m in members {
            let u = self.unit(m.index());
            let r = self.uref(m.index());
            let def = self.d.insts[r.inst].def;
            let (_, rr) = self.local(m.index());
            let hazard = self.facts[def.index()].hazard[r.unit.index()];
            let selfread = u.reads.subtract(&u.covered).overlaps(&u.writes);
            let kind = if hazard {
                "hazard"
            } else if selfread {
                "self-read"
            } else if !matches!(u.class, UnitClass::Comb) {
                "not-comb"
            } else {
                "plain"
            };
            let loc = match u.origin {
                UnitOrigin::Proc(p) => self.d.defs[def].procs[p].loc,
                _ => SrcLoc::NONE,
            };
            let e = by
                .entry((def.index(), loc.line, kind))
                .or_insert_with(|| (0, String::new()));
            e.0 += 1;
            if e.1.is_empty() {
                let left: Vec<String> = u
                    .writes
                    .subtract(&u.must_writes)
                    .iter()
                    .take(3)
                    .map(|a| format!("{}[{}..{}]", self.cell_name(a.slot), a.lo, a.hi))
                    .collect();
                let w: Vec<String> = u
                    .writes
                    .iter()
                    .take(2)
                    .map(|a| self.cell_name(a.slot))
                    .collect();
                e.1 = format!(
                    "{}:{} {:?} writes {w:?} unwritten-on-a-path {left:?}",
                    self.d.files.file_name(loc),
                    loc.line,
                    rr.unit.index()
                );
            }
        }
        let mut v: Vec<_> = by.into_iter().collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1.0));
        for ((_, _, kind), (n, ex)) in v.into_iter().take(12) {
            eprintln!(
                "SCHED-LOOPCENSUS {what} size {} {kind} x{n}: {ex}",
                members.len()
            );
        }
    }

    /// A hidden variable of the `force`/`assign` lowering (`carc-elab` `force.rs`: site number,
    /// epoch snapshot, epochs, `force` flag). Its writers set it to values that only the site
    /// followers read, and a follower re-applies an expression whose operands are tracked on
    /// their own, so the order of its blocking writes against a reader is not observable.
    fn is_force_state(&self, c: CellId) -> bool {
        let CellKind::Var(inst, v) = self.g.cells[c].kind else {
            return false;
        };
        let n = self.d.defs[self.d.insts[inst].def].vars[v].name.as_str();
        ["__Vfact", "__Vfsnap", "__Vfepoch", "__Vaepoch", "__Vfon"]
            .iter()
            .any(|p| {
                n.strip_prefix(p)
                    .is_some_and(|r| r.bytes().all(|b| b.is_ascii_digit()))
            })
    }

    fn cell_name(&self, c: CellId) -> String {
        match self.g.cells[c].kind {
            CellKind::Var(inst, v) => {
                let i = &self.d.insts[inst];
                format!(
                    "{}:{}.{}",
                    inst.index(),
                    i.name.as_str(),
                    self.d.defs[i.def].vars[v].name.as_str()
                )
            }
            k => format!("{k:?}"),
        }
    }

    /// The members of a settle loop in a reverse post-order of the dependence graph restricted to
    /// the loop (writer unit -> signal stretch -> reader unit): a feedback edge is the only kind that
    /// makes an activity-driven pass visit a member twice. DFS roots are the members with the fewest
    /// predecessors inside the loop, lowest id first, so the order is deterministic.
    fn settle_order(&self, members: &[UnitId]) -> Vec<UnitId> {
        let comb = &self.g.comb;
        let n = comb.nunits;
        let idx: HashMap<usize, usize> = members
            .iter()
            .enumerate()
            .map(|(i, m)| (m.index(), i))
            .collect();
        // unit successors inside the loop
        let mut succ: Vec<Vec<usize>> = vec![Vec::new(); members.len()];
        let mut indeg = vec![0usize; members.len()];
        for (i, m) in members.iter().enumerate() {
            let mut out: Vec<usize> = Vec::new();
            for &seg in comb.fwd.succ(m.index() as u32) {
                for &r in comb.fwd.succ(seg) {
                    if (r as usize) < n
                        && let Some(&j) = idx.get(&(r as usize))
                        && j != i
                    {
                        out.push(j);
                    }
                }
            }
            out.sort_unstable();
            out.dedup();
            for &j in &out {
                indeg[j] += 1;
            }
            succ[i] = out;
        }
        let mut roots: Vec<usize> = (0..members.len()).collect();
        roots.sort_by_key(|&i| (indeg[i], members[i]));
        let mut seen = vec![false; members.len()];
        let mut post: Vec<usize> = Vec::with_capacity(members.len());
        for &r in &roots {
            if seen[r] {
                continue;
            }
            seen[r] = true;
            let mut stack: Vec<(usize, usize)> = vec![(r, 0)];
            while let Some((v, at)) = stack.last_mut() {
                let v = *v;
                if let Some(&w) = succ[v].get(*at) {
                    *at += 1;
                    if !seen[w] {
                        seen[w] = true;
                        stack.push((w, 0));
                    }
                } else {
                    post.push(v);
                    stack.pop();
                }
            }
        }
        post.iter().rev().map(|&i| members[i]).collect()
    }

    /// Is the loop of `members` free of bit-level feedback, and are all its members stateless?
    /// Then it only looks cyclic because a unit groups several outputs (or a bus is one slot):
    /// the bits it computes have exactly one value for given inputs, whichever order they are
    /// evaluated in and whatever transient values the inputs went through, and the settle
    /// iteration reaches it. A store is one node (writes it makes, storage it depends on); a unit
    /// without per-store dependencies is one node reading what it does not write itself (the
    /// LRM sensitivity of `always_comb`).
    fn false_loop(&self, members: &[UnitId]) -> bool {
        let Some((nodes, _)) = self.loop_nodes(members, false) else {
            return false;
        };
        self.nodes_acyclic(members.len(), &nodes)
    }

    /// The dependence nodes of a loop (see [`Sched::false_loop`]) and, per node, the index in
    /// `members` of its unit. With `conservative` a member that keeps state, or reads what it
    /// writes, is one node of its writes and its exposed reads (a self-edge where they overlap)
    /// instead of ending the analysis: the loop's bit-level feedback is then found by
    /// [`Sched::loop_groups`], and the member's state is the business of the latch rule.
    fn loop_nodes(&self, members: &[UnitId], conservative: bool) -> Option<LoopNodes> {
        let mut nodes: Vec<(AccessSet, AccessSet)> = Vec::new();
        let mut meta: Vec<Option<carc_analyze::footprint::WriteDep>> = Vec::new();
        let mut owner: Vec<usize> = Vec::new();
        for (mi, m) in members.iter().enumerate() {
            let u = &self.g.units[*m];
            let r = self.uref(m.index());
            if !conservative && self.facts[self.d.insts[r.inst].def.index()].hazard[r.unit.index()]
            {
                if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                    eprintln!("SCHED-FALSELOOP size {} no: stateful member", members.len());
                }
                return None;
            }
            // What the unit assigns before it reads it (`temps`) is not an input: its value in this
            // activation comes from the unit's own stores.
            let closed = u
                .write_deps
                .as_ref()
                .and_then(|v| carc_analyze::footprint::inputs_through_temps(v, &u.covered));
            match closed {
                Some(v) if v.iter().all(|(_, r, _)| !r.overlaps(&u.writes)) => {
                    for (w, r, d) in v {
                        nodes.push((w, r));
                        meta.push(Some(d));
                        owner.push(mi);
                    }
                }
                // a unit that reads what it also writes may read the previous activation's value
                // (`h2 = g2; g2 = f2;`): its result depends on history, not on the inputs alone
                _ => {
                    let exposed = u.reads.subtract(&u.covered);
                    if exposed.overlaps(&u.writes) && !conservative {
                        if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                            let w: Vec<String> = u
                                .writes
                                .iter()
                                .take(3)
                                .map(|a| self.cell_name(a.slot))
                                .chain(
                                    exposed
                                        .iter()
                                        .filter(|a| u.writes.overlaps_access(a))
                                        .take(6)
                                        .map(|a| {
                                            format!(
                                                "EXPOSED {}[{}..{}{}]",
                                                self.cell_name(a.slot),
                                                a.lo,
                                                a.hi,
                                                if a.exact { "" } else { "~" }
                                            )
                                        }),
                                )
                                .collect();
                            eprintln!(
                                "SCHED-FALSELOOP size {} no: unit {} reads what it writes {w:?} (write_deps {})",
                                members.len(),
                                m.index(),
                                u.write_deps.is_some()
                            );
                        }
                        return None;
                    }
                    nodes.push((u.writes.clone(), exposed));
                    meta.push(None);
                    owner.push(mi);
                }
            }
        }
        // A store that copies bit for bit (a port connection, `a = b`, a concatenation) is cut at
        // the bounds of every interval in the loop: bit `b` of the target then depends on bit
        // `b + off` of the source only.
        let mut cuts: HashMap<SlotId, std::collections::BTreeSet<u64>> = HashMap::new();
        for (w, r) in &nodes {
            for a in w.iter().chain(r.iter()) {
                let c = cuts.entry(a.slot).or_default();
                c.insert(a.lo);
                c.insert(a.hi);
            }
        }
        let mut refined: Vec<(AccessSet, AccessSet)> = Vec::new();
        let mut rowner: Vec<usize> = Vec::new();
        for (((w, r), m), ow) in nodes.into_iter().zip(meta).zip(owner) {
            let one = match (&m, w.as_slice()) {
                (Some(d), [a]) if !d.aligned.is_empty() && a.exact => Some((d, *a)),
                _ => None,
            };
            let Some((d, a)) = one else {
                refined.push((w, r));
                rowner.push(ow);
                continue;
            };
            let mut pts: std::collections::BTreeSet<u64> = [a.lo, a.hi].into_iter().collect();
            for b in &cuts[&a.slot] {
                if a.lo < *b && *b < a.hi {
                    pts.insert(*b);
                }
            }
            for (rs, off) in &d.aligned {
                for b in cuts.get(rs).into_iter().flatten() {
                    let x = *b as i64 - *off;
                    if x > a.lo as i64 && x < a.hi as i64 {
                        pts.insert(x as u64);
                    }
                }
            }
            if pts.len() > 129 {
                refined.push((w, r));
                rowner.push(ow);
                continue;
            }
            let pts: Vec<u64> = pts.into_iter().collect();
            for win in pts.windows(2) {
                let (lo, hi) = (win[0], win[1]);
                let mut rd = vec![];
                let mut ok = true;
                for (rs, off) in &d.aligned {
                    let (l, h) = (lo as i64 + *off, hi as i64 + *off);
                    if l < 0 {
                        ok = false;
                        break;
                    }
                    rd.push(Access {
                        slot: *rs,
                        lo: l as u64,
                        hi: h as u64,
                        exact: true,
                    });
                }
                if !ok {
                    refined.push((w.clone(), r.clone()));
                    rowner.push(ow);
                    continue;
                }
                rowner.push(ow);
                refined.push((
                    AccessSet::from_raw(vec![Access {
                        slot: a.slot,
                        lo,
                        hi,
                        exact: true,
                    }]),
                    AccessSet::from_raw(rd).union(&d.rest),
                ));
            }
        }
        Some((refined, rowner))
    }

    /// Do the units of a loop read and write one unpacked array? Only consulted with
    /// `CARC_ARRAY_LOOP_SETTLE=1`: the code generator used to keep such a loop one settle step
    /// (a cut-down loop of thousands of static members then ran all of them, twice, on every
    /// evaluation that touched one: OpenTitan, three loops of about 6000 units through the OTBN
    /// register file, +50 s), so it stayed dynamic as a whole. Since the loop steps are
    /// dirty-driven per element (`stat.rs loop_arr`) that is the A/B switch only.
    fn through_array(&self, members: &[UnitId]) -> bool {
        let mut written: HashSet<CellId> = HashSet::new();
        for m in members {
            for a in self.unit(m.index()).writes.iter() {
                written.insert(a.slot);
            }
        }
        members.iter().any(|m| {
            self.unit(m.index()).reads.iter().any(|a| {
                written.contains(&a.slot)
                    && matches!(
                        self.g.cells[a.slot].kind,
                        CellKind::Var(inst, v)
                            if matches!(
                                self.d.types.get(self.d.defs[self.d.insts[inst].def].vars[v].ty),
                                Type::Unpacked { .. }
                            )
                    )
            })
        })
    }

    /// The members of `members` that lie on a bit-level cycle, grouped: the strongly connected
    /// components of the dependence graph of [`Sched::loop_nodes`] (conservative nodes), with the
    /// units of one component, and the units sharing a component through different stores, in
    /// one group. A member in no group is not on any feedback path: it only looks cyclic
    /// because the loop is found on units and slots. `None` when the nodes cannot be built.
    fn loop_groups(&self, members: &[UnitId]) -> Option<Vec<Vec<UnitId>>> {
        let (nodes, owner) = self.loop_nodes(members, true)?;
        let n = nodes.len();
        let mut readers: HashMap<SlotId, Vec<(usize, u64, u64)>> = HashMap::new();
        for (i, (_, rd)) in nodes.iter().enumerate() {
            for a in rd.iter() {
                readers.entry(a.slot).or_default().push((i, a.lo, a.hi));
            }
        }
        let mut succ: Vec<Vec<u32>> = vec![Vec::new(); n];
        for (i, (wr, _)) in nodes.iter().enumerate() {
            let mut seen = HashSet::new();
            for a in wr.iter() {
                for (j, lo, hi) in readers.get(&a.slot).into_iter().flatten() {
                    if a.lo < *hi && *lo < a.hi && seen.insert(*j) {
                        succ[i].push(*j as u32);
                    }
                }
            }
        }
        // Tarjan, iterative
        const NONE: u32 = u32::MAX;
        let mut index = vec![NONE; n];
        let mut low = vec![0u32; n];
        let mut on = vec![false; n];
        let mut comp = vec![NONE; n];
        let mut ncomp = 0u32;
        let mut stack: Vec<u32> = Vec::new();
        let mut next = 0u32;
        let mut work: Vec<(u32, u32)> = Vec::new();
        for root in 0..n as u32 {
            if index[root as usize] != NONE {
                continue;
            }
            index[root as usize] = next;
            low[root as usize] = next;
            next += 1;
            stack.push(root);
            on[root as usize] = true;
            work.push((root, 0));
            while let Some(top) = work.len().checked_sub(1) {
                let (v, at) = work[top];
                let vi = v as usize;
                if let Some(&w) = succ[vi].get(at as usize) {
                    work[top].1 += 1;
                    let wi = w as usize;
                    if index[wi] == NONE {
                        index[wi] = next;
                        low[wi] = next;
                        next += 1;
                        stack.push(w);
                        on[wi] = true;
                        work.push((w, 0));
                    } else if on[wi] {
                        low[vi] = low[vi].min(index[wi]);
                    }
                } else {
                    if low[vi] == index[vi] {
                        while let Some(x) = stack.pop() {
                            on[x as usize] = false;
                            comp[x as usize] = ncomp;
                            if x == v {
                                break;
                            }
                        }
                        ncomp += 1;
                    }
                    work.pop();
                    if let Some(&(p, _)) = work.last() {
                        low[p as usize] = low[p as usize].min(low[vi]);
                    }
                }
            }
        }
        let mut size = vec![0u32; ncomp as usize];
        for c in &comp {
            size[*c as usize] += 1;
        }
        let mut cyclic = vec![false; ncomp as usize];
        for c in 0..ncomp as usize {
            cyclic[c] = size[c] > 1;
        }
        for (i, s) in succ.iter().enumerate() {
            if s.contains(&(i as u32)) {
                cyclic[comp[i] as usize] = true;
            }
        }
        // `CARC_SCHED_DEBUG`: one shortest cycle through the first node of each large component
        if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
            let mut shown = vec![false; ncomp as usize];
            for start in 0..n {
                let c = comp[start] as usize;
                if !cyclic[c] || size[c] < 100 || shown[c] {
                    continue;
                }
                shown[c] = true;
                // BFS inside the component from `start` back to `start`
                let mut prev = vec![u32::MAX; n];
                let mut q = std::collections::VecDeque::new();
                q.push_back(start as u32);
                let mut found = None;
                'bfs: while let Some(v) = q.pop_front() {
                    for &w in &succ[v as usize] {
                        if comp[w as usize] as usize != c {
                            continue;
                        }
                        if w as usize == start {
                            found = Some(v);
                            break 'bfs;
                        }
                        if prev[w as usize] == u32::MAX {
                            prev[w as usize] = v;
                            q.push_back(w);
                        }
                    }
                }
                let Some(mut v) = found else { continue };
                let mut path = vec![v];
                while v as usize != start {
                    v = prev[v as usize];
                    path.push(v);
                }
                path.reverse();
                eprintln!(
                    "SCHED-CYCLE component of {} nodes, shortest cycle {} nodes:",
                    size[c],
                    path.len()
                );
                for v in path.iter().take(40) {
                    let nm = |s: &AccessSet| -> String {
                        s.iter()
                            .take(3)
                            .map(|a| {
                                format!(
                                    "{}[{}..{}]{}",
                                    self.cell_name(CellId::new(a.slot.index())),
                                    a.lo,
                                    a.hi,
                                    if a.exact { "" } else { "~" }
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(",")
                    };
                    let (w, r) = &nodes[*v as usize];
                    let m = members[owner[*v as usize]];
                    eprintln!(
                        "SCHED-CYCLE   unit {} writes [{}] reads [{}]",
                        m.index(),
                        nm(w),
                        nm(r)
                    );
                }
            }
        }
        // units that share a cyclic component are one group
        let mut uf: Vec<usize> = (0..members.len()).collect();
        fn find(uf: &mut [usize], mut x: usize) -> usize {
            while uf[x] != x {
                uf[x] = uf[uf[x]];
                x = uf[x];
            }
            x
        }
        let mut first_owner: Vec<Option<usize>> = vec![None; ncomp as usize];
        let mut in_group = vec![false; members.len()];
        for (i, c) in comp.iter().enumerate() {
            let c = *c as usize;
            if !cyclic[c] {
                continue;
            }
            in_group[owner[i]] = true;
            match first_owner[c] {
                None => first_owner[c] = Some(owner[i]),
                Some(f) => {
                    let (a, b) = (find(&mut uf, f), find(&mut uf, owner[i]));
                    uf[a] = b;
                }
            }
        }
        let mut by_root: HashMap<usize, Vec<UnitId>> = HashMap::new();
        for (mi, m) in members.iter().enumerate() {
            if in_group[mi] {
                let r = find(&mut uf, mi);
                by_root.entry(r).or_default().push(*m);
            }
        }
        let mut groups: Vec<Vec<UnitId>> = by_root.into_values().collect();
        for g in &mut groups {
            g.sort();
        }
        groups.sort();
        Some(groups)
    }

    /// Is the dependence graph of `nodes` (writes to reads, bit ranges) free of cycles?
    fn nodes_acyclic(&self, nmembers: usize, nodes: &[(AccessSet, AccessSet)]) -> bool {
        let mut readers: HashMap<SlotId, Vec<(usize, u64, u64)>> = HashMap::new();
        for (i, (_, rd)) in nodes.iter().enumerate() {
            for a in rd.iter() {
                readers.entry(a.slot).or_default().push((i, a.lo, a.hi));
            }
        }
        let n = nodes.len();
        let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
        let mut indeg = vec![0u32; n];
        for (i, (wr, _)) in nodes.iter().enumerate() {
            let mut seen = HashSet::new();
            for a in wr.iter() {
                for (j, lo, hi) in readers.get(&a.slot).into_iter().flatten() {
                    if a.lo < *hi && *lo < a.hi && seen.insert(*j) {
                        succ[i].push(*j);
                        indeg[*j] += 1;
                    }
                }
            }
        }
        let succ0 = succ.clone();
        let mut ready: Vec<usize> = (0..n).filter(|i| indeg[*i] == 0).collect();
        let mut done = 0;
        while let Some(i) = ready.pop() {
            done += 1;
            for j in std::mem::take(&mut succ[i]) {
                indeg[j] -= 1;
                if indeg[j] == 0 {
                    ready.push(j);
                }
            }
        }
        if std::env::var_os("CARC_SCHED_DEBUG").is_some() && done < n {
            let fmt = |s: &AccessSet| -> String {
                s.iter()
                    .take(4)
                    .map(|a| {
                        format!(
                            "{}[{}..{}]{}",
                            self.cell_name(CellId::new(a.slot.index())),
                            a.lo,
                            a.hi,
                            if a.exact { "" } else { "~" }
                        )
                    })
                    .collect::<Vec<_>>()
                    .join(",")
            };
            // the core of the cycle: peel the nodes that nothing remaining reads from
            let mut alive: Vec<bool> = indeg.iter().map(|d| *d > 0).collect();
            loop {
                let mut peeled = false;
                for i in 0..n {
                    if alive[i] && !succ0[i].iter().any(|j| alive[*j]) {
                        alive[i] = false;
                        peeled = true;
                    }
                }
                if !peeled {
                    break;
                }
            }
            let lim: usize = std::env::var("CARC_CYC_NODES")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(3);
            for (w, r) in nodes
                .iter()
                .enumerate()
                .filter(|(i, _)| alive[*i])
                .map(|(_, n)| n)
                .take(lim)
            {
                eprintln!("SCHED-CYCNODE w=[{}] r=[{}]", fmt(w), fmt(r));
            }
        }
        if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
            eprintln!(
                "SCHED-FALSELOOP size {} nodes {n} {}",
                nmembers,
                if done == n {
                    "yes".to_string()
                } else {
                    format!("no: {} nodes on a cycle", n - done)
                }
            );
        }
        done == n
    }

    /// Stimulus-like: waits on time or events and is not itself reactive logic.
    fn timed_only(&self, i: usize) -> bool {
        let u = self.unit(i);
        !u.class.is_comb_like()
            && !u.class.is_edge()
            && self.why[i]
                .iter()
                .all(|r| matches!(r, DynReason::Timed | DynReason::Suspends | DynReason::Forks))
    }

    /// Does the process wait for a delay before it writes anything (`always #5 ...`)?
    fn delays_first(&self, i: usize) -> bool {
        let (da, r) = self.local(i);
        let Some((_, body)) = proc_body(self.d, da.def, &da.units[r.unit]) else {
            return false;
        };
        let mut b = body.entry;
        for _ in 0..4 {
            let blk = &body.blocks[b];
            if blk
                .ops
                .iter()
                .any(|v| !matches!(body.values[*v].op, Op::Read(_) | Op::Const(_)))
            {
                return false;
            }
            match &blk.term {
                Terminator::Delay { .. } => return true,
                Terminator::Jump(t) => b = *t,
                _ => return false,
            }
        }
        false
    }

    /// Storage a dynamic unit's correctness depends on being up to date when it runs.
    fn needs(&self, i: usize) -> Vec<Access> {
        let u = self.unit(i);
        let wait_only = self.timed_only(i);
        let mut v: Vec<Access> = u.trigger.iter().copied().collect();
        v.extend(u.watches.iter().flat_map(|w| w.iff_reads.iter().copied()));
        if !wait_only {
            v.extend(u.reads.iter().copied());
            return v;
        }
        let (da, r) = self.local(i);
        let Some((_, body)) = proc_body(self.d, da.def, &da.units[r.unit]) else {
            v.extend(u.reads.iter().copied());
            return v;
        };
        let mut places: Vec<&Place> = Vec::new();
        for b in body.blocks.iter() {
            match &b.term {
                Terminator::Wait { event, .. } => {
                    for t in &event.terms {
                        roots(&t.place, &mut places);
                    }
                }
                Terminator::WaitCond { cond_body, .. } => {
                    let cb = &self.d.defs[da.def].bodies[*cond_body];
                    for vd in cb.values.iter() {
                        match &vd.op {
                            Op::Read(p) => roots(p, &mut places),
                            Op::Call { .. } | Op::DpiCall { .. } | Op::Dpi(..) => {
                                v.extend(u.reads.iter().copied());
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        for p in places {
            if let Some(s) = da.slots.root_slot(Ctx::Def, p) {
                v.push(Access {
                    slot: self.g.cell(r.inst, s),
                    lo: 0,
                    hi: u64::MAX,
                    exact: false,
                });
            }
        }
        v
    }

    /// Are all of `us` clocked bodies of one instance with the same clock and reset edge terms,
    /// writing `slot` only non-blockingly?
    fn same_edge_nba_writers(&self, us: &[&UnitId], slot: SlotId, precise: bool) -> bool {
        self.same_edge_nba_only(us, slot)
            && ((!precise && self.disjoint_lanes(us, slot))
                || (std::env::var_os("CARC_NO_SAME_CONST_NBA").is_none()
                    && self.same_const_nba(us, slot)))
    }

    /// Every body of `us` stores to variable `slot` non-blockingly with the one constant, to the
    /// whole variable and in no other way, and calls nothing: whatever order the queued writes
    /// apply in, the variable ends up the same (the testbench's per-slot `flag <= 1'b0` copies of
    /// one generate loop). `CARC_NO_SAME_CONST_NBA=1` switches the rule off.
    fn same_const_nba(&self, us: &[&UnitId], slot: SlotId) -> bool {
        let CellKind::Var(_, var) = self.g.cells[CellId::new(slot.index())].kind else {
            return false;
        };
        let mut seen: Option<Vec<u64>> = None;
        for u in us {
            let r = self.uref(u.index());
            let def = &self.d.defs[self.d.insts[r.inst].def];
            let UnitOrigin::Proc(p) = self.unit(u.index()).origin else {
                return false;
            };
            let body = &def.bodies[def.procs[p].body];
            let mut any = false;
            for vd in body.values.iter() {
                match &vd.op {
                    Op::Call { .. } | Op::DpiCall { .. } => return false,
                    Op::Write { place, value, kind } => {
                        let mut root = place;
                        while let Place::Index(b, _) | Place::Field(b, _) | Place::Slice(b, ..) =
                            root
                        {
                            root = b;
                        }
                        if !matches!(root, Place::Var(v) if *v == var) {
                            continue;
                        }
                        any = true;
                        if !matches!(place, Place::Var(_))
                            || !matches!(kind, WriteKind::NonBlocking { delay: None })
                        {
                            return false;
                        }
                        let Op::Const(Const::Bits(b)) = &body.values[*value].op else {
                            return false;
                        };
                        if b.unknown.iter().any(|x| *x != 0) {
                            return false;
                        }
                        // With several constants the last queued write wins: queued writes
                        // apply in unit order, which is the order the bodies run in, so the
                        // result is the interpreter's. `CARC_NO_NBA_CONST_ANY=1`: one value only.
                        match &seen {
                            None => seen = Some(b.value.to_vec()),
                            Some(s)
                                if *s == b.value.to_vec()
                                    || std::env::var_os("CARC_NO_NBA_CONST_ANY").is_none() => {}
                            Some(_) => return false,
                        }
                    }
                    _ => {}
                }
            }
            if !any {
                return false;
            }
        }
        true
    }

    fn same_edge_nba_only(&self, us: &[&UnitId], slot: SlotId) -> bool {
        let units = &self.g.units;
        let Some(first) = us.first() else {
            return false;
        };
        let key = |u: &UnitId| {
            let un = &units[*u];
            let edges = |v: &[carc_analyze::units::EdgeRef]| -> Vec<(Edge, AccessSet)> {
                v.iter().map(|e| (e.edge, e.acc.clone())).collect()
            };
            (
                self.uref(u.index()).inst,
                edges(&un.clocks),
                edges(&un.async_resets),
            )
        };
        let k0 = key(first);
        if k0.1.is_empty()
            || !us.iter().all(|u| {
                let un = &units[**u];
                un.class == UnitClass::Clocked
                    && key(u) == k0
                    && un
                        .writes
                        .subtract(&un.writes_nba)
                        .iter()
                        .all(|a| a.slot != slot)
            })
        {
            return false;
        }
        true
    }

    fn disjoint_lanes(&self, us: &[&UnitId], slot: SlotId) -> bool {
        // Their stores must hit pairwise disjoint bits of an element whatever the addresses are
        // (the lane writers of a RAM model, `mem[addr][8*i+7:8*i] <= ..`): then no two bodies can
        // write the same bit in one cycle and the order the queued writes apply in is not
        // observable. Writers that may collide (the same element bits under dynamic addresses)
        // stay dynamic, where the interpreter's order applies (Verilator's differs).
        let CellKind::Var(_, var) = self.g.cells[CellId::new(slot.index())].kind else {
            return false;
        };
        let mut lanes: Vec<Vec<(u64, u64)>> = Vec::new();
        for u in us {
            match self.element_ranges(**u, var) {
                Some(r) => lanes.push(r),
                None => return false,
            }
        }
        lanes.iter().enumerate().all(|(i, a)| {
            lanes[i + 1..]
                .iter()
                .all(|b| a.iter().all(|x| b.iter().all(|y| x.1 <= y.0 || y.1 <= x.0)))
        })
    }

    /// The bits of an element of array `var` that the process behind unit `u` stores to, all of
    /// them constant part selects (`var[addr][lsb +: w]`); `None` when the body stores to the
    /// variable any other way, or calls anything that could.
    fn element_ranges(&self, u: UnitId, var: VarId) -> Option<Vec<(u64, u64)>> {
        let r = self.uref(u.index());
        let inst = &self.d.insts[r.inst];
        let def = &self.d.defs[inst.def];
        let UnitOrigin::Proc(p) = self.unit(u.index()).origin else {
            return None;
        };
        let body = &def.bodies[def.procs[p].body];
        let konst = |v: ValueId| match &body.values[v].op {
            Op::Const(Const::Bits(b))
                if b.unknown.iter().all(|x| *x == 0) && b.value.len() == 1 =>
            {
                Some(b.value[0])
            }
            _ => None,
        };
        let mut out = Vec::new();
        for vd in body.values.iter() {
            match &vd.op {
                Op::Call { .. } | Op::DpiCall { .. } | Op::SysCall(..) => return None,
                Op::Write { place, .. } => {
                    let mut root = place;
                    let mut sel = None;
                    loop {
                        match root {
                            Place::Slice(b, lsb, w, SliceDir::Fixed | SliceDir::Up) => {
                                if sel.is_some() {
                                    return None;
                                }
                                sel = Some((konst(*lsb)?, u64::from(*w)));
                                root = b;
                            }
                            Place::Index(b, _) | Place::Field(b, _) => root = b,
                            Place::Concat(_) | Place::Hier(..) => return None,
                            _ => break,
                        }
                    }
                    if matches!(root, Place::Var(v) if *v == var) {
                        let (lo, w) = sel?;
                        out.push((lo, lo + w));
                    }
                }
                _ => {}
            }
        }
        (!out.is_empty()).then_some(out)
    }

    fn run(&mut self, pkg_inits: Vec<(PkgId, VarId)>) -> Schedule {
        let (d, g, o) = (self.d, self.g, self.o);
        let units = &g.units;
        let n = units.len();
        self.why = vec![Vec::new(); n];
        self.settled = vec![false; n];
        let comb_topo: HashSet<UnitId> = g.comb.topo.iter().copied().collect();
        let mut events: Vec<Option<&EventExpr>> = vec![None; n];

        // ---- intrinsic reasons ---------------------------------------------------------
        for (uid, u) in units.iter_enumerated() {
            let i = uid.index();
            let r = self.uref(i);
            let inst = &d.insts[r.inst];
            let f = &self.facts[inst.def.index()];
            for why in &f.why[r.unit.index()] {
                self.add(i, why.clone());
            }
            events[i] = f.events[r.unit.index()];
            if self.o.dynamic.contains(&(inst.def.index(), r.unit.index())) {
                self.add(i, DynReason::Incomplete);
            }
            if g.is_nonlocal(uid) {
                self.add(i, DynReason::NonLocalStorage);
            }
            if d.defs[inst.def].kind == DefKind::Program {
                self.add(i, DynReason::Program);
            }
            if u.class.is_comb_like() && !comb_topo.contains(&uid) {
                if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                    eprintln!(
                        "SCHED-INCOMPLETE unit {i} (comb unit outside the topological order)"
                    );
                }
                self.add(i, DynReason::Incomplete);
            }
        }

        // ---- conflicting drivers -------------------------------------------------------
        // judged on the intrinsic reasons only, before conflicts add theirs
        let exempt: Vec<bool> = (0..n)
            .map(|i| {
                matches!(
                    units[UnitId::new(i)].class,
                    UnitClass::Initial | UnitClass::Timed
                ) && self.timed_only(i)
            })
            .collect();
        // Bits some unit uses as anything but a private temporary. A shared loop counter that
        // every user assigns before it reads is neither a driver conflict nor a blocking race:
        // nothing observes its value across activations, so the order of the users is free.
        let nonpriv = {
            let mut buf = carc_analyze::AccessBuf::default();
            for u in units.iter() {
                for a in all_accesses(u).chain(u.watches.iter().flat_map(|w| w.acc.iter())) {
                    let one = AccessSet::from_raw(vec![*a]);
                    buf.extend_set(&one.subtract(&u.temps));
                }
            }
            buf.finish()
        };
        // Bits no unit reads or waits on except as its own temporary: whatever order the writers
        // run in, nothing observes the stored value (`random_key_size` of the Caliptra testbench,
        // assigned by 384 generate copies and read only inside the one that forces with it).
        // `CARC_NO_UNREAD_PRIVATE=1` switches the rule off.
        // The follower of a `force`/`assign` site (a combinational unit that re-applies the
        // expression, `carc-elab` `force.rs`) reads the expression's operands: it runs after
        // the clocked writers settled and ends with the last write whatever their order, so its
        // read does not make an operand observable either.
        let nonread = {
            let mut buf = carc_analyze::AccessBuf::default();
            for u in units.iter() {
                if u.flags.forces && u.class.is_comb_like() && !follower_reads_counted() {
                    continue;
                }
                let rs = u
                    .reads
                    .iter()
                    .chain(u.trigger.iter())
                    .chain(u.forced.iter())
                    .chain(u.watches.iter().flat_map(|w| w.iff_reads.iter()))
                    .chain(u.watches.iter().flat_map(|w| w.acc.iter()));
                for a in rs {
                    let one = AccessSet::from_raw(vec![*a]);
                    buf.extend_set(&one.subtract(&u.temps));
                }
            }
            buf.finish()
        };
        // (blocking writers only: a variable some unit writes non-blockingly keeps its conflict)
        // and only when every writer is a clocked body or a combinational-like one: the unrolled loop counter `j` that several
        // `always @*` blocks share (LRM 9.2.2.2.2 makes them change-event processes, whose constant loops are unrolled, so the
        // counter is only stored, never read back; HummingbirdV2-E203's bus arbiters). `CARC_NO_UNREAD_COMB=1`: clocked only.
        let unread_comb = std::env::var_os("CARC_NO_UNREAD_COMB").is_none();
        let nba_written = {
            let mut buf = carc_analyze::AccessBuf::default();
            for u in units.iter() {
                buf.extend_set(&u.writes_nba);
                if u.class != UnitClass::Clocked && !(unread_comb && u.class.is_comb_like()) {
                    buf.extend_set(&u.writes);
                }
            }
            buf.finish()
        };
        let unread_rule = std::env::var_os("CARC_NO_UNREAD_PRIVATE").is_none();
        let is_private = |slot: SlotId, lo: u64, hi: u64| {
            let acc = Access {
                slot,
                lo,
                hi,
                exact: true,
            };
            !nonpriv.overlaps_access(&acc)
                || (unread_rule
                    && !nonread.overlaps_access(&acc)
                    && !nba_written.overlaps_access(&acc))
        };
        for c in &g.drivers.conflicts {
            if is_private(c.slot, c.lo, c.hi) {
                continue;
            }
            // Resolved nets are legal and scheduled, except where a port connection drives
            // them: the driver of a connection is resolved with the others by the interpreter,
            // and that order is not modelled.
            if c.kind == ConflictKind::NetResolved
                && !c
                    .units
                    .iter()
                    .any(|u| matches!(units[*u].origin, UnitOrigin::Conn { .. }))
            {
                continue;
            }
            // Procedural sharing between one clocked body and a single one-shot `initial` body or
            // stimulus-like timed code is order independent: the `initial` body runs once before
            // any edge, the stimulus writes away from the static instants (precondition 1). A
            // second clocked or combinational writer, or two such exempt writers, keeps the
            // conflict.
            if matches!(
                c.kind,
                ConflictKind::ProceduralShared | ConflictKind::SingleWriterVsInitial
            ) {
                let n_exempt = c.units.iter().filter(|u| exempt[u.index()]).count();
                let rest: Vec<&UnitId> = c.units.iter().filter(|u| !exempt[u.index()]).collect();
                if n_exempt == 1 && rest.len() == 1 && units[*rest[0]].class == UnitClass::Clocked {
                    continue;
                }
                // The usual clock generator: a one-shot `initial` sets `clk = 0` at time zero, and
                // `always #5 clk = ~clk;` first waits, so its writes come strictly after the
                // `initial` body ran to its end (the interpreter runs a time step's processes to
                // their first wait before time advances). Nothing else writes the bits.
                if rest.is_empty()
                    && std::env::var_os("CARC_NO_CLKGEN_RULE").is_none()
                    && c.units.len() == 2
                    && c.units.iter().any(|u| {
                        units[*u].class == UnitClass::Initial && self.why[u.index()].is_empty()
                    })
                    && c.units.iter().any(|u| {
                        units[*u].class == UnitClass::Timed && self.delays_first(u.index())
                    })
                {
                    continue;
                }
                // Several clocked bodies of one instance on the same clock edge that only
                // write the variable non-blockingly, where the overlap is not proved bit for bit
                // (a dynamic array address widens each store to the whole array, so the byte
                // lane writers of a RAM model `mem[addr][8*i+7:8*i] <= ..` all overlap): their
                // queued writes apply in unit order, which is the order the bodies run in.
                // At most one exempt `initial` / stimulus writer may join them.
                if n_exempt <= 1 && self.same_edge_nba_writers(&rest, c.slot, c.precise) {
                    continue;
                }
            }
            if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                let nm = match self.g.cells[CellId::new(c.slot.index())].kind {
                    CellKind::Var(inst, var) => {
                        format!("{:?}", self.d.defs[self.d.insts[inst].def].vars[var].name)
                    }
                    _ => String::from("?"),
                };
                eprintln!(
                    "SCHED-CONFLICT slot {} var {nm} kind {:?} precise {} writers {} first {:?}",
                    c.slot.index(),
                    c.kind,
                    c.precise,
                    c.units.len(),
                    c.units.first().map(|u| u.index())
                );
            }
            for u in &c.units {
                self.add(u.index(), DynReason::Conflict(c.kind));
            }
        }

        // ---- blocking writes of clocked bodies seen by other units ---------------------
        let mut cand: HashMap<CellId, Vec<(usize, Access)>> = HashMap::new();
        for (uid, u) in units.iter_enumerated() {
            if u.class.is_edge() {
                for a in u.writes.subtract(&u.writes_nba).iter() {
                    if is_private(a.slot, a.lo, a.hi)
                        || self.is_force_state(CellId::new(a.slot.index()))
                    {
                        continue;
                    }
                    cand.entry(a.slot).or_default().push((uid.index(), *a));
                }
            }
        }
        if !cand.is_empty() {
            let mut hits = Vec::new();
            for (vid, v) in units.iter_enumerated() {
                // stimulus-like code samples and drives away from the static instants
                // (precondition 1 of the equivalence rule)
                if self.timed_only(vid.index()) || v.class == UnitClass::Final {
                    continue;
                }
                for a in all_accesses(v).chain(v.watches.iter().flat_map(|w| w.acc.iter())) {
                    if let Some(list) = cand.get(&a.slot) {
                        for (i, w) in list {
                            if *i != vid.index()
                                && overlaps(w, a)
                                && !self.opposite_edges(&units[UnitId::new(*i)], v)
                            {
                                hits.push((*i, vid.index()));
                            }
                        }
                    }
                }
            }
            for (i, j) in hits {
                if std::env::var_os("CARC_SCHED_WHY").is_some() {
                    // which blocking write of the clocked unit `i` the unit `j` sees
                    let slots: Vec<String> = units[UnitId::new(i)]
                        .writes
                        .subtract(&units[UnitId::new(i)].writes_nba)
                        .iter()
                        .filter(|w| {
                            all_accesses(&units[UnitId::new(j)])
                                .chain(
                                    units[UnitId::new(j)]
                                        .watches
                                        .iter()
                                        .flat_map(|x| x.acc.iter()),
                                )
                                .any(|a| a.slot == w.slot && overlaps(w, a))
                        })
                        .map(|w| self.cell_name(w.slot))
                        .collect();
                    eprintln!("SCHED-RACE unit {i} blocking-writes {slots:?} seen by unit {j}");
                }
                self.add(i, DynReason::BlockingRace);
                self.add(j, DynReason::BlockingRace);
            }
        }

        // ---- census: side-effect / NBA comb units whose inputs cannot glitch ---------------------
        if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
            for (uid, u) in units.iter_enumerated() {
                let i = uid.index();
                if !(self.why[i].contains(&DynReason::SideEffectsInComb)
                    || self.why[i].contains(&DynReason::NbaInComb))
                {
                    continue;
                }
                let rd: Vec<&Access> = u.trigger.iter().collect();
                let ok = rd.iter().all(|a| self.glitch_free_clock(a, 0));
                let atom = rd.iter().all(|a| self.comb_writers(a).is_empty());
                eprintln!(
                    "SCHED-SIDEEFFECT unit {i} {:?} inputs {} atomic(no comb writer) {atom} glitch-free {ok} reasons {:?}",
                    u.kind,
                    rd.len(),
                    self.why[i]
                );
            }
        }

        // ---- non-idempotent combinational processes ---------------------------------------
        // A static unit runs when a mark of something it reads is set, and the marks are only
        // as exact as the writers' compares: an array store cannot tell which element changed,
        // the members of a cluster run together, a re-evaluation after a glitch settles. For a
        // body that is a function of what it reads that is harmless (the same stores again); a
        // body that reads what it writes (`n = n + 1`, an accumulator, a static variable of a
        // called function) counts the extra runs. LRM 9.4.2: an event control resumes on a
        // *value change* of an event expression, so a store of the held value must not run the
        // process, and only the event kernel (which compares the old and the new value at each
        // store) is exact for it. A side effect in a combinational process goes the same way
        // (`SideEffectsInComb`). `CARC_NO_NONIDEM=1` keeps such a unit static (A/B, reducers).
        if std::env::var_os("CARC_NO_NONIDEM").is_none() {
            for (uid, u) in units.iter_enumerated() {
                let i = uid.index();
                if matches!(u.class, UnitClass::Comb | UnitClass::Latch)
                    && matches!(
                        u.kind,
                        Some(
                            ProcKind::Always
                                | ProcKind::AlwaysComb
                                | ProcKind::AlwaysLatch
                                | ProcKind::AlwaysFF
                        )
                    )
                    && self.counts_its_runs(i)
                {
                    if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                        let w: Vec<String> = u
                            .writes
                            .iter()
                            .take(3)
                            .map(|a| self.cell_name(a.slot))
                            .collect();
                        eprintln!(
                            "SCHED-NONIDEM unit {i} {:?} writes {w:?} already {:?}",
                            u.kind, self.why[i]
                        );
                    }
                    self.add(i, DynReason::NonIdempotent);
                }
            }
        }

        // ---- latch glitches ---------------------------------------
        let mut comb_written = vec![false; g.ncells()];
        for u in units.iter() {
            if u.class.is_comb_like() {
                for a in u.writes.iter() {
                    comb_written[a.slot.index()] = true;
                }
            }
        }
        for (uid, _) in units.iter_enumerated() {
            let i = uid.index();
            let u = &units[uid];
            let r = self.uref(i);
            let hazard = self.facts[d.insts[r.inst].def.index()].hazard[r.unit.index()];
            if hazard {
                // Only a change of what decides the path (conditions, store addresses) can make
                // the unit visit an assigning path it would not take on the settled values; a
                // glitch on the data it stores is overwritten by the final evaluation while the
                // path is the same (clock-gate latch: `if (!clk) q = en`).
                let rd = u
                    .control_reads
                    .as_ref()
                    .unwrap_or(&u.reads)
                    .subtract(&u.writes);
                // a latch decided only by clocks that cannot glitch (clock-gate cells) is exact
                if self.o.strictness == Strictness::Exact
                    && !latch_rule_off()
                    && rd.iter().any(|a| comb_written[a.slot.index()])
                    && !rd
                        .iter()
                        .filter(|a| comb_written[a.slot.index()])
                        .all(|a| self.glitch_free_clock(a, 0))
                {
                    if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                        let w: Vec<String> =
                            u.writes.iter().map(|a| self.cell_name(a.slot)).collect();
                        let r: Vec<String> = rd
                            .iter()
                            .filter(|a| comb_written[a.slot.index()])
                            .map(|a| self.cell_name(a.slot))
                            .collect();
                        eprintln!(
                            "SCHED-LATCH unit {i} kind {:?} writes {w:?} reads-comb {r:?}",
                            u.kind
                        );
                    }
                    // The comb logic that feeds the latch may show it values that settle away
                    // before the latch looks again. A legal execution (IEEE 1800-2023 4.7)
                    // evaluates the latch only on the settled values, and that is what the
                    // schedule does; a unit whose result depends on when it ran (it reads what
                    // it writes) stays event-driven.
                    if settle_enabled() && self.idempotent(i) {
                        self.settled[i] = true;
                        if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                            self.settled_census("latch", &[i]);
                        }
                    } else {
                        if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                            self.settled_census("kept-latch", &[i]);
                        }
                        self.add(i, DynReason::LatchGlitch);
                    }
                }
            }
        }

        // ---- loops ---------------------------------------------------------------------
        let mut cycle_of: Vec<Option<usize>> = vec![None; n];
        // Per cycle: is it stateless with exactly one fixed point for every input (filled when
        // the question was asked: the glitch rule below, or the placement of the step)?
        let mut proven_cycle: Vec<Option<bool>> = vec![None; g.comb.cycles.len()];
        // Loops cut down to their bit-level feedback groups (`Sched::loop_groups`).
        let mut split: Vec<Option<CycleSplit>> = (0..g.comb.cycles.len()).map(|_| None).collect();
        // Loops that are not cut down and are static by the settle rule (all members idempotent).
        let mut cycle_settled: Vec<bool> = vec![false; g.comb.cycles.len()];
        for (ci, c) in g.comb.cycles.iter().enumerate() {
            for u in &c.units {
                cycle_of[u.index()] = Some(ci);
                if o.loops == LoopPolicy::Dynamic {
                    self.add(u.index(), DynReason::LoopPolicy);
                }
            }
            // A loop can hold state (a monotone ring keeps bits it once set), so like a latch it
            // must not be fed by values that glitch on the way to their settled value.
            let glitchy = c.units.iter().any(|m| {
                units[*m].reads.iter().any(|a| {
                    g.drivers
                        .writers(a)
                        .any(|e| units[e.unit].class.is_comb_like() && !c.units.contains(&e.unit))
                })
            });
            if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                let names: Vec<String> = c
                    .units
                    .iter()
                    .take(4)
                    .map(|m| {
                        units[*m]
                            .writes
                            .iter()
                            .next()
                            .map_or_else(String::new, |a| self.cell_name(a.slot))
                    })
                    .collect();
                eprintln!(
                    "SCHED-LOOP size {} glitchy {glitchy} e.g. {names:?}",
                    c.units.len()
                );
            }
            if glitchy && self.o.strictness == Strictness::Exact && !latch_rule_off() {
                let ok = self.false_loop(&c.units) || self.unique_fixpoint(&c.units);
                proven_cycle[ci] = Some(ok);
                if !ok {
                    if std::env::var_os("CARC_SCHED_DEBUG").is_some() && c.units.len() >= 8 {
                        self.loop_census(&c.units, "glitchy-loop");
                    }
                    // Only the units on a bit-level feedback path can hold the loop's state: the
                    // rest are ordinary combinational units whose own latch rule has been applied.
                    let arr = self.through_array(&c.units);
                    let groups = if loop_split_enabled()
                        && c.units.len() >= 2
                        && (!arr || !array_loop_settle())
                    {
                        self.loop_groups(&c.units)
                    } else {
                        None
                    };
                    match groups {
                        Some(groups) => {
                            let mut sp = CycleSplit {
                                group_of: HashMap::new(),
                                proved: Vec::new(),
                                ok: Vec::new(),
                                idem: Vec::new(),
                            };
                            for (gi, grp) in groups.iter().enumerate() {
                                // a group only fed by itself (or by sequential logic) sees no glitch
                                let fed = grp.iter().any(|m| {
                                    units[*m].reads.iter().any(|a| {
                                        g.drivers.writers(a).any(|e| {
                                            units[e.unit].class.is_comb_like()
                                                && !grp.contains(&e.unit)
                                        })
                                    })
                                });
                                let proved = self.unique_fixpoint(grp);
                                let idem = grp.iter().all(|m| self.idempotent(m.index()));
                                let gok = !fed || proved || (settle_enabled() && idem);
                                if fed && !proved && gok {
                                    for u in grp {
                                        self.settled[u.index()] = true;
                                    }
                                    if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                                        let ms: Vec<usize> =
                                            grp.iter().map(|u| u.index()).collect();
                                        self.settled_census("group", &ms);
                                    }
                                }
                                if !gok {
                                    if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                                        self.loop_census(grp, "feedback-group");
                                        let ms: Vec<usize> =
                                            grp.iter().map(|u| u.index()).collect();
                                        self.settled_census("kept-group", &ms);
                                    }
                                    for u in grp {
                                        self.add(u.index(), DynReason::LatchGlitch);
                                    }
                                }
                                for u in grp {
                                    sp.group_of.insert(u.index(), gi);
                                }
                                sp.ok.push(gok);
                                sp.proved.push(proved);
                                sp.idem.push(idem);
                            }
                            if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                                eprintln!(
                                    "SCHED-LOOPSPLIT size {} groups {} (units {}) bad groups {} (units {})",
                                    c.units.len(),
                                    groups.len(),
                                    groups.iter().map(Vec::len).sum::<usize>(),
                                    sp.ok.iter().filter(|o| !**o).count(),
                                    groups
                                        .iter()
                                        .zip(&sp.ok)
                                        .filter(|(_, o)| !**o)
                                        .map(|(g, _)| g.len())
                                        .sum::<usize>()
                                );
                            }
                            split[ci] = Some(sp);
                        }
                        None => {
                            // not cut down: the whole loop is one group
                            if settle_enabled()
                                && (!arr || !array_loop_settle())
                                && c.units.iter().all(|m| self.idempotent(m.index()))
                            {
                                cycle_settled[ci] = true;
                                for u in &c.units {
                                    self.settled[u.index()] = true;
                                }
                                if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                                    let ms: Vec<usize> =
                                        c.units.iter().map(|u| u.index()).collect();
                                    self.settled_census("loop", &ms);
                                }
                            } else {
                                if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                                    let ms: Vec<usize> =
                                        c.units.iter().map(|u| u.index()).collect();
                                    self.settled_census(
                                        if arr { "kept-loop-array" } else { "kept-loop" },
                                        &ms,
                                    );
                                }
                                for u in &c.units {
                                    self.add(u.index(), DynReason::LatchGlitch);
                                }
                            }
                        }
                    }
                }
            }
        }

        // ---- closure: what feeds a dynamic unit is dynamic -----------------------------
        let mut readers: HashMap<CellId, Vec<(usize, Access)>> = HashMap::new();
        for (uid, u) in units.iter_enumerated() {
            for a in u.reads.iter().chain(u.trigger.iter()).chain(
                u.watches
                    .iter()
                    .flat_map(|w| w.acc.iter().chain(w.iff_reads.iter())),
            ) {
                readers.entry(a.slot).or_default().push((uid.index(), *a));
            }
        }
        let mut queue: Vec<usize> = (0..n).filter(|i| !self.why[*i].is_empty()).collect();
        let mut parent: Vec<usize> = (0..n).collect();
        // Freshness (`Strictness::Relaxed` only). Event-driven code that runs in the active
        // region reads, before the schedule's evaluation at the end of that region, the values
        // the last evaluation left: flop outputs (committed only by an evaluation) and
        // combinational logic of them are exactly what the event-driven run shows it. Only
        // combinational logic that depends on something event-driven code (or the host) writes
        // can be stale, so only that must be event-driven when a dynamic unit reads it.
        let relaxed = self.o.strictness == Strictness::Relaxed;
        let mut fresh = Fresh::new(g.ncells(), n);
        if relaxed {
            for (uid, u) in units.iter_enumerated() {
                if !self.why[uid.index()].is_empty() {
                    for a in u.writes.iter().chain(u.forced.iter()) {
                        fresh.cell(a.slot, units, &readers);
                    }
                }
            }
            // cells nobody writes (top-level inputs) are changed by the host
            let mut written = vec![false; g.ncells()];
            for u in units.iter() {
                for a in u.writes.iter().chain(u.forced.iter()) {
                    written[a.slot.index()] = true;
                }
            }
            for (c, info) in g.cells.iter_enumerated() {
                if !written[c.index()] && !info.constant {
                    fresh.cell(c, units, &readers);
                }
            }
        }
        let mut deferred: HashMap<usize, usize> = HashMap::new();
        // `CARC_SCHED_DEBUG`: the cells through which `ReadsDynamic` spreads (they cannot cross)
        let mut reads_dyn_tally: Option<HashMap<CellId, usize>> =
            std::env::var_os("CARC_SCHED_DEBUG")
                .is_some()
                .then(HashMap::new);
        while let Some(i) = queue.pop() {
            if relaxed && !self.timed_only(i) {
                for a in units[UnitId::new(i)].writes.iter() {
                    for e in g.drivers.of_slot(a.slot) {
                        let w = e.unit.index();
                        if w != i && self.why[w].is_empty() && !self.timed_only(w) {
                            self.add(w, DynReason::SharedVariable);
                            parent[w] = i;
                            queue.push(w);
                        }
                    }
                }
            }
            // A combinational unit that is only dynamic because the code generator cannot emit it
            // (or touches storage the schedule does not model) is a pure function of its inputs
            // run by the event kernel, which iterates with the static evaluation to a fixed
            // point: neither what it reads nor what reads it needs to join it.
            if relaxed
                && units[UnitId::new(i)].class.is_comb_like()
                && !units[UnitId::new(i)].flags.side_effects
                && self.why[i].iter().all(|r| {
                    matches!(
                        r,
                        DynReason::Incomplete
                            | DynReason::NonLocalStorage
                            | DynReason::SharedVariable
                    )
                })
            {
                continue;
            }
            if let Some(ci) = cycle_of[i] {
                // a cut-down loop: only the feedback group of `i` goes along with it
                let cut = split[ci].as_ref();
                let grp: Vec<UnitId> = match cut {
                    None => g.comb.cycles[ci].units.clone(),
                    Some(sp) => match sp.group_of.get(&i) {
                        Some(gi) => g.comb.cycles[ci]
                            .units
                            .iter()
                            .copied()
                            .filter(|m| sp.group_of.get(&m.index()) == Some(gi))
                            .collect(),
                        None => Vec::new(),
                    },
                };
                for m in &grp {
                    if self.why[m.index()].is_empty() {
                        self.add(m.index(), DynReason::FeedsDynamic);
                        queue.push(m.index());
                    }
                }
            }
            // Event-driven writers (everything but stimulus-like timed code) order their writes
            // against static readers by subscription; a static reader would instead see the
            // final value of its round.
            if !self.timed_only(i) {
                let u = &units[UnitId::new(i)];
                for a in u.writes.iter().chain(u.forced.iter()) {
                    if self.crosses(a.slot) {
                        continue;
                    }
                    for (r, ra) in readers.get(&a.slot).into_iter().flatten() {
                        if *r != i
                            && self.why[*r].is_empty()
                            && !matches!(
                                units[UnitId::new(*r)].class,
                                UnitClass::Initial | UnitClass::Final
                            )
                            && overlaps(a, ra)
                        {
                            if let Some(t) = reads_dyn_tally.as_mut() {
                                *t.entry(a.slot).or_default() += 1;
                            }
                            self.add(*r, DynReason::ReadsDynamic);
                            parent[*r] = i;
                            queue.push(*r);
                        }
                    }
                }
            }
            let timed = self.timed_only(i);
            for acc in self.needs(i) {
                if self.crosses(acc.slot) {
                    continue;
                }
                for e in g.drivers.writers(&acc) {
                    let w = e.unit.index();
                    let wc = units[e.unit].class;
                    // an event-driven consumer also orders the commits of clocked writers by
                    // subscription, which the schedule cannot reproduce
                    if relaxed && wc.is_comb_like() && !fresh.unit[w] && self.why[w].is_empty() {
                        deferred.insert(w, i);
                        continue;
                    }
                    if w != i
                        && (wc.is_comb_like()
                            || (wc == UnitClass::Clocked
                                && !timed
                                && self.o.strictness == Strictness::Exact))
                        && self.why[w].is_empty()
                    {
                        self.add(w, DynReason::FeedsDynamic);
                        parent[w] = i;
                        queue.push(w);
                    }
                }
            }
            // `i` is dynamic: what it writes is now fresh to the combinational logic reading it,
            // and a logic cone skipped earlier because it was not may have become fresh
            if relaxed {
                for a in units[UnitId::new(i)].writes.iter() {
                    fresh.cell(a.slot, units, &readers);
                }
                for u in std::mem::take(&mut fresh.newly) {
                    if let Some(c) = deferred.remove(&u)
                        && self.why[u].is_empty()
                    {
                        self.add(u, DynReason::FeedsDynamic);
                        parent[u] = c;
                        queue.push(u);
                    }
                }
            }
        }

        if std::env::var_os("CARC_IDEM_DEBUG").is_some() {
            for i in 0..self.g.units.len() {
                if matches!(self.unit(i).class, UnitClass::Comb | UnitClass::Level) {
                    self.idempotent(i);
                }
            }
        }
        if let Some(t) = reads_dyn_tally.take() {
            let mut v: Vec<(CellId, usize)> = t.into_iter().collect();
            v.sort_by_key(|x| std::cmp::Reverse(x.1));
            let total: usize = v.iter().map(|x| x.1).sum();
            eprintln!("SCHED-READSDYN total {total} over {} cells", v.len());
            for (c, n) in v.into_iter().take(25) {
                let info = &self.g.cells[c];
                let why = match (&info.kind, &info.var_kind) {
                    (CellKind::Var(inst, vid), vk) => {
                        let def = self.d.insts[*inst].def;
                        if self.o.opaque.contains(&(def.index(), vid.index())) {
                            "opaque".to_string()
                        } else if matches!(vk, Some(VarKind::Net { .. })) {
                            format!("net/{} drivers", self.g.drivers.of_slot(c).len())
                        } else {
                            "?".to_string()
                        }
                    }
                    _ => "other".to_string(),
                };
                eprintln!("SCHED-READSDYN {n} {} [{why}]", self.cell_name(c));
            }
        }
        if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
            // which seed (a unit dynamic for an intrinsic reason) drags in how many units
            let root = |mut i: usize| {
                while parent[i] != i {
                    i = parent[i];
                }
                i
            };
            let mut count: HashMap<usize, usize> = HashMap::new();
            for (i, p) in parent.iter().enumerate() {
                if *p != i {
                    *count.entry(root(i)).or_default() += 1;
                }
            }
            // one line per dynamic unit: its seed (root of the drag chain), reasons, loop group
            let mut gsize: HashMap<(usize, usize), usize> = HashMap::new();
            for (ci, sp) in split.iter().enumerate() {
                if let Some(sp) = sp {
                    for gi in sp.group_of.values() {
                        *gsize.entry((ci, *gi)).or_default() += 1;
                    }
                }
            }
            for i in 0..n {
                if self.why[i].is_empty() {
                    continue;
                }
                let r = root(i);
                let grp = cycle_of[r]
                    .and_then(|ci| {
                        let sp = split[ci].as_ref()?;
                        let gi = sp.group_of.get(&r)?;
                        Some(format!(
                            "cyc{}:{}",
                            g.comb.cycles[ci].units.len(),
                            gsize[&(ci, *gi)]
                        ))
                    })
                    .or_else(|| {
                        cycle_of[r].map(|ci| format!("cyc{}:whole", g.comb.cycles[ci].units.len()))
                    })
                    .unwrap_or_default();
                let w = units[UnitId::new(r)]
                    .writes
                    .iter()
                    .next()
                    .map_or_else(String::new, |a| self.cell_name(a.slot));
                let own = units[UnitId::new(i)]
                    .writes
                    .iter()
                    .next()
                    .map_or_else(String::new, |a| self.cell_name(a.slot));
                eprintln!(
                    "SCHED-ATTR u={i} root={r} why={:?} rootwhy={:?} grp={grp} rootw={w} own={own}",
                    self.why[i], self.why[r]
                );
            }
            let mut top: Vec<(usize, usize)> = count.into_iter().collect();
            top.sort_by_key(|x| std::cmp::Reverse(x.1));
            for (r, c) in top.into_iter().take(12) {
                let w: Vec<String> = units[UnitId::new(r)]
                    .writes
                    .iter()
                    .take(3)
                    .map(|a| self.cell_name(a.slot))
                    .collect();
                eprintln!(
                    "SCHED-SEED unit {r} drags {c}: {:?} {:?} writes {w:?}",
                    self.why[r],
                    units[UnitId::new(r)].class
                );
            }
        }

        if std::env::var_os("CARC_SCHED_WHY").is_some() {
            for (uid, u) in units.iter_enumerated() {
                if !self.why[uid.index()].is_empty() {
                    let w: Vec<String> = u
                        .writes
                        .iter()
                        .take(3)
                        .map(|a| self.cell_name(a.slot))
                        .collect();
                    eprintln!(
                        "SCHED-WHY unit {} {:?} writes {w:?}: {:?}",
                        uid.index(),
                        u.class,
                        self.why[uid.index()]
                    );
                }
            }
        }

        // ---- placement -----------------------------------------------------------------
        let dynf: Vec<bool> = self.why.iter().map(|w| !w.is_empty()).collect();
        let mut placement: Vec<Placement> = vec![Placement::Dynamic; n];
        let mut initial = Vec::new();
        let mut finals = Vec::new();
        for (uid, u) in units.iter_enumerated() {
            if dynf[uid.index()] {
                continue;
            }
            match u.class {
                UnitClass::Initial => {
                    initial.push(self.uref(uid.index()));
                    placement[uid.index()] = Placement::Initial;
                }
                UnitClass::Final => {
                    finals.push(self.uref(uid.index()));
                    placement[uid.index()] = Placement::Final;
                }
                _ => {}
            }
        }

        // combinational steps
        let is_input = |s: CellId| {
            matches!(
                g.cells[s].var_kind,
                Some(VarKind::Port {
                    dir: PortDir::Input | PortDir::Inout | PortDir::Ref
                })
            )
        };
        let comp = |u: UnitId| g.comb.scc.comp[u.index()];
        let topo = &g.comb.topo;
        let mut ico_unit = vec![false; n];
        let mut ico_steps: Vec<CombStep> = Vec::new();
        let mut comb_steps: Vec<CombStep> = Vec::new();
        let mut k = 0;
        while k < topo.len() {
            let c = comp(topo[k]);
            let mut j = k;
            while j < topo.len() && comp(topo[j]) == c {
                j += 1;
            }
            let is_loop = j - k > 1 || cycle_of[topo[k].index()].is_some();
            let mut members: Vec<UnitId> = topo[k..j]
                .iter()
                .copied()
                .filter(|u| !dynf[u.index()])
                .collect();
            k = j;
            if members.is_empty() {
                continue;
            }
            members.sort();
            let mut ico = false;
            for m in &members {
                for a in consumed(&units[*m]).iter() {
                    if is_input(a.slot) && g.drivers.of_slot(a.slot).is_empty() {
                        ico = true;
                    }
                    for e in g.drivers.writers(a) {
                        if !members.contains(&e.unit) && ico_unit[e.unit.index()] {
                            ico = true;
                        }
                    }
                }
            }
            for m in &members {
                ico_unit[m.index()] = ico;
                placement[m.index()] = if ico { Placement::Ico } else { Placement::Comb };
            }
            let refs: Vec<UnitRef> = members.iter().map(|m| g.unit_ref(*m)).collect();
            let step = if is_loop {
                // Proven: every member of the cycle is static (a member left out would be a
                // dynamic writer the loop's fixed point depends on) and the cycle holds no state
                // and has one fixed point. `CARC_NO_PROVEN_LOOPS=1` records nothing (A/B runs).
                let ci = cycle_of[topo[k - 1].index()];
                // `Comb` members, and level-sensitive blocks (`always @(a or b)`) that do not read what
                // they write: such a block runs when its event terms changed, and a read of its own
                // earlier output makes the result depend on when it ran, not on the inputs alone
                // (`t_order_multialways`: `h2 = g2; g2 = f2;`).
                // A `Comb` member that reads what it writes (`assign b = {1'b0, b[4:1]} ^ g;`) is
                // not run once even when the loop is bit-acyclic: one evaluation of the unit reads
                // the old value of the bits it is computing, so it iterates to its fixed point.
                let stateless = |m: &UnitId| {
                    let u = &units[*m];
                    match u.class {
                        UnitClass::Comb => !u.reads.subtract(&u.covered).overlaps(&u.writes),
                        UnitClass::Level => !u.reads.subtract(&u.covered).overlaps(&u.writes),
                        _ => false,
                    }
                };
                let proven = std::env::var_os("CARC_NO_PROVEN_LOOPS").is_none()
                    && ci.is_some_and(|ci| {
                        let cyc = &g.comb.cycles[ci];
                        if let Some(sp) = &split[ci] {
                            // a cut-down loop: the members off every feedback path run like
                            // acyclic units; a feedback group must be proved
                            members.iter().all(stateless)
                                && members.iter().all(|m| {
                                    sp.group_of.get(&m.index()).is_none_or(|gi| sp.proved[*gi])
                                })
                        } else {
                            members.len() == cyc.units.len()
                                && members.iter().all(stateless)
                                && *proven_cycle[ci].get_or_insert_with(|| {
                                    self.false_loop(&cyc.units) || self.unique_fixpoint(&cyc.units)
                                })
                        }
                    });
                if std::env::var_os("CARC_LOOP_LOG").is_some() && members.len() >= 8 {
                    let ncomb = members
                        .iter()
                        .filter(|m| units[**m].class == UnitClass::Comb)
                        .count();
                    eprintln!(
                        "SCHED-LOOPSTEP size {} cycle {:?} cycle-size {:?} comb-members {ncomb} proven-cached {:?} => proven {proven}",
                        members.len(),
                        ci,
                        ci.map(|c| g.comb.cycles[c].units.len()),
                        ci.and_then(|c| proven_cycle[c])
                    );
                }
                // Settled: static only by the settle rule, every member stateless or an idempotent
                // latch, so the members may run as triggered, dirty-driven steps (bounded).
                let settled = !proven
                    && ci.is_some_and(|ci| {
                        let cyc = &g.comb.cycles[ci];
                        members.iter().any(|m| self.settled[m.index()])
                            && members
                                .iter()
                                .all(|m| stateless(m) || units[*m].class == UnitClass::Latch)
                            && match &split[ci] {
                                Some(sp) => members.iter().all(|m| {
                                    sp.group_of.get(&m.index()).is_none_or(|gi| sp.idem[*gi])
                                }),
                                None => cycle_settled[ci] && members.len() == cyc.units.len(),
                            }
                    });
                let refs = if proven || settled {
                    self.settle_order(&members)
                        .into_iter()
                        .map(|m| g.unit_ref(m))
                        .collect()
                } else {
                    refs
                };
                CombStep::Loop {
                    units: refs,
                    proven,
                    settled,
                }
            } else {
                CombStep::Unit(refs[0])
            };
            if ico {
                ico_steps.push(step);
            } else {
                comb_steps.push(step);
            }
        }
        let mut comb_rank: Vec<u32> = vec![u32::MAX; n];
        for (r, st) in ico_steps.iter().chain(comb_steps.iter()).enumerate() {
            for u in st.units() {
                comb_rank[self.gid(*u)] = r as u32;
            }
        }

        // clocked groups
        let mut triggers: Vec<Trigger> = Vec::new();
        let mut shared: HashMap<(Edge, Place, InstId), TrigId> = HashMap::new();
        let mut group_of: HashMap<Vec<TrigId>, usize> = HashMap::new();
        let mut clocked: Vec<ClockedGroup> = Vec::new();
        for (uid, u) in units.iter_enumerated() {
            let i = uid.index();
            if dynf[i] || u.class != UnitClass::Clocked {
                continue;
            }
            let Some(ev) = events[i] else { continue };
            let r = self.uref(i);
            let mut ids: Vec<TrigId> = Vec::new();
            for (t, w) in ev.terms.iter().zip(&u.watches) {
                let key = (t.edge, t.place.clone(), r.inst);
                let shareable = t.iff.is_none() && value_free(&t.place);
                let id = match shared.get(&key) {
                    Some(id) if shareable => *id,
                    _ => {
                        let mut slots: Vec<SlotId> = w
                            .acc
                            .iter()
                            .chain(w.iff_reads.iter())
                            .map(|a| a.slot)
                            .collect();
                        slots.sort();
                        slots.dedup();
                        let id = TrigId::new(triggers.len());
                        triggers.push(Trigger {
                            edge: t.edge,
                            place: t.place.clone(),
                            iff: t.iff,
                            unit: r,
                            slots,
                        });
                        if shareable {
                            shared.insert(key, id);
                        }
                        id
                    }
                };
                ids.push(id);
            }
            ids.sort();
            ids.dedup();
            let gi = *group_of.entry(ids.clone()).or_insert_with(|| {
                clocked.push(ClockedGroup {
                    triggers: ids,
                    units: Vec::new(),
                    nba_slots: Vec::new(),
                });
                clocked.len() - 1
            });
            clocked[gi].units.push(r);
            for a in u.writes_nba.iter() {
                if !clocked[gi].nba_slots.contains(&a.slot) {
                    clocked[gi].nba_slots.push(a.slot);
                }
            }
            placement[i] = Placement::Clocked(gi);
        }
        for gp in &mut clocked {
            gp.nba_slots.sort();
        }

        let dynamic: Vec<DynamicUnit> = (0..n)
            .filter(|i| dynf[*i])
            .map(|i| {
                let r = self.uref(i);
                DynamicUnit {
                    inst: r.inst,
                    unit: r.unit,
                    reasons: self.why[i].clone(),
                }
            })
            .collect();

        // ---- per Definition and per instance tables -------------------------------------
        let mut defs: IndexVec<DefId, DefInfo> = IndexVec::new();
        for da in self.a.defs.iter() {
            let df = &d.defs[da.def];
            let var_inits = df
                .vars
                .iter_enumerated()
                .filter(|(_, v)| v.init.is_some())
                .map(|(id, _)| id)
                .collect();
            let mut proc_unit = vec![None; df.procs.len()];
            let mut conn_unit = Vec::new();
            for (uid, u) in da.units.iter_enumerated() {
                match u.origin {
                    UnitOrigin::Proc(p) => proc_unit[p.index()] = Some(uid),
                    UnitOrigin::Conn { body, .. } => conn_unit.push((body, uid)),
                }
            }
            defs.push(DefInfo {
                def: da.def,
                var_inits,
                proc_unit,
                conn_unit,
            });
        }
        let mut insts: IndexVec<InstId, InstSchedule> = IndexVec::new();
        for (iid, inst) in d.insts.iter_enumerated() {
            let nu = self.a.defs[inst.def].units.len();
            let base = g.gid(UnitRef {
                inst: iid,
                unit: UnitId::new(0),
            });
            let base = base.index();
            insts.push(InstSchedule {
                placement: placement[base..base + nu].iter().cloned().collect(),
                comb_rank: comb_rank[base..base + nu].iter().copied().collect(),
            });
        }
        Schedule {
            options: o.clone(),
            pkg_inits,
            defs,
            insts,
            triggers,
            initial,
            finals,
            ico: ico_steps,
            comb: comb_steps,
            clocked,
            dynamic,
            dead: Vec::new(),
            settled: (0..n)
                .filter(|i| self.settled[*i] && placement[*i] != Placement::Dynamic)
                .map(|i| self.uref(i))
                .collect(),
        }
    }
}
