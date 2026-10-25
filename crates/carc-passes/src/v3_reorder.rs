// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Reorder.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Reorders statements within individual blocks to avoid shadow variables used by
//! non-blocking assignments when possible.  The scoreboard graph, vertex and edge classes
//! are the `carc_util::graph` port; the C++ vertex and edge subclasses become the payload
//! types [`ReorderVertex`] / [`ReorderEdge`] distinguished by a kind enum.
//!
//! Differences from the C++:
//! * `dumpGraphLevel() >= 9` dot dumps and `UINFO` output are not ported, nor is the
//!   `V3EmitV::debugVerilogForTree` text in the vertex `name()` (dump-only).
//! * `ReorderEdge::s_stepNum` is a thread-local counter, never reset, like the C++ static.
//! * `V3Graph::acyclic` reports non-cutable loops through `v3error`; those edges are all
//!   program-order edges, so a loop is impossible, and the port panics if one is reported.
//! * `firstAbovep()` is checked as "has a back pointer".

use std::cell::Cell;
use std::collections::HashMap;

use carc_ast::{Ast, NodeId, UserGuard, Visitor};
use carc_util::graph::{EdgeData, EdgeFn, EdgeId, Graph, VertexData, VertexId};

use crate::Ctx;
use crate::p3util::{child, is_pure, is_timing_control};

/// V3Reorder.cpp:77 `ReorderNodeVertex` and subclasses.
#[derive(Copy, Clone, PartialEq, Eq)]
enum VertexKind {
    /// `ReorderImpureVertex`
    Impure,
    /// `ReorderLogicVertex`
    Logic,
    /// `ReorderVarStdVertex`
    VarStd,
    /// `ReorderVarPostVertex`
    VarPost,
}

struct ReorderVertex {
    kind: VertexKind,
    /// Do not rely on it after reordering a lower block, it is not repaired (V3Reorder.cpp:87).
    nodep: NodeId,
}

impl VertexData for ReorderVertex {
    fn name(&self) -> String {
        match self.kind {
            VertexKind::Impure => "*IMPURE*".into(),
            VertexKind::VarPost => format!("POST {}", self.nodep.index()),
            _ => format!("{}", self.nodep.index()),
        }
    }
    fn dot_color(&self) -> String {
        match self.kind {
            VertexKind::Impure => "red",
            VertexKind::Logic => "black",
            VertexKind::VarStd => "blue",
            VertexKind::VarPost => "green",
        }
        .into()
    }
}

/// V3Reorder.cpp:149 edge classes.
#[derive(Copy, Clone, PartialEq, Eq)]
enum EdgeKind {
    /// `ReorderPostEdge`
    Post,
    /// `ReorderLVEdge`
    Lv,
    /// `ReorderRVEdge`
    Rv,
    /// `ReorderScorebdEdge`
    Scorebd,
    /// `ReorderStrictEdge`: a strict order, based on the original statement order in the
    /// graph; the only non-cutable edge type
    Strict,
}

thread_local! {
    /// `ReorderEdge::s_stepNum`
    static STEP_NUM: Cell<u32> = const { Cell::new(0) };
}

/// V3Reorder.cpp:149 `ReorderEdge`
struct ReorderEdge {
    kind: EdgeKind,
    /// Step number that if set to, causes this edge to be ignored
    ignore_in_step: u32,
}

/// `ReorderEdge::WEIGHT_NORMAL`
const WEIGHT_NORMAL: i32 = 10;

impl ReorderEdge {
    fn increment_step() {
        STEP_NUM.with(|s| s.set(s.get() + 1));
    }
    fn ignore_this_step(&self) -> bool {
        self.ignore_in_step == STEP_NUM.with(Cell::get)
    }
    fn set_ignore_this_step(&mut self) {
        self.ignore_in_step = STEP_NUM.with(Cell::get);
    }
    /// `followScoreboard() const`
    fn follow_scoreboard_kind(&self) -> bool {
        self.kind != EdgeKind::Post
    }
    /// `static followScoreboard(const V3GraphEdge*)`
    fn follow_scoreboard(g: &RGraph, e: EdgeId) -> bool {
        let edge = g.e(e);
        !edge.ignore_this_step() && edge.follow_scoreboard_kind()
    }
    /// `static followCyclic(const V3GraphEdge*)`
    fn follow_cyclic(g: &RGraph, e: EdgeId) -> bool {
        !g.e(e).ignore_this_step()
    }
}

