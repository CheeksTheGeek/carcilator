// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Active.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Moves every always/initial/final into an `AstActive` selected by its sensitivity list,
//! warns about latches (`LATCH`/`NOLATCH`) and about non-blocking assignments in
//! combinational or final processes (`COMBDLY`/`FINALDLY`).
//!
//! Differences from the C++:
//! * The covergroup passes (`CovergroupCollectVisitor`, `CovergroupEventBindVisitor`,
//!   `CovergroupInjectVisitor`, V3Active.cpp:661-817) are not ported: they need the class and
//!   covergroup AST, which the loader does not yet produce, and run only when
//!   `v3Global.useCovergroup()`.
//! * `V3Const::constifyExpensiveEdit` is the identity placeholder of `v3_const` (lane p4).
//! * `m_activeMap` (an `unordered_map` keyed by `VNRef<AstSenTree>`, i.e. `sameTree`) is a
//!   vector searched linearly with `Ast::same_tree`.
//! * The latch-detect graph's `dotColor`, and the `dumpGraphLevel() >= 9` dot dump, are not
//!   ported (debug output only).

use carc_ast::{
    Ast, NodeId, NodeKind, UserGuard, VAlwaysKwd, VBasicDTypeKwd, VEdgeType, VVarType, Visitor,
};
use carc_util::graph::{Graph, VertexData, VertexId};
use carc_util::{Code, Severity};

use crate::Ctx;
use crate::p3util::{
    add_child, child, exists, is_pure, is_timing_control, lifetime_is_automatic, pretty_name,
    var_type_is_signal,
};
use crate::v3_const;

// ---------------------------------------------------------------------------------------
// Latch detection graph (V3Active.cpp:45-203)
// ---------------------------------------------------------------------------------------

/// V3Active.cpp:50 `LatchDetectGraphVertex::VertexType`
#[derive(Clone, Copy, PartialEq, Eq)]
enum LatchKind {
    Block,
    Branch,
    Output,
}

/// V3Active.cpp:47 `LatchDetectGraphVertex`
struct LatchVertex {
    /// Only used for .dot file generation
    name: String,
    kind: LatchKind,
}

impl VertexData for LatchVertex {
    fn name(&self) -> String {
        let t = match self.kind {
            LatchKind::Block => "(||)",
            LatchKind::Branch => "(&&)",
            LatchKind::Output => "(out)",
        };
        format!("{} {}", self.name, t)
    }
}

/// V3Active.cpp:78 `LatchDetectGraph`
struct LatchDetectGraph {
    g: Graph<LatchVertex, ()>,
    /// Current latch detection graph vertex
    cur_vertexp: Option<VertexId>,
    /// Lvalues (VarRefs) encountered on this pass
    outputs: Vec<NodeId>,
}

impl LatchDetectGraph {
    fn new() -> Self {
        LatchDetectGraph {
            g: Graph::new(),
            cur_vertexp: None,
            outputs: Vec::new(),
        }
    }

    /// V3Active.cpp:94 `latchCheckInternal`
    fn latch_check_internal(&mut self, vertexp: VertexId) -> bool {
        let mut result = false;
        match self.g.v(vertexp).kind {
            // Base case
            LatchKind::Output => result = self.g.user(vertexp) != 0,
            // OR of potentially many siblings
            LatchKind::Block => {
                let edges: Vec<_> = self.g.out_edges(vertexp).collect();
                for e in edges {
                    let top = self.g.to(e);
                    if self.latch_check_internal(top) {
                        result = true;
                        break;
                    }
                }
            }
            // AND of both siblings; a BRANCH vertex always has exactly 2 siblings
            LatchKind::Branch => {
                let edges: Vec<_> = self.g.out_edges(vertexp).collect();
                let ifp = self.g.to(*edges.first().expect("branch without edges"));
                let elsp = self.g.to(*edges.last().expect("branch without edges"));
                result = self.latch_check_internal(ifp) && self.latch_check_internal(elsp);
            }
        }
        self.g.set_user(vertexp, u32::from(result));
        result
    }

