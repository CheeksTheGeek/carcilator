// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Is a structurally cyclic group of combinational units logically acyclic?
//!
//! A valid/ready handshake (`valid = a & ready_other`, `ready = ~full | ren`, ...) is a cycle of
//! the dependency graph at every granularity, yet for every value of its inputs the loop has
//! exactly one fixed point: the dependence only exists on paths a condition (`vld_r`) switches
//! off. Such a loop holds no state, so a glitch on its inputs cannot leave a trace, and the
//! static settle loop and the event-driven run reach the same value.
//!
//! The proof is three-valued simulation (Eichelberger 1965; Bryant 1987): with the loop's own
//! bits unknown (`X`) and the outside bits known, iterate the bit functions from the bottom
//! of the information order. The least fixed point `T` so reached is below every Boolean fixed
//! point `s` (`X <= s`, the functions are monotone, `s = F(s)`), so a `T` without `X` is the only
//! fixed point; any evaluation order from any start state reaches it (iterates from a Boolean
//! state stay above the iterates from `X`). The outside bits are not all known at once: the
//! simulation case-splits on the outside bit whose unknown value blocks most loop bits until every
//! bit that lies on a cycle resolves in every case. Bits off every cycle are functions of the
//! cyclic ones and need no proof.
//!
//! The functions come from [`carc_analyze::footprint::sym::sym_unit`]; a unit it cannot express
//! (arithmetic, loops, calls, four-state types) is opaque: its outputs never resolve, so the proof
//! fails when such a unit is on a cycle and is unaffected when it is downstream of one.

use super::Sched;
use carc_analyze::footprint::Env;
use carc_analyze::footprint::sym::{Dag, Nd, SymUnit, sym_unit};
use carc_analyze::global::CellId;
use carc_analyze::layout::Layout;
use carc_analyze::slots::Ctx;
use carc_analyze::{SlotId, UnitClass, UnitId};
use carc_ir::*;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

/// Case splits per proof.
const MAX_SPLITS: usize = 30_000;
/// Depth of the case-split tree.
const MAX_DEPTH: usize = 40;
/// DAG nodes evaluated per proof (a proof that needs more is given up: the loop stays dynamic).
const MAX_WORK: u64 = 400_000_000;
/// Loop bits per proof.
const MAX_BITS: usize = 200_000;
/// Feeder units (combinational drivers of outside bits) per proof, and how far back they go.
const MAX_FEEDERS: usize = 4_000;
const MAX_FEED_DEPTH: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum T {
    Zero,
    One,
    X,
}

