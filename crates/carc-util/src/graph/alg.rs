// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3GraphAlg.cpp / V3GraphAlg.h (Verilator 5.053 rev 1838b6ed0)
//!
//! Recursion depth equals graph depth, exactly as in the C++; run on a thread with a large
//! stack for very deep graphs.

use super::stable_sort::stable_sort_by;
use super::stream::GraphStreamUnordered;
use super::{EdgeData, EdgeFn, EdgeId, Graph, GraphWay, VertexData, VertexId};

/// `V3Graph::ParallelismReport` (V3Graph.h:453)
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct ParallelismReport {
    total_graph_cost: u64,
    critical_path_cost: u64,
    vertex_count: u64,
    edge_count: u64,
}
impl ParallelismReport {
    pub fn total_graph_cost(&self) -> u64 {
        self.total_graph_cost
    }
    pub fn critical_path_cost(&self) -> u64 {
        self.critical_path_cost
    }
    pub fn vertex_count(&self) -> u64 {
        self.vertex_count
    }
    pub fn edge_count(&self) -> u64 {
        self.edge_count
    }
    pub fn parallelism_factor(&self) -> f64 {
        self.total_graph_cost as f64 / self.critical_path_cost as f64
    }
}

const UNCOLORED: u32 = u32::MAX;

impl<V: VertexData, E: EdgeData> Graph<V, E> {
    /// `GraphAlg::followEdge` (V3GraphAlg.h:41)
    #[inline]
    pub(crate) fn follow_edge(&self, e: EdgeId, f: EdgeFn<V, E>) -> bool {
        self.weight(e) != 0 && f(self, e)
    }

    // ------------------------------------------------------------------
    // Remove redundancies (V3GraphAlg.cpp:43-101).  Changes user() and weight().

    /// `V3Graph::removeRedundantEdgesMax`
    pub fn remove_redundant_edges_max(&mut self, f: EdgeFn<V, E>) {
        self.remove_redundant(f, false);
    }
    /// `V3Graph::removeRedundantEdgesSum`
    pub fn remove_redundant_edges_sum(&mut self, f: EdgeFn<V, E>) {
        self.remove_redundant(f, true);
    }

    fn remove_redundant(&mut self, f: EdgeFn<V, E>, sum_weights: bool) {
        let mut vc = self.first_vertex();
        while let Some(vertex) = vc {
            self.remove_redundant_vertex(vertex, f, sum_weights);
            vc = self.next_vertex(vertex);
        }
    }