    /// V3Active.cpp:127 `begin`: start a new if/else tracking graph
    fn begin(&mut self) {
        self.cur_vertexp = Some(self.g.add_vertex(LatchVertex {
            name: "ROOT".into(),
            kind: LatchKind::Block,
        }));
    }

    /// V3Active.cpp:141 `addPathVertex`: add a new control path and connect it to its parent
    fn add_path_vertex(&mut self, parent: VertexId, name: &str, branch: bool) -> VertexId {
        let v = self.g.add_vertex(LatchVertex {
            name: name.into(),
            kind: if branch {
                LatchKind::Branch
            } else {
                LatchKind::Block
            },
        });
        self.cur_vertexp = Some(v);
        self.g.add_edge(parent, v, 1, true, ());
        v
    }

    /// V3Active.cpp:152 `addUnreachableVertex`: an output vertex with `user()` set represents a
    /// path that assigns every output, which is what an unreachable path must do.
    fn add_unreachable_vertex(&mut self, parent: VertexId) {
        let v = self.g.add_vertex(LatchVertex {
            name: "UNREACHABLE".into(),
            kind: LatchKind::Output,
        });
        self.g.set_user(v, 1);
        self.g.add_edge(parent, v, 1, true, ());
    }
}

// ---------------------------------------------------------------------------------------
// ActiveNamer (V3Active.cpp:208-313)
// ---------------------------------------------------------------------------------------

/// The four `getSpecialActive<T_SenItemKind>` instantiations
#[derive(Clone, Copy)]
enum Special {
    Static,
    Initial,
    Final,
    Combo,
}

impl Special {
    fn edge_type(self) -> VEdgeType {
        match self {
            Special::Static => VEdgeType::STATIC,
            Special::Initial => VEdgeType::INITIAL,
            Special::Final => VEdgeType::FINAL,
            Special::Combo => VEdgeType::COMBO,
        }
    }
}

/// V3Active.cpp:208 `ActiveNamer`; the traversal state only, see [`NamerVisitor`].
#[derive(Default)]
struct ActiveNamer {
    /// Current scope to add statement to
    scopep: Option<NodeId>,
    /// For current scope, the Static active we're building
    s_activep: Option<NodeId>,
    /// ... Initial
    i_activep: Option<NodeId>,
    /// ... Final
    f_activep: Option<NodeId>,
    /// ... Combo
    c_activep: Option<NodeId>,
    /// Map from AstSenTree (equivalence) to the corresponding AstActive created. Keyed by the
    /// SenTree stored under the active; searched with `sameTree`.
    active_map: Vec<(NodeId, NodeId)>,
}

impl ActiveNamer {
    /// V3Active.cpp:220 `addActive`
    fn add_active(&self, ast: &mut Ast, nodep: NodeId) {
        let scopep = self.scopep.expect("nullptr scope");
        add_child(ast, scopep, "blocksp", nodep);
    }

    /// V3Active.cpp:253 `makeActive`: make a new AstActive sensitive to the given sentree
    fn make_active(&self, ast: &mut Ast, fl: carc_util::FileLineId, sen_treep: NodeId) -> NodeId {
        let activep = new_active(ast, fl, "", sen_treep);
        self.add_active(ast, activep);
        activep
    }

    /// V3Active.cpp:261 `makeSpecialActive`
    fn make_special_active(
        &self,
        ast: &mut Ast,
        fl: carc_util::FileLineId,
        which: Special,
    ) -> NodeId {
        let itemp = ast.new_node(NodeKind::SenItem, fl);
        ast.sen_item_data_mut(itemp).edge_type = which.edge_type();
        let sen_treep = ast.new_node(NodeKind::SenTree, fl);
        add_child(ast, sen_treep, "sensesp", itemp);
        self.make_active(ast, fl, sen_treep)
    }

