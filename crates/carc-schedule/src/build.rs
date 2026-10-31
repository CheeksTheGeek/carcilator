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
use carc_analyze::{Access, Analysis, DefAnalysis, SlotId, Unit, UnitClass, UnitId, UnitOrigin};
use carc_ir::*;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

/// What is decided by a Definition's bodies alone, per unit.
struct DefFacts<'d> {
    /// Intrinsic reasons.
    why: Vec<Vec<DynReason>>,
    /// The event control of a clocked unit, when its watches line up with it.
    events: Vec<Option<&'d EventExpr>>,
    /// A combinational process that may keep state (does not assign everything on every path).
    hazard: Vec<bool>,
}

fn def_facts<'d>(d: &'d Design, da: &DefAnalysis) -> DefFacts<'d> {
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
            UnitClass::Timed => add(i, DynReason::Timed),
            UnitClass::Hybrid => add(i, DynReason::Hybrid),
            UnitClass::Clocked | UnitClass::Level => {}
            _ => {
                if u.flags.suspends {
                    add(i, DynReason::Suspends);
                }
            }
        }
        if u.flags.forks {
            add(i, DynReason::Forks);
        }
        if u.flags.forces {
            add(i, DynReason::Forces);
        }
        if u.flags.dpi {
            add(i, DynReason::Dpi);
        }
        if u.incomplete {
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
            if delayed_nba {
                add(i, DynReason::Suspends);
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
                    _ => add(i, DynReason::Incomplete),
                }
            }
            let proc_comb =
                u.class.is_comb_like() && u.kind.is_some_and(|k| k != ProcKind::ContAssign);
            if proc_comb {
                let whole = whole_writes(&d.defs[da.def], &d.types, body);
                hazard[i] = u.writes.iter().any(|a| {
                    !da.slots
                        .as_var(a.slot)
                        .and_then(|v| whole.get(&v))
                        .is_some_and(|c| cover_has(c, a.lo, a.hi))
                });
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
        .map(|da| def_facts(d, da))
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
    };
    sb.run(pkg_inits)
}

/// Side effects whose order against other side effects is not fixed by the schedule. Initial,
/// final and timed code is excluded: the equivalence rule requires it to print at instants that
/// no static unit prints at (precondition 1).
fn effectful(u: &Unit) -> bool {
    u.flags.side_effects
        && !matches!(
            u.class,
            UnitClass::Initial | UnitClass::Final | UnitClass::Timed
        )
}

