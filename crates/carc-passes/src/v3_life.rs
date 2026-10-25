// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Life.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Lifetime assignment elimination: builds a control-flow picture of assignments and
//! variable usages per entry-point function and per procedure, deletes assignments that
//! are overwritten before being read (`ASSIGN(x,...), ASSIGN(x,...)` => first one is
//! dead, also across `if`/`else` when both branches set the variable first) and
//! propagates known constants into later reads.
//!
//! Differences from the C++:
//! * `VNDeleter` (one per `LifeBlock`) is a plain `Vec<NodeId>` deleted when the block is
//!   destroyed, matching the C++ destruction points.
//! * `VIsCached::clearCacheTree` (V3Life.cpp:524) is not ported; this port keeps no purity
//!   cache.
//! * `UINFO`/`lifeDump` debug output is not ported.
//! * `V3Const::constifyEdit` (V3Life.cpp:300) is the identity until the V3Const port
//!   lands, so constant propagation results that need folding differ from the reference.

use std::collections::HashMap;

use carc_ast::{Ast, NodeId, NodeKind, UserGuard, VVarType, Visitor};

use crate::Ctx;
use crate::p3util::{child, is_timing_control};
use crate::v3_const;

// ---------------------------------------------------------------------------
// Structure for global state (V3Life.cpp:34)

/// V3Life.cpp:34 `LifeState`
struct LifeState {
    // NODE STATE
    // AstVarScope::user1() -> used in dualBranch to detect duplicates (V3Life.cpp:40)
    user1: UserGuard<1, bool>,

    // STATE
    stat_assn_del: f64,
    stat_assn_con: f64,
    /// `v3Global.opt.allPublic()`, read by `AstVar::isSigPublic`
    all_public: bool,
}

/// `AstVar::isSigPublic` (V3AstNodes.cpp:4610)
fn is_sig_public(ast: &Ast, varp: NodeId, all_public: bool) -> bool {
    let d = ast.var_data(varp);
    let vt = d.var_type;
    let is_temp = vt == VVarType::BLOCKTEMP
        || vt == VVarType::MODULETEMP
        || vt == VVarType::STMTTEMP
        || vt == VVarType::XTEMP;
    (d.sig_public || (all_public && !is_temp && vt != VVarType::GENVAR)) && vt != VVarType::IFACEREF
}

