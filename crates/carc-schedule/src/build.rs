// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Schedule construction. See the crate documentation for the rule it implements.

use crate::model::*;
use carc_analyze::comb::consumed;
use carc_analyze::drivers::ConflictKind;
use carc_analyze::slots::{Ctx, SlotKind};
use carc_analyze::{Access, Analysis, DefAnalysis, SlotId, Unit, UnitClass, UnitId, UnitOrigin};
use carc_ir::*;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

pub(crate) fn schedule_design(d: &Design, a: &Analysis, o: &SchedOptions) -> Schedule {
    let mut inst_count = vec![0usize; d.defs.len()];
    let mut hier = vec![false; d.defs.len()];
    for inst in d.insts.iter() {
        inst_count[inst.def.index()] += 1;
        if inst.parent.is_some() || !inst.children.is_empty() {
            hier[inst.def.index()] = true;
        }
    }
    // Side-effecting bodies whose relative order is decided by event subscription, design wide.
    let effects: usize = a
        .defs
        .iter()
        .map(|da| da.units.iter().filter(|u| effectful(u)).count() * inst_count[da.def.index()])
        .sum();
    let refs: Vec<&DefAnalysis> = a.defs.iter().collect();
    let defs: Vec<DefSchedule> = refs
        .par_iter()
        .map(|da| schedule_def(d, da, o, hier[da.def.index()], effects <= 1))
        .collect();
    let mut pkg_inits = Vec::new();
    for (pid, p) in d.packages.iter_enumerated() {
        for (vid, v) in p.vars.iter_enumerated() {
            if v.init.is_some() {
                pkg_inits.push((pid, vid));
            }
        }
    }
    Schedule {
        options: *o,
        pkg_inits,
        defs: defs.into_iter().collect(),
    }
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

/// Variables written as a whole on every path from the entry to the end of the body.
fn whole_writes(body: &Body) -> HashSet<VarId> {
    let n = body.blocks.len();
    let own: Vec<HashSet<VarId>> = body
        .blocks
        .iter()
        .map(|b| {
            let mut s = HashSet::new();
            for v in &b.ops {
                if let Op::Write {
                    place: Place::Var(x),
                    kind: WriteKind::Blocking,
                    ..
                } = &body.values[*v].op
                {
                    s.insert(*x);
                }
            }
            s
        })
        .collect();
    // None = "everything" (not yet constrained).
    let mut out: Vec<Option<HashSet<VarId>>> = vec![None; n];
    for _ in 0..(4 * n + 8) {
        let mut changed = false;
        for bi in (0..n).rev() {
            let succs = body.blocks[BlockId::new(bi)].term.successors();
            let mut meet: Option<HashSet<VarId>> = if succs.is_empty() {
                Some(HashSet::new())
            } else {
                None
            };
            for s in succs {
                if let Some(so) = &out[s.index()] {
                    meet = Some(match meet {
                        None => so.clone(),
                        Some(m) => m.intersection(so).copied().collect(),
                    });
                }
            }
            let new = meet.map(|m| m.union(&own[bi]).copied().collect::<HashSet<_>>());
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

struct Builder<'a> {
    d: &'a Design,
    da: &'a DefAnalysis,
    why: Vec<Vec<DynReason>>,
}

impl<'a> Builder<'a> {
    fn add(&mut self, u: usize, r: DynReason) {
        if !self.why[u].contains(&r) {
            self.why[u].push(r);
        }
    }

    fn proc_body(&self, u: &Unit) -> Option<(&'a Process, &'a Body)> {
        let UnitOrigin::Proc(p) = u.origin else {
            return None;
        };
        let def = &self.d.defs[self.da.def];
        let pr = &def.procs[p];
        Some((pr, &def.bodies[pr.body]))
    }

    /// Does the unit touch storage other than plain variables of its own Definition?
    fn non_var(&self, u: &Unit) -> bool {
        all_accesses(u)
            .chain(u.watches.iter().flat_map(|w| w.acc.iter()))
            .any(|a| !matches!(self.da.slots.slots[a.slot].kind, SlotKind::Var(_)))
    }

    /// Is something in the driver cone of `slot` an edge-triggered writer?
    fn generated(&self, slot: SlotId) -> bool {
        let mut stack = vec![slot];
        let mut seen_slots = HashSet::new();
        let mut seen_units = HashSet::new();
        while let Some(s) = stack.pop() {
            if !seen_slots.insert(s) {
                continue;
            }
            for e in self.da.drivers.of_slot(s) {
                let w = &self.da.units[e.unit];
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
        let u = &self.da.units[UnitId::new(i)];
        !u.class.is_comb_like()
            && !u.class.is_edge()
            && self.why[i]
                .iter()
                .all(|r| matches!(r, DynReason::Timed | DynReason::Suspends | DynReason::Forks))
    }

    /// Storage a dynamic unit's correctness depends on being up to date when it runs.
    fn needs(&self, i: usize) -> Vec<Access> {
        let u = &self.da.units[UnitId::new(i)];
        let wait_only = !u.class.is_comb_like()
            && !u.class.is_edge()
            && self.why[i]
                .iter()
                .all(|r| matches!(r, DynReason::Timed | DynReason::Suspends | DynReason::Forks));
        let mut v: Vec<Access> = u.trigger.iter().copied().collect();
        v.extend(u.watches.iter().flat_map(|w| w.iff_reads.iter().copied()));
        if !wait_only {
            v.extend(u.reads.iter().copied());
            return v;
        }
        let Some((_, body)) = self.proc_body(u) else {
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
                    let cb = &self.d.defs[self.da.def].bodies[*cond_body];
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
            if let Some(s) = self.da.slots.root_slot(Ctx::Def, p) {
                v.push(Access {
                    slot: s,
                    lo: 0,
                    hi: u64::MAX,
                    exact: false,
                });
            }
        }
        v
    }
}

fn schedule_def(
    d: &Design,
    da: &DefAnalysis,
    o: &SchedOptions,
    hier: bool,
    only_effect: bool,
) -> DefSchedule {
    let n = da.units.len();
    let mut b = Builder {
        d,
        da,
        why: vec![Vec::new(); n],
    };
    let units = &da.units;
    let comb_topo: HashSet<UnitId> = da.comb.topo.iter().copied().collect();
    let mut events: Vec<Option<&EventExpr>> = vec![None; n];

    // ---- intrinsic reasons -------------------------------------------------------------
    for (uid, u) in units.iter_enumerated() {
        let i = uid.index();
        if hier {
            b.add(i, DynReason::Hierarchy);
        }
        if matches!(u.origin, UnitOrigin::Conn { .. }) {
            b.add(i, DynReason::NonLocalStorage);
        }
        match u.class {
            UnitClass::Timed => b.add(i, DynReason::Timed),
            UnitClass::Hybrid => b.add(i, DynReason::Hybrid),
            UnitClass::Clocked | UnitClass::Level => {}
            _ => {
                if u.flags.suspends {
                    b.add(i, DynReason::Suspends);
                }
            }
        }
        if u.flags.forks {
            b.add(i, DynReason::Forks);
        }
        if u.flags.forces {
            b.add(i, DynReason::Forces);
        }
        if u.flags.dpi {
            b.add(i, DynReason::Dpi);
        }
        if u.incomplete {
            b.add(i, DynReason::Incomplete);
        }
        if b.non_var(u) {
            b.add(i, DynReason::NonLocalStorage);
        }
        if let Some((pr, body)) = b.proc_body(u) {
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
                b.add(i, DynReason::Suspends);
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
                    _ => b.add(i, DynReason::Incomplete),
                }
            }
        }
        if u.class.is_comb_like() {
            if !u.writes_nba.is_empty() {
                b.add(i, DynReason::NbaInComb);
            }
            if u.flags.side_effects {
                b.add(i, DynReason::SideEffectsInComb);
            }
            if !comb_topo.contains(&uid) {
                b.add(i, DynReason::Incomplete);
            }
        } else if u.class == UnitClass::Clocked && u.flags.side_effects && !only_effect {
            b.add(i, DynReason::OrderedEffects);
        }
    }

    // ---- conflicting drivers -----------------------------------------------------------
    for c in &da.drivers.conflicts {
        if c.kind == ConflictKind::NetResolved {
            continue;
        }
        for u in &c.units {
            b.add(u.index(), DynReason::Conflict(c.kind));
        }
    }

    // ---- blocking writes of clocked bodies seen by other units -------------------------
    let mut cand: HashMap<SlotId, Vec<(usize, Access)>> = HashMap::new();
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
            if b.timed_only(vid.index()) {
                continue;
            }
            for a in all_accesses(v).chain(v.watches.iter().flat_map(|w| w.acc.iter())) {
                if let Some(list) = cand.get(&a.slot) {
                    for (i, w) in list {
                        if *i != vid.index() && overlaps(w, a) {
                            hits.push((*i, vid.index()));
                        }
                    }
                }
            }
        }
        for (i, j) in hits {
            b.add(i, DynReason::BlockingRace);
            b.add(j, DynReason::BlockingRace);
        }
    }

    // ---- generated clocks and latch glitches -------------------------------------------
    let mut comb_written = vec![false; da.slots.len()];
    for u in units.iter() {
        if u.class.is_comb_like() {
            for a in u.writes.iter() {
                comb_written[a.slot.index()] = true;
            }
        }
    }
    let mut gen_memo: HashMap<SlotId, bool> = HashMap::new();
    for (uid, u) in units.iter_enumerated() {
        let i = uid.index();
        if u.class == UnitClass::Clocked {
            let mut gen_ = false;
            for w in &u.watches {
                if matches!(w.edge, Edge::Pos | Edge::Neg) {
                    for a in w.acc.iter() {
                        let g = *gen_memo
                            .entry(a.slot)
                            .or_insert_with(|| b.generated(a.slot));
                        gen_ |= g;
                    }
                }
            }
            if gen_ {
                let reads_comb = u
                    .reads
                    .iter()
                    .chain(u.watches.iter().flat_map(|w| w.iff_reads.iter()))
                    .any(|a| comb_written[a.slot.index()]);
                if reads_comb {
                    b.add(i, DynReason::GeneratedClockReadsComb);
                }
            }
        }
        let proc_comb = u.class.is_comb_like() && u.kind.is_some_and(|k| k != ProcKind::ContAssign);
        if proc_comb && let Some((_, body)) = b.proc_body(u) {
            let whole = whole_writes(body);
            let hazard = u
                .writes
                .iter()
                .any(|a| !da.slots.as_var(a.slot).is_some_and(|v| whole.contains(&v)));
            if hazard {
                let rd = u.reads.subtract(&u.writes);
                if rd.iter().any(|a| comb_written[a.slot.index()]) {
                    b.add(i, DynReason::LatchGlitch);
                }
            }
        }
    }

    // ---- loops -------------------------------------------------------------------------
    let mut cycle_of: Vec<Option<usize>> = vec![None; n];
    for (ci, c) in da.comb.cycles.iter().enumerate() {
        for u in &c.units {
            cycle_of[u.index()] = Some(ci);
            if o.loops == LoopPolicy::Dynamic {
                b.add(u.index(), DynReason::LoopPolicy);
            }
        }
        // A loop can hold state (a monotone ring keeps bits it once set), so like a latch it
        // must not be fed by values that glitch on the way to their settled value.
        let glitchy = c.units.iter().any(|m| {
            units[*m].reads.iter().any(|a| {
                da.drivers
                    .writers(a)
                    .any(|e| units[e.unit].class.is_comb_like() && !c.units.contains(&e.unit))
            })
        });
        if glitchy {
            for u in &c.units {
                b.add(u.index(), DynReason::LatchGlitch);
            }
        }
    }

    // ---- closure: what feeds a dynamic unit is dynamic ---------------------------------
    let mut readers: HashMap<SlotId, Vec<(usize, Access)>> = HashMap::new();
    for (uid, u) in units.iter_enumerated() {
        for a in u.reads.iter().chain(u.trigger.iter()).chain(
            u.watches
                .iter()
                .flat_map(|w| w.acc.iter().chain(w.iff_reads.iter())),
        ) {
            readers.entry(a.slot).or_default().push((uid.index(), *a));
        }
    }
    let mut queue: Vec<usize> = (0..n).filter(|i| !b.why[*i].is_empty()).collect();
    while let Some(i) = queue.pop() {
        if let Some(ci) = cycle_of[i] {
            for m in &da.comb.cycles[ci].units {
                if b.why[m.index()].is_empty() {
                    b.add(m.index(), DynReason::FeedsDynamic);
                    queue.push(m.index());
                }
            }
        }
        // Event-driven writers (everything but stimulus-like timed code) order their writes
        // against static readers by subscription; a static reader would instead see the final
        // value of its round.
        if !b.timed_only(i) {
            let u = &units[UnitId::new(i)];
            for a in u.writes.iter().chain(u.forced.iter()) {
                for (r, ra) in readers.get(&a.slot).into_iter().flatten() {
                    if *r != i
                        && b.why[*r].is_empty()
                        && !matches!(
                            units[UnitId::new(*r)].class,
                            UnitClass::Initial | UnitClass::Final
                        )
                        && overlaps(a, ra)
                    {
                        b.add(*r, DynReason::ReadsDynamic);
                        queue.push(*r);
                    }
                }
            }
        }
        let timed = b.timed_only(i);
        for acc in b.needs(i) {
            for e in da.drivers.writers(&acc) {
                let w = e.unit.index();
                let wc = units[e.unit].class;
                // an event-driven consumer also orders the commits of clocked writers by
                // subscription, which the schedule cannot reproduce
                if w != i
                    && (wc.is_comb_like() || (wc == UnitClass::Clocked && !timed))
                    && b.why[w].is_empty()
                {
                    b.add(w, DynReason::FeedsDynamic);
                    queue.push(w);
                }
            }
        }
    }

    // ---- placement ---------------------------------------------------------------------
    let dynf: Vec<bool> = b.why.iter().map(|w| !w.is_empty()).collect();
    let mut placement: IndexVec<UnitId, Placement> = (0..n).map(|_| Placement::Dynamic).collect();
    let mut initial = Vec::new();
    let mut finals = Vec::new();
    for (uid, u) in units.iter_enumerated() {
        if dynf[uid.index()] {
            continue;
        }
        match u.class {
            UnitClass::Initial => {
                initial.push(uid);
                placement[uid] = Placement::Initial;
            }
            UnitClass::Final => {
                finals.push(uid);
                placement[uid] = Placement::Final;
            }
            _ => {}
        }
    }

    // combinational steps
    let is_input = |s: SlotId| {
        matches!(
            da.slots.slots[s].var_kind,
            Some(VarKind::Port {
                dir: PortDir::Input | PortDir::Inout | PortDir::Ref
            })
        )
    };
    let comp = |u: UnitId| da.comb.scc.comp[u.index()];
    let topo = &da.comb.topo;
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
                if is_input(a.slot) && da.drivers.of_slot(a.slot).is_empty() {
                    ico = true;
                }
                for e in da.drivers.writers(a) {
                    if !members.contains(&e.unit) && ico_unit[e.unit.index()] {
                        ico = true;
                    }
                }
            }
        }
        for m in &members {
            ico_unit[m.index()] = ico;
            placement[*m] = if ico { Placement::Ico } else { Placement::Comb };
        }
        let step = if is_loop {
            CombStep::Loop(members)
        } else {
            CombStep::Unit(members[0])
        };
        if ico {
            ico_steps.push(step);
        } else {
            comb_steps.push(step);
        }
    }
    let mut comb_rank: IndexVec<UnitId, u32> = (0..n).map(|_| u32::MAX).collect();
    for (r, st) in ico_steps.iter().chain(comb_steps.iter()).enumerate() {
        for u in st.units() {
            comb_rank[*u] = r as u32;
        }
    }

    // clocked groups
    let mut triggers: Vec<Trigger> = Vec::new();
    let mut shared: HashMap<(Edge, Place), TrigId> = HashMap::new();
    let mut group_of: HashMap<Vec<TrigId>, usize> = HashMap::new();
    let mut clocked: Vec<ClockedGroup> = Vec::new();
    for (uid, u) in units.iter_enumerated() {
        let i = uid.index();
        if dynf[i] || u.class != UnitClass::Clocked {
            continue;
        }
        let Some(ev) = events[i] else { continue };
        let mut ids: Vec<TrigId> = Vec::new();
        for (t, w) in ev.terms.iter().zip(&u.watches) {
            let key = (t.edge, t.place.clone());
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
                        unit: uid,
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
        let g = *group_of.entry(ids.clone()).or_insert_with(|| {
            clocked.push(ClockedGroup {
                triggers: ids,
                units: Vec::new(),
                nba_slots: Vec::new(),
            });
            clocked.len() - 1
        });
        clocked[g].units.push(uid);
        for a in u.writes_nba.iter() {
            if !clocked[g].nba_slots.contains(&a.slot) {
                clocked[g].nba_slots.push(a.slot);
            }
        }
        placement[uid] = Placement::Clocked(g);
    }
    for g in &mut clocked {
        g.nba_slots.sort();
    }

    let dynamic: Vec<DynamicUnit> = (0..n)
        .filter(|i| dynf[*i])
        .map(|i| DynamicUnit {
            unit: UnitId::new(i),
            reasons: b.why[i].clone(),
        })
        .collect();
    let var_inits = d.defs[da.def]
        .vars
        .iter_enumerated()
        .filter(|(_, v)| v.init.is_some())
        .map(|(id, _)| id)
        .collect();
    let mut proc_unit = vec![None; d.defs[da.def].procs.len()];
    for (uid, u) in units.iter_enumerated() {
        if let UnitOrigin::Proc(p) = u.origin {
            proc_unit[p.index()] = Some(uid);
        }
    }
    DefSchedule {
        proc_unit,
        def: da.def,
        var_inits,
        triggers,
        initial,
        finals,
        ico: ico_steps,
        comb: comb_steps,
        clocked,
        dynamic,
        placement,
        comb_rank,
    }
}