/// Two clocked bodies that wait on the opposite edges of the same bits: they never run in the same
/// time step, so neither the order of their side effects nor a blocking write one makes and the
/// other reads is observable (Verilator orders `act`-region triggers by edge, never both at once).
fn opposite_edges(a: &Unit, b: &Unit) -> bool {
    if a.class != UnitClass::Clocked || b.class != UnitClass::Clocked {
        return false;
    }
    let ([wa], [wb]) = (a.watches.as_slice(), b.watches.as_slice()) else {
        return false;
    };
    matches!(
        (wa.edge, wb.edge),
        (Edge::Pos, Edge::Neg) | (Edge::Neg, Edge::Pos)
    ) && wa.acc == wb.acc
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

/// Disjoint, sorted bit intervals `[lo, hi)`.
type Cover = Vec<(u64, u64)>;

fn cover_add(c: &mut Cover, lo: u64, hi: u64) {
    if lo >= hi {
        return;
    }
    c.push((lo, hi));
    c.sort_unstable();
    let mut out: Cover = Vec::with_capacity(c.len());
    for &(l, h) in c.iter() {
        match out.last_mut() {
            Some(last) if l <= last.1 => last.1 = last.1.max(h),
            _ => out.push((l, h)),
        }
    }
    *c = out;
}

fn cover_meet(a: &Cover, b: &Cover) -> Cover {
    let mut out = Cover::new();
    for &(al, ah) in a {
        for &(bl, bh) in b {
            let (l, h) = (al.max(bl), ah.min(bh));
            if l < h {
                out.push((l, h));
            }
        }
    }
    out.sort_unstable();
    out
}

fn cover_has(c: &Cover, lo: u64, hi: u64) -> bool {
    c.iter().any(|&(l, h)| l <= lo && hi <= h)
}

/// The bits of a variable a blocking write assigns for certain: the whole variable, or a
/// constant part select / bit select of a packed variable (`x[7:0] = ...`, `x[3] = ...`).
fn written_bits(
    def: &Definition,
    types: &TypeTable,
    body: &Body,
    pl: &Place,
) -> Option<(VarId, u64, u64)> {
    let konst = |v: ValueId| -> Option<u64> {
        match &body.values[v].op {
            Op::Const(Const::Bits(b)) if b.unknown.iter().all(|u| *u == 0) => {
                (b.value.len() == 1).then(|| b.value[0])
            }
            _ => None,
        }
    };
    let width_of = |v: VarId| types.bits_info(def.vars[v].ty).map(|i| u64::from(i.width));
    match pl {
        Place::Var(v) => Some((*v, 0, width_of(*v)?)),
        Place::Index(b, i) => {
            let Place::Var(v) = &**b else { return None };
            let w = width_of(*v)?;
            let at = konst(*i)?;
            (at < w).then_some((*v, at, at + 1))
        }
        Place::Slice(b, i, w, dir) => {
            let Place::Var(v) = &**b else { return None };
            let total = width_of(*v)?;
            let at = konst(*i)?;
            let w = u64::from(*w);
            // the offset is the zero-based LSB whatever the written form (`SliceDir`)
            let _ = dir;
            (at + w <= total).then_some((*v, at, at + w))
        }
        _ => None,
    }
}

/// Bits of each variable written (blocking) on every path from the entry to the end of the body.
fn whole_writes(def: &Definition, types: &TypeTable, body: &Body) -> HashMap<VarId, Cover> {
    type M = HashMap<VarId, Cover>;
    let n = body.blocks.len();
    let own: Vec<M> = body
        .blocks
        .iter()
        .map(|b| {
            let mut m = M::new();
            for v in &b.ops {
                if let Op::Write {
                    place,
                    kind: WriteKind::Blocking,
                    ..
                } = &body.values[*v].op
                    && let Some((x, lo, hi)) = written_bits(def, types, body, place)
                {
                    cover_add(m.entry(x).or_default(), lo, hi);
                }
            }
            m
        })
        .collect();
    let union = |a: &M, b: &M| -> M {
        let mut r = a.clone();
        for (x, c) in b {
            let e = r.entry(*x).or_default();
            for &(l, h) in c {
                cover_add(e, l, h);
            }
        }
        r
    };
    let meet = |a: &M, b: &M| -> M {
        a.iter()
            .filter_map(|(x, c)| {
                let m = cover_meet(c, b.get(x)?);
                (!m.is_empty()).then_some((*x, m))
            })
            .collect()
    };
    // None = "everything" (not yet constrained).
    let mut out: Vec<Option<M>> = vec![None; n];
    for _ in 0..(4 * n + 8) {
        let mut changed = false;
        for bi in (0..n).rev() {
            let succs = body.blocks[BlockId::new(bi)].term.successors();
            let mut m: Option<M> = if succs.is_empty() {
                Some(M::new())
            } else {
                None
            };
            for s in succs {
                if let Some(so) = &out[s.index()] {
                    m = Some(match m {
                        None => so.clone(),
                        Some(m) => meet(&m, so),
                    });
                }
            }
            let new = m.map(|m| union(&m, &own[bi]));
            if new != out[bi] {
                out[bi] = new;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    out[body.entry.index()].take().unwrap_or_default()
}

struct Sched<'a> {
    d: &'a Design,
    a: &'a Analysis,
    g: &'a GlobalView,
    o: &'a SchedOptions,
    facts: &'a [DefFacts<'a>],
    /// Reasons per global unit.
    why: Vec<Vec<DynReason>>,
}

impl<'a> Sched<'a> {
    fn add(&mut self, u: usize, r: DynReason) {
        if !self.why[u].contains(&r) {
            self.why[u].push(r);
        }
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

    /// `CARC_SCHED_DEBUG`: why unit `i` counts as clocked by a generated clock.
    fn debug_generated(&self, i: usize, u: &Unit) {
        for w in &u.watches {
            for a in w.acc.iter() {
                if !self.generated(a.slot) {
                    continue;
                }
                let mut chain = vec![self.cell_name(a.slot)];
                let mut cur = a.slot;
                let mut seen = HashSet::new();
                'outer: while seen.insert(cur) {
                    for e in self.g.drivers.of_slot(cur) {
                        let wu = &self.g.units[e.unit];
                        if wu.class.is_edge() {
                            chain.push(format!("<-EDGE unit {}", e.unit.index()));
                            break 'outer;
                        }
                        if wu.class.is_comb_like() {
                            if let Some(r) = wu.reads.iter().find(|r| self.generated(r.slot)) {
                                cur = r.slot;
                                chain.push(self.cell_name(cur));
                                continue 'outer;
                            }
                        }
                    }
                    break;
                }
                eprintln!(
                    "SCHED-GENCLK unit {} ({}) clock {}",
                    i,
                    self.cell_name(u.writes.iter().next().map(|a| a.slot).unwrap_or(a.slot)),
                    chain.join(" <- ")
                );
            }
        }
    }

    /// Is something in the driver cone of `cell` an edge-triggered writer?
    fn generated(&self, cell: CellId) -> bool {
        let mut stack = vec![cell];
        let mut seen_cells = HashSet::new();
        let mut seen_units = HashSet::new();
        while let Some(s) = stack.pop() {
            if !seen_cells.insert(s) {
                continue;
            }
            for e in self.g.drivers.of_slot(s) {
                let w = &self.g.units[e.unit];
                if w.class.is_edge() {
                    return true;
                }
                if w.class.is_comb_like() && seen_units.insert(e.unit) {
                    stack.extend(w.reads.iter().map(|r| r.slot));
                }
            }
        }
        false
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

    fn run(&mut self, pkg_inits: Vec<(PkgId, VarId)>) -> Schedule {
        let (d, g, o) = (self.d, self.g, self.o);
        let units = &g.units;
        let n = units.len();
        let only_effect = units.iter().filter(|u| effectful(u)).count() <= 1;
        self.why = vec![Vec::new(); n];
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
            if g.is_nonlocal(uid) {
                self.add(i, DynReason::NonLocalStorage);
            }
            if d.defs[inst.def].kind == DefKind::Program {
                self.add(i, DynReason::Program);
            }
            if u.class.is_comb_like() && !comb_topo.contains(&uid) {
                self.add(i, DynReason::Incomplete);
            }
            if u.class == UnitClass::Clocked
                && u.flags.side_effects
                && !only_effect
                && units
                    .iter_enumerated()
                    .any(|(j, v)| j != uid && effectful(v) && !opposite_edges(u, v))
            {
                self.add(i, DynReason::OrderedEffects);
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
        for c in &g.drivers.conflicts {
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
                                && !opposite_edges(&units[UnitId::new(*i)], v)
                            {
                                hits.push((*i, vid.index()));
                            }
                        }
                    }
                }
            }
            for (i, j) in hits {
                self.add(i, DynReason::BlockingRace);
                self.add(j, DynReason::BlockingRace);
            }
        }

        // ---- generated clocks and latch glitches ---------------------------------------
        let mut comb_written = vec![false; g.ncells()];
        for u in units.iter() {
            if u.class.is_comb_like() {
                for a in u.writes.iter() {
                    comb_written[a.slot.index()] = true;
                }
            }
        }
        let mut gen_memo: HashMap<CellId, bool> = HashMap::new();
        for (uid, u) in units.iter_enumerated() {
            let i = uid.index();
            if u.class == UnitClass::Clocked {
                let mut gen_ = false;
                for w in &u.watches {
                    if matches!(w.edge, Edge::Pos | Edge::Neg) {
                        for a in w.acc.iter() {
                            let gn = *gen_memo
                                .entry(a.slot)
                                .or_insert_with(|| self.generated(a.slot));
                            gen_ |= gn;
                        }
                    }
                }
                if gen_ {
                    if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                        self.debug_generated(i, u);
                    }
                    let reads_comb = u
                        .reads
                        .iter()
                        .chain(u.watches.iter().flat_map(|w| w.iff_reads.iter()))
                        .any(|a| comb_written[a.slot.index()]);
                    if reads_comb {
                        self.add(i, DynReason::GeneratedClockReadsComb);
                    }
                }
            }
            let r = self.uref(i);
            let hazard = self.facts[d.insts[r.inst].def.index()].hazard[r.unit.index()];
            if hazard {
                let rd = u.reads.subtract(&u.writes);
                if rd.iter().any(|a| comb_written[a.slot.index()]) {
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
                    self.add(i, DynReason::LatchGlitch);
                }
            }
        }

        // ---- loops ---------------------------------------------------------------------
        let mut cycle_of: Vec<Option<usize>> = vec![None; n];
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
            if glitchy {
                for u in &c.units {
                    self.add(u.index(), DynReason::LatchGlitch);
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
        while let Some(i) = queue.pop() {
            if let Some(ci) = cycle_of[i] {
                for m in &g.comb.cycles[ci].units {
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
                    for (r, ra) in readers.get(&a.slot).into_iter().flatten() {
                        if *r != i
                            && self.why[*r].is_empty()
                            && !matches!(
                                units[UnitId::new(*r)].class,
                                UnitClass::Initial | UnitClass::Final
                            )
                            && overlaps(a, ra)
                        {
                            self.add(*r, DynReason::ReadsDynamic);
                            queue.push(*r);
                        }
                    }
                }
            }
            let timed = self.timed_only(i);
            for acc in self.needs(i) {
                for e in g.drivers.writers(&acc) {
                    let w = e.unit.index();
                    let wc = units[e.unit].class;
                    // an event-driven consumer also orders the commits of clocked writers by
                    // subscription, which the schedule cannot reproduce
                    if w != i
                        && (wc.is_comb_like() || (wc == UnitClass::Clocked && !timed))
                        && self.why[w].is_empty()
                    {
                        self.add(w, DynReason::FeedsDynamic);
                        queue.push(w);
                    }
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
                CombStep::Loop(refs)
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
            options: *o,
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
        }
    }
}