/// `AstVar::isVirtIface` (V3AstNodeOther.h:2684)
fn is_virt_iface(ast: &Ast, varp: NodeId) -> bool {
    match ast.dtype(varp) {
        Some(dt) if ast.kind(dt) == NodeKind::IfaceRefDType => {
            ast.iface_ref_d_type_data(dt).virtual_
        }
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// Structure for each variable encountered (V3Life.cpp:57)

/// V3Life.cpp:57 `LifeVarEntry`
struct LifeVarEntry {
    /// Last assignment to this varscope, `None` if no longer relevant
    assignp: Option<NodeId>,
    /// Known constant value
    constp: Option<NodeId>,
    /// Is just created
    is_new: bool,
    /// First access was a set (and thus block above may have a set that can be deleted)
    set_before_use: bool,
    /// Was ever assigned (and thus above block may not preserve constant propagation)
    ever_set: bool,
}

impl Default for LifeVarEntry {
    fn default() -> Self {
        LifeVarEntry {
            assignp: None,
            constp: None,
            is_new: true,
            set_before_use: false,
            ever_set: false,
        }
    }
}

impl LifeVarEntry {
    fn init(&mut self, set_before_use: bool) {
        assert!(self.is_new, "Not a new entry");
        self.is_new = false;
        self.set_before_use = set_before_use;
    }

    /// New simple `A=....` assignment (V3Life.cpp:81)
    fn simple_assign(&mut self, ast: &Ast, nodep: NodeId) {
        assert!(!self.is_new, "Uninitialized new entry");
        self.assignp = Some(nodep);
        self.constp = None;
        self.ever_set = true;
        if ast.kind(nodep).is_node_assign()
            && let Some(rhsp) = child(ast, nodep, "rhsp")
            && ast.kind(rhsp) == NodeKind::Const
        {
            self.constp = Some(rhsp);
        }
    }

    /// `A[x]=...` or some complicated assignment
    fn complex_assign(&mut self) {
        assert!(!self.is_new, "Uninitialized new entry");
        self.assignp = None;
        self.constp = None;
        self.ever_set = true;
    }

    /// Rvalue read of A
    fn consumed(&mut self) {
        assert!(!self.is_new, "Uninitialized new entry");
        self.assignp = None;
    }
}

// ---------------------------------------------------------------------------
// Structure for all variables under a given meta-basic block (V3Life.cpp:123)

/// V3Life.cpp:123 `LifeBlock`. The "above" block is the previous entry of the visitor's
/// block stack.
#[derive(Default)]
struct LifeBlock {
    /// For each basic block, a map of what variables that if/else is changing
    map: HashMap<NodeId, LifeVarEntry>,
    /// Opaque operation seen; invalidates the block above at exit
    noopt: bool,
    /// Replaced a variable reference since last clearing
    replaced_vref: bool,
    /// `VNDeleter m_deleter`: used to delay deletion of nodes
    deleter: Vec<NodeId>,
}

impl LifeBlock {
    /// V3Life.cpp:156
    fn check_remove_assign(
        ast: &mut Ast,
        statep: &mut LifeState,
        deleter: &mut Vec<NodeId>,
        vscp: NodeId,
        entr: &mut LifeVarEntry,
    ) {
        let varp = ast.var_scope_data(vscp).varp.expect("VarScope without Var");
        // We don't optimize any public sigs
        if is_sig_public(ast, varp, statep.all_public) {
            return;
        }
        if ast.var_data(varp).is_read_by_dpi {
            return;
        }
        if ast.var_data(varp).sens_ifacep.is_some() {
            return;
        }
        // Check the var entry, and remove if appropriate
        let Some(oldassp) = entr.assignp else {
            return;
        };
        // Redundant assignment, in same level block
        // Don't delete it now as it will confuse iteration since it maybe WAY
        // above our current iteration point.
        entr.complex_assign();
        let oldassp = ast.unlink_fr_back_nolink(oldassp);
        statep.stat_assn_del += 1.0;
        deleter.push(oldassp);
    }

    /// V3Life.cpp:178
    fn simple_assign(
        &mut self,
        ast: &mut Ast,
        statep: &mut LifeState,
        nodep: NodeId,
        assp: NodeId,
    ) {
        // Do we have a old assignment we can nuke?
        let entr = self.map.entry(nodep).or_default();
        if entr.is_new {
            entr.init(true);
        } else {
            Self::check_remove_assign(ast, statep, &mut self.deleter, nodep, entr);
        }
        entr.simple_assign(ast, assp);
    }

    /// V3Life.cpp:191
    fn complex_assign(&mut self, nodep: NodeId) {
        let entr = self.map.entry(nodep).or_default();
        if entr.is_new {
            entr.init(false);
        }
        entr.complex_assign();
    }

    fn clear_replaced(&mut self) {
        self.replaced_vref = false;
    }

    fn replaced(&self) -> bool {
        self.replaced_vref
    }

    /// V3Life.cpp:200: variable rvalue. If it references a constant, we can replace it.
    fn var_usage_replace(
        &mut self,
        ast: &mut Ast,
        statep: &mut LifeState,
        nodep: NodeId,
        varrefp: NodeId,
    ) {
        let entr = self.map.entry(nodep).or_default();
        if entr.is_new {
            entr.init(false);
        } else {
            if let Some(constp) = entr.constp {
                let varp = ast.var_ref_data(varrefp).varp.expect("VarRef without Var");
                if !is_sig_public(ast, varp, statep.all_public)
                    && !ast.var_data(varp).is_written_by_dpi
                    && !is_virt_iface(ast, varp)
                {
                    // Aha, variable is constant; substitute in.
                    // We'll later constant propagate
                    let newp = ast.clone_tree(constp, false);
                    ast.replace_with(varrefp, newp);
                    self.replaced_vref = true;
                    ast.delete_tree(varrefp);
                    statep.stat_assn_con += 1.0;
                    return; // **DONE, no longer a var reference**
                }
            }
        }
        entr.consumed();
    }

    /// V3Life.cpp:226
    fn complex_assign_find(&mut self, nodep: NodeId) {
        let entr = self.map.entry(nodep).or_default();
        if entr.is_new {
            entr.init(false);
        }
        entr.complex_assign();
    }

    /// V3Life.cpp:231
    fn consumed_find(&mut self, nodep: NodeId) {
        let entr = self.map.entry(nodep).or_default();
        if entr.is_new {
            entr.init(false);
        }
        entr.consumed();
    }

    /// V3Life.cpp:236: any varrefs under a if/else branch affect statements outside and
    /// after the if/else.
    fn life_to_above(&mut self, abovep: &mut LifeBlock) {
        if self.noopt {
            abovep.noopt();
        }
        let keys: Vec<(NodeId, bool)> = self.map.iter().map(|(k, v)| (*k, v.ever_set)).collect();
        for (nodep, ever_set) in keys {
            abovep.complex_assign_find(nodep);
            if ever_set {
                // Record there may be an assignment, so we don't constant propagate across the if.
                self.complex_assign_find(nodep);
            } else {
                // Record consumption, so we don't eliminate earlier assignments
                self.consumed_find(nodep);
            }
        }
    }

    /// V3Life.cpp:252: find any common sets on both branches of IF and propagate upwards.
    fn dual_branch(
        &mut self,
        ast: &mut Ast,
        statep: &mut LifeState,
        life1p: &LifeBlock,
        life2p: &LifeBlock,
    ) {
        statep.user1.clear(); // AstNode::user1ClearTree(): user1p() used on entire tree
        for (k, v) in &life1p.map {
            // When the if branch sets a var before it's used, mark that variable
            if v.set_before_use {
                statep.user1.set(*k, true);
            }
        }
        for (nodep, v) in &life2p.map {
            // When the else branch sets a var before it's used
            if v.set_before_use && statep.user1.get(*nodep) {
                // Both branches set the var, we can remove the assignment before the IF.
                if let Some(entr) = self.map.get_mut(nodep) {
                    Self::check_remove_assign(ast, statep, &mut self.deleter, *nodep, entr);
                }
            }
        }
    }

    /// V3Life.cpp:276: the block above is invalidated at exit, see `life_to_above`
    fn noopt(&mut self) {
        self.map.clear();
        self.noopt = true;
    }

    /// Destruct: `VNDeleter` deletes its nodes
    fn destroy(self, ast: &mut Ast) {
        for n in self.deleter {
            ast.delete_tree(n);
        }
    }
}

// ---------------------------------------------------------------------------
// Life state, as a visitor of each AstNode (V3Life.cpp:298)

/// V3Life.cpp:298 `LifeVisitor`
struct LifeVisitor<'a> {
    // STATE
    statep: &'a mut LifeState,
    ctx: &'a mut Ctx,
    /// Statement contains timing control
    contains_timing: bool,
    /// Side effects discovered in assign RHS
    side_effect: bool,
    /// Disable optimization of variables in this block
    noopt: bool,
    /// Iterating into a CCall to a CFunc
    tracing_call: bool,
    /// Stack of lifetime maps; the last is `m_lifep`, the one before it its `m_aboveLifep`
    blocks: Vec<LifeBlock>,
}

impl LifeVisitor<'_> {
    /// V3Life.cpp:306
    fn set_noopt(&mut self) {
        self.noopt = true;
        self.blocks.last_mut().expect("no life block").noopt();
    }

    /// V3Life.cpp:313
    fn process_assignment(&mut self, ast: &mut Ast, nodep: NodeId, lhsp: NodeId, rhsp: NodeId) {
        // Collect any used variables first, as lhs may also be on rhs
        // Similar code in V3Dead
        let saved_side_effect = self.side_effect;
        self.side_effect = false;
        self.blocks.last_mut().unwrap().clear_replaced();
        let rhsp = ast.iterate_subtree_return_edits(self, rhsp);
        if self.blocks.last().unwrap().replaced() {
            // We changed something, try to constant propagate, but don't delete the
            // assignment as we still need nodep to remain.
            v3_const::constify_edit(ast, rhsp, self.ctx);
        }
        // Has to be direct assignment without any EXTRACTing.
        if ast.kind(lhsp) == NodeKind::VarRef && !self.side_effect && !self.noopt {
            let vscp = ast
                .var_ref_data(lhsp)
                .var_scopep
                .expect("Scope lost on variable");
            let blockp = self.blocks.last_mut().unwrap();
            blockp.simple_assign(ast, self.statep, vscp, nodep);
        } else {
            ast.iterate_and_next(self, lhsp);
        }
        self.side_effect = saved_side_effect;
    }

    /// `m_lifep = new LifeBlock{m_lifep}` for `Loop` and `JumpBlock`: V3Life.cpp:393/415
    fn structural_block(&mut self, ast: &mut Ast, stmtsp: Option<NodeId>) {
        let saved_timing = self.contains_timing;
        {
            let saved_noopt = self.noopt;
            self.blocks.push(LifeBlock::default());
            // Disable optimization in the body, but don't flag the block:
            // a pure body must not invalidate tracking above
            self.noopt = true;
            if let Some(s) = stmtsp {
                ast.iterate_and_next(self, s);
            }
            // For the next assignments, clear any variables that were read or written in the block
            let mut me = self.blocks.pop().unwrap();
            me.life_to_above(self.blocks.last_mut().unwrap());
            me.destroy(ast);
            self.noopt = saved_noopt;
        }
        if self.contains_timing {
            self.set_noopt();
        }
        self.contains_timing = saved_timing;
    }
}