    /// V3Active.cpp:269 `getSpecialActive`
    fn get_special_active(
        &mut self,
        ast: &mut Ast,
        fl: carc_util::FileLineId,
        which: Special,
    ) -> NodeId {
        let cached = match which {
            Special::Static => self.s_activep,
            Special::Initial => self.i_activep,
            Special::Final => self.f_activep,
            Special::Combo => self.c_activep,
        };
        if let Some(a) = cached {
            return a;
        }
        let a = self.make_special_active(ast, fl, which);
        match which {
            Special::Static => self.s_activep = Some(a),
            Special::Initial => self.i_activep = Some(a),
            Special::Final => self.f_activep = Some(a),
            Special::Combo => self.c_activep = Some(a),
        }
        a
    }

    /// V3Active.cpp:276 `getActive`: an AstActive sensitive to a SenTree equivalent to the
    /// given sentreep
    fn get_active(&mut self, ast: &mut Ast, fl: carc_util::FileLineId, sentreep: NodeId) -> NodeId {
        if let Some(&(_, a)) = self
            .active_map
            .iter()
            .find(|&&(key, _)| ast.same_tree(key, sentreep))
        {
            return a;
        }
        // No such AstActive yet, create it, and add to map.
        let newsenp = ast.clone_tree(sentreep, false);
        let activep = new_active(ast, fl, "sequent", newsenp);
        self.add_active(ast, activep);
        self.active_map.push((newsenp, activep));
        activep
    }
}

/// `new AstActive{fl, name, sentreep}` followed by `activep->senTreeStorep(activep->sentreep())`
fn new_active(ast: &mut Ast, fl: carc_util::FileLineId, name: &str, sentreep: NodeId) -> NodeId {
    let activep = ast.new_node(NodeKind::Active, fl);
    {
        let d = ast.active_data_mut(activep);
        d.name = name.to_string();
        d.sentreep = Some(sentreep);
    }
    add_child(ast, activep, "senTreeStorep", sentreep);
    activep
}

/// The `VNVisitor` face of `ActiveNamer` (V3Active.cpp:226-242): `ActiveNamer::main` iterates
/// a scope with this.
struct NamerVisitor<'a> {
    namer: &'a mut ActiveNamer,
    ctx: &'a mut Ctx,
}

impl Visitor for NamerVisitor<'_> {
    fn visit_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        let n = &mut *self.namer;
        n.scopep = Some(nodep);
        n.s_activep = None;
        n.i_activep = None;
        n.f_activep = None;
        n.c_activep = None;
        n.active_map.clear();
        ast.iterate_children(self, nodep);
        // Don't clear scopep, the namer persists beyond this visit
    }
    fn visit_sen_tree(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Simplify sensitivity list
        v3_const::constify_expensive_edit(ast, nodep, self.ctx);
    }
    fn visit_node_stmt(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // Accelerate
}

// ---------------------------------------------------------------------------------------
// Latch checking visitor (V3Active.cpp:318-380)
// ---------------------------------------------------------------------------------------

struct ActiveLatchCheckVisitor {
    /// AstVar::user1p: the LatchDetectGraphVertex handling this variable
    user1: UserGuard<1, u64>,
    /// Graph used to detect latches in combo always
    graph: LatchDetectGraph,
    /// Traversing the else-if chain of a 'unique if'
    unique_if_chain: bool,
}

impl ActiveLatchCheckVisitor {
    /// V3Active.cpp:168 `addAssignment` (with `addOutputVertex`)
    fn add_assignment(&mut self, ast: &Ast, nodep: NodeId) {
        let varp = ast.var_ref_data(nodep).varp.expect("unlinked VarRef");
        let out_vertex = match VertexId::from_userp(self.user1.get(varp)) {
            // Not seen this output before
            None => {
                let v = self.graph.g.add_vertex(LatchVertex {
                    name: ast.name(varp).to_string(),
                    kind: LatchKind::Output,
                });
                self.user1.set(varp, v.to_userp());
                self.graph.outputs.push(nodep);
                v
            }
            Some(v) => v,
        };
        let cur = self.graph.cur_vertexp.expect("begin() not called");
        self.graph.g.add_edge(cur, out_vertex, 1, true, ());
    }

