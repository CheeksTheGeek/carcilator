// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The combinational graph: units connected through the bit ranges they write and read, its
//! strongly connected components (combinational loops) and a topological level for every unit.
//!
//! The graph is bipartite. A *segment* is a stretch of one slot between two consecutive interval
//! boundaries; a writer points at the segments it covers, a segment points at the readers that
//! cover it. Two units that touch different bits of one vector therefore never connect, which is
//! what makes `assign a[0] = a[1]; assign a[1] = a[0];` an honest loop and
//! `assign a[1] = a[0]; assign a[2] = a[1];` a chain.
//!
//! Cf. Verilator `V3SchedAcyclic.cpp:100-165` (variable/logic vertices, ignoring a read of a
//! variable the same logic writes) and `:365-383` (UNOPTFLAT report with an example path). We
//! differ by keeping loops in the graph (the component is settled, not split) and by working on
//! bit ranges instead of whole variables.

use crate::access::{Access, AccessBuf, AccessSet, SlotId};
use crate::graph::{Csr, Scc, tarjan};
use crate::units::{Unit, UnitClass, UnitId};
use carc_ir::*;
use std::collections::VecDeque;

/// Total segment-edge budget for one slot before it is coarsened to a single segment.
const SLOT_EDGE_BUDGET: usize = 1 << 20;

/// A stretch of one slot.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SegRef {
    /// The storage root.
    pub slot: SlotId,
    /// First bit.
    pub lo: u64,
    /// One past the last bit.
    pub hi: u64,
}

/// One step of a cycle path.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CycleStep {
    /// A unit.
    Unit(UnitId),
    /// A stretch of a signal passed from one unit to the next.
    Signal(SegRef),
}

/// A signal that could be split to break a loop (cf. Verilator `reportLoopVars`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SplitCandidate {
    /// The signal.
    pub slot: SlotId,
    /// Its size in bits.
    pub bits: u64,
}

/// A combinational loop.
#[derive(Clone, Debug)]
pub struct CombCycle {
    /// The units in the strongly connected component, sorted.
    pub units: Vec<UnitId>,
    /// The signal stretches in it.
    pub signals: Vec<SegRef>,
    /// One shortest cycle, alternating unit and signal, starting at the lowest unit and ending at
    /// the signal that leads back to it.
    pub path: Vec<CycleStep>,
    /// A latch is part of the loop (it may be intentional state).
    pub through_latch: bool,
    /// Signals in the loop, narrowest first.
    pub candidates: Vec<SplitCandidate>,
}

/// The combinational graph of a Definition.
#[derive(Clone, Debug, Default)]
pub struct CombGraph {
    /// Number of units; nodes `0..nunits` are units, the rest segments.
    pub nunits: usize,
    /// The segments (node `nunits + i` is `segs[i]`).
    pub segs: Vec<SegRef>,
    /// Writer → segment → reader edges.
    pub fwd: Csr,
    /// The same reversed.
    pub rev: Csr,
    /// Components of all nodes.
    pub scc: Scc,
    /// Non-trivial components.
    pub cycles: Vec<CombCycle>,
    /// Combinational units in topological order (loops grouped).
    pub topo: Vec<UnitId>,
    /// Longest chain of combinational units ending at each unit (0 for sources);
    /// `u32::MAX` for units that are not combinational.
    pub level: Vec<u32>,
    /// Slots whose segments were coarsened to one for the edge budget.
    pub coarse_slots: Vec<SlotId>,
}

/// The bits a unit consumes in the combinational network.
pub fn consumed(u: &Unit) -> AccessSet {
    match u.class {
        UnitClass::Comb | UnitClass::Latch => match u.kind {
            Some(ProcKind::ContAssign) | None => u.reads.clone(),
            _ => u.reads.subtract(&u.writes),
        },
        UnitClass::Level => u.trigger.clone(),
        UnitClass::Clocked | UnitClass::Hybrid => u.reads.union(&u.trigger),
        _ => AccessSet::new(),
    }
}

/// The bits a unit produces for the combinational network.
pub fn produced(u: &Unit) -> &AccessSet {
    static EMPTY: AccessSet = AccessSet::new();
    if u.class.is_comb_like() {
        &u.writes
    } else {
        &EMPTY
    }
}