impl Visitor for LifeVisitor<'_> {
    // V3Life.cpp:341
    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Consumption/generation of a variable,
        // it's used so can't elim assignment before this use.
        let vscp = ast
            .var_ref_data(nodep)
            .var_scopep
            .expect("Scope not assigned");
        let access = ast.var_ref_data(nodep).access;
        if access.is_write_or_rw() {
            self.side_effect = true; // $sscanf etc may have RHS vars that are lvalues
            self.blocks.last_mut().unwrap().complex_assign(vscp);
        } else {
            let blockp = self.blocks.last_mut().unwrap();
            blockp.var_usage_replace(ast, self.statep, vscp, nodep);
        }
    }

    // V3Life.cpp:356
    fn visit_node_assign(&mut self, ast: &mut Ast, nodep: NodeId) {
        let timing = is_timing_control(ast, nodep);
        if timing || ast.kind(nodep) == NodeKind::AssignForce {
            // V3Life doesn't understand time sense nor force assigns - don't optimize
            self.set_noopt();
            if timing {
                self.contains_timing = true;
            }
            ast.iterate_children(self, nodep);
            return;
        }
        let lhsp = child(ast, nodep, "lhsp").unwrap();
        let rhsp = child(ast, nodep, "rhsp").unwrap();
        self.process_assignment(ast, nodep, lhsp, rhsp);
    }

    // V3Life.cpp:366
    fn visit_s_format(&mut self, ast: &mut Ast, nodep: NodeId) {
        // AstSFormat is just a special form of assignment
        let lhsp = child(ast, nodep, "lhsp").unwrap();
        let fmtp = child(ast, nodep, "fmtp").unwrap();
        self.process_assignment(ast, nodep, lhsp, fmtp);
    }

    // V3Life.cpp:370
    fn visit_assign_dly(&mut self, ast: &mut Ast, nodep: NodeId) {
        // V3Life doesn't understand time sense
        if is_timing_control(ast, nodep) {
            // Don't optimize
            self.set_noopt();
            self.contains_timing = true;
        }
        // Don't treat as normal assign
        ast.iterate_children(self, nodep);
    }

    //---- Track control flow changes
    // V3Life.cpp:381
    fn visit_node_if(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Condition is part of PREVIOUS block
        if let Some(condp) = child(ast, nodep, "condp") {
            ast.iterate_and_next(self, condp);
        }
        self.blocks.push(LifeBlock::default());
        if let Some(thensp) = child(ast, nodep, "thensp") {
            ast.iterate_and_next(self, thensp);
        }
        let mut if_life = self.blocks.pop().unwrap();
        self.blocks.push(LifeBlock::default());
        if let Some(elsesp) = child(ast, nodep, "elsesp") {
            ast.iterate_and_next(self, elsesp);
        }
        let mut else_life = self.blocks.pop().unwrap();
        // Find sets on both flows
        self.blocks
            .last_mut()
            .unwrap()
            .dual_branch(ast, self.statep, &if_life, &else_life);
        // For the next assignments, clear any variables that were read or written in the block
        if_life.life_to_above(self.blocks.last_mut().unwrap());
        else_life.life_to_above(self.blocks.last_mut().unwrap());
        if_life.destroy(ast);
        else_life.destroy(ast);
    }

    // V3Life.cpp:411
    fn visit_loop(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Similar problem to AstJumpBlock, don't optimize loop bodies - most are unrolled
        assert!(
            child(ast, nodep, "contsp").is_none(),
            "'contsp' only used before LinkJump"
        );
        let stmtsp = child(ast, nodep, "stmtsp");
        self.structural_block(ast, stmtsp);
    }

    // V3Life.cpp:431
    fn visit_jump_block(&mut self, ast: &mut Ast, nodep: NodeId) {
        // As with Loop's we can't predict if a JumpGo will kill us or not
        // It's worse though as an IF(..., JUMPGO) may change the control flow.
        // Just don't optimize blocks with labels; they're rare - so far.
        let stmtsp = child(ast, nodep, "stmtsp");
        self.structural_block(ast, stmtsp);
    }

    // V3Life.cpp:450
    fn visit_node_c_call(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        // Enter the function and trace it
        // else is non-inline or public function we optimize separately
        let funcp = ast
            .node_c_call_funcp(nodep)
            .expect("CCall without function");
        if ast.c_func_data(funcp).entry_point {
            self.set_noopt();
        } else {
            self.tracing_call = true;
            ast.accept(self, funcp);
        }
    }

    // V3Life.cpp:461
    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        let d = ast.c_func_data(nodep);
        if !self.tracing_call && !d.entry_point {
            return;
        }
        self.tracing_call = false;
        let (recursive, no_life, dpi_proto, dpi_pure) =
            (d.recursive, d.no_life, d.dpi_import_prototype, d.dpi_pure);
        if recursive {
            self.set_noopt();
        }
        if no_life {
            self.set_noopt();
        }
        if dpi_proto && !dpi_pure {
            self.side_effect = true; // If appears on assign RHS, don't ever delete the assignment
        }
        ast.iterate_children(self, nodep);
    }

    // V3Life.cpp:474
    fn visit_c_expr_user(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.side_effect = true; // If appears on assign RHS, don't ever delete the assignment
        ast.iterate_children(self, nodep);
    }

    // V3Life.cpp:478
    fn visit_c_expr(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.side_effect = true; // If appears on assign RHS, don't ever delete the assignment
        ast.iterate_children(self, nodep);
    }

    // V3Life.cpp:483
    fn visit_var(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // Don't want varrefs under it

    // V3Life.cpp:484
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        if is_timing_control(ast, nodep) {
            // V3Life doesn't understand time sense - don't optimize
            self.set_noopt();
            self.contains_timing = true;
        }
        ast.iterate_children(self, nodep);
    }
}

