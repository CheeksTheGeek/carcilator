// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3GraphAcyc.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Break the minimal number of backward edges to make the graph acyclic.  The "break
//! graph" has one vertex per original vertex in a non-trivial strongly connected
//! component; each break edge carries (in its `userp`) the list of original edges it
//! represents (`OrigEdgeList`), stored here as an index+1 into `orig_lists`.
//!
//! Not ported: the `dumpGraphLevel()`/`UINFO` debug dumps, and the extra
//! `if (debug()) v3error("Non-cutable vertex=")` line (debug builds only).

use super::stable_sort::stable_sort_by;
use super::{EdgeData, EdgeFn, EdgeId, Graph, VertexData, VertexId};
use std::collections::VecDeque;

/// `GraphAcycVertex`
#[derive(Default)]
struct AcycV {
    /// Pointer to first vertex this represents
    orig: Option<VertexId>,
    /// Rank held until commit to edge placement
    stored_rank: u32,
    /// True if already on list of work to do
    on_work_list: bool,
    /// True if deleted
    deleted: bool,
}
impl VertexData for AcycV {}

struct GraphAcyc<'a, V: VertexData, E: EdgeData> {
    orig: &'a mut Graph<V, E>,
    break_graph: Graph<AcycV, ()>,
    work: VecDeque<VertexId>,
    /// `OrigEdgeList`s; a break edge's userp is index+1 (0 = none)
    orig_lists: Vec<Vec<EdgeId>>,
    orig_edge_fn: EdgeFn<V, E>,
    place_step: u32,
    f_acyc_simp: bool,
    errors: &'a mut dyn FnMut(String),
}

impl<V: VertexData, E: EdgeData> Graph<V, E> {
    /// `V3Graph::acyclic`: cut (set weight 0 on) a minimal set of cutable edges so the
    /// graph, restricted to `edge_fn`, has no loops.
    ///
    /// `f_acyc_simp` is `v3Global.opt.fAcycSimp()`.  `errors` receives the text of each
    /// `v3error` (non-cutable loop); the C++ reports those without a fileline.
    pub fn acyclic(
        &mut self,
        edge_fn: EdgeFn<V, E>,
        f_acyc_simp: bool,
        errors: &mut dyn FnMut(String),
    ) {
        let mut acyc = GraphAcyc {
            orig: self,
            break_graph: Graph::new(),
            work: VecDeque::new(),
            orig_lists: Vec::new(),
            orig_edge_fn: edge_fn,
            place_step: 0,
            f_acyc_simp,
            errors,
        };
        acyc.main();
    }
}

