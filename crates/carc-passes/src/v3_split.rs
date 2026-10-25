// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Split.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Splits `always` blocks into one block per weakly connected component of the statement
//! dependency graph (see the file header of V3Split.cpp for the edge rules).  The C++
//! `V3Graph` is the port in `carc_util::graph`; the four vertex classes share one payload
//! type here, [`SplitVertex`], and are told apart by [`SplitKind`].
//!
//! Differences from the C++:
//! * The `dumpGraphLevel() >= 9` dot dumps and the `UINFO` output are not ported.
//! * The vertex `name()` used only by those dumps keeps the node kind in place of the C++
//!   pointer value.

use carc_ast::{Ast, NodeId, NodeKind, UserGuard, Visitor};
use carc_util::graph::{Graph, VertexData, VertexId};

use crate::Ctx;
use crate::p3util::{add_child, child, is_pure, is_timing_control};

/// Which of the C++ `SplitNodeVertex` subclasses a vertex is.
#[derive(Copy, Clone, PartialEq, Eq)]
enum SplitKind {
    /// `SplitImpureVertex`
    Impure,
    /// `SplitStmtVertex`
    Stmt,
    /// `SplitVarStdVertex`
    VarStd,
    /// `SplitVarPostVertex`
    VarPost,
}

/// V3Split.cpp:79 `SplitNodeVertex` and subclasses.
struct SplitVertex {
    kind: SplitKind,
    nodep: NodeId,
}

impl VertexData for SplitVertex {
    fn name(&self) -> String {
        match self.kind {
            SplitKind::Impure => "*IMPURE*".into(),
            SplitKind::VarPost => format!("POST {}", self.nodep.index()),
            _ => format!("{}", self.nodep.index()),
        }
    }
    fn dot_color(&self) -> String {
        match self.kind {
            SplitKind::Impure => "green",
            SplitKind::Stmt => "yellow",
            SplitKind::VarStd => "skyblue",
            SplitKind::VarPost => "CadetBlue",
        }
        .into()
    }
}

type SplitGraph = Graph<SplitVertex, ()>;

/// V3Split.cpp:138 `SplitVisitor`
struct SplitVisitor {
    // NODE STATE - Only under AstAlways
    // AstVarScope::user1p  -> SplitVarStdVertex*: Regular program-flow variable vertex
    // AstVarScope::user2p  -> SplitVarPostVertex*: NBA written delayed variable vertex
    // Ast{StmtIsh}::user1p -> SplitStmtVertex*
    // (vertex ids are stored as `VertexId::to_userp`; 0 is null)
    user1: Option<UserGuard<1, u64>>,
    user2: Option<UserGuard<2, u64>>,
    // NODE STATE
    // AstAlways::user3     -> bool: Block created by splitting, needs no further splitting
    user3: UserGuard<3, bool>,

    // STATE
    /// Dependency graph to analyze statement connectivity
    graphp: Option<SplitGraph>,
    /// Current statements being tracked
    stmt_stackps: Vec<VertexId>,
    /// Vertex connecting impure statements
    impure_vtxp: Option<VertexId>,
    /// Reason current block cannot be split
    no_split_why: Option<&'static str>,
    /// Inside AstAssignDly Lhs
    in_dly: bool,
    /// The AstIf whose condition is currently visited
    curr_ifp: Option<NodeId>,
    /// Statistic tracking
    stat_splits: f64,
}

impl SplitVisitor {
    fn graph(&mut self) -> &mut SplitGraph {
        self.graphp.as_mut().expect("not under an AstAlways")
    }

    /// V3Split.cpp:158 `addEdge`
    fn add_edge(&mut self, fromp: VertexId, top: VertexId) {
        self.graph().add_edge(fromp, top, 1, false, ());
    }

    fn user1_vertex(&self, nodep: NodeId) -> Option<VertexId> {
        VertexId::from_userp(self.user1.as_ref().unwrap().get(nodep))
    }