impl EdgeData for ReorderEdge {
    fn dot_color(&self, _cutable: bool) -> String {
        match self.kind {
            EdgeKind::Post => "khaki",
            EdgeKind::Lv => "yellowGreen",
            EdgeKind::Rv => "green",
            EdgeKind::Scorebd | EdgeKind::Strict => "blue",
        }
        .into()
    }
    fn dot_style(&self, cutable: bool) -> String {
        if self.ignore_this_step() {
            "dotted".into()
        } else if cutable {
            "dashed".into()
        } else {
            String::new()
        }
    }
}

type RGraph = Graph<ReorderVertex, ReorderEdge>;

/// V3Reorder.cpp:237 `ReorderVisitor`
struct ReorderVisitor {
    // NODE STATE - Only under AstAlways
    // AstVarScope::user1p  -> ReorderVarStdVertex*.  Usage var, 0=not set yet
    // AstVarScope::user2p  -> ReorderVarPostVertex*.  Delayed assignment var, 0=not set yet
    // Ast*::user3p         -> ReorderLogicVertex*.  Statement (temporary only)
    // Ast*::user4          -> int.  Current ordering number (reorderBlock usage)
    // (vertex ids are stored as `VertexId::to_userp`; 0 is null)
    user1: Option<UserGuard<1, u64>>,
    user2: Option<UserGuard<2, u64>>,
    user3: Option<UserGuard<3, u64>>,
    user4: Option<UserGuard<4, i32>>,

    // STATE
    /// Scoreboard of var usages/dependencies
    graphp: Option<RGraph>,
    /// Element specifying PLI ordering
    impure_vtxp: Option<VertexId>,
    /// Inside ASSIGNDLY
    in_dly: bool,
    /// Reason we can't reorder
    no_reorder_why: Option<&'static str>,
    /// Current statements being tracked
    stmt_stackps: Vec<VertexId>,
    /// `v3Global.opt.fAcycSimp()`
    f_acyc_simp: bool,
}

impl ReorderVisitor {
    fn graph(&mut self) -> &mut RGraph {
        self.graphp.as_mut().expect("not under an AstAlways")
    }

    fn user3_vertex(&self, nodep: NodeId) -> Option<VertexId> {
        VertexId::from_userp(self.user3.as_ref().unwrap().get(nodep))
    }

    fn add_edge(&mut self, kind: EdgeKind, fromp: VertexId, top: VertexId) {
        let cutable = kind != EdgeKind::Strict;
        self.graph().add_edge(
            fromp,
            top,
            WEIGHT_NORMAL,
            cutable,
            ReorderEdge {
                kind,
                ignore_in_step: 0,
            },
        );
    }

    /// The nodes of the list starting at `nodep`, following `nextp()`.
    fn list_of(ast: &Ast, nodep: NodeId) -> Vec<NodeId> {
        let mut v = Vec::new();
        let mut cur = Some(nodep);
        while let Some(n) = cur {
            v.push(n);
            cur = ast.next(n);
        }
        v
    }