    fn remove_redundant_vertex(&mut self, vertexp: VertexId, f: EdgeFn<V, E>, sum_weights: bool) {
        // Clear marks
        let mut ec = self.out_front(vertexp);
        while let Some(e) = ec {
            let t = self.to(e);
            self.set_userp(t, 0);
            ec = self.out_next(e);
        }
        // Mark edges and detect duplications
        let mut ec = self.out_front(vertexp);
        while let Some(edgep) = ec {
            ec = self.out_next(edgep); // unlinkable()
            if self.follow_edge(edgep, f) {
                let out_vertexp = self.to(edgep);
                match EdgeId::from_userp(self.userp(out_vertexp)) {
                    None => self.set_userp(out_vertexp, edgep.to_userp()),
                    Some(prev) => {
                        let save_old;
                        if self.cutable(prev) && !self.cutable(edgep) {
                            save_old = false; // new !cutable more important than old
                        } else if !self.cutable(prev) && self.cutable(edgep) {
                            save_old = true; // old !cutable more important than new
                        } else {
                            save_old = true;
                            if !sum_weights && self.weight(prev) < self.weight(edgep) {
                                // Keep max weight
                                let w = self.weight(edgep);
                                self.set_weight(prev, w);
                            }
                        }
                        if save_old {
                            if sum_weights {
                                let w = self.weight(prev) + self.weight(edgep);
                                self.set_weight(prev, w);
                            }
                            self.unlink_delete_edge(edgep);
                        } else {
                            if sum_weights {
                                let w = self.weight(prev) + self.weight(edgep);
                                self.set_weight(edgep, w);
                            }
                            self.unlink_delete_edge(prev);
                            self.set_userp(out_vertexp, edgep.to_userp());
                        }
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Remove transitive edges (V3GraphAlg.cpp:107-131)

    /// `V3Graph::removeTransitiveEdges`
    pub fn remove_transitive_edges(&mut self) {
        let mut checker =
            super::path_checker::GraphPathChecker::new(self, Self::follow_always_true);
        let mut vc = self.first_vertex();
        while let Some(vtx) = vc {
            let mut deletep: Option<EdgeId> = None;
            let mut ec = self.out_front(vtx);
            while let Some(edge) = ec {
                if let Some(d) = deletep.take() {
                    self.unlink_delete_edge(d);
                }
                // It should be safe to modify the graph, despite using the GraphPathChecker,
                // as none of the modifications change what can be reached from what.
                if checker.is_transitive_edge(self, edge) {
                    deletep = Some(edge);
                }
                ec = self.out_next(edge);
            }
            if let Some(d) = deletep {
                self.unlink_delete_edge(d);
            }
            vc = self.next_vertex(vtx);
        }
        // ~GraphPathChecker frees every GraphPCNode and nulls userp()
        let mut vc = self.first_vertex();
        while let Some(v) = vc {
            self.set_userp(v, 0);
            vc = self.next_vertex(v);
        }
    }

    // ------------------------------------------------------------------
    // Weakly connected components (V3GraphAlg.cpp:138).  Changes color().

    /// `V3Graph::weaklyConnected`: returns the number of colors, assigned densely 0..n-1.
    pub fn weakly_connected(&mut self, f: EdgeFn<V, E>) -> u32 {
        let mut num_colors = 0u32;
        let mut vc = self.first_vertex();
        while let Some(v) = vc {
            self.set_color(v, UNCOLORED);
            vc = self.next_vertex(v);
        }
        let mut vc = self.first_vertex();
        while let Some(v) = vc {
            if self.color(v) == UNCOLORED {
                self.weakly_iterate(v, num_colors, f);
                num_colors += 1;
            }
            vc = self.next_vertex(v);
        }
        num_colors
    }

    fn weakly_iterate(&mut self, vertexp: VertexId, current_color: u32, f: EdgeFn<V, E>) {
        if self.color(vertexp) != UNCOLORED {
            return; // Already colored it
        }
        self.set_color(vertexp, current_color);
        let mut ec = self.out_front(vertexp);
        while let Some(e) = ec {
            if self.follow_edge(e, f) {
                let t = self.to(e);
                self.weakly_iterate(t, current_color, f);
            }
            ec = self.out_next(e);
        }
        let mut ec = self.in_front(vertexp);
        while let Some(e) = ec {
            if self.follow_edge(e, f) {
                let t = self.from(e);
                self.weakly_iterate(t, current_color, f);
            }
            ec = self.in_next(e);
        }
    }

    // ------------------------------------------------------------------
    // Strongly connected components (V3GraphAlg.cpp:185).  Changes user() and color().

    /// `V3Graph::stronglyConnected` (Pearce's algorithm)
    pub fn strongly_connected(&mut self, f: EdgeFn<V, E>) {
        let mut st = Strongly {
            current_dfs: 0,
            call_trace: Vec::new(),
        };
        // Clear info
        let mut vc = self.first_vertex();
        while let Some(v) = vc {
            self.set_color(v, 0);
            self.set_user(v, 0);
            vc = self.next_vertex(v);
        }
        // Color graph
        let mut vc = self.first_vertex();
        while let Some(v) = vc {
            if self.user(v) == 0 {
                st.current_dfs += 1;
                st.vertex_iterate(self, v, f);
            }
            vc = self.next_vertex(v);
        }
        // If there's a single vertex of a color, it doesn't need a subgraph
        let mut vc = self.first_vertex();
        while let Some(vertex) = vc {
            let mut onecolor = true;
            let mut ec = self.out_front(vertex);
            while let Some(e) = ec {
                if self.follow_edge(e, f) && self.color(vertex) == self.color(self.to(e)) {
                    onecolor = false;
                    break;
                }
                ec = self.out_next(e);
            }
            if onecolor {
                self.set_color(vertex, 0);
            }
            vc = self.next_vertex(vertex);
        }
    }

    // ------------------------------------------------------------------
    // Ranking (V3GraphAlg.cpp:272).  Changes user() and rank().

    /// `V3Graph::rank()`
    pub fn rank_all(&mut self) {
        self.rank_with(Self::follow_always_true);
    }

    /// `V3Graph::rank(edgeFuncp)`: rank = max over inbound ranks + 1; roots get 1.
    pub fn rank_with(&mut self, f: EdgeFn<V, E>) {
        let mut vc = self.first_vertex();
        while let Some(v) = vc {
            self.set_rank(v, 0);
            self.set_user(v, 0);
            vc = self.next_vertex(v);
        }
        let mut vc = self.first_vertex();
        while let Some(v) = vc {
            if self.user(v) == 0 {
                self.rank_iterate(v, 1, f);
            }
            vc = self.next_vertex(v);
        }
    }

    fn rank_iterate(&mut self, vertexp: VertexId, current_rank: u32, f: EdgeFn<V, E>) {
        // Vertex::user: 1 indicates processing, 2 indicates completed
        if self.user(vertexp) == 1 {
            self.call_loops_message_cb(vertexp, f);
            return;
        }
        if self.rank(vertexp) >= current_rank {
            return; // Already processed it
        }
        self.set_user(vertexp, 1);
        self.set_rank(vertexp, current_rank);
        let adder = self.v(vertexp).rank_adder();
        let mut ec = self.out_front(vertexp);
        while let Some(e) = ec {
            if self.follow_edge(e, f) {
                let t = self.to(e);
                self.rank_iterate(t, current_rank + adder, f);
            }
            ec = self.out_next(e);
        }
        self.set_user(vertexp, 2);
    }

    /// `V3Graph::rankMin()`
    pub fn rank_min_all(&mut self) {
        self.rank_min_with(Self::follow_always_true);
    }

    /// `V3Graph::rankMin(edgeFuncp)` (V3GraphAlg.cpp:318)
    pub fn rank_min_with(&mut self, f: EdgeFn<V, E>) {
        let mut vc = self.first_vertex();
        while let Some(v) = vc {
            self.set_rank(v, 0);
            self.set_user(v, 0);
            vc = self.next_vertex(v);
        }
        let mut vc = self.first_vertex();
        while let Some(v) = vc {
            if self.user(v) == 0 {
                self.rank_min_iterate(v, f);
            }
            vc = self.next_vertex(v);
        }
    }

    fn rank_min_iterate(&mut self, vertexp: VertexId, f: EdgeFn<V, E>) -> u32 {
        if self.user(vertexp) == 1 {
            self.call_loops_message_cb(vertexp, f);
            return self.rank(vertexp);
        }
        if self.user(vertexp) != 0 {
            return self.rank(vertexp); // Done earlier
        }
        self.set_user(vertexp, 1);
        self.set_rank(vertexp, 1); // In case loop
        // If no input edges, then rank 1 (+ adder); otherwise minimum from following all inputs.
        let mut minrank = !0u32;
        let mut ec = self.in_front(vertexp);
        while let Some(e) = ec {
            if self.follow_edge(e, f) {
                let fr = self.from(e);
                let nrank = self.rank_min_iterate(fr, f);
                minrank = minrank.min(nrank);
            }
            ec = self.in_next(e);
        }
        if minrank == !0u32 {
            minrank = 0;
        }
        let adder = self.v(vertexp).rank_adder();
        self.set_rank(vertexp, minrank.wrapping_add(adder));
        self.set_user(vertexp, 2);
        self.rank(vertexp)
    }

    // ------------------------------------------------------------------
    // Report loops (V3GraphAlg.cpp:372).  Changes user().

    /// `V3Graph::reportLoops`: concatenated `loopsVertexCb` text for one loop through `vertexp`.
    pub fn report_loops(&mut self, f: EdgeFn<V, E>, vertexp: VertexId) -> String {
        self.user_clear_vertices();
        let mut st = RLoops {
            call_trace: Vec::with_capacity(100),
            msgs: Vec::new(),
            done: false,
        };
        st.vertex_iterate(self, vertexp, 0, f);
        st.msgs.concat()
    }

    // ------------------------------------------------------------------
    // Subtree loops (V3GraphAlg.cpp:428).  Changes user().

    /// `V3Graph::subtreeLoops`: build in `loop_graph` a copy of everything reachable from
    /// `vertexp`.  `clone_v`/`clone_e` stand in for the virtual `clone()` of the payloads.
    pub fn subtree_loops(
        &mut self,
        f: EdgeFn<V, E>,
        vertexp: VertexId,
        loop_graph: &mut Graph<V, E>,
        clone_v: &dyn Fn(&V) -> V,
        clone_e: &dyn Fn(&E) -> E,
    ) {
        // Vertex::userp - new vertex if we have seen this vertex already
        // Edge::userp - new edge if we have seen this edge already
        self.user_clear_vertices();
        self.user_clear_edges();
        self.subtrees_iterate_all(f, vertexp, loop_graph, clone_v, clone_e);
    }

    fn subtrees_iterate_all(
        &mut self,
        f: EdgeFn<V, E>,
        vertexp: VertexId,
        lg: &mut Graph<V, E>,
        clone_v: &dyn Fn(&V) -> V,
        clone_e: &dyn Fn(&E) -> E,
    ) -> VertexId {
        if let Some(nv) = VertexId::from_userp(self.userp(vertexp)) {
            return nv;
        }
        let new_vertexp = lg.add_vertex_with(
            clone_v(self.v(vertexp)),
            self.fanout(vertexp),
            self.color(vertexp),
            self.rank(vertexp),
        );
        self.set_userp(vertexp, new_vertexp.to_userp());
        let mut ec = self.out_front(vertexp);
        while let Some(edge) = ec {
            if self.follow_edge(edge, f) && EdgeId::from_userp(self.edge_userp(edge)).is_none() {
                let t = self.to(edge);
                let new_top = self.subtrees_iterate_all(f, t, lg, clone_v, clone_e);
                let ne = lg.add_edge(
                    new_vertexp,
                    new_top,
                    self.weight(edge),
                    self.cutable(edge),
                    clone_e(self.e(edge)),
                );
                self.set_edge_userp(edge, ne.to_userp());
            }
            ec = self.out_next(edge);
        }
        new_vertexp
    }

    // ------------------------------------------------------------------
    // Sorting (V3GraphAlg.cpp:476)

    /// `V3Graph::sortVertices`: by rank, then fanout (libstdc++ `stable_sort`).
    pub fn sort_vertices(&mut self) {
        let mut vs = self.vertex_ids();
        stable_sort_by(&mut vs, |a, b| self.vertex_sort_cmp(*a, *b) < 0);
        // Re-insert in sorted order
        for v in vs {
            self.relink_vertex_back(v);
        }
    }

    /// `V3Graph::sortEdges`: each vertex's out edges by rank then fanout of the vertex pointed to.
    pub fn sort_edges(&mut self) {
        let mut vc = self.first_vertex();
        while let Some(vertex) = vc {
            let mut edges: Vec<EdgeId> = self.out_edges(vertex).collect();
            stable_sort_by(&mut edges, |a, b| self.edge_sort_cmp(*a, *b) < 0);
            for e in edges {
                self.relink_fromp(e, vertex);
            }
            vc = self.next_vertex(vertex);
        }
    }

    // ------------------------------------------------------------------
    // Ordering (V3GraphAlg.cpp:517)

    /// `V3Graph::order`: rank, compute fanouts, then sort vertices and edges.
    pub fn order(&mut self) {
        self.rank_with(Self::follow_always_true);
        self.order_pre_ranked();
    }

    /// `V3Graph::orderPreRanked`
    pub fn order_pre_ranked(&mut self) {
        // Vertex::user: 1 indicates processing, 2 indicates completed
        self.user_clear_vertices();
        let mut vc = self.first_vertex();
        while let Some(v) = vc {
            if self.user(v) == 0 {
                self.order_dfs_iterate(v);
            }
            vc = self.next_vertex(v);
        }
        // Fanout is a bit of a misnomer.  It is the sum of all the fanouts of nodes reached
        // from a node *plus* the count of edges in to that node.
        self.sort_vertices();
        self.sort_edges();
    }

    fn order_dfs_iterate(&mut self, vertexp: VertexId) -> f64 {
        if self.user(vertexp) == 2 {
            return self.fanout(vertexp); // Already processed it
        }
        assert!(
            self.user(vertexp) != 1,
            "Internal Error: Loop found, backward edges should be dead"
        );
        self.set_user(vertexp, 1);
        let mut fanout = 0.0f64;
        let mut ec = self.out_front(vertexp);
        while let Some(e) = ec {
            if self.weight(e) != 0 {
                let t = self.to(e);
                fanout += self.order_dfs_iterate(t);
            }
            ec = self.out_next(e);
        }
        // Just count inbound edges
        let mut ec = self.in_front(vertexp);
        while let Some(e) = ec {
            if self.weight(e) != 0 {
                fanout += 1.0;
            }
            ec = self.in_next(e);
        }
        self.set_fanout(vertexp, fanout);
        self.set_user(vertexp, 2);
        fanout
    }

    // ------------------------------------------------------------------
    // Parallelism report (V3GraphAlg.cpp:564)

    /// `V3Graph::parallelismReport`
    pub fn parallelism_report(
        &mut self,
        vertex_cost: &dyn Fn(&Graph<V, E>, VertexId) -> u64,
    ) -> ParallelismReport {
        let mut report = ParallelismReport::default();
        let mut crit_paths: std::collections::HashMap<VertexId, u64> =
            std::collections::HashMap::new();
        let mut serialize = GraphStreamUnordered::new(self, GraphWay::Forward);
        while let Some(vertexp) = serialize.nextp(self) {
            report.vertex_count += 1;
            let mut cp_cost_to_here = 0u64;
            let mut ec = self.in_front(vertexp);
            while let Some(e) = ec {
                report.edge_count += 1;
                cp_cost_to_here = cp_cost_to_here.max(*crit_paths.entry(self.from(e)).or_insert(0));
                ec = self.in_next(e);
            }
            cp_cost_to_here += vertex_cost(self, vertexp);
            crit_paths.insert(vertexp, cp_cost_to_here);
            report.critical_path_cost = report.critical_path_cost.max(cp_cost_to_here);
            report.total_graph_cost += vertex_cost(self, vertexp);
        }
        report
    }
}

// ----------------------------------------------------------------------
struct Strongly {
    current_dfs: u32,
    call_trace: Vec<VertexId>,
}

impl Strongly {
    fn vertex_iterate<V: VertexData, E: EdgeData>(
        &mut self,
        g: &mut Graph<V, E>,
        vertexp: VertexId,
        f: EdgeFn<V, E>,
    ) {
        // Node State:
        //     Vertex::user     // DFS number indicating possible root of subtree, 0=not iterated
        //     Vertex::color    // Output subtree number (fully processed)
        let this_dfs_num = self.current_dfs;
        self.current_dfs += 1;
        g.set_user(vertexp, this_dfs_num);
        g.set_color(vertexp, 0);
        let mut ec = g.out_front(vertexp);
        while let Some(e) = ec {
            if g.follow_edge(e, f) {
                let top = g.to(e);
                if g.user(top) == 0 {
                    // Dest not computed yet
                    self.vertex_iterate(g, top, f);
                }
                if g.color(top) == 0 {
                    // Dest not in a component
                    if g.user(vertexp) > g.user(top) {
                        let u = g.user(top);
                        g.set_user(vertexp, u);
                    }
                }
            }
            ec = g.out_next(e);
        }
        if g.user(vertexp) == this_dfs_num {
            // New head of subtree
            g.set_color(vertexp, this_dfs_num); // Mark as component
            while let Some(&pop) = self.call_trace.last() {
                if g.user(pop) >= this_dfs_num {
                    // Lower node is part of this subtree
                    self.call_trace.pop();
                    g.set_color(pop, this_dfs_num);
                } else {
                    break;
                }
            }
        } else {
            // In another subtree (maybe...)
            self.call_trace.push(vertexp);
        }
    }
}

struct RLoops {
    call_trace: Vec<VertexId>,
    msgs: Vec<String>,
    done: bool,
}

impl RLoops {
    fn vertex_iterate<V: VertexData, E: EdgeData>(
        &mut self,
        g: &mut Graph<V, E>,
        vertexp: VertexId,
        mut current_rank: u32,
        f: EdgeFn<V, E>,
    ) {
        // When we hit ourself again, return the list of all loops
        if self.done {
            return;
        }
        while self.call_trace.len() <= current_rank as usize {
            self.call_trace.push(vertexp);
        }
        self.call_trace[current_rank as usize] = vertexp;
        current_rank += 1;

        if g.user(vertexp) == 1 {
            for i in 0..current_rank as usize {
                let m = g.call_loops_vertex_cb(self.call_trace[i]);
                self.msgs.push(m);
            }
            self.done = true;
            return;
        }
        if g.user(vertexp) == 2 {
            return; // Already processed it
        }
        g.set_user(vertexp, 1);
        let mut ec = g.out_front(vertexp);
        while let Some(e) = ec {
            if g.follow_edge(e, f) {
                let t = g.to(e);
                self.vertex_iterate(g, t, current_rank, f);
            }
            ec = g.out_next(e);
        }
        g.set_user(vertexp, 2);
    }
}