/// V3Life.cpp:497 `LifeVisitor` constructor: simulate `nodep` with a fresh top block
fn life_visitor(ast: &mut Ast, nodep: NodeId, statep: &mut LifeState, ctx: &mut Ctx) {
    let mut v = LifeVisitor {
        statep,
        ctx,
        contains_timing: false,
        side_effect: false,
        noopt: false,
        tracing_call: false,
        blocks: vec![LifeBlock::default()],
    };
    ast.accept(&mut v, nodep);
    for b in v.blocks.drain(..) {
        b.destroy(ast);
    }
}

// ---------------------------------------------------------------------------

/// V3Life.cpp:515 `LifeTopVisitor`: visit all top nodes searching for functions that are
/// entry points we want to start finding code within.
struct LifeTopVisitor<'a> {
    statep: &'a mut LifeState,
    ctx: &'a mut Ctx,
}

impl Visitor for LifeTopVisitor<'_> {
    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        if ast.c_func_data(nodep).entry_point {
            // Usage model 1: Simulate all C code, doing lifetime analysis
            life_visitor(ast, nodep, self.statep, self.ctx);
        }
    }
    fn visit_node_procedure(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Usage model 2: Cleanup basic blocks
        life_visitor(ast, nodep, self.statep, self.ctx);
    }
    fn visit_var(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // Accelerate
    fn visit_node_stmt(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // Accelerate
    fn visit_node_expr(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // Accelerate
}

/// V3Life.cpp:553 `V3Life::lifeAll`
pub fn life_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let mut state = LifeState {
        user1: ast.user_in_use::<1, bool>(),
        stat_assn_del: 0.0,
        stat_assn_con: 0.0,
        all_public: ctx.opts.flag("public"),
    };
    {
        let mut top = LifeTopVisitor {
            statep: &mut state,
            ctx,
        };
        ast.accept(&mut top, netlist);
    } // Destruct before checking
    ctx.diag.stats.add_sum(
        "Optimizations, Lifetime assign deletions",
        state.stat_assn_del,
    );
    ctx.diag
        .stats
        .add_sum("Optimizations, Lifetime constant prop", state.stat_assn_con);
}