    /// V3Active.cpp:179 `latchCheck`: run latchCheckInternal on each variable assigned by the
    /// always block to see if all control paths make an assignment. Detected latches are flagged
    /// in the variables' AstVar.
    fn latch_check(&mut self, ast: &mut Ast, ctx: &mut Ctx, nodep: NodeId, latch_expected: bool) {
        let fl = ast.fileline(nodep);
        let mut latch_detected = false;
        let outputs = self.graph.outputs.clone();
        for vrp in outputs {
            let varp = ast.var_ref_data(vrp).varp.expect("unlinked VarRef");
            let vertp = VertexId::from_userp(self.user1.get(varp)).expect("output vertex");
            // Identify the output vertex we are checking paths _to_
            self.graph.g.set_user(vertp, 1);
            let front = self.graph.g.first_vertex().expect("graph has a root");
            if !self.graph.latch_check_internal(front) {
                latch_detected = true;
            }
            if latch_detected && !latch_expected {
                let msg = format!(
                    "Latch inferred for signal '{}' (not all control paths of combinational \
                     always assign a value)\n{}... Suggest use of always_latch for intentional \
                     latches",
                    pretty_name(ast.name(varp)),
                    carc_util::error::WARN_MORE
                );
                ctx.diag
                    .emit(Severity::Warning, Some(Code::LATCH), fl, &msg);
            }
            // Clear again (see above)
            self.graph.g.set_user(vertp, 0);
            ast.var_data_mut(varp).is_latched = latch_detected;
        }
        // Should _all_ variables assigned in always_latch be latches? Probably, but this only
        // warns if none of them are
        if latch_expected && !latch_detected {
            ctx.diag.emit(
                Severity::Warning,
                Some(Code::NOLATCH),
                fl,
                "No latches detected in always_latch block",
            );
        }
    }
}

impl Visitor for ActiveLatchCheckVisitor {
    // V3Active.cpp:327
    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        let d = ast.var_ref_data(nodep);
        let varp = d.varp.expect("unlinked VarRef");
        let access = d.access;
        let vd = ast.var_data(varp);
        if access.is_write_or_rw()
            && var_type_is_signal(vd.var_type)
            && !vd.used_loop_idx
            && !vd.func_local_sticky
            && !lifetime_is_automatic(vd.lifetime)
        {
            self.add_assignment(ast, nodep);
        }
    }
    // This visitor only walks procedural always blocks, so AstNodeIf nodes here are always AstIf.
    // V3Active.cpp:335
    fn visit_if(&mut self, ast: &mut Ast, nodep: NodeId) {
        if ast.if_data(nodep).is_bounds_check {
            ast.iterate_children(self, nodep);
            return;
        }

        // IEEE 1800-2023 12.4.2 requires a violation report if a 'unique if' has no matching
        // condition and no explicit else.  Treat that missing else as unreachable for latch
        // detection, consistent with the V3Assert check; 'unique0 if' permits no match and
        // therefore still has a potentially latching path.
        let exhaustive = self.unique_if_chain || ast.if_data(nodep).unique_pragma;

        let parentp = self.graph.cur_vertexp.expect("begin() not called");
        let branchp = self.graph.add_path_vertex(parentp, "BRANCH", true);

        self.graph.add_path_vertex(branchp, "IF", false);
        {
            let saved = self.unique_if_chain;
            self.unique_if_chain = false;
            if let Some(thensp) = child(ast, nodep, "thensp") {
                ast.iterate_and_next(self, thensp);
            }
            self.unique_if_chain = saved;
        }

        let elsesp = child(ast, nodep, "elsesp");
        if exhaustive && elsesp.is_none() {
            self.graph.add_unreachable_vertex(branchp);
        } else {
            self.graph.add_path_vertex(branchp, "ELSE", false);
            let saved = self.unique_if_chain;
            self.unique_if_chain =
                exhaustive && elsesp.is_some_and(|e| ast.kind(e) == NodeKind::If);
            if let Some(elsesp) = elsesp {
                ast.iterate_and_next(self, elsesp);
            }
            self.unique_if_chain = saved;
        }
        self.graph.cur_vertexp = Some(parentp);
    }
}

