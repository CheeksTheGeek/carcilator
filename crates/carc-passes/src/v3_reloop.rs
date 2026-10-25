// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Reloop.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Recreates loops from runs of consecutive `ASSIGN(SEL(var, #), SEL(var, #+C))` (or
//! assignments of one constant to consecutive elements), to help pack caches:
//!
//! ```text
//!   __Vilp = low; LOOP { LOOPTEST(__Vilp <= high); ASSIGN(var[__Vilp], ...); __Vilp = 1 + __Vilp; }
//! ```
//!
//! C++-emission-motivated: the whole transformation. Its only purpose is to keep the
//! generated C++ small and I-cache friendly (`--reloop-limit`); semantics are unchanged.
//! The tree transform itself is faithful, a Rust emitter may simply ignore the result.
//!
//! Differences: `AstNodeVarRef::isSame` is implemented for `AstVarRef` only
//! (`AstVarRef::sameNode`, V3AstInlines.h:199, with `AstVar::sameNode`, :165, minus the
//! covergroup-member test which is absent from the payload); a `VarXRef` never
//! survives to this stage.

use std::collections::HashMap;

use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, VAccess, VBasicDTypeKwd, VVarType, Visitor};

use carc_util::FileLineId;

use crate::Ctx;
use crate::late_util::{dtype_table, new_assign, new_const_u32, new_var, new_var_ref};

/// V3Reloop.cpp:36 `ReloopVisitor`.
struct ReloopVisitor {
    /// `AstCFunc::user1p`: Var number temp var, 0 = not set yet.
    user1: HashMap<NodeId, u32>,
    dtt: DTypeTable,
    reloop_limit: i64,

    // STATE
    stat_reloops: f64,
    stat_re_items: f64,
    cfuncp: Option<NodeId>,

    mg_assignps: Vec<NodeId>,
    mg_cfuncp: Option<NodeId>,
    mg_nextp: Option<NodeId>,
    mg_sel_lp: Option<NodeId>,
    mg_sel_rp: Option<NodeId>,
    mg_varref_lp: Option<NodeId>,
    mg_varref_rp: Option<NodeId>,
    mg_offset: i64,
    mg_const_rp: Option<NodeId>,
    mg_index_lo: u32,
    mg_index_hi: u32,
}

fn is_node_sel(ast: &Ast, id: NodeId) -> bool {
    matches!(
        ast.kind(id),
        NodeKind::ArraySel | NodeKind::WordSel | NodeKind::AssocSel
    ) || ast.kind(id).is_node_sel()
}

fn is_node_var_ref(ast: &Ast, id: NodeId) -> bool {
    matches!(ast.kind(id), NodeKind::VarRef | NodeKind::VarXRef)
}

/// `AstNode::isSame` for two `AstVarRef` (V3AstInlines.h:199, :165).
fn var_ref_is_same(ast: &Ast, a: NodeId, b: NodeId) -> bool {
    if ast.kind(a) != ast.kind(b) || ast.kind(a) != NodeKind::VarRef {
        return false;
    }
    let (da, db) = (ast.var_ref_data(a), ast.var_ref_data(b));
    if da.var_scopep.is_some() {
        return da.var_scopep == db.var_scopep && da.access == db.access;
    }
    da.self_pointer == db.self_pointer
        && da.class_or_packagep == db.class_or_packagep
        && da.access == db.access
        && match (da.varp, db.varp) {
            (Some(x), Some(y)) => {
                let (vx, vy) = (ast.var_data(x), ast.var_data(y));
                vx.name == vy.name
                    && vx.var_type == vy.var_type
                    && vx.covergroup_ref_member == vy.covergroup_ref_member
                    && vx.lib_inout_id == vy.lib_inout_id
                    && vx.lib_inout_enable == vy.lib_inout_enable
            }
            _ => false,
        }
}

/// `AstNode::isSame` for two `AstConst` (V3AstNodeExpr.h:1175).
fn const_is_same(ast: &Ast, a: NodeId, b: NodeId) -> bool {
    ast.kind(a) == NodeKind::Const
        && ast.kind(b) == NodeKind::Const
        && ast.const_data(a).num.is_case_eq(&ast.const_data(b).num)
}