impl T {
    fn not(self) -> T {
        match self {
            T::Zero => T::One,
            T::One => T::Zero,
            T::X => T::X,
        }
    }
    fn and(self, o: T) -> T {
        match (self, o) {
            (T::Zero, _) | (_, T::Zero) => T::Zero,
            (T::One, T::One) => T::One,
            _ => T::X,
        }
    }
    fn or(self, o: T) -> T {
        match (self, o) {
            (T::One, _) | (_, T::One) => T::One,
            (T::Zero, T::Zero) => T::Zero,
            _ => T::X,
        }
    }
    fn xor(self, o: T) -> T {
        match (self, o) {
            (T::X, _) | (_, T::X) => T::X,
            (a, b) => {
                if a == b {
                    T::Zero
                } else {
                    T::One
                }
            }
        }
    }
    fn mux(c: T, t: T, e: T) -> T {
        match c {
            T::One => t,
            T::Zero => e,
            T::X => {
                if t == e {
                    t
                } else {
                    T::X
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum VarRef {
    /// A bit of the loop.
    Loop(u32),
    /// A bit of the outside.
    Ext(u32),
}

/// One unit of the loop with a symbolic form, its variables resolved to loop or outside bits.
struct Member {
    sym: Rc<SymUnit>,
    /// Per DAG node: what a `Var` node stands for (unused for other nodes).
    vars: Vec<Option<VarRef>>,
    /// Loop bit and DAG node of each output.
    outs: Vec<(u32, u32)>,
}

pub(crate) type SymCache = std::cell::RefCell<HashMap<(usize, usize), Option<Rc<SymUnit>>>>;

impl Sched<'_> {
    fn sym_of(&self, i: usize) -> Option<Rc<SymUnit>> {
        let r = self.uref(i);
        let key = (self.d.insts[r.inst].def.index(), r.unit.index());
        if let Some(c) = self.sym.borrow().get(&key) {
            return c.clone();
        }
        let (da, _) = self.local(i);
        let body = self.unit_body(i);
        let layout = self.layout.get_or_init(|| Layout::new(&self.d.types));
        let res = body.and_then(|b| {
            let env = Env {
                d: self.d,
                def: da.def,
                layout,
                slots: &da.slots,
            };
            sym_unit(env, Ctx::Def, b).map(Rc::new)
        });
        self.sym.borrow_mut().insert(key, res.clone());
        res
    }

    /// Does the loop of `members` have exactly one fixed point for every value of its inputs,
    /// shown by three-valued simulation with case splitting (module docs)?
    pub(crate) fn unique_fixpoint(&self, members: &[UnitId]) -> bool {
        let dbg = std::env::var_os("CARC_SCHED_DEBUG").is_some();
        let fail = |why: &str| {
            if dbg {
                eprintln!("SCHED-PROOF size {} no: {why}", members.len());
            }
            false
        };
        // stateless combinational members only
        for m in members {
            let r = self.uref(m.index());
            let u = self.unit(m.index());
            if !u.class.is_comb_like()
                || u.class == UnitClass::Latch
                || self.facts[self.d.insts[r.inst].def.index()].hazard[r.unit.index()]
                || self.g.is_nonlocal(*m)
            {
                if dbg && members.len() >= 8 {
                    // how many members are of each kind, with an example of each
                    let mut cnt = [0usize; 4];
                    let mut ex: [Option<String>; 4] = Default::default();
                    for m in members {
                        let r = self.uref(m.index());
                        let u = self.unit(m.index());
                        let k = if !u.class.is_comb_like() {
                            0
                        } else if u.class == UnitClass::Latch {
                            1
                        } else if self.facts[self.d.insts[r.inst].def.index()].hazard
                            [r.unit.index()]
                        {
                            2
                        } else if self.g.is_nonlocal(*m) {
                            3
                        } else {
                            continue;
                        };
                        cnt[k] += 1;
                        if ex[k].is_none() {
                            ex[k] = Some(
                                u.writes
                                    .iter()
                                    .take(2)
                                    .map(|a| self.cell_name(a.slot))
                                    .collect::<Vec<_>>()
                                    .join(","),
                            );
                        }
                    }
                    eprintln!(
                        "SCHED-PROOF-WHY size {} not-comb {} latch {} hazard {} nonlocal {} e.g. {:?}",
                        members.len(),
                        cnt[0],
                        cnt[1],
                        cnt[2],
                        cnt[3],
                        ex
                    );
                }
                return fail("stateful or non-local member");
            }
        }
        let mut syms: Vec<Option<Rc<SymUnit>>> =
            members.iter().map(|m| self.sym_of(m.index())).collect();
        // Outside bits that other combinational units compute from still-outside bits stay
        // correlated (`o_vld = vld`): the units driving them join as feeders, up to a depth.
        let nmem = members.len();
        let mut all: Vec<UnitId> = members.to_vec();
        {
            let mut included: std::collections::HashSet<usize> =
                members.iter().map(|m| m.index()).collect();
            let mut depth: Vec<usize> = vec![0; all.len()];
            let mut at = 0;
            while at < all.len() && all.len() < MAX_FEEDERS {
                let Some(s) = syms[at].clone() else {
                    at += 1;
                    continue;
                };
                if depth[at] >= MAX_FEED_DEPTH {
                    at += 1;
                    continue;
                }
                let r = self.uref(all[at].index());
                for nd in &s.dag.nodes {
                    let Nd::Var(slot, bit) = nd else { continue };
                    let cell = self.g.cell(r.inst, *slot);
                    let mut found: Vec<usize> = self
                        .g
                        .drivers
                        .of_slot(cell)
                        .iter()
                        .filter(|e| e.acc.lo <= *bit && *bit < e.acc.hi)
                        .map(|e| e.unit.index())
                        .collect();
                    found.sort_unstable();
                    found.dedup();
                    let [f] = found[..] else { continue };
                    if included.contains(&f) {
                        continue;
                    }
                    let fr = self.uref(f);
                    let fu = self.unit(f);
                    if !fu.class.is_comb_like()
                        || fu.class == UnitClass::Latch
                        || self.facts[self.d.insts[fr.inst].def.index()].hazard[fr.unit.index()]
                        || self.g.is_nonlocal(UnitId::new(f))
                    {
                        continue;
                    }
                    let Some(fs) = self.sym_of(f) else { continue };
                    included.insert(f);
                    all.push(UnitId::new(f));
                    syms.push(Some(fs));
                    depth.push(depth[at] + 1);
                }
                at += 1;
            }
        }
        let members = &all[..];
        // the loop's bits: everything a member writes
        let mut loop_idx: HashMap<(CellId, u64), u32> = HashMap::new();
        let mut by_cell: HashMap<CellId, BTreeMap<u64, u32>> = HashMap::new();
        let mut add =
            |c: CellId, b: u64, loop_idx: &mut HashMap<(CellId, u64), u32>| -> Option<u32> {
                if loop_idx.len() >= MAX_BITS {
                    return None;
                }
                let n = loop_idx.len() as u32;
                match loop_idx.entry((c, b)) {
                    std::collections::hash_map::Entry::Occupied(_) => None,
                    std::collections::hash_map::Entry::Vacant(v) => {
                        v.insert(n);
                        by_cell.entry(c).or_default().insert(b, n);
                        Some(n)
                    }
                }
            };
        let mut opaque: Vec<usize> = Vec::new();
        for (k, m) in members.iter().enumerate() {
            let r = self.uref(m.index());
            match &syms[k] {
                Some(s) => {
                    for ((slot, bit), _) in &s.outs {
                        if self.g.is_variant(r.inst, *slot) {
                            return fail("variant storage");
                        }
                        let c = self.g.cell(r.inst, *slot);
                        if add(c, *bit, &mut loop_idx).is_none() {
                            return fail("two writers of a bit, or too many bits");
                        }
                    }
                }
                None => {
                    opaque.push(k);
                    for a in self.unit(m.index()).writes.iter() {
                        for b in a.lo..a.hi {
                            if add(a.slot, b, &mut loop_idx).is_none() {
                                return fail("two writers of a bit, or too many bits");
                            }
                        }
                    }
                }
            }
        }
        let nloop = loop_idx.len();
        // resolve variables of the symbolic members
        let mut ext_idx: HashMap<(CellId, u64), u32> = HashMap::new();
        let mut mem: Vec<Member> = Vec::new();
        for (k, m) in members.iter().enumerate() {
            let Some(s) = &syms[k] else { continue };
            let r = self.uref(m.index());
            let mut vars = vec![None; s.dag.nodes.len()];
            for (ni, nd) in s.dag.nodes.iter().enumerate() {
                if let Nd::Var(slot, bit) = nd {
                    if self.g.is_variant(r.inst, *slot) {
                        return fail("variant storage");
                    }
                    let key = (self.g.cell(r.inst, *slot), *bit);
                    vars[ni] = Some(match loop_idx.get(&key) {
                        Some(l) => VarRef::Loop(*l),
                        None => {
                            let n = ext_idx.len() as u32;
                            VarRef::Ext(*ext_idx.entry(key).or_insert(n))
                        }
                    });
                }
            }
            let outs = s
                .outs
                .iter()
                .map(|((slot, bit), n)| (loop_idx[&(self.g.cell(r.inst, *slot), *bit)], *n))
                .collect();
            mem.push(Member {
                sym: s.clone(),
                vars,
                outs,
            });
        }
        let must = match self.cyclic_bits(&mem, members, &syms, &opaque, &by_cell, nloop) {
            Some(m) => m,
            None => return fail("cycle graph too large"),
        };
        if must.is_empty() {
            if dbg {
                eprintln!(
                    "SCHED-PROOF size {nmem} yes: no bit lies on a cycle once the functions are simplified ({nloop} bits, {} feeders, {} opaque members)",
                    members.len() - nmem,
                    opaque.len()
                );
            }
            return true;
        }
        let mut names: Vec<String> = Vec::new();
        if dbg {
            names = vec![String::new(); nloop];
            for ((c, b), l) in &loop_idx {
                names[*l as usize] = format!("{}[{b}]", self.cell_name(*c));
            }
            for k in &opaque {
                eprintln!(
                    "SCHED-PROOF opaque member {}",
                    self.unit(members[*k].index())
                        .writes
                        .iter()
                        .take(2)
                        .map(|a| self.cell_name(a.slot))
                        .collect::<Vec<_>>()
                        .join(",")
                );
            }
        }
        let mut producer = vec![None; nloop];
        for (mi, m) in mem.iter().enumerate() {
            for (l, n) in &m.outs {
                producer[*l as usize] = Some((mi as u32, *n));
            }
        }
        let mut px = Prover {
            producer,
            names,
            mem: &mem,
            must: &must,
            ext_n: ext_idx.len(),
            splits: 0,
            work: 0,
            dbg,
        };
        let ok = px.solve(vec![T::X; nloop], vec![T::X; ext_idx.len()], 0);
        if dbg {
            eprintln!(
                "SCHED-PROOF size {} {} ({} bits, {} feeders, {} on cycles, {} outside bits, {} splits, {} opaque members)",
                nmem,
                if ok { "yes" } else { "no" },
                nloop,
                members.len() - nmem,
                must.len(),
                ext_idx.len(),
                px.splits,
                opaque.len()
            );
        }
        ok
    }

    /// The loop bits that lie on a cycle of the bit-level dependence graph (strongly connected
    /// components with an edge inside).
    fn cyclic_bits(
        &self,
        mem: &[Member],
        members: &[UnitId],
        syms: &[Option<Rc<SymUnit>>],
        opaque: &[usize],
        by_cell: &HashMap<CellId, BTreeMap<u64, u32>>,
        nloop: usize,
    ) -> Option<Vec<u32>> {
        // nodes: loop bits, then every member's DAG nodes, then one hub per opaque member
        let mut base = Vec::with_capacity(mem.len());
        let mut total = nloop;
        for m in mem {
            base.push(total);
            total += m.sym.dag.nodes.len();
        }
        let hub0 = total;
        total += opaque.len();
        if total > 4_000_000 {
            return None;
        }
        let mut succ: Vec<Vec<u32>> = vec![Vec::new(); total];
        for (mi, m) in mem.iter().enumerate() {
            let b = base[mi];
            for (ni, nd) in m.sym.dag.nodes.iter().enumerate() {
                let me = (b + ni) as u32;
                match *nd {
                    Nd::Const(_) => {}
                    Nd::Var(..) => {
                        if let Some(VarRef::Loop(l)) = m.vars[ni] {
                            succ[l as usize].push(me);
                        }
                    }
                    Nd::Not(a) => succ[b + a as usize].push(me),
                    Nd::And(a, c) | Nd::Or(a, c) | Nd::Xor(a, c) => {
                        succ[b + a as usize].push(me);
                        succ[b + c as usize].push(me);
                    }
                    Nd::Mux(c, t, e) => {
                        succ[b + c as usize].push(me);
                        succ[b + t as usize].push(me);
                        succ[b + e as usize].push(me);
                    }
                }
            }
            for (l, n) in &m.outs {
                succ[b + *n as usize].push(*l);
            }
        }
        for (oi, k) in opaque.iter().enumerate() {
            let hub = (hub0 + oi) as u32;
            let u = self.unit(members[*k].index());
            for a in u.reads.iter() {
                if let Some(bm) = by_cell.get(&a.slot) {
                    for (_, l) in bm.range(a.lo..a.hi) {
                        succ[*l as usize].push(hub);
                    }
                }
            }
            for a in u.writes.iter() {
                if let Some(bm) = by_cell.get(&a.slot) {
                    for (_, l) in bm.range(a.lo..a.hi) {
                        succ[hub as usize].push(*l);
                    }
                }
            }
        }
        let _ = syms;
        // Tarjan, iterative
        let n = total;
        let mut index = vec![u32::MAX; n];
        let mut low = vec![0u32; n];
        let mut on = vec![false; n];
        let mut comp = vec![u32::MAX; n];
        let mut csize: Vec<u32> = Vec::new();
        let mut st: Vec<u32> = Vec::new();
        let mut next = 0u32;
        for s in 0..n {
            if index[s] != u32::MAX {
                continue;
            }
            let mut work: Vec<(u32, usize)> = vec![(s as u32, 0)];
            index[s] = next;
            low[s] = next;
            next += 1;
            st.push(s as u32);
            on[s] = true;
            while let Some(&mut (v, ref mut ei)) = work.last_mut() {
                let vu = v as usize;
                if *ei < succ[vu].len() {
                    let w = succ[vu][*ei] as usize;
                    *ei += 1;
                    if index[w] == u32::MAX {
                        index[w] = next;
                        low[w] = next;
                        next += 1;
                        st.push(w as u32);
                        on[w] = true;
                        work.push((w as u32, 0));
                    } else if on[w] {
                        low[vu] = low[vu].min(index[w]);
                    }
                } else {
                    work.pop();
                    if let Some(&(p, _)) = work.last() {
                        low[p as usize] = low[p as usize].min(low[vu]);
                    }
                    if low[vu] == index[vu] {
                        let id = csize.len() as u32;
                        let mut sz = 0;
                        while let Some(x) = st.pop() {
                            on[x as usize] = false;
                            comp[x as usize] = id;
                            sz += 1;
                            if x as usize == vu {
                                break;
                            }
                        }
                        csize.push(sz);
                    }
                }
            }
        }
        let mut out = Vec::new();
        for l in 0..nloop {
            let selfloop = succ[l].contains(&(l as u32));
            if csize[comp[l] as usize] > 1 || selfloop {
                out.push(l as u32);
            }
        }
        Some(out)
    }
}

struct Prover<'a> {
    /// Member and DAG node that compute each loop bit.
    producer: Vec<Option<(u32, u32)>>,
    names: Vec<String>,
    mem: &'a [Member],
    must: &'a [u32],
    ext_n: usize,
    splits: usize,
    /// DAG nodes evaluated so far.
    work: u64,
    dbg: bool,
}

impl Prover<'_> {
    fn eval(dag: &Dag, vars: &[Option<VarRef>], st: &[T], ext: &[T], vals: &mut Vec<T>) {
        vals.clear();
        for (i, nd) in dag.nodes.iter().enumerate() {
            let v = match *nd {
                Nd::Const(b) => {
                    if b {
                        T::One
                    } else {
                        T::Zero
                    }
                }
                Nd::Var(..) => match vars[i] {
                    Some(VarRef::Loop(l)) => st[l as usize],
                    Some(VarRef::Ext(e)) => ext[e as usize],
                    None => T::X,
                },
                Nd::Not(a) => vals[a as usize].not(),
                Nd::And(a, b) => vals[a as usize].and(vals[b as usize]),
                Nd::Or(a, b) => vals[a as usize].or(vals[b as usize]),
                Nd::Xor(a, b) => vals[a as usize].xor(vals[b as usize]),
                Nd::Mux(c, t, e) => T::mux(vals[c as usize], vals[t as usize], vals[e as usize]),
            };
            vals.push(v);
        }
    }

    /// Run the loop from `st` under the outside assignment `ext` to its least fixed point.
    fn settle(&mut self, st: &mut [T], ext: &[T]) {
        let mut vals: Vec<T> = Vec::new();
        loop {
            let mut changed = false;
            for m in self.mem {
                self.work += m.sym.dag.nodes.len() as u64;
                Self::eval(&m.sym.dag, &m.vars, st, ext, &mut vals);
                for (l, n) in &m.outs {
                    let v = vals[*n as usize];
                    if st[*l as usize] != v {
                        st[*l as usize] = v;
                        changed = true;
                    }
                }
            }
            if !changed || self.work > MAX_WORK {
                return;
            }
        }
    }

    fn solve(&mut self, mut st: Vec<T>, mut ext: Vec<T>, depth: usize) -> bool {
        self.settle(&mut st, &ext);
        let unresolved: Vec<u32> = self
            .must
            .iter()
            .copied()
            .filter(|l| st[*l as usize] == T::X)
            .collect();
        if unresolved.is_empty() {
            return true;
        }
        if depth >= MAX_DEPTH || self.splits >= MAX_SPLITS || self.work > MAX_WORK {
            if self.dbg {
                eprintln!("SCHED-PROOF budget exhausted at depth {depth}");
            }
            return false;
        }
        // the outside bit that most of the unknown cone waits on (the cone continues through the
        // loop bits it reads, into the unit that computes them)
        let mut count = vec![0u32; self.ext_n];
        let mut allvals: Vec<Vec<T>> = Vec::with_capacity(self.mem.len());
        for m in self.mem {
            let mut vals: Vec<T> = Vec::new();
            Self::eval(&m.sym.dag, &m.vars, &st, &ext, &mut vals);
            allvals.push(vals);
        }
        let mut seen: Vec<Vec<bool>> = self
            .mem
            .iter()
            .map(|m| vec![false; m.sym.dag.nodes.len()])
            .collect();
        let mut work: Vec<(u32, u32)> = unresolved
            .iter()
            .filter_map(|l| self.producer[*l as usize])
            .collect();
        while let Some((mi, x)) = work.pop() {
            let m = &self.mem[mi as usize];
            if std::mem::replace(&mut seen[mi as usize][x as usize], true)
                || allvals[mi as usize][x as usize] != T::X
            {
                continue;
            }
            match m.sym.dag.nodes[x as usize] {
                Nd::Var(..) => match m.vars[x as usize] {
                    Some(VarRef::Ext(e)) => count[e as usize] += 1,
                    Some(VarRef::Loop(l)) => {
                        if let Some(p) = self.producer[l as usize] {
                            work.push(p);
                        }
                    }
                    None => {}
                },
                Nd::Const(_) => {}
                Nd::Not(a) => work.push((mi, a)),
                Nd::And(a, b) | Nd::Or(a, b) | Nd::Xor(a, b) => {
                    work.push((mi, a));
                    work.push((mi, b));
                }
                Nd::Mux(c, t, e) => {
                    work.push((mi, c));
                    work.push((mi, t));
                    work.push((mi, e));
                }
            }
        }
        let Some((pick, _)) = count
            .iter()
            .enumerate()
            .filter(|(i, c)| **c > 0 && ext[*i] == T::X)
            .max_by_key(|(i, c)| (**c, std::cmp::Reverse(*i)))
        else {
            if self.dbg {
                eprintln!(
                    "SCHED-PROOF {} cyclic bits stay unknown with every outside bit that matters fixed: {:?}",
                    unresolved.len(),
                    unresolved
                        .iter()
                        .take(8)
                        .map(|l| self.names[*l as usize].as_str())
                        .collect::<Vec<_>>()
                );
            }
            return false;
        };
        self.splits += 1;
        for v in [T::Zero, T::One] {
            ext[pick] = v;
            if !self.solve(st.clone(), ext.clone(), depth + 1) {
                return false;
            }
        }
        true
    }
}

#[allow(dead_code)]
fn _unused(_: SlotId) {}