impl CombGraph {
    /// Build for the given units.
    pub fn build(units: &IndexVec<UnitId, Unit>) -> Self {
        let n = units.len();
        let mut prod: Vec<(SlotId, u64, u64, u32)> = Vec::new();
        let mut cons: Vec<(SlotId, u64, u64, u32)> = Vec::new();
        for (id, u) in units.iter_enumerated() {
            for a in produced(u).iter() {
                prod.push((a.slot, a.lo, a.hi, id.index() as u32));
            }
            for a in consumed(u).iter() {
                cons.push((a.slot, a.lo, a.hi, id.index() as u32));
            }
        }
        prod.sort_unstable();
        cons.sort_unstable();
        let mut segs: Vec<SegRef> = Vec::new();
        let mut edges: Vec<(u32, u32)> = Vec::new();
        let mut coarse = Vec::new();
        let (mut i, mut j) = (0, 0);
        while i < prod.len() && j < cons.len() {
            let (ps, cs) = (prod[i].0, cons[j].0);
            if ps < cs {
                while i < prod.len() && prod[i].0 == ps {
                    i += 1;
                }
                continue;
            }
            if cs < ps {
                while j < cons.len() && cons[j].0 == cs {
                    j += 1;
                }
                continue;
            }
            let slot = ps;
            let i2 = i + prod[i..].iter().take_while(|x| x.0 == slot).count();
            let j2 = j + cons[j..].iter().take_while(|x| x.0 == slot).count();
            let (pp, cc) = (&prod[i..i2], &cons[j..j2]);
            let mut pts: Vec<u64> = Vec::with_capacity(2 * (pp.len() + cc.len()));
            for x in pp.iter().chain(cc.iter()) {
                pts.push(x.1);
                pts.push(x.2);
            }
            pts.sort_unstable();
            pts.dedup();
            // Estimate the number of edges; coarsen to one segment if too many.
            let cover = |lo: u64, hi: u64, pts: &[u64]| {
                let a = pts.partition_point(|&p| p < lo);
                let b = pts.partition_point(|&p| p < hi);
                (a, b)
            };
            let est: usize = pp
                .iter()
                .chain(cc.iter())
                .map(|x| {
                    let (a, b) = cover(x.1, x.2, &pts);
                    b - a
                })
                .sum();
            if est > SLOT_EDGE_BUDGET {
                coarse.push(slot);
                pts = vec![pts[0], *pts.last().unwrap_or(&0)];
            }
            let base = segs.len();
            for w in pts.windows(2) {
                segs.push(SegRef {
                    slot,
                    lo: w[0],
                    hi: w[1],
                });
            }
            for x in pp {
                let (a, b) = cover(x.1, x.2, &pts);
                for s in a..b {
                    edges.push((x.3, (n + base + s) as u32));
                }
            }
            for x in cc {
                let (a, b) = cover(x.1, x.2, &pts);
                for s in a..b {
                    edges.push(((n + base + s) as u32, x.3));
                }
            }
            i = i2;
            j = j2;
        }
        let total = n + segs.len();
        let fwd = Csr::from_edges(total, edges);
        let rev = fwd.reversed();
        let scc = tarjan(&fwd);
        let mut g = CombGraph {
            nunits: n,
            segs,
            fwd,
            rev,
            scc,
            cycles: Vec::new(),
            topo: Vec::new(),
            level: vec![u32::MAX; n],
            coarse_slots: coarse,
        };
        g.derive(units);
        g
    }