    /// V3Reorder.cpp:252 `cleanupBlockGraph`
    fn cleanup_block_graph(&mut self, ast: &Ast, nodep: NodeId) {
        // Transform the graph into what we need

        // Simplify graph by removing redundant edges
        self.graph()
            .remove_redundant_edges_max(RGraph::follow_always_true);

        // Mark all the logic for this step by setting Vertex::user() to true
        self.graph().user_clear_vertices();
        for nextp in Self::list_of(ast, nodep) {
            let v = self.user3_vertex(nextp).expect("statement without vertex");
            self.graph().set_user(v, 1);
        }

        // New step
        ReorderEdge::increment_step();

        // If a var vertex has only inputs, it's a input-only node,
        // and can be ignored for coloring **this block only**
        for vtx in self.graph().vertex_ids() {
            if !self.graph().out_empty(vtx) {
                continue;
            }
            if self.graph().v(vtx).kind != VertexKind::VarStd {
                continue;
            }
            for e in self.graph().in_edges(vtx).collect::<Vec<_>>() {
                self.graph().e_mut(e).set_ignore_this_step();
            }
        }

        // For reordering this single block only, mark all logic
        // vertexes not involved with this step as unimportant
        for vertex in self.graph().vertex_ids() {
            if self.graph().user(vertex) != 0 {
                continue;
            }
            if self.graph().v(vertex).kind != VertexKind::Logic {
                continue;
            }
            for e in self.graph().in_edges(vertex).collect::<Vec<_>>() {
                self.graph().e_mut(e).set_ignore_this_step();
            }
            for e in self.graph().out_edges(vertex).collect::<Vec<_>>() {
                self.graph().e_mut(e).set_ignore_this_step();
            }
        }

        // Weak coloring to determine what needs to remain in order
        // This follows all step-relevant edges excluding PostEdges, which are done later
        self.graph()
            .weakly_connected(ReorderEdge::follow_scoreboard as EdgeFn<_, _>);

        // Add hard orderings between all nodes of same color, in the order they appeared
        let mut last_of_color: HashMap<u32, VertexId> = HashMap::new();
        for currp in Self::list_of(ast, nodep) {
            let vtxp = self.user3_vertex(currp).expect("statement without vertex");
            let color = self.graph().color(vtxp);
            if let Some(&last) = last_of_color.get(&color) {
                self.add_edge(EdgeKind::Strict, last, vtxp);
            }
            last_of_color.insert(color, vtxp);
        }

        // And a real ordering to get the statements into something reasonable
        // We don't care if there's cutable violations here...
        // Non-cutable violations should be impossible; as those edges are program-order
        let f_acyc_simp = self.f_acyc_simp;
        self.graph().acyclic(
            ReorderEdge::follow_cyclic as EdgeFn<_, _>,
            f_acyc_simp,
            &mut |m| panic!("V3Reorder: non-cutable loop (program-order edges): {m}"),
        );
        // Or order(), but that's more expensive
        self.graph()
            .rank_with(ReorderEdge::follow_cyclic as EdgeFn<_, _>);
    }

    /// V3Reorder.cpp:309 `reorderBlock`: reorder statements in the completed graph
    fn reorder_block(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Map the rank numbers into nodes they associate with
        // (a std::multimap: ordered by rank, equal ranks in insertion order)
        let mut rank_map: Vec<(u32, NodeId)> = Vec::new();
        let mut curr_order = 0; // Existing sequence number of assignment
        for currp in Self::list_of(ast, nodep) {
            let vtxp = self.user3_vertex(currp).expect("statement without vertex");
            let rank = self.graph().rank(vtxp);
            rank_map.push((rank, currp));
            curr_order += 1;
            self.user4.as_mut().unwrap().set(currp, curr_order); // Record current ordering
        }
        rank_map.sort_by_key(|&(rank, _)| rank); // stable

        // Is the current ordering OK?
        let mut leave_alone = true;
        let mut new_order: i32 = 0; // New sequence number of assignment
        for &(_, nextp) in &rank_map {
            new_order += 1;
            if new_order != self.user4.as_ref().unwrap().get(nextp) {
                leave_alone = false;
            }
        }
        if leave_alone {
            return;
        }

        let mut replace_handle = None; // Where to add the list
        let mut new_listp: Option<NodeId> = None;
        for &(_, nextp) in &rank_map {
            if nextp == nodep {
                let (_, linker) = ast.unlink_fr_back(nextp);
                replace_handle = Some(linker);
            } else {
                ast.unlink_fr_back_nolink(nextp);
            }
            new_listp = Some(ast.add_next(new_listp, nextp));
        }
        replace_handle
            .expect("head of the list was not reordered")
            .relink(ast, new_listp.unwrap());
    }