impl<V: VertexData, E: EdgeData> GraphAcyc<'_, V, E> {
    fn orig_follow_edge(&self, e: EdgeId) -> bool {
        self.orig.weight(e) != 0 && (self.orig_edge_fn)(self.orig, e)
    }

    fn is_delete(&self, v: VertexId) -> bool {
        self.break_graph.v(v).deleted
    }

    /// Make new breakGraph edge, with old edge as a template
    fn edge_from_edge(&mut self, old: EdgeId, from: VertexId, to: VertexId) {
        let bg = &mut self.break_graph;
        let (w, c, u) = (bg.weight(old), bg.cutable(old), bg.edge_userp(old));
        let ne = bg.add_edge(from, to, w, c, ());
        bg.set_edge_userp(ne, u); // Keep pointer to OrigEdgeList
    }

    fn list_of(&mut self, to: EdgeId) -> usize {
        let u = self.break_graph.edge_userp(to);
        if u == 0 {
            self.orig_lists.push(Vec::new());
            let idx = self.orig_lists.len();
            self.break_graph.set_edge_userp(to, idx as u64);
            idx - 1
        } else {
            (u - 1) as usize
        }
    }

    /// `addOrigEdgep` where `add` is an edge of the original graph (no list of its own).
    fn add_orig_edge_orig(&mut self, to: EdgeId, add: EdgeId) {
        let i = self.list_of(to);
        self.orig_lists[i].push(add);
    }

    /// `addOrigEdgep` where `add` is a break edge, which may carry a list.
    fn add_orig_edge_break(&mut self, to: EdgeId, add: EdgeId) {
        let i = self.list_of(to);
        let au = self.break_graph.edge_userp(add);
        if au != 0 {
            let j = (au - 1) as usize;
            let taken = std::mem::take(&mut self.orig_lists[j]); // Done with it
            self.orig_lists[i].extend(taken);
        } else {
            // C++ pushes the break edge pointer itself here; no caller hits this path
            // (every break edge has a list), so mirror it as a fatal.
            panic!("Internal Error: Adding break edge without original edges");
        }
    }

    /// From the break edge, cut edges in original graph it represents
    fn cut_orig_edge(&mut self, break_edge: EdgeId) {
        self.break_graph.cut(break_edge);
        let u = self.break_graph.edge_userp(break_edge);
        assert!(
            u != 0,
            "Internal Error: No original edge associated with cutting edge"
        );
        // The breakGraph edge may represent multiple real edges; cut them all
        for &oe in &self.orig_lists[(u - 1) as usize] {
            self.orig.cut(oe);
        }
    }

    fn work_push(&mut self, v: VertexId) {
        // Add vertex to list of nodes needing further optimization trials
        if !self.break_graph.v(v).on_work_list {
            self.break_graph.v_mut(v).on_work_list = true;
            self.work.push_back(v);
        }
    }

    fn work_pop(&mut self) -> Option<VertexId> {
        let v = self.work.pop_front()?;
        self.break_graph.v_mut(v).on_work_list = false;
        Some(v)
    }

    // ------------------------------------------------------------------

    /// Presumes the graph has been strongly ordered, and thus there's a unique color if
    /// there are loops in this subgraph.
    fn build_graph(&mut self) {
        // For each old node, make a new graph node for optimization
        self.orig.user_clear_vertices();
        self.orig.user_clear_edges();
        let mut vc = self.orig.first_vertex();
        while let Some(overtex) = vc {
            if self.orig.color(overtex) != 0 {
                let a = self.break_graph.add_vertex(AcycV {
                    orig: Some(overtex),
                    ..Default::default()
                });
                self.orig.set_userp(overtex, a.to_userp()); // Stash so can look up later
            }
            vc = self.orig.next_vertex(overtex);
        }
        // Build edges between logic vertices
        let mut vc = self.orig.first_vertex();
        while let Some(overtex) = vc {
            if self.orig.color(overtex) != 0 {
                let avertex =
                    VertexId::from_userp(self.orig.userp(overtex)).expect("stashed acyc vertex");
                self.build_graph_iterate(overtex, avertex);
            }
            vc = self.orig.next_vertex(overtex);
        }
    }

    fn build_graph_iterate(&mut self, overtex: VertexId, avertex: VertexId) {
        let mut ec = self.orig.out_front(overtex);
        while let Some(edge) = ec {
            if self.orig_follow_edge(edge) {
                // not cut
                let to_vertex = self.orig.to(edge);
                if self.orig.color(to_vertex) != 0 {
                    let to_a = VertexId::from_userp(self.orig.userp(to_vertex))
                        .expect("stashed acyc vertex");
                    // Replicate the old edge into the new graph.
                    // There may be multiple edges between same pairs of vertices
                    let be = self.break_graph.add_edge(
                        avertex,
                        to_a,
                        self.orig.weight(edge),
                        self.orig.cutable(edge),
                        (),
                    );
                    self.add_orig_edge_orig(be, edge); // So can find original edge
                }
            }
            ec = self.orig.out_next(edge);
        }
    }

    fn simplify(&mut self, allow_cut: bool) {
        // Add all nodes to list of work to do
        for v in self.break_graph.vertex_ids() {
            self.work_push(v);
        }
        // Optimize till everything finished
        while let Some(vertex) = self.work_pop() {
            self.simplify_none(vertex);
            self.simplify_one(vertex);
            self.simplify_out(vertex);
            self.simplify_dup(vertex);
            if allow_cut {
                // The main algorithm works without these, though slower
                if self.f_acyc_simp {
                    self.cut_basic(vertex);
                    self.cut_backward(vertex);
                }
            }
        }
        self.delete_marked();
    }

    fn delete_marked(&mut self) {
        // Delete nodes marked for removal (unlinkable iteration)
        let mut vc = self.break_graph.first_vertex();
        while let Some(v) = vc {
            vc = self.break_graph.next_vertex(v);
            if self.is_delete(v) {
                self.break_graph.unlink_delete_vertex(v);
            }
        }
    }

    fn simplify_none(&mut self, a: VertexId) {
        // Don't need any vertices with no inputs, There's no way they can have a loop.
        // Likewise, vertices with no outputs
        if self.is_delete(a) {
            return;
        }
        if self.break_graph.in_empty(a) || self.break_graph.out_empty(a) {
            self.break_graph.v_mut(a).deleted = true; // Mark so we won't delete it twice
            // Remove edges
            while let Some(e) = self.break_graph.out_front(a) {
                let t = self.break_graph.to(e);
                self.work_push(t);
                self.break_graph.unlink_delete_edge(e);
            }
            while let Some(e) = self.break_graph.in_front(a) {
                let f = self.break_graph.from(e);
                self.work_push(f);
                self.break_graph.unlink_delete_edge(e);
            }
        }
    }

    fn simplify_one(&mut self, a: VertexId) {
        // If a node has one input and one output, we can remove it and change the edges
        if self.is_delete(a) {
            return;
        }
        if self.break_graph.in_size1(a) && self.break_graph.out_size1(a) {
            let in_edge = self.break_graph.in_front(a).expect("in edge");
            let out_edge = self.break_graph.out_front(a).expect("out edge");
            let in_vertex = self.break_graph.from(in_edge);
            let out_vertex = self.break_graph.to(out_edge);
            // The in and out may be the same node; we'll make a loop.
            // The in OR out may be THIS node; we can't delete it then.
            if in_vertex != a && out_vertex != a {
                self.break_graph.v_mut(a).deleted = true;
                // If both are breakable, we pick the one with less weight, else it's arbitrary.
                // (This is why we must give preference to the cutable set.)
                let bg = &self.break_graph;
                let template = if bg.cutable(in_edge)
                    && (!bg.cutable(out_edge) || bg.weight(in_edge) < bg.weight(out_edge))
                {
                    in_edge
                } else {
                    out_edge
                };
                self.edge_from_edge(template, in_vertex, out_vertex);
                // Remove old edge
                self.break_graph.unlink_delete_edge(in_edge);
                self.break_graph.unlink_delete_edge(out_edge);
                self.work_push(in_vertex);
                self.work_push(out_vertex);
            }
        }
    }

    fn simplify_out(&mut self, a: VertexId) {
        // If a node has one output that's not cutable, all its inputs can be reassigned
        // to the next node in the list
        if self.is_delete(a) {
            return;
        }
        if self.break_graph.out_size1(a) {
            let out_edge = self.break_graph.out_front(a).expect("out edge");
            if !self.break_graph.cutable(out_edge) {
                let out_vertex = self.break_graph.to(out_edge);
                self.break_graph.v_mut(a).deleted = true;
                let mut ic = self.break_graph.in_front(a);
                while let Some(in_edge) = ic {
                    ic = self.break_graph.in_next(in_edge); // unlinkable()
                    let in_vertex = self.break_graph.from(in_edge);
                    if in_vertex == a {
                        let ov = self.break_graph.v(a).orig.expect("orig vertex");
                        let loops = self
                            .orig
                            .report_loops(Graph::<V, E>::follow_not_cutable, ov);
                        (self.errors)(format!(
                            "Circular logic when ordering code (non-cutable edge loop)\n{loops}"
                        ));
                        // Things are unlikely to end well at this point,
                        // but we'll try something to get to further errors...
                        self.break_graph.set_cutable(in_edge, true);
                        return;
                    }
                    // Make a new edge connecting the two vertices directly
                    self.edge_from_edge(in_edge, in_vertex, out_vertex);
                    // Remove old edge
                    self.break_graph.unlink_delete_edge(in_edge);
                    self.work_push(in_vertex);
                }
                self.break_graph.unlink_delete_edge(out_edge);
                self.work_push(out_vertex);
            }
        }
    }

    fn simplify_dup(&mut self, a: VertexId) {
        // Remove redundant edges
        if self.is_delete(a) {
            return;
        }
        // Clear marks
        let mut ec = self.break_graph.out_front(a);
        while let Some(e) = ec {
            let t = self.break_graph.to(e);
            self.break_graph.set_userp(t, 0);
            ec = self.break_graph.out_next(e);
        }
        // Mark edges and detect duplications
        let mut ec = self.break_graph.out_front(a);
        while let Some(edge) = ec {
            ec = self.break_graph.out_next(edge); // unlinkable()
            let out_vertex = self.break_graph.to(edge);
            if let Some(prev) = EdgeId::from_userp(self.break_graph.userp(out_vertex)) {
                if !self.break_graph.cutable(prev) {
                    // !cutable duplicates prev !cutable: we can ignore it, redundant
                    //  cutable duplicates prev !cutable: know it's not a relevant loop, ignore it
                    self.break_graph.unlink_delete_edge(edge);
                } else if !self.break_graph.cutable(edge) {
                    // !cutable duplicates prev  cutable: delete the earlier cutable
                    self.break_graph.unlink_delete_edge(prev);
                    self.break_graph.set_userp(out_vertex, edge.to_userp());
                } else {
                    //  cutable duplicates prev  cutable: combine weights
                    let w = self.break_graph.weight(prev) + self.break_graph.weight(edge);
                    self.break_graph.set_weight(prev, w);
                    self.add_orig_edge_break(prev, edge);
                    self.break_graph.unlink_delete_edge(edge);
                }
                self.work_push(out_vertex);
                self.work_push(a);
            } else {
                // No previous assignment
                self.break_graph.set_userp(out_vertex, edge.to_userp());
            }
        }
    }

    fn cut_basic(&mut self, a: VertexId) {
        // Detect and cleanup any loops from node to itself
        if self.is_delete(a) {
            return;
        }
        let mut ec = self.break_graph.out_front(a);
        while let Some(edge) = ec {
            ec = self.break_graph.out_next(edge); // unlinkable()
            if self.break_graph.cutable(edge) && self.break_graph.to(edge) == a {
                self.cut_orig_edge(edge);
                self.break_graph.unlink_delete_edge(edge);
                self.work_push(a);
            }
        }
    }

    fn cut_backward(&mut self, a: VertexId) {
        // If a cutable edge is from A->B, and there's a non-cutable edge B->A, then must cut!
        if self.is_delete(a) {
            return;
        }
        // Clear marks
        let mut ec = self.break_graph.out_front(a);
        while let Some(e) = ec {
            let t = self.break_graph.to(e);
            self.break_graph.set_user(t, 0);
            ec = self.break_graph.out_next(e);
        }
        let mut ec = self.break_graph.in_front(a);
        while let Some(e) = ec {
            if !self.break_graph.cutable(e) {
                let f = self.break_graph.from(e);
                self.break_graph.set_user(f, 1);
            }
            ec = self.break_graph.in_next(e);
        }
        // Detect duplications
        let mut ec = self.break_graph.out_front(a);
        while let Some(edge) = ec {
            ec = self.break_graph.out_next(edge); // unlinkable()
            if self.break_graph.cutable(edge)
                && self.break_graph.user(self.break_graph.to(edge)) != 0
            {
                self.cut_orig_edge(edge);
                self.break_graph.unlink_delete_edge(edge);
                self.work_push(a);
            }
        }
    }

    /// Input is breakGraph with ranks already assigned on non-breakable edges
    fn place(&mut self) {
        // Make a list of all cutable edges in the graph
        let mut edges: Vec<EdgeId> = Vec::new();
        let mut vc = self.break_graph.first_vertex();
        while let Some(vertex) = vc {
            self.break_graph.set_user(vertex, 0); // Clear in prep of next step
            let mut ec = self.break_graph.out_front(vertex);
            while let Some(e) = ec {
                if self.break_graph.weight(e) != 0 && self.break_graph.cutable(e) {
                    edges.push(e);
                }
                ec = self.break_graph.out_next(e);
            }
            vc = self.break_graph.next_vertex(vertex);
        }
        // Sort by weight, then by vertex (so that we completely process one vertex, when possible)
        // V3GraphAcyc.cpp:476 stable_sort with GraphAcycEdgeCmp
        {
            let bg = &self.break_graph;
            stable_sort_by(&mut edges, |l, r| bg.weight(*l) > bg.weight(*r));
        }
        // Process each edge in weighted order
        self.place_step = 10;
        for e in edges {
            self.place_try_edge(e);
        }
    }

    fn place_try_edge(&mut self, edge: EdgeId) {
        // Try to make this edge uncutable
        self.place_step += 1;
        // Make the edge uncutable so we detect it in placement
        self.break_graph.set_cutable(edge, false);
        // Try to assign ranks, presuming this edge is in place.
        // If we come across user()==placestep, we've detected a loop and must back out
        let top = self.break_graph.to(edge);
        let from_rank = self.break_graph.rank(self.break_graph.from(edge));
        let loop_found = self.place_iterate(top, from_rank + 1);
        if !loop_found {
            // No loop, we can keep it as uncutable. Commit the new ranks we calculated.
            while self.work_pop().is_some() {}
        } else {
            // Adding this edge would cause a loop, kill it
            self.break_graph.set_cutable(edge, true); // So graph still looks pretty
            self.cut_orig_edge(edge);
            self.break_graph.unlink_delete_edge(edge);
            // Back out the ranks we calculated
            while let Some(v) = self.work_pop() {
                let r = self.break_graph.v(v).stored_rank;
                self.break_graph.set_rank(v, r);
            }
        }
    }

    fn place_iterate(&mut self, vertex: VertexId, current_rank: u32) -> bool {
        // Assign rank to each unvisited node
        //   rank() is the "committed rank" of the graph known without loops
        // If larger rank is found, assign it and loop back through
        if self.break_graph.rank(vertex) >= current_rank {
            return false; // Already processed it
        }
        if self.break_graph.user(vertex) == self.place_step {
            return true; // Loop detected
        }
        self.break_graph.set_user(vertex, self.place_step);
        // Remember we're changing the rank of this node; might need to back out
        if !self.break_graph.v(vertex).on_work_list {
            let r = self.break_graph.rank(vertex);
            self.break_graph.v_mut(vertex).stored_rank = r;
            self.work_push(vertex);
        }
        self.break_graph.set_rank(vertex, current_rank);
        // Follow all edges and increase their ranks
        let mut ec = self.break_graph.out_front(vertex);
        while let Some(edge) = ec {
            if self.break_graph.weight(edge) != 0 && !self.break_graph.cutable(edge) {
                let t = self.break_graph.to(edge);
                if self.place_iterate(t, current_rank + 1) {
                    // We don't need to reset user(); we'll use a different placeStep for the next edge
                    return true; // Loop detected
                }
            }
            ec = self.break_graph.out_next(edge);
        }
        self.break_graph.set_user(vertex, 0);
        false
    }

    /// `GraphAcyc::main`
    fn main(&mut self) {
        self.break_graph.user_clear_edges();
        // Color based on possible loops
        self.orig.strongly_connected(self.orig_edge_fn);
        // Make a new graph with vertices that have only a single vertex for each group of old
        // vertices that are interconnected with unbreakable edges
        self.build_graph();
        // Perform simple optimizations before any cuttings
        self.simplify(false);
        self.simplify(true);
        self.break_graph
            .rank_with(Graph::<AcycV, ()>::follow_not_cutable);
        self.place();
        // Only needed to assert there are no loops in completed graph
        self.break_graph
            .rank_with(Graph::<AcycV, ()>::follow_always_true);
    }
}
