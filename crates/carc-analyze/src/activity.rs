// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A first activity-partition grouping, in the spirit of ESSENT (Beamer & Donofrio, "Efficient
//! Essential Signal Simulation").
//!
//! The combinational network, condensed by its loops, is cut into partitions that can be skipped
//! together when none of their inputs changed. Partitions are grown by three safe contractions:
//!
//! 1. a node with exactly one predecessor partition joins it (cannot create a cycle);
//! 2. nodes with identical predecessor partitions are siblings and are merged;
//! 3. small partitions merge into a successor one level above them (contractible: no other path).
//!
//! All merges respect a cost cap. Clocked units are grouped per clock domain. The result is
//! verified acyclic; on failure the grouping falls back to one partition per component.

use crate::access::{AccessBuf, AccessSet};
use crate::comb::{CombGraph, consumed};
use crate::domains::Domains;
use crate::graph::{Csr, tarjan};
use crate::units::{Unit, UnitClass, UnitId};
use carc_ir::*;
use std::collections::HashMap;

/// Tuning knobs.
#[derive(Clone, Copy, Debug)]
pub struct ActivityOptions {
    /// Partitions are not grown beyond this cost (IR values).
    pub max_cost: u64,
    /// Partitions below this cost are merged into a neighbour when possible.
    pub min_cost: u64,
}

impl Default for ActivityOptions {
    fn default() -> Self {
        ActivityOptions {
            max_cost: 4096,
            min_cost: 64,
        }
    }
}

/// What a partition holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PartKind {
    /// Combinational units, evaluated when an input changes.
    Comb,
    /// Edge-sensitive units of one clock domain.
    Clocked(usize),
}

/// One activity partition.
#[derive(Clone, Debug)]
pub struct Partition {
    /// Kind.
    pub kind: PartKind,
    /// Its units (topologically ordered for combinational ones).
    pub units: Vec<UnitId>,
    /// Sum of unit costs.
    pub cost: u64,
    /// Bits read but not produced inside the partition: a change here activates it.
    pub inputs: AccessSet,
    /// Bits written.
    pub outputs: AccessSet,
    /// Combinational partitions it depends on.
    pub preds: Vec<usize>,
}

/// The grouping.
#[derive(Clone, Debug, Default)]
pub struct ActivityPlan {
    /// Combinational partitions first, in topological order, then clocked ones per domain.
    pub partitions: Vec<Partition>,
    /// Partition of each combinational or edge unit.
    pub unit_part: HashMap<UnitId, usize>,
    /// The contraction produced a cycle and the fallback grouping was used (should not happen).
    pub fell_back: bool,
}

struct Uf(Vec<u32>);
impl Uf {
    fn find(&mut self, x: u32) -> u32 {
        let mut r = x;
        while self.0[r as usize] != r {
            r = self.0[r as usize];
        }
        let mut c = x;
        while self.0[c as usize] != r {
            let n = self.0[c as usize];
            self.0[c as usize] = r;
            c = n;
        }
        r
    }
    fn union(&mut self, a: u32, b: u32) -> u32 {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            self.0[b as usize] = a;
        }
        a
    }
}

