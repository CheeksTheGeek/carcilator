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
                hazard[i] = !u.writes.subtract(&u.must_writes).is_empty();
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

    /// Is the loop of `members` free of bit-level feedback, and are all its members stateless?
    /// Then it only looks cyclic because a unit groups several outputs (or a bus is one slot):
    /// the bits it computes have exactly one value for given inputs, whichever order they are
    /// evaluated in and whatever transient values the inputs went through, and the settle
    /// iteration reaches it. A store is one node (writes it makes, storage it depends on); a unit
    /// without per-store dependencies is one node reading what it does not write itself (the
    /// LRM sensitivity of `always_comb`).
    fn false_loop(&self, members: &[UnitId]) -> bool {
        let mut nodes: Vec<(AccessSet, AccessSet)> = Vec::new();
        for m in members {
            let u = &self.g.units[*m];
            let r = self.uref(m.index());
            if self.facts[self.d.insts[r.inst].def.index()].hazard[r.unit.index()] {
                if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
                    eprintln!("SCHED-FALSELOOP size {} no: stateful member", members.len());
                }
                return false;
            }
            match &u.write_deps {
                Some(v) if v.iter().all(|w| !w.reads.overlaps(&u.writes)) => {
                    nodes.extend(v.iter().map(|w| (w.writes.clone(), w.reads.clone())))
                }
                _ => nodes.push((u.writes.clone(), u.reads.subtract(&u.writes))),
            }
        }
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
            for (w, r) in nodes
                .iter()
                .enumerate()
                .filter(|(i, _)| indeg[*i] > 0)
                .map(|(_, n)| n)
                .take(3)
            {
                eprintln!("SCHED-CYCNODE w=[{}] r=[{}]", fmt(w), fmt(r));
            }
        }
        if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
            eprintln!(
                "SCHED-FALSELOOP size {} nodes {n} {}",
                members.len(),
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
                if self.o.strictness == Strictness::Exact
                    && rd.iter().any(|a| comb_written[a.slot.index()])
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
            if glitchy && self.o.strictness == Strictness::Exact && !self.false_loop(&c.units) {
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
        let mut parent: Vec<usize> = (0..n).collect();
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
                            parent[*r] = i;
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
                        parent[w] = i;
                        queue.push(w);
                    }
                }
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
            for i in 0..n {
                if parent[i] != i {
                    *count.entry(root(i)).or_default() += 1;
                }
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
