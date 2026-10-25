// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Clock-domain classification.
//!
//! An edge-sensitive unit is assigned the clock terms of its sensitivity list. In
//! `always @(posedge clk or negedge rst_n)` the reset is recognised as the edge term whose signal
//! decides the first branch after the wake-up (`if (!rst_n) ... else ...`); the other terms are
//! the clocks. When every term looks like a reset the unit is ambiguous and all terms are
//! treated as clocks.

use crate::access::AccessSet;
use crate::drivers::Drivers;
use crate::footprint::{Env, Summaries};
use crate::units::{EdgeRef, Unit, UnitClass, UnitId, UnitOrigin, first_branch_reads};
use carc_ir::*;
use std::collections::HashMap;

/// A set of clock edges shared by some units.
#[derive(Clone, Debug)]
pub struct ClockDomain {
    /// The clock terms (edge, signal), sorted.
    pub clocks: Vec<(Edge, AccessSet)>,
    /// The units clocked by exactly this set.
    pub units: Vec<UnitId>,
    /// Asynchronous resets seen on these units (edge, signal), deduplicated.
    pub resets: Vec<(Edge, AccessSet)>,
}

/// A signal used as a clock.
#[derive(Clone, Debug)]
pub struct ClockSignal {
    /// The bits.
    pub acc: AccessSet,
    /// Edges it is used with.
    pub edges: Vec<Edge>,
    /// The units it clocks.
    pub units: Vec<UnitId>,
    /// Units that write it (non-empty means a generated or gated clock).
    pub driven_by: Vec<UnitId>,
}

/// Clock domains of a Definition.
#[derive(Clone, Debug, Default)]
pub struct Domains {
    /// The distinct domains.
    pub domains: Vec<ClockDomain>,
    /// Domain index of each edge-sensitive unit.
    pub unit_domain: HashMap<UnitId, usize>,
    /// Every clock-like signal.
    pub signals: Vec<ClockSignal>,
    /// Units that wait on named events or have a dynamic clock, not classified into a domain.
    pub timed: Vec<UnitId>,
    /// Edge units whose reset/clock roles could not be separated.
    pub ambiguous: Vec<UnitId>,
}

type TermKey = (u8, AccessSet);

fn edge_code(e: Edge) -> u8 {
    match e {
        Edge::Change => 0,
        Edge::Pos => 1,
        Edge::Neg => 2,
        Edge::Event => 3,
    }
}

impl Domains {
    /// Fill the role fields of the units and group them.
    pub fn build(
        env: Env<'_>,
        sums: &Summaries,
        units: &mut IndexVec<UnitId, Unit>,
        drivers: &Drivers,
    ) -> Self {
        let mut out = Domains::default();
        let mut by_key: HashMap<Vec<TermKey>, usize> = HashMap::new();
        let mut sigs: HashMap<AccessSet, usize> = HashMap::new();
        let ids: Vec<UnitId> = units.indices().collect();
        for id in ids {
            let class = units[id].class;
            if class == UnitClass::Timed {
                out.timed.push(id);
                continue;
            }
            if !class.is_edge() {
                continue;
            }
            let u = &units[id];
            let edge_idx: Vec<usize> = u
                .watches
                .iter()
                .enumerate()
                .filter(|(_, w)| matches!(w.edge, Edge::Pos | Edge::Neg))
                .map(|(i, _)| i)
                .collect();
            let mut resets_idx: Vec<usize> = Vec::new();
            if edge_idx.len() > 1 {
                if let UnitOrigin::Proc(pid) = u.origin {
                    let body = &env.d.defs[env.def].bodies[env.d.defs[env.def].procs[pid].body];
                    let br = first_branch_reads(env, sums, body);
                    resets_idx = edge_idx
                        .iter()
                        .copied()
                        .filter(|&i| u.watches[i].acc.overlaps(&br))
                        .collect();
                }
                if resets_idx.len() == edge_idx.len() {
                    resets_idx.clear();
                    out.ambiguous.push(id);
                }
            }
            let mk = |i: usize| EdgeRef {
                watch: i,
                edge: u.watches[i].edge,
                acc: u.watches[i].acc.clone(),
            };
            let clocks: Vec<EdgeRef> = edge_idx
                .iter()
                .filter(|i| !resets_idx.contains(i))
                .map(|&i| mk(i))
                .collect();
            let resets: Vec<EdgeRef> = resets_idx.iter().map(|&i| mk(i)).collect();
            let mut key: Vec<TermKey> = clocks
                .iter()
                .map(|c| (edge_code(c.edge), c.acc.clone()))
                .collect();
            key.sort_by(|a, b| {
                (a.0, a.1.as_slice().first().map(|x| (x.slot, x.lo)))
                    .cmp(&(b.0, b.1.as_slice().first().map(|x| (x.slot, x.lo))))
            });
            key.dedup();
            let di = *by_key.entry(key.clone()).or_insert_with(|| {
                out.domains.push(ClockDomain {
                    clocks: key
                        .iter()
                        .map(|(e, a)| (code_edge(*e), a.clone()))
                        .collect(),
                    units: vec![],
                    resets: vec![],
                });
                out.domains.len() - 1
            });
            out.domains[di].units.push(id);
            for r in &resets {
                let ent = (r.edge, r.acc.clone());
                if !out.domains[di].resets.contains(&ent) {
                    out.domains[di].resets.push(ent);
                }
            }
            for c in &clocks {
                let si = *sigs.entry(c.acc.clone()).or_insert_with(|| {
                    out.signals.push(ClockSignal {
                        acc: c.acc.clone(),
                        edges: vec![],
                        units: vec![],
                        driven_by: vec![],
                    });
                    out.signals.len() - 1
                });
                let sg = &mut out.signals[si];
                if !sg.edges.contains(&c.edge) {
                    sg.edges.push(c.edge);
                }
                sg.units.push(id);
            }
            out.unit_domain.insert(id, di);
            let uu = &mut units[id];
            uu.clocks = clocks;
            uu.async_resets = resets;
        }
        for sg in &mut out.signals {
            let mut w: Vec<UnitId> = sg
                .acc
                .iter()
                .flat_map(|a| drivers.writers(a).map(|e| e.unit))
                .collect();
            w.sort_unstable();
            w.dedup();
            sg.driven_by = w;
            sg.units.sort_unstable();
            sg.units.dedup();
        }
        out
    }
}

fn code_edge(c: u8) -> Edge {
    match c {
        1 => Edge::Pos,
        2 => Edge::Neg,
        3 => Edge::Event,
        _ => Edge::Change,
    }
}
