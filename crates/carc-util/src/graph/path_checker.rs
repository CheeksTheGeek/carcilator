// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3GraphPathChecker.h / V3GraphPathChecker.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Unlike the C++ the per-vertex `GraphPCNode` lives in a side table indexed by
//! `VertexId`, and the graph is passed to each call, so the caller may edit the graph in
//! ways that do not change reachability (as `removeTransitiveEdges` does).

use super::stream::GraphStreamUnordered;
use super::{EdgeData, EdgeFn, EdgeId, Graph, GraphWay, VertexData, VertexId};

#[derive(Copy, Clone, Default)]
struct GraphPCNode {
    cp: [u32; GraphWay::NUM_WAYS],
    seen_at_generation: u64,
}

/// `GraphPathChecker`
pub struct GraphPathChecker<V: VertexData, E: EdgeData> {
    edge_fn: EdgeFn<V, E>,
    generation: u64,
    nodes: Vec<GraphPCNode>,
}

impl<V: VertexData, E: EdgeData> GraphPathChecker<V, E> {
    /// Constructor.  Clobbers vertex `color` (through `GraphStreamUnordered`), as the C++ does.
    pub fn new(g: &mut Graph<V, E>, edge_fn: EdgeFn<V, E>) -> Self {
        let mut s = GraphPathChecker {
            edge_fn,
            generation: 0,
            nodes: vec![GraphPCNode::default(); g.vertex_slots()],
        };
        s.init_half_critical_paths(g, GraphWay::Forward, false);
        s.init_half_critical_paths(g, GraphWay::Reverse, false);
        s
    }

    fn init_half_critical_paths(&mut self, g: &mut Graph<V, E>, way: GraphWay, check_only: bool) {
        let rev = way.invert();
        let mut order = GraphStreamUnordered::new(g, way);
        while let Some(vertex) = order.nextp(g) {
            let mut crit_path_cost = 0u32;
            let mut ec = g.way_front(vertex, rev);
            while let Some(e) = ec {
                ec = g.way_next(e, rev);
                if !(self.edge_fn)(g, e) {
                    continue;
                }
                let relative = g.furtherp(e, rev);
                crit_path_cost =
                    crit_path_cost.max(self.nodes[relative.0 as usize].cp[way as usize] + 1);
            }
            let our = &mut self.nodes[vertex.0 as usize];
            if check_only {
                assert!(
                    our.cp[way as usize] == crit_path_cost,
                    "Internal Error: Validation of critical paths failed"
                );
            } else {
                our.cp[way as usize] = crit_path_cost;
            }
        }
    }

    fn path_exists_internal(
        &mut self,
        g: &Graph<V, E>,
        a: VertexId,
        b: VertexId,
        mut costp: Option<&mut u32>,
    ) -> bool {
        // If have already searched this node on the current search, don't recurse through it again.
        if self.nodes[a.0 as usize].seen_at_generation == self.generation {
            if let Some(c) = costp {
                *c = 0;
            }
            return false;
        }
        self.nodes[a.0 as usize].seen_at_generation = self.generation;
        if let Some(c) = costp.as_deref_mut() {
            *c = 1; // count 'a' toward the search cost
        }
        if a == b {
            return true;
        }
        // Rule out an a->b path based on their CPs
        let (an, bn) = (self.nodes[a.0 as usize], self.nodes[b.0 as usize]);
        let (r, f) = (GraphWay::Reverse as usize, GraphWay::Forward as usize);
        if an.cp[r] < bn.cp[r] + 1 {
            return false;
        }
        if bn.cp[f] < an.cp[f] + 1 {
            return false;
        }
        // Slow path; visit some extended family
        let mut found_path = false;
        let mut ec = g.out_front(a);
        while let Some(e) = ec {
            ec = g.out_next(e);
            if !(self.edge_fn)(g, e) {
                continue;
            }
            let mut child_cost = 0u32;
            if self.path_exists_internal(g, g.to(e), b, Some(&mut child_cost)) {
                found_path = true;
            }
            if let Some(c) = costp.as_deref_mut() {
                *c += child_cost;
            }
        }
        found_path
    }

    /// `pathExistsFrom`
    pub fn path_exists_from(&mut self, g: &Graph<V, E>, from: VertexId, to: VertexId) -> bool {
        self.generation += 1;
        self.path_exists_internal(g, from, to, None)
    }

    /// `isTransitiveEdge`: A->C is transitive if A->B and a path B..C also exist.
    pub fn is_transitive_edge(&mut self, g: &Graph<V, E>, edge: EdgeId) -> bool {
        let (from, to) = (g.from(edge), g.to(edge));
        self.generation += 1;
        let mut ec = g.out_front(from);
        while let Some(e) = ec {
            ec = g.out_next(e);
            if e == edge {
                continue;
            }
            if self.path_exists_internal(g, g.to(e), to, None) {
                return true;
            }
        }
        false
    }
}