/// V3Active.cpp:374 `ActiveLatchCheckVisitor` constructor
fn active_latch_check(ast: &mut Ast, ctx: &mut Ctx, nodep: NodeId, expect_latch: bool) {
    let mut v = ActiveLatchCheckVisitor {
        user1: ast.user_in_use::<1, u64>(),
        graph: LatchDetectGraph::new(),
        unique_if_chain: false,
    };
    v.graph.begin();
    ast.accept(&mut v, nodep);
    v.latch_check(ast, ctx, nodep, expect_latch);
}

// ---------------------------------------------------------------------------------------
// Replace unsupported non-blocking assignments with blocking assignments (V3Active.cpp:385)
// ---------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum CheckType {
    Comb,
    Final,
}

struct ActiveDlyVisitor<'a> {
    /// Process type we are checking
    check: CheckType,
    ctx: &'a mut Ctx,
}

impl Visitor for ActiveDlyVisitor<'_> {
    // V3Active.cpp:394
    fn visit_assign_dly(&mut self, ast: &mut Ast, nodep: NodeId) {
        let fl = ast.fileline(nodep);
        // Issue appropriate warning
        if self.check == CheckType::Final {
            self.ctx.diag.emit(
                Severity::Warning,
                Some(Code::FINALDLY),
                fl,
                "Non-blocking assignment '<=' in final block",
            );
        } else {
            let msg = format!(
                "Non-blocking assignment '<=' in combinational logic process\n{}... This will \
                 be executed as a blocking assignment '='!",
                carc_util::error::WARN_MORE
            );
            self.ctx
                .diag
                .emit(Severity::Warning, Some(Code::COMBDLY), fl, &msg);
        }

        // Convert to blocking assignment
        let lhsp = child(ast, nodep, "lhsp").expect("AssignDly without lhsp");
        let rhsp = child(ast, nodep, "rhsp").expect("AssignDly without rhsp");
        let lhsp = ast.unlink_fr_back_nolink(lhsp);
        let rhsp = ast.unlink_fr_back_nolink(rhsp);
        let timingp = child(ast, nodep, "timingControlp").map(|t| ast.unlink_fr_back_nolink(t));
        let newp = ast.new_node_assign(NodeKind::Assign, fl, lhsp, rhsp);
        if let Some(t) = timingp {
            add_child(ast, newp, "timingControlp", t);
        }
        ast.replace_with(nodep, newp);
        ast.delete_tree(nodep);
    }

    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }
}

fn active_dly(ast: &mut Ast, ctx: &mut Ctx, nodep: NodeId, check: CheckType) {
    let mut v = ActiveDlyVisitor { check, ctx };
    ast.accept(&mut v, nodep);
}

// ---------------------------------------------------------------------------------------
// Active class functions (V3Active.cpp:429)
// ---------------------------------------------------------------------------------------

struct ActiveVisitor<'a> {
    ctx: &'a mut Ctx,
    /// Tracking of active names
    namer: ActiveNamer,
    /// AstVarScope::user1(): this VarScope is referenced in the sensitivity list
    user1: Option<UserGuard<1, bool>>,
    /// AstVarScope::user2(): this VarScope is written in the current process
    user2: Option<UserGuard<2, bool>>,
    /// Whether current process is a clocked process
    clocked_process: bool,
    /// Whether all SenItem in the SenTree are ET_CHANGED
    all_changed: bool,
    /// Walking body of a process
    walking_body: bool,
    /// Whether current clocked process can be turned into a comb process
    can_be_comb: bool,
}