    fn set_user1_vertex(&mut self, nodep: NodeId, v: Option<VertexId>) {
        self.user1
            .as_mut()
            .unwrap()
            .set(nodep, v.map_or(0, VertexId::to_userp));
    }

    /// V3Split.cpp:163 `scanBlock`: iterate the given list of statements, building the
    /// dependency graph
    fn scan_block(&mut self, ast: &mut Ast, stmtsp: Option<NodeId>) {
        if self.no_split_why.is_some() {
            return;
        }
        let mut cur = stmtsp;
        while let Some(stmtp) = cur {
            cur = ast.next(stmtp);
            // Skip comments. They have no dependencies at all, so would always
            // form an independent component, and hence a split block, of their
            // own, which would be subsequently deleted as it does nothing.
            if ast.kind(stmtp) == NodeKind::Comment {
                continue;
            }
            assert!(
                self.user1_vertex(stmtp).is_none(),
                "user1p should not be set"
            );
            let vtxp = self.graph().add_vertex(SplitVertex {
                kind: SplitKind::Stmt,
                nodep: stmtp,
            });
            self.set_user1_vertex(stmtp, Some(vtxp));
            self.stmt_stackps.push(vtxp);
            ast.accept(self, stmtp);
            self.stmt_stackps.pop();
        }
    }

    /// V3Split.cpp:180 `colorAlwaysGraph`: remove unnecessary edges, then color to find
    /// weakly connected components
    fn color_always_graph(&mut self, ast: &Ast) -> u32 {
        // Prune duplicate edges. Not necessary for correctness, but simplifies dumps.
        self.graph()
            .remove_redundant_edges_max(SplitGraph::follow_always_true);

        // Remove variable vertices that are not written in the block.
        // These are input-only to the block, so carry no dependency.
        for vtxp in self.graph().vertex_ids() {
            let (kind, nodep) = {
                let v = self.graph().v(vtxp);
                (v.kind, v.nodep)
            };
            if kind != SplitKind::VarStd || !self.graph().out_empty(vtxp) {
                continue;
            }
            self.set_user1_vertex(nodep, None); // Don't leave a dangling pointer behind
            self.graph().unlink_delete_vertex(vtxp);
        }
        // A statement under an 'if' also has an edge to the 'if' itself, from
        // each variable it writes, so an 'if' holds its whole body together.
        // An 'if' has out edges only for what its own condition reads. If
        // after the pruning of block inputs above, an 'if' has no remaining
        // out edges (dependencies of its condition), then it constrains
        // nothing. If so, then remove the 'if' statement vertex, so
        // its contents can split apart, each part taking a copy of the
        // condition.  This is what allows splitting within an if/else at all,
        // and is what breaks up the reset tree in the example at the top of
        // this file.
        for vtxp in self.graph().vertex_ids() {
            let (kind, nodep) = {
                let v = self.graph().v(vtxp);
                (v.kind, v.nodep)
            };
            if kind != SplitKind::Stmt || ast.kind(nodep) != NodeKind::If {
                continue;
            }
            // Can't remove if dependent on a variable written in the block
            if !self.graph().out_empty(vtxp) {
                continue;
            }
            // Depends only on block inputs, so can be split. Remove the vertex.
            self.set_user1_vertex(nodep, None);
            self.graph().unlink_delete_vertex(vtxp);
        }

        // Weak coloring to determine what must stay together in a single block
        self.graph()
            .weakly_connected(SplitGraph::follow_always_true)
    }