impl ActivityPlan {
    /// Build the plan.
    pub fn build(
        units: &IndexVec<UnitId, Unit>,
        g: &CombGraph,
        domains: &Domains,
        opts: ActivityOptions,
    ) -> Self {
        let n = g.nunits;
        let total = g.fwd.len();
        // Included nodes: combinational units and the segments between them.
        let included: Vec<bool> = (0..total)
            .map(|v| v >= n || units[UnitId::new(v)].class.is_comb_like())
            .collect();
        // Work on components of the full graph (loops collapse).
        let ncomp = g.scc.ncomp;
        let mut cost = vec![0u64; ncomp];
        let mut has_node = vec![false; ncomp];
        for v in 0..total {
            if !included[v] {
                continue;
            }
            let c = g.scc.comp[v] as usize;
            has_node[c] = true;
            if v < n {
                cost[c] += u64::from(units[UnitId::new(v)].cost);
            }
        }
        // Predecessor components (restricted to included nodes).
        let mut preds: Vec<Vec<u32>> = vec![Vec::new(); ncomp];
        for v in 0..total {
            if !included[v] {
                continue;
            }
            let cv = g.scc.comp[v];
            for &w in g.fwd.succ(v as u32) {
                if included[w as usize] {
                    let cw = g.scc.comp[w as usize];
                    if cw != cv {
                        preds[cw as usize].push(cv);
                    }
                }
            }
        }
        for p in &mut preds {
            p.sort_unstable();
            p.dedup();
        }
        let mut uf = Uf((0..ncomp as u32).collect());
        let mut pcost = cost.clone();
        let order: Vec<usize> = (0..ncomp).rev().filter(|c| has_node[*c]).collect();
        // 1. single-parent absorption.
        for &c in &order {
            let mut ps: Vec<u32> = preds[c].iter().map(|&p| uf.find(p)).collect();
            ps.sort_unstable();
            ps.dedup();
            let me = uf.find(c as u32);
            ps.retain(|&p| p != me);
            if ps.len() == 1 {
                let p = ps[0];
                if pcost[p as usize] + pcost[me as usize] <= opts.max_cost {
                    let r = uf.union(p, me);
                    let sum = pcost[p as usize] + pcost[me as usize];
                    pcost[r as usize] = sum;
                }
            }
        }
        // 2. identical-predecessor siblings.
        let mut groups: HashMap<Vec<u32>, u32> = HashMap::new();
        for &c in &order {
            let me = uf.find(c as u32);
            if me != c as u32 {
                continue;
            }
            let mut ps: Vec<u32> = preds[c].iter().map(|&p| uf.find(p)).collect();
            ps.sort_unstable();
            ps.dedup();
            ps.retain(|&p| p != me);
            if ps.is_empty() {
                continue;
            }
            if let Some(&other) = groups.get(&ps) {
                let o = uf.find(other);
                if o != me && pcost[o as usize] + pcost[me as usize] <= opts.max_cost {
                    let sum = pcost[o as usize] + pcost[me as usize];
                    let r = uf.union(o, me);
                    pcost[r as usize] = sum;
                    groups.insert(ps, r);
                    continue;
                }
            }
            groups.insert(ps, me);
        }
        // 3. merge small partitions into a successor one level up.
        for _ in 0..4 {
            let (part_of, nparts, ppreds) = Self::partition_graph(&mut uf, &order, &preds);
            let lvl = Self::levels(nparts, &ppreds);
            let mut used = vec![false; nparts];
            let mut merged = false;
            // successor lists
            let mut succs: Vec<Vec<u32>> = vec![Vec::new(); nparts];
            for (s, ps) in ppreds.iter().enumerate() {
                for &p in ps {
                    succs[p as usize].push(s as u32);
                }
            }
            let mut rep_of_part: Vec<u32> = vec![0; nparts];
            for &c in &order {
                rep_of_part[part_of[uf.find(c as u32) as usize] as usize] = uf.find(c as u32);
            }
            for p in 0..nparts {
                if used[p] || pcost[rep_of_part[p] as usize] >= opts.min_cost {
                    continue;
                }
                let target = succs[p].iter().copied().find(|&s| {
                    !used[s as usize]
                        && lvl[s as usize] == lvl[p] + 1
                        && pcost[rep_of_part[s as usize] as usize] + pcost[rep_of_part[p] as usize]
                            <= opts.max_cost
                });
                if let Some(s) = target {
                    used[p] = true;
                    used[s as usize] = true;
                    let (a, b) = (rep_of_part[p], rep_of_part[s as usize]);
                    let sum = pcost[a as usize] + pcost[b as usize];
                    let r = uf.union(b, a);
                    pcost[r as usize] = sum;
                    merged = true;
                }
            }
            if !merged {
                break;
            }
        }
        // Materialise and verify.
        let (part_of, nparts, ppreds) = Self::partition_graph(&mut uf, &order, &preds);
        let edges: Vec<(u32, u32)> = ppreds
            .iter()
            .enumerate()
            .flat_map(|(s, ps)| ps.iter().map(move |&p| (p, s as u32)))
            .collect();
        let pg = Csr::from_edges(nparts, edges);
        let acyclic = tarjan(&pg).ncomp == nparts;
        let mut plan = ActivityPlan::default();
        let (part_of, nparts, ppreds) = if acyclic {
            (part_of, nparts, ppreds)
        } else {
            plan.fell_back = true;
            let mut uf2 = Uf((0..ncomp as u32).collect());
            let _ = &mut uf2;
            let mut m = vec![u32::MAX; ncomp];
            for (k, &c) in order.iter().enumerate() {
                m[c] = k as u32;
            }
            let pp: Vec<Vec<u32>> = order
                .iter()
                .map(|&c| {
                    preds[c]
                        .iter()
                        .filter(|&&p| m[p as usize] != u32::MAX)
                        .map(|&p| m[p as usize])
                        .collect()
                })
                .collect();
            (m, order.len(), pp)
        };
        // Topological order of partitions by level, then index.
        let lvl = Self::levels(nparts, &ppreds);
        let mut idx: Vec<usize> = (0..nparts).collect();
        idx.sort_by_key(|&p| (lvl[p], p));
        let mut newid = vec![0usize; nparts];
        for (k, &p) in idx.iter().enumerate() {
            newid[p] = k;
        }
        let mut parts: Vec<Partition> = (0..nparts)
            .map(|_| Partition {
                kind: PartKind::Comb,
                units: Vec::new(),
                cost: 0,
                inputs: AccessSet::new(),
                outputs: AccessSet::new(),
                preds: Vec::new(),
            })
            .collect();
        let rep_to_part = |uf: &mut Uf, c: u32| -> usize {
            let key = if plan.fell_back { c } else { uf.find(c) };
            newid[part_of[key as usize] as usize]
        };
        for &u in &g.topo {
            let c = g.scc.comp[u.index()];
            let pi = rep_to_part(&mut uf, c);
            parts[pi].units.push(u);
            parts[pi].cost += u64::from(units[u].cost);
            plan.unit_part.insert(u, pi);
        }
        for (s, ps) in ppreds.iter().enumerate() {
            let me = newid[s];
            let mut v: Vec<usize> = ps.iter().map(|&p| newid[p as usize]).collect();
            v.sort_unstable();
            v.dedup();
            parts[me].preds = v;
        }
        parts.retain(|p| !p.units.is_empty());
        // Re-number after dropping partitions that hold only segments.
        let mut remap: HashMap<usize, usize> = HashMap::new();
        let mut keep: Vec<usize> = plan.unit_part.values().copied().collect();
        keep.sort_unstable();
        keep.dedup();
        for (k, &o) in keep.iter().enumerate() {
            remap.insert(o, k);
        }
        for v in plan.unit_part.values_mut() {
            *v = remap[v];
        }
        // `parts` was filtered in index order, which matches `keep` order.
        for p in &mut parts {
            p.preds = p
                .preds
                .iter()
                .filter_map(|x| remap.get(x).copied())
                .collect();
        }
        for p in &mut parts {
            let mut ins = AccessBuf::default();
            let mut outs = AccessBuf::default();
            for &u in &p.units {
                ins.extend_set(&consumed(&units[u]));
                outs.extend_set(&units[u].writes);
            }
            let outs = outs.finish();
            p.inputs = ins.finish().subtract(&outs);
            p.outputs = outs;
        }
        // Clocked groups, one per domain.
        for (di, d) in domains.domains.iter().enumerate() {
            let mut p = Partition {
                kind: PartKind::Clocked(di),
                units: d.units.clone(),
                cost: 0,
                inputs: AccessSet::new(),
                outputs: AccessSet::new(),
                preds: Vec::new(),
            };
            let (mut ins, mut outs) = (AccessBuf::default(), AccessBuf::default());
            for &u in &p.units {
                p.cost += u64::from(units[u].cost);
                ins.extend_set(&units[u].reads);
                outs.extend_set(&units[u].writes);
            }
            p.inputs = ins.finish();
            p.outputs = outs.finish();
            let id = parts.len();
            for &u in &p.units {
                if units[u].class == UnitClass::Hybrid || units[u].class.is_edge() {
                    plan.unit_part.insert(u, id);
                }
            }
            parts.push(p);
        }
        plan.partitions = parts;
        plan
    }