impl ReloopVisitor {
    // V3Reloop.cpp:56 `createVarTemp`
    fn create_var_temp(&mut self, ast: &mut Ast, fl: FileLineId, cfuncp: NodeId) -> NodeId {
        let n = self.user1.entry(cfuncp).or_insert(0);
        *n += 1; // user1Inc()
        let newvarname = format!("__Vilp{}", *n);
        // VFlagLogicPacked, 32
        let dtp = self
            .dtt
            .find_logic(ast, fl, 32, 32, carc_ast::VSigning::UNSIGNED);
        let varp = new_var(ast, fl, VVarType::STMTTEMP, &newvarname, dtp);
        ast.add_op(cfuncp, 2, varp); // addVarsp
        varp
    }

    fn new_u32(&mut self, ast: &mut Ast, fl: FileLineId, v: u32) -> NodeId {
        new_const_u32(ast, &mut self.dtt, fl, v)
    }

    // V3Reloop.cpp:63 `mergeEnd`
    fn merge_end(&mut self, ast: &mut Ast) {
        if self.mg_assignps.is_empty() {
            return;
        }
        let items = self
            .mg_index_hi
            .wrapping_sub(self.mg_index_lo)
            .wrapping_add(1);
        if i64::from(items) >= self.reloop_limit {
            self.stat_reloops += 1.0;
            self.stat_re_items += f64::from(items);

            // Transform first assign into for loop body
            let bodyp = self.mg_assignps[0];
            let sel_lp = self.mg_sel_lp.expect("merge without select");
            assert_eq!(ast.op(bodyp, 2), Some(sel_lp), "Corrupt queue/state");
            let fl = ast.fileline(bodyp);
            let mg_cfuncp = self.mg_cfuncp.expect("Assignment not under a function");
            let itp = self.create_var_temp(ast, fl, mg_cfuncp);

            if self.mg_offset > 0 {
                assert!(
                    i64::from(self.mg_index_lo) >= self.mg_offset,
                    "Reloop iteration starts at negative index"
                );
                self.mg_index_lo = (i64::from(self.mg_index_lo) - self.mg_offset) as u32;
                self.mg_index_hi = (i64::from(self.mg_index_hi) - self.mg_offset) as u32;
            }

            let it_w = new_var_ref(ast, fl, itp, VAccess::WRITE);
            let lo = self.new_u32(ast, fl, self.mg_index_lo);
            let initp = new_assign(ast, fl, it_w, lo);
            let it_r = new_var_ref(ast, fl, itp, VAccess::READ);
            let hi = self.new_u32(ast, fl, self.mg_index_hi);
            let condp = ast.new_node(NodeKind::Lte, fl);
            ast.set_op1p(condp, it_r);
            ast.set_op2p(condp, hi);
            // dtypeSetBitOrLogic(isFourstateOrNoDtype(lhsp, rhsp)): lhs is a logic var
            let logic = self.dtt.find_basic(ast, fl, VBasicDTypeKwd::LOGIC);
            ast.set_dtype(condp, Some(logic));
            let it_w2 = new_var_ref(ast, fl, itp, VAccess::WRITE);
            let one = self.new_u32(ast, fl, 1);
            let it_r2 = new_var_ref(ast, fl, itp, VAccess::READ);
            let addp = ast.new_node(NodeKind::Add, fl);
            ast.set_op1p(addp, one);
            ast.set_op2p(addp, it_r2);
            ast.dtype_from(addp, one);
            let incp = new_assign(ast, fl, it_w2, addp);
            let loopp = ast.new_node(NodeKind::Loop, fl);
            let looptestp = ast.new_node(NodeKind::LoopTest, fl);
            ast.loop_test_data_mut(looptestp).loopp = Some(loopp);
            ast.set_op1p(looptestp, condp);
            ast.add_op(loopp, 1, looptestp);
            ast.add_next(Some(initp), loopp);
            ast.replace_with(bodyp, initp);
            ast.add_op(loopp, 1, bodyp);
            ast.add_op(loopp, 1, incp);

            // Replace constant index with new loop index
            let offset = self.mg_offset;
            let mut offsetp = if offset == 0 {
                None
            } else {
                Some(self.new_u32(ast, fl, offset.unsigned_abs() as u32))
            };
            let lbitp = ast.op(sel_lp, 2).expect("sel without bit");
            let lvrefp = new_var_ref(ast, fl, itp, VAccess::READ);
            let lnew = if offset > 0 {
                let a = ast.new_node(NodeKind::Add, fl);
                ast.set_op1p(a, lvrefp);
                ast.set_op2p(a, offsetp.take().expect("offset"));
                ast.dtype_from(a, lvrefp);
                a
            } else {
                lvrefp
            };
            ast.replace_with(lbitp, lnew);
            ast.delete_tree(lbitp);
            if let Some(sel_rp) = self.mg_sel_rp {
                // else constant and no replace
                let rbitp = ast.op(sel_rp, 2).expect("sel without bit");
                let rvrefp = new_var_ref(ast, fl, itp, VAccess::READ);
                let rnew = if offset < 0 {
                    let a = ast.new_node(NodeKind::Add, fl);
                    ast.set_op1p(a, rvrefp);
                    ast.set_op2p(a, offsetp.take().expect("offset"));
                    ast.dtype_from(a, rvrefp);
                    a
                } else {
                    rvrefp
                };
                ast.replace_with(rbitp, rnew);
                ast.delete_tree(rbitp);
            }
            if let Some(unused) = offsetp {
                ast.delete_tree(unused);
            }

            // Remove remaining assigns
            let assigns = self.mg_assignps.clone();
            for assp in assigns {
                if assp != bodyp {
                    let n = ast.unlink_fr_back_nolink(assp);
                    ast.delete_tree(n);
                }
            }
        }
        // Setup for next merge
        self.mg_assignps.clear();
        self.mg_sel_lp = None;
        self.mg_sel_rp = None;
        self.mg_varref_lp = None;
        self.mg_varref_rp = None;
        self.mg_offset = 0;
        self.mg_const_rp = None;
    }
}