/// `AstNodeDType::basicp()->isEvent()`
fn dtype_is_event(ast: &Ast, dtypep: Option<NodeId>) -> bool {
    dtypep
        .and_then(|d| ast.basicp(d))
        .is_some_and(|b| ast.basic_d_type_data(b).keyword == VBasicDTypeKwd::EVENT)
}

impl ActiveVisitor<'_> {
    /// V3Active.cpp:445 `moveUnderSpecial`
    fn move_under_special(&mut self, ast: &mut Ast, nodep: NodeId, which: Special) {
        let fl = ast.fileline(nodep);
        let wantactivep = self.namer.get_special_active(ast, fl, which);
        ast.unlink_fr_back_nolink(nodep);
        add_child(ast, wantactivep, "stmtsp", nodep);
    }

    /// V3Active.cpp:451 `visitAlways`
    fn visit_always_common(
        &mut self,
        ast: &mut Ast,
        nodep: NodeId,
        oldsentreep: Option<NodeId>,
        kwd: VAlwaysKwd,
    ) {
        // Move always to appropriate ACTIVE based on its sense list
        if let Some(old) = oldsentreep {
            if let Some(first) = child(ast, old, "sensesp") {
                if ast.sen_item_data(first).edge_type == VEdgeType::NEVER {
                    // Never executing.  Kill it.
                    assert!(
                        ast.next(first).is_none(),
                        "Never senitem should be alone, else the never should be eliminated."
                    );
                    ast.unlink_fr_back_nolink(nodep);
                    ast.delete_tree(nodep);
                    return;
                }
            }
        }

        {
            self.user1 = Some(ast.user_in_use::<1, bool>());

            // Walk sensitivity list
            self.clocked_process = false;
            self.all_changed = true;
            if let Some(old) = oldsentreep {
                ast.unlink_fr_back_nolink(old);
                ast.iterate_children(self, old);
            }

            // If all SenItems are ET_CHANGE, then walk the body to determine if this process
            // could be turned into a combinational process instead.
            if self.all_changed {
                self.user2 = Some(ast.user_in_use::<2, bool>());
                self.walking_body = true;
                self.can_be_comb = true;
                ast.iterate_children(self, nodep);
                self.walking_body = false;
                if self.can_be_comb {
                    self.clocked_process = false;
                }
                self.user2 = None;
            }
            self.user1 = None;
        }

        let fl = ast.fileline(nodep);
        let wantactivep = if !self.clocked_process {
            self.namer.get_special_active(ast, fl, Special::Combo)
        } else if let Some(old) = oldsentreep {
            self.namer.get_active(ast, fl, old)
        } else {
            // Clocked, no sensitivity lists, it's a suspendable, put it in initial
            self.namer.get_special_active(ast, fl, Special::Initial)
        };

        // Move node to new active
        ast.unlink_fr_back_nolink(nodep);
        add_child(ast, wantactivep, "stmtsp", nodep);

        // Warn and convert any delayed assignments
        if !self.clocked_process {
            active_dly(ast, self.ctx, nodep, CheckType::Comb);
        }

        // Delete sensitivity list
        if let Some(old) = oldsentreep {
            ast.delete_tree(old);
        }

        // check combinational processes for latches
        if !self.clocked_process || kwd == VAlwaysKwd::ALWAYS_LATCH {
            active_latch_check(ast, self.ctx, nodep, kwd == VAlwaysKwd::ALWAYS_LATCH);
        }
    }

    /// V3Active.cpp:506 `visitSenItems`
    fn visit_sen_items(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.ctx.opts.timing == Some(true) {
            let mut items = Vec::new();
            exists(ast, nodep, &mut |a, n| {
                if a.kind(n) == NodeKind::SenItem {
                    items.push(n);
                }
                false
            });
            for item in items {
                self.visit_sen_item(ast, item);
            }
        }
    }

    /// V3Active.cpp:512 `markEventEdges`
    fn mark_event_edges(ast: &mut Ast, sentreep: NodeId) {
        let mut cur = child(ast, sentreep, "sensesp");
        while let Some(senip) = cur {
            cur = ast.next(senip);
            let Some(sensp) = child(ast, senip, "sensp") else {
                continue;
            };
            if dtype_is_event(ast, ast.dtype(sensp)) {
                ast.sen_item_data_mut(senip).edge_type = VEdgeType::EVENT;
            }
        }
    }

    /// AlwaysObserved / AlwaysReactive: the sentree moves into a new active of its own
    fn visit_always_sched(&mut self, ast: &mut Ast, nodep: NodeId) {
        let sentreep = child(ast, nodep, "sentreep").expect("Should have a sentree");
        Self::mark_event_edges(ast, sentreep);
        ast.unlink_fr_back_nolink(sentreep);
        // Make a new active for it, needs to be the only item under the active for V3Sched
        let fl = ast.fileline(nodep);
        let activep = self.namer.make_active(ast, fl, sentreep);
        ast.unlink_fr_back_nolink(nodep);
        add_child(ast, activep, "stmtsp", nodep);
    }
}