    /// Dense partition numbering over the surviving representatives; returns the map from
    /// representative component to dense id, the count and the predecessor lists.
    fn partition_graph(
        uf: &mut Uf,
        order: &[usize],
        preds: &[Vec<u32>],
    ) -> (Vec<u32>, usize, Vec<Vec<u32>>) {
        let mut part_of: Vec<u32> = vec![u32::MAX; preds.len()];
        let mut count = 0u32;
        for &c in order {
            let r = uf.find(c as u32) as usize;
            if part_of[r] == u32::MAX {
                part_of[r] = count;
                count += 1;
            }
        }
        let mut pp: Vec<Vec<u32>> = vec![Vec::new(); count as usize];
        for &c in order {
            let me = part_of[uf.find(c as u32) as usize];
            for &p in &preds[c] {
                let pr = part_of[uf.find(p) as usize];
                if pr != me {
                    pp[me as usize].push(pr);
                }
            }
        }
        for v in &mut pp {
            v.sort_unstable();
            v.dedup();
        }
        (part_of, pp.len(), pp)
    }

    /// Longest-path level of every partition (assumes acyclic).
    fn levels(n: usize, preds: &[Vec<u32>]) -> Vec<u32> {
        let mut lvl = vec![0u32; n];
        let mut indeg = vec![0u32; n];
        let mut succs: Vec<Vec<u32>> = vec![Vec::new(); n];
        for (s, ps) in preds.iter().enumerate() {
            indeg[s] = ps.len() as u32;
            for &p in ps {
                succs[p as usize].push(s as u32);
            }
        }
        let mut q: Vec<u32> = (0..n as u32).filter(|&i| indeg[i as usize] == 0).collect();
        while let Some(v) = q.pop() {
            for &s in &succs[v as usize] {
                lvl[s as usize] = lvl[s as usize].max(lvl[v as usize] + 1);
                indeg[s as usize] -= 1;
                if indeg[s as usize] == 0 {
                    q.push(s);
                }
            }
        }
        lvl
    }
}
