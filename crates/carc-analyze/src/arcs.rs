// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Arcs: for each state-holding unit, the combinational cone that feeds it.
//!
//! A state element is anything written by an edge-sensitive or latch unit. Its arc records the
//! immediate combinational producers, the whole transitive cone, and the leaves: the bits the cone
//! reads that no combinational unit produces (primary inputs and other state). Cones are computed
//! in parallel, each with an epoch-stamped visited array so the cost is the cone size, not the
//! graph size.

use crate::access::{AccessBuf, AccessSet};
use crate::comb::CombGraph;
use crate::units::{Unit, UnitClass, UnitId};
use carc_ir::*;
use rayon::prelude::*;

/// The cone feeding one state-holding unit.
#[derive(Clone, Debug)]
pub struct Arc {
    /// The state-holding unit.
    pub unit: UnitId,
    /// The state it writes.
    pub state: AccessSet,
    /// Combinational units feeding it directly.
    pub fanin: Vec<UnitId>,
    /// All combinational units feeding it, transitively, sorted.
    pub cone: Vec<UnitId>,
    /// What the cone and the unit read that is not produced inside the cone.
    pub leaves: AccessSet,
}

/// All arcs of a Definition.
#[derive(Clone, Debug, Default)]
pub struct Arcs {
    /// One per state-holding unit, in unit order.
    pub arcs: Vec<Arc>,
}

impl Arcs {
    /// Build the arcs.
    pub fn build(units: &IndexVec<UnitId, Unit>, g: &CombGraph, parallel: bool) -> Self {
        let state_units: Vec<UnitId> = units
            .iter_enumerated()
            .filter(|(_, u)| u.class.is_edge() || u.class == UnitClass::Latch)
            .map(|(i, _)| i)
            .collect();
        let total = g.rev.len();
        let one = |(stamp, epoch): &mut (Vec<u32>, u32), uid: UnitId| -> Arc {
            *epoch += 1;
            let e = *epoch;
            let mut work = vec![uid.index() as u32];
            stamp[uid.index()] = e;
            let mut cone = Vec::new();
            while let Some(v) = work.pop() {
                for &w in g.rev.succ(v) {
                    if stamp[w as usize] != e {
                        stamp[w as usize] = e;
                        if (w as usize) < g.nunits {
                            cone.push(UnitId::new(w as usize));
                        }
                        work.push(w);
                    }
                }
            }
            cone.sort_unstable();
            let mut reads = AccessBuf::default();
            let mut produced = AccessBuf::default();
            reads.extend_set(&units[uid].reads);
            reads.extend_set(&units[uid].trigger);
            for c in &cone {
                reads.extend_set(&units[*c].reads);
                produced.extend_set(&units[*c].writes);
            }
            let (reads, produced) = (reads.finish(), produced.finish());
            Arc {
                unit: uid,
                state: units[uid].writes.clone(),
                fanin: g.fanin(uid),
                leaves: reads.subtract(&produced),
                cone,
            }
        };
        let arcs = if parallel && state_units.len() > 64 {
            // One visited array per chunk, not per rayon split: the array is graph-sized.
            let chunk = state_units
                .len()
                .div_ceil(rayon::current_num_threads() * 4)
                .max(16);
            state_units
                .par_chunks(chunk)
                .flat_map_iter(|us| {
                    let mut st = (vec![0u32; total], 0u32);
                    us.iter().map(|&u| one(&mut st, u)).collect::<Vec<_>>()
                })
                .collect()
        } else {
            let mut st = (vec![0u32; total], 0u32);
            state_units.iter().map(|&u| one(&mut st, u)).collect()
        };
        Arcs { arcs }
    }

    /// The arc of a unit.
    pub fn of(&self, u: UnitId) -> Option<&Arc> {
        self.arcs
            .binary_search_by_key(&u, |a| a.unit)
            .ok()
            .map(|i| &self.arcs[i])
    }
}