impl Visitor for ActiveVisitor<'_> {
    // V3Active.cpp:525
    fn visit_scope(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Clear last scope's names, and collect this scope's existing names
        let mut nv = NamerVisitor {
            namer: &mut self.namer,
            ctx: &mut *self.ctx,
        };
        ast.accept(&mut nv, nodep);
        ast.iterate_children(self, nodep);
    }
    // Actives are being formed, so we can ignore any already made
    fn visit_active(&mut self, _ast: &mut Ast, _nodep: NodeId) {}

    fn visit_initial_static(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.move_under_special(ast, nodep, Special::Static);
    }
    fn visit_initial(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_sen_items(ast, nodep);
        self.move_under_special(ast, nodep, Special::Initial);
    }
    fn visit_final(&mut self, ast: &mut Ast, nodep: NodeId) {
        active_dly(ast, self.ctx, nodep, CheckType::Final);
        self.move_under_special(ast, nodep, Special::Final);
    }
    fn visit_cover_toggle(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.move_under_special(ast, nodep, Special::Combo);
    }
    fn visit_always(&mut self, ast: &mut Ast, nodep: NodeId) {
        if child(ast, nodep, "stmtsp").is_none() {
            // Empty always. Remove it now.
            ast.unlink_fr_back_nolink(nodep);
            ast.delete_tree(nodep);
            return;
        }
        let kwd = ast.always_data(nodep).keyword;
        if kwd == VAlwaysKwd::CONT_ASSIGN {
            self.move_under_special(ast, nodep, Special::Combo);
            return;
        }
        self.visit_sen_items(ast, nodep);
        let sentreep = child(ast, nodep, "sentreep");
        self.visit_always_common(ast, nodep, sentreep, kwd);
    }
    fn visit_always_postponed(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Might be empty with later optimizations, so this assertion can be removed,
        // but for now it is guaranteed to be not empty.
        assert!(child(ast, nodep, "stmtsp").is_some(), "Should not be empty");
        // Make a new active for it, needs to be the only item under the active for V3Sched
        let fl = ast.fileline(nodep);
        let activep = self.namer.make_special_active(ast, fl, Special::Combo);
        ast.unlink_fr_back_nolink(nodep);
        add_child(ast, activep, "stmtsp", nodep);
    }
    fn visit_always_observed(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_always_sched(ast, nodep);
    }
    fn visit_always_reactive(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_always_sched(ast, nodep);
    }
    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_sen_items(ast, nodep);
    }
    fn visit_sen_item(&mut self, ast: &mut Ast, nodep: NodeId) {
        assert!(
            !self.walking_body,
            "Should not reach here when walking body without --timing"
        );
        // Ignore sequential items (e.g.: initial, comb, etc.)
        let Some(sensp) = child(ast, nodep, "sensp") else {
            return;
        };

        self.clocked_process = true;
        if ast.sen_item_data(nodep).edge_type != VEdgeType::CHANGED {
            self.all_changed = false;
        }

        if dtype_is_event(ast, ast.dtype(sensp)) {
            ast.sen_item_data_mut(nodep).edge_type = VEdgeType::EVENT;
        }

        // The user1 guard exists only while a process's sensitivity list is walked; under
        // `visitSenItems` (--timing) the C++ write is to an unclaimed slot and so has no effect.
        if let Some(user1) = self.user1.as_mut() {
            let mut refs = Vec::new();
            exists(ast, sensp, &mut |a, n| {
                if a.kind(n) == NodeKind::VarRef {
                    refs.push(n);
                }
                false
            });
            for r in refs {
                let vscp = ast.var_ref_data(r).var_scopep.expect("unlinked VarRef");
                user1.set(vscp, true);
            }
        }
    }

    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        let d = ast.var_ref_data(nodep);
        let vscp = d.var_scopep.expect("unlinked VarRef");
        let write_only = d.access.is_write_only();
        let Some(user2) = self.user2.as_mut() else {
            return;
        };
        if write_only {
            user2.set(vscp, true);
        } else {
            // If the variable is read before it is written (and is not a never-changing value,
            // including an X randomization temporary set once at initialization), and is not
            // in the sensitivity list, then this cannot be optimized into a combinational
            // process
            // TODO: live variable analysis would be more precise
            let varp = ast.var_scope_data(vscp).varp.expect("unlinked VarScope");
            let written = user2.get(vscp);
            let x_temp = ast.var_data(varp).var_type == VVarType::XTEMP;
            let in_sens = self.user1.as_ref().is_some_and(|u| u.get(vscp));
            if !written && child(ast, varp, "valuep").is_none() && !x_temp && !in_sens {
                self.can_be_comb = false;
            }
        }
    }
    fn visit_assign_dly(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.can_be_comb = false;
        if is_timing_control(ast, nodep) {
            self.clocked_process = true;
        }
        ast.iterate_children(self, nodep);
    }
    fn visit_fire_event(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.can_be_comb = false;
        ast.iterate_children(self, nodep);
    }
    fn visit_assign_force(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.can_be_comb = false;
        ast.iterate_children(self, nodep);
    }
    fn visit_release(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.can_be_comb = false;
        ast.iterate_children(self, nodep);
    }
    fn visit_fork(&mut self, ast: &mut Ast, nodep: NodeId) {
        if is_timing_control(ast, nodep) {
            self.can_be_comb = false;
            self.clocked_process = true;
        }
        // Do not iterate children, technically not part of this process
    }

    //--------------------
    fn visit_var(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // Accelerate
    fn visit_var_scope(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // Accelerate
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.ctx.opts.timing != Some(true) && self.walking_body && !self.can_be_comb {
            return; // Accelerate
        }
        if !is_pure(ast, nodep) {
            self.can_be_comb = false;
        }
        if is_timing_control(ast, nodep) {
            self.can_be_comb = false;
            self.clocked_process = true;
            return;
        }
        ast.iterate_children(self, nodep);
    }
}

/// V3Active.cpp:822 `V3Active::activeAll`
pub fn active_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    {
        let mut v = ActiveVisitor {
            ctx,
            namer: ActiveNamer::default(),
            user1: None,
            user2: None,
            clocked_process: false,
            all_changed: false,
            walking_body: false,
            can_be_comb: false,
        };
        ast.accept(&mut v, netlist);
    }
    // The covergroup passes (V3Active.cpp:826-833) are not ported; see the module comment.
}