    /// V3Reorder.cpp:344 `processBlock`
    fn process_block(&mut self, ast: &mut Ast, nodep: Option<NodeId>) {
        if self.no_reorder_why.is_some() {
            return;
        }

        // Empty lists are ignorable
        let Some(mut nodep) = nodep else { return };
        assert!(
            ast.back(nodep).is_some(),
            "Node passed is in not head of list"
        );
        assert!(
            self.user3_vertex(nodep).is_none(),
            "Should not have a logic vertex"
        );

        // It nothing to reorder with, just iterate
        if ast.next(nodep).is_none() {
            ast.accept(self, nodep);
            return;
        }

        // Iterate across current block, making the scoreboard
        for currp in Self::list_of(ast, nodep) {
            // Create the logic vertex for this statement
            assert!(
                self.user3_vertex(currp).is_none(),
                "user3p should not be set"
            );
            let vtxp = self.graph().add_vertex(ReorderVertex {
                kind: VertexKind::Logic,
                nodep: currp,
            });
            self.user3.as_mut().unwrap().set(currp, vtxp.to_userp());

            // Visit the statement - this can recursively reorder sub statements
            self.stmt_stackps.push(vtxp);
            ast.accept(self, currp);
            self.stmt_stackps.pop();
        }

        if self.no_reorder_why.is_some() {
            // Jump or something nasty
            return;
        }

        // Reorder statements in this block
        self.cleanup_block_graph(ast, nodep);
        self.reorder_block(ast, nodep);

        // 'nodep' might no longer be the head of the list, rewind
        while let Some(b) = ast.back(nodep)
            && ast.next(b) == Some(nodep)
        {
            nodep = b;
        }

        // Delete vertexes and edges only applying to this block
        for currp in Self::list_of(ast, nodep) {
            let v = self.user3_vertex(currp).expect("statement without vertex");
            self.graph().unlink_delete_vertex(v);
            self.user3.as_mut().unwrap().set(currp, 0);
        }
    }

    /// The `ReorderVarStdVertex` of `vscp`, created on first use.
    fn var_std_vertex(&mut self, vscp: NodeId) -> VertexId {
        if let Some(v) = VertexId::from_userp(self.user1.as_ref().unwrap().get(vscp)) {
            return v;
        }
        let v = self.graph().add_vertex(ReorderVertex {
            kind: VertexKind::VarStd,
            nodep: vscp,
        });
        self.user1.as_mut().unwrap().set(vscp, v.to_userp());
        v
    }
}

impl Visitor for ReorderVisitor {
    // V3Reorder.cpp:394
    fn visit_always(&mut self, ast: &mut Ast, nodep: NodeId) {
        assert!(self.graphp.is_none(), "AstAlways should not nest");
        self.graphp = Some(RGraph::new());
        self.impure_vtxp = None;
        self.in_dly = false;
        self.no_reorder_why = None;

        self.user1 = Some(ast.user_in_use::<1, u64>());
        self.user2 = Some(ast.user_in_use::<2, u64>());
        self.user3 = Some(ast.user_in_use::<3, u64>());
        self.user4 = Some(ast.user_in_use::<4, i32>());

        let stmtsp = child(ast, nodep, "stmtsp");
        self.process_block(ast, stmtsp);

        self.stmt_stackps.clear();
        self.graphp = None;
        self.impure_vtxp = None;
        self.in_dly = false;
        self.no_reorder_why = None;
        self.user1 = None;
        self.user2 = None;
        self.user3 = None;
        self.user4 = None;
    }

    // V3Reorder.cpp:419
    fn visit_node_if(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.graphp.is_none() || self.no_reorder_why.is_some() {
            return;
        }
        if let Some(condp) = child(ast, nodep, "condp") {
            ast.iterate_and_next(self, condp);
        }
        let thensp = child(ast, nodep, "thensp");
        self.process_block(ast, thensp);
        let elsesp = child(ast, nodep, "elsesp");
        self.process_block(ast, elsesp);
    }

    // V3Reorder.cpp:426
    fn visit_jump_go(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.graphp.is_none() || self.no_reorder_why.is_some() {
            return;
        }
        self.no_reorder_why = Some("JumpGo");
        ast.iterate_children(self, nodep);
    }

    // V3Reorder.cpp:432
    fn visit_node_c_call(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.graphp.is_none() || self.no_reorder_why.is_some() {
            return;
        }
        // The callee is not inlined, so the variables it reads and writes carry no VarRef at
        // the call site, and the scoreboard would let assignments to them move across the
        // call. Treat any such call as a barrier.
        self.no_reorder_why = Some("CCall");
        ast.iterate_children(self, nodep);
    }

    // V3Reorder.cpp:441
    fn visit_expr_stmt(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.graphp.is_none() || self.no_reorder_why.is_some() {
            return;
        }
        let saved = self.in_dly;
        self.in_dly = false;
        ast.iterate_children(self, nodep);
        self.in_dly = saved;
    }