impl Visitor for ReloopVisitor {
    // V3Reloop.cpp:131 `visit(AstCFunc*)`
    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.cfuncp;
        self.cfuncp = Some(nodep);
        ast.iterate_children(self, nodep);
        self.merge_end(ast); // Finish last pending merge, if any
        self.cfuncp = saved;
    }

    // V3Reloop.cpp:138 `visit(AstNodeAssign*)`
    fn visit_node_assign(&mut self, ast: &mut Ast, nodep: NodeId) {
        let Some(cfuncp) = self.cfuncp else { return };

        // Left select WordSel or ArraySel
        let lhsp = ast.op(nodep, 2).expect("assign without lhs");
        if !is_node_sel(ast, lhsp) {
            // Not ever merged
            self.merge_end(ast);
            return;
        }
        let lselp = lhsp;
        // Of a constant index
        let lbit = ast.op(lselp, 2).expect("sel without bit");
        if ast.kind(lbit) != NodeKind::Const {
            self.merge_end(ast);
            return;
        }
        if ast.width(lbit) > 32 {
            // Assoc arrays can do this
            self.merge_end(ast);
            return;
        }
        let lindex = ast.const_data(lbit).num.to_uint();
        // Of variable
        let lfrom = ast.op(lselp, 1).expect("sel without from");
        if !is_node_var_ref(ast, lfrom) {
            self.merge_end(ast);
            return;
        }
        let lvarrefp = lfrom;

        // RHS is a constant or a select
        let rhsp = ast.op(nodep, 1).expect("assign without rhs");
        let rconstp = (ast.kind(rhsp) == NodeKind::Const).then_some(rhsp);
        let rselp = is_node_sel(ast, rhsp).then_some(rhsp);
        let mut rvarrefp = None;
        let mut rindex = lindex;
        if rconstp.is_some() {
            // Ok
        } else if let Some(rsel) = rselp {
            let rbit = ast.op(rsel, 2).expect("sel without bit");
            let rfrom = ast.op(rsel, 1).expect("sel without from");
            let rbitc = (ast.kind(rbit) == NodeKind::Const).then_some(rbit);
            rvarrefp = is_node_var_ref(ast, rfrom).then_some(rfrom);
            let same_var = match rvarrefp {
                Some(r) => ast.var_ref_data(lvarrefp).varp == ast.var_ref_data(r).varp,
                None => false,
            };
            if rbitc.is_none() || rvarrefp.is_none() || same_var {
                self.merge_end(ast);
                return;
            }
            rindex = ast.const_data(rbitc.expect("checked")).num.to_uint();
        } else {
            self.merge_end(ast);
            return;
        }

        if self.mg_sel_lp.is_some() {
            // Old merge
            let continues = self.mg_cfuncp == Some(cfuncp) // In same function
                && self.mg_nextp == Some(nodep) // Consecutive node
                && var_ref_is_same(ast, self.mg_varref_lp.expect("lp"), lvarrefp) // Same array on left hand side
                && match self.mg_const_rp {
                    // On the right hand side either ...
                    Some(mc) => rconstp.is_some_and(|rc| const_is_same(ast, mc, rc)), // ... same constant
                    None => {
                        rselp.is_some()
                            && var_ref_is_same(
                                ast,
                                self.mg_varref_rp.expect("rp"),
                                rvarrefp.expect("rvarref"),
                            ) // ... or same array
                    }
                }
                && (lindex == self.mg_index_lo.wrapping_sub(1)
                    || lindex == self.mg_index_hi.wrapping_add(1)) // Left index +/- 1
                && (self.mg_const_rp.is_some()
                    || i64::from(lindex) == i64::from(rindex) + self.mg_offset); // Same right index offset
            if continues {
                // Sequentially next to last assign; continue merge
                if lindex == self.mg_index_lo.wrapping_sub(1) {
                    self.mg_index_lo = lindex;
                } else if lindex == self.mg_index_hi.wrapping_add(1) {
                    self.mg_index_hi = lindex;
                }
                self.mg_assignps.push(nodep);
                self.mg_nextp = ast.next(nodep);
                return;
            }
            // This assign doesn't merge with previous assign,
            // but should start a new merge
            self.merge_end(ast);
        }

        // Merge start
        self.mg_assignps.push(nodep);
        self.mg_cfuncp = Some(cfuncp);
        self.mg_nextp = ast.next(nodep);
        self.mg_sel_lp = Some(lselp);
        self.mg_sel_rp = rselp;
        self.mg_varref_lp = Some(lvarrefp);
        self.mg_varref_rp = rvarrefp;
        self.mg_offset = i64::from(lindex) - i64::from(rindex);
        self.mg_const_rp = rconstp;
        self.mg_index_lo = lindex;
        self.mg_index_hi = lindex;
    }

    // V3Reloop.cpp:253 `visit(AstExprStmt*)`
    fn visit_expr_stmt(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }

    // Accelerate
    fn visit_var(&mut self, _ast: &mut Ast, _nodep: NodeId) {}
    fn visit_node_expr(&mut self, _ast: &mut Ast, _nodep: NodeId) {}
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }
}

/// `V3Reloop::reloopAll` (V3Reloop.cpp:261).
pub fn reloop_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let dtt = dtype_table(ast, netlist);
    let mut v = ReloopVisitor {
        user1: HashMap::new(),
        dtt,
        reloop_limit: ctx.opts.int("reloop-limit"),
        stat_reloops: 0.0,
        stat_re_items: 0.0,
        cfuncp: None,
        mg_assignps: Vec::new(),
        mg_cfuncp: None,
        mg_nextp: None,
        mg_sel_lp: None,
        mg_sel_rp: None,
        mg_varref_lp: None,
        mg_varref_rp: None,
        mg_offset: 0,
        mg_const_rp: None,
        mg_index_lo: 0,
        mg_index_hi: 0,
    };
    ast.iterate_children(&mut v, netlist);
    // ~ReloopVisitor
    ctx.diag
        .stats
        .add_sum("Optimizations, Reloops", v.stat_reloops);
    ctx.diag
        .stats
        .add_sum("Optimizations, Reloop iterations", v.stat_re_items);
}