    /// V3Split.cpp:226 `splitStatements`: take the statements of the given list, and return
    /// them distributed into one list per color.
    fn split_statements(
        &mut self,
        ast: &mut Ast,
        stmtsp: Option<NodeId>,
        num_colors: u32,
    ) -> Vec<Option<NodeId>> {
        let mut result: Vec<Option<NodeId>> = vec![None; num_colors as usize];
        let mut cur = stmtsp;
        while let Some(stmtp) = cur {
            cur = ast.next(stmtp); // 'stmtp' is unlinked below

            // Comments are dropped if the block is split
            if ast.kind(stmtp) == NodeKind::Comment {
                continue;
            }

            // Pick up the statement vertex, which might be nullptr after pruning during analysis
            let vtxp = self.user1_vertex(stmtp);

            // If statements are duplicated for each split branch
            if ast.kind(stmtp) == NodeKind::If {
                let ifp = stmtp;
                let thensp = child(ast, ifp, "thensp");
                let thens = self.split_statements(ast, thensp, num_colors);
                let elsesp = child(ast, ifp, "elsesp");
                let elses = self.split_statements(ast, elsesp, num_colors);
                let flp = ast.fileline(ifp);
                // Rebuild the 'if' for each color present in either branch
                let mut empty = true;
                for color in 0..num_colors as usize {
                    if thens[color].is_none() && elses[color].is_none() {
                        continue;
                    }
                    empty = false;
                    // The condition is cloned for each color. An impure condition
                    // keeps the 'if' and all it holds in one component, so just once.
                    let condp = child(ast, ifp, "condp").unwrap();
                    let cond_clone = ast.clone_tree(condp, true);
                    let clonep = ast.new_node(NodeKind::If, flp);
                    add_child(ast, clonep, "condp", cond_clone);
                    if let Some(t) = thens[color] {
                        add_child(ast, clonep, "thensp", t);
                    }
                    if let Some(e) = elses[color] {
                        add_child(ast, clonep, "elsesp", e);
                    }
                    // Preserve pragmas from unique if's so assertions work properly
                    let (u, u0, p) = {
                        let d = ast.if_data(ifp);
                        (d.unique_pragma, d.unique0_pragma, d.priority_pragma)
                    };
                    let d = ast.if_data_mut(clonep);
                    d.unique_pragma = u;
                    d.unique0_pragma = u0;
                    d.priority_pragma = p;
                    result[color] = Some(ast.add_next(result[color], clonep));
                }
                // There is nothing under the 'if' to guard. If its vertex was
                // removed as having no dependencies at all, then its
                // condition reads only block inputs and is pure, so the whole
                // 'if' can go. Otherwise the condition might have a side
                // effect, so keep just the condition, evaluated as a
                // statement, under the color of the 'if' itself.
                if empty && let Some(vtxp) = vtxp {
                    let color = self.graph().color(vtxp) as usize;
                    let condp = child(ast, ifp, "condp").unwrap();
                    ast.unlink_fr_back_nolink(condp);
                    let stmt = ast.new_node(NodeKind::StmtExpr, flp);
                    add_child(ast, stmt, "exprp", condp);
                    result[color] = Some(ast.add_next(result[color], stmt));
                }
                continue;
            }

            // Move the leaf into its color's list
            let color = self.graph().color(vtxp.expect("leaf without vertex")) as usize;
            let leafp = ast.unlink_fr_back_nolink(stmtp);
            result[color] = Some(ast.add_next(result[color], leafp));
        }
        result
    }

    /// Stack top `SplitVarStdVertex` for `vscp`, creating it on first use.
    fn var_std_vertex(&mut self, vscp: NodeId) -> VertexId {
        if let Some(v) = self.user1_vertex(vscp) {
            return v;
        }
        let v = self.graph().add_vertex(SplitVertex {
            kind: SplitKind::VarStd,
            nodep: vscp,
        });
        self.set_user1_vertex(vscp, Some(v));
        v
    }
}