    // V3Reorder.cpp:448
    fn visit_assign_dly(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.graphp.is_none() || self.no_reorder_why.is_some() {
            return;
        }
        // An intra-assignment timing control does not block, but it reads variables when the
        // NBA executes, like the value
        if let Some(controlp) = child(ast, nodep, "timingControlp") {
            ast.iterate_children(self, controlp);
        }
        let rhsp = child(ast, nodep, "rhsp").unwrap();
        ast.accept(self, rhsp);
        let saved = self.in_dly;
        self.in_dly = true;
        let lhsp = child(ast, nodep, "lhsp").unwrap();
        ast.accept(self, lhsp);
        self.in_dly = saved;
    }

    // V3Reorder.cpp:459
    fn visit_member_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        // A variable selected through a handle can be the same as one accessed otherwise, which
        // is not known here, so the accesses must be kept in order
        if self.graphp.is_some() {
            self.no_reorder_why = Some("Handle");
        }
        self.visit_node(ast, nodep);
    }

    // V3Reorder.cpp:466
    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.graphp.is_none() || self.no_reorder_why.is_some() {
            return;
        }
        if self.stmt_stackps.is_empty() {
            return;
        }

        let (varp, vscp, access) = {
            let d = ast.var_ref_data(nodep);
            (d.varp, d.var_scopep, d.access)
        };
        // Reads of constants can be ignored - TODO: This should be "constexpr", not run-time
        // const
        if ast.var_data(varp.expect("VarRef without var")).is_const {
            return;
        }

        // SPEEDUP: We add duplicate edges, that should be fixed

        let vscp = vscp.expect("Scope not assigned");

        // Create vertexes for variable
        let vstdp = self.var_std_vertex(vscp);

        // Variable is read
        if access.is_read_only() {
            for vtxp in self.stmt_stackps.clone() {
                self.add_edge(EdgeKind::Rv, vtxp, vstdp);
            }
            return;
        }

        // Variable is written, not NBA
        if !self.in_dly {
            for vtxp in self.stmt_stackps.clone() {
                self.add_edge(EdgeKind::Lv, vstdp, vtxp);
            }
            return;
        }

        // Variable is written by NBA
        let vpostp = match VertexId::from_userp(self.user2.as_ref().unwrap().get(vscp)) {
            Some(v) => v,
            None => {
                let v = self.graph().add_vertex(ReorderVertex {
                    kind: VertexKind::VarPost,
                    nodep: vscp,
                });
                self.user2.as_mut().unwrap().set(vscp, v.to_userp());
                self.add_edge(EdgeKind::Post, vstdp, v);
                v
            }
        };
        for vtxp in self.stmt_stackps.clone() {
            self.add_edge(EdgeKind::Lv, vpostp, vtxp);
        }
    }

    // V3Reorder.cpp:509
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Outside AstAlways, just descend
        if self.graphp.is_none() {
            ast.iterate_children(self, nodep);
            return;
        }

        // Early exit if decided not to reorder
        if self.no_reorder_why.is_some() {
            return;
        }

        // Timing control prevents reordering
        if is_timing_control(ast, nodep) {
            self.no_reorder_why = Some("TimingControl");
            return;
        }

        // Order all impure statements with other impure statements
        if !is_pure(ast, nodep) {
            let impurep = match self.impure_vtxp {
                Some(v) => v,
                None => {
                    let v = self.graph().add_vertex(ReorderVertex {
                        kind: VertexKind::Impure,
                        nodep,
                    });
                    self.impure_vtxp = Some(v);
                    v
                }
            };
            // This edge is only used to find weakly connected components, so one edge is
            // enough
            for vtxp in self.stmt_stackps.clone() {
                self.add_edge(EdgeKind::Scorebd, impurep, vtxp);
            }
        }

        ast.iterate_children(self, nodep);
    }
}

/// V3Reorder.cpp:548 `V3Reorder::reorderAll`
pub fn reorder_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let mut v = ReorderVisitor {
        user1: None,
        user2: None,
        user3: None,
        user4: None,
        graphp: None,
        impure_vtxp: None,
        in_dly: false,
        no_reorder_why: None,
        stmt_stackps: Vec::new(),
        f_acyc_simp: ctx.opts.fopt("acyc-simp"),
    };
    ast.accept(&mut v, netlist);
}