    fn derive(&mut self, units: &IndexVec<UnitId, Unit>) {
        let n = self.nunits;
        let total = self.fwd.len();
        let (off, nodes) = self.scc.members();
        // Levels in topological order: highest component number first.
        let mut lvl = vec![0u32; self.scc.ncomp];
        for c in (0..self.scc.ncomp).rev() {
            let mem = &nodes[off[c] as usize..off[c + 1] as usize];
            let w = mem.iter().any(|&m| (m as usize) < n) as u32;
            let here = lvl[c];
            for &m in mem {
                for &s in self.fwd.succ(m) {
                    let sc = self.scc.comp[s as usize] as usize;
                    if sc != c {
                        lvl[sc] = lvl[sc].max(here + w);
                    }
                }
            }
        }
        for u in 0..n {
            if units[UnitId::new(u)].class.is_comb_like() {
                self.level[u] = lvl[self.scc.comp[u] as usize];
            }
        }
        for c in (0..self.scc.ncomp).rev() {
            for &m in &nodes[off[c] as usize..off[c + 1] as usize] {
                if (m as usize) < n && units[UnitId::new(m as usize)].class.is_comb_like() {
                    self.topo.push(UnitId::new(m as usize));
                }
            }
        }
        // Cycles.
        let mut cycles = Vec::new();
        for c in 0..self.scc.ncomp {
            let mem = &nodes[off[c] as usize..off[c + 1] as usize];
            if mem.len() < 2 {
                continue;
            }
            cycles.push(self.describe_cycle(c as u32, mem, units));
        }
        cycles.sort_by_key(|c| c.units.first().copied());
        self.cycles = cycles;
        let _ = total;
    }

    fn seg(&self, node: u32) -> SegRef {
        self.segs[node as usize - self.nunits]
    }

    fn describe_cycle(&self, comp: u32, mem: &[u32], units: &IndexVec<UnitId, Unit>) -> CombCycle {
        let n = self.nunits;
        let us: Vec<UnitId> = mem
            .iter()
            .filter(|&&m| (m as usize) < n)
            .map(|&m| UnitId::new(m as usize))
            .collect();
        let signals: Vec<SegRef> = mem
            .iter()
            .filter(|&&m| (m as usize) >= n)
            .map(|&m| self.seg(m))
            .collect();
        // Shortest cycle through the lowest unit, by BFS inside the component.
        let start = us.first().map_or(mem[0], |u| u.index() as u32);
        let mut parent: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
        let mut q = VecDeque::new();
        q.push_back(start);
        let mut closing = None;
        'bfs: while let Some(v) = q.pop_front() {
            for &w in self.fwd.succ(v) {
                if self.scc.comp[w as usize] != comp {
                    continue;
                }
                if w == start {
                    closing = Some(v);
                    break 'bfs;
                }
                if let std::collections::hash_map::Entry::Vacant(e) = parent.entry(w) {
                    e.insert(v);
                    q.push_back(w);
                }
            }
        }
        let mut rev_path = Vec::new();
        if let Some(mut v) = closing {
            loop {
                rev_path.push(v);
                if v == start {
                    break;
                }
                v = parent[&v];
            }
        }
        rev_path.reverse();
        let path = rev_path
            .into_iter()
            .map(|v| {
                if (v as usize) < n {
                    CycleStep::Unit(UnitId::new(v as usize))
                } else {
                    CycleStep::Signal(self.seg(v))
                }
            })
            .collect();
        let mut cands: Vec<SplitCandidate> = Vec::new();
        for s in &signals {
            if !cands.iter().any(|c| c.slot == s.slot) {
                cands.push(SplitCandidate {
                    slot: s.slot,
                    bits: 0,
                });
            }
        }
        CombCycle {
            through_latch: us.iter().any(|u| units[*u].class == UnitClass::Latch),
            units: us,
            signals,
            path,
            candidates: cands,
        }
    }

    /// Fill the sizes of split candidates and order them narrowest first.
    pub fn rank_candidates(&mut self, bits_of: impl Fn(SlotId) -> u64) {
        for c in &mut self.cycles {
            for x in &mut c.candidates {
                x.bits = bits_of(x.slot);
            }
            c.candidates.sort_by_key(|x| (x.bits, x.slot));
        }
    }

    /// Units that directly feed `unit` through some segment.
    pub fn fanin(&self, unit: UnitId) -> Vec<UnitId> {
        let mut out = Vec::new();
        for &s in self.rev.succ(unit.index() as u32) {
            for &p in self.rev.succ(s) {
                if (p as usize) < self.nunits {
                    out.push(UnitId::new(p as usize));
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Merge accesses into one set (small helper for callers that gather them).
pub fn collect(a: impl IntoIterator<Item = Access>) -> AccessSet {
    let mut b = AccessBuf::default();
    for x in a {
        b.push(x);
    }
    b.finish()
}