impl Visitor for SplitVisitor {
    // V3Split.cpp:280
    fn visit_always(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Skip blocks created below
        if self.user3.get(nodep) {
            return;
        }

        assert!(self.graphp.is_none(), "AstAlways should not nest");
        self.graphp = Some(SplitGraph::new());
        self.impure_vtxp = None;
        self.no_split_why = None;
        self.in_dly = false;
        assert!(self.stmt_stackps.is_empty(), "Statement stack not empty");

        // Build the graph
        self.user1 = Some(ast.user_in_use::<1, u64>());
        self.user2 = Some(ast.user_in_use::<2, u64>());
        let stmtsp = child(ast, nodep, "stmtsp");
        self.scan_block(ast, stmtsp);

        let num_colors = if self.no_split_why.is_some() {
            // We might have to give up
            0
        } else {
            // Color the graph to identify separable statements
            self.color_always_graph(ast)
        };
        // If the whole block is one component (or empty), then nothing to split
        if num_colors > 1 {
            // Count the number of new blocks inserted into the Ast: '1 -> n' split, so
            // 'n - 1' extra
            self.stat_splits += f64::from(num_colors - 1);

            // Unpick the statements out of the original block, into one list per color
            let stmtsp = child(ast, nodep, "stmtsp");
            let lists = self.split_statements(ast, stmtsp, num_colors);
            assert_eq!(lists.len(), num_colors as usize, "Inconsistent split");

            // Whatever 'splitStatements' did not take, (comments, empty ifs) is not needed
            // any more
            if let Some(restp) = child(ast, nodep, "stmtsp") {
                let r = ast.unlink_fr_back_with_next(restp);
                ast.delete_tree(r);
            }

            // Every color has a statement in it. Reuse the original block for the
            // first color, and add a new block after it for each of the rest.
            add_child(
                ast,
                nodep,
                "stmtsp",
                lists[0].expect("Color with no statements"),
            );
            let mut lastp = nodep;
            let flp = ast.fileline(nodep);
            let kwd = ast.always_data(nodep).keyword;
            for list in &lists[1..] {
                let stmtsp = list.expect("Color with no statements");
                let newp = ast.new_node(NodeKind::Always, flp);
                ast.always_data_mut(newp).keyword = kwd;
                add_child(ast, newp, "stmtsp", stmtsp);
                self.user3.set(newp, true); // Do not split again
                ast.add_next_here(lastp, newp);
                lastp = newp;
            }
        }

        // Leave the block: drop the graph and the per-block user state
        self.graphp = None;
        self.user1 = None;
        self.user2 = None;
        self.impure_vtxp = None;
        self.no_split_why = None;
        self.in_dly = false;
    }

    // V3Split.cpp:343
    fn visit_if(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.graphp.is_none() || self.no_split_why.is_some() {
            return;
        }
        {
            let saved = self.curr_ifp;
            self.curr_ifp = Some(nodep);
            if let Some(condp) = child(ast, nodep, "condp") {
                ast.iterate_and_next(self, condp);
            }
            self.curr_ifp = saved;
        }
        let thensp = child(ast, nodep, "thensp");
        self.scan_block(ast, thensp);
        let elsesp = child(ast, nodep, "elsesp");
        self.scan_block(ast, elsesp);
    }

    // V3Split.cpp:354
    fn visit_expr_stmt(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.graphp.is_none() || self.no_split_why.is_some() {
            return;
        }
        let saved = self.in_dly;
        self.in_dly = false;
        ast.iterate_children(self, nodep);
        self.in_dly = saved;
    }

    // V3Split.cpp:361
    fn visit_assign_dly(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.graphp.is_none() || self.no_split_why.is_some() {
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

    // V3Split.cpp:372
    fn visit_member_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        // A variable selected through a handle can be the same as one accessed otherwise, which
        // is not known here, so the accesses must be kept in order
        if self.graphp.is_some() {
            self.no_split_why = Some("Handle");
        }
        self.visit_node(ast, nodep);
    }

    // V3Split.cpp:379
    fn visit_jump_go(&mut self, _ast: &mut Ast, _nodep: NodeId) {
        if self.graphp.is_none() || self.no_split_why.is_some() {
            return;
        }
        self.no_split_why = Some("JumpGo");
    }

    // V3Split.cpp:384
    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.graphp.is_none() || self.no_split_why.is_some() {
            return;
        }
        assert!(!self.stmt_stackps.is_empty(), "Not under a statement");

        let (varp, vscp, access) = {
            let d = ast.var_ref_data(nodep);
            (d.varp, d.var_scopep, d.access)
        };
        // Constant lookups can be ignored
        if ast.var_data(varp.expect("VarRef without var")).is_const {
            return;
        }
        let vscp = vscp.expect("Scope not assigned");

        // SPEEDUP: We add duplicate edges, that should be fixed
        if self.in_dly && access.is_write_or_rw() {
            // Delayed variable: is different from non-delayed variable, writes to it
            // are not observable while executing this block (NBA not yet committed),
            // so add only a write edge to a separate 'post' vertex.
            let vpostp = match VertexId::from_userp(self.user2.as_ref().unwrap().get(vscp)) {
                Some(v) => v,
                None => {
                    let v = self.graph().add_vertex(SplitVertex {
                        kind: SplitKind::VarPost,
                        nodep: vscp,
                    });
                    self.user2.as_mut().unwrap().set(vscp, v.to_userp());
                    v
                }
            };
            for vtxp in self.stmt_stackps.clone() {
                self.add_edge(vpostp, vtxp);
            }
        } else if access.is_write_or_rw() {
            // Regular (non-blocking) write: Need to maintain program-flow order
            let vstdp = self.var_std_vertex(vscp);
            for vtxp in self.stmt_stackps.clone() {
                self.add_edge(vstdp, vtxp);
            }
        } else {
            // Regular (non-blocking) read: Need to maintain program-flow order
            let vstdp = self.var_std_vertex(vscp);
            for vtxp in self.stmt_stackps.clone() {
                // If this is an if statement it only depends on refs in its
                // own condition only (not those in its branches). For other
                // statements, just record the referene as normal.
                let stmt_nodep = self.graph().v(vtxp).nodep;
                if ast.kind(stmt_nodep) == NodeKind::If && Some(stmt_nodep) != self.curr_ifp {
                    continue;
                }
                self.add_edge(vtxp, vstdp);
            }
        }
    }

    // V3Split.cpp:422
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Outside AstAlways, just descend
        if self.graphp.is_none() {
            ast.iterate_children(self, nodep);
            return;
        }
        // Early exit if decided not to split
        if self.no_split_why.is_some() {
            return;
        }

        assert!(!self.stmt_stackps.is_empty(), "Not under a statement");

        // Timing control prevents splitting
        if is_timing_control(ast, nodep) {
            self.no_split_why = Some("TimingControl");
            return;
        }

        // All impure statements must be grouped together.
        if !is_pure(ast, nodep) {
            let impurep = match self.impure_vtxp {
                Some(v) => v,
                None => {
                    let v = self.graph().add_vertex(SplitVertex {
                        kind: SplitKind::Impure,
                        nodep,
                    });
                    self.impure_vtxp = Some(v);
                    v
                }
            };
            // One edge is enough to find the weakly connected components, but
            // it must point at the impure vertex, so it is an out edge (input
            // dependency) of any enclosing 'if' to prevent pruning.
            for vtxp in self.stmt_stackps.clone() {
                self.add_edge(vtxp, impurep);
            }
        }

        ast.iterate_children(self, nodep);
    }
}

/// V3Split.cpp:463 `V3Split::splitAll`
pub fn split_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let mut v = SplitVisitor {
        user1: None,
        user2: None,
        user3: ast.user_in_use::<3, bool>(),
        graphp: None,
        stmt_stackps: Vec::new(),
        impure_vtxp: None,
        no_split_why: None,
        in_dly: false,
        curr_ifp: None,
        stat_splits: 0.0,
    };
    ast.accept(&mut v, netlist);
    ctx.diag
        .stats
        .add_sum("Optimizations, Split always", v.stat_splits);
}
