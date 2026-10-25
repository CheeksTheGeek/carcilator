// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3SenExprBuilder.h (Verilator 5.053 rev 1838b6ed0)
//!
//! `SenExprBuilder` constructs the expressions used to compute if an `AstSenTree` has
//! triggered. `VNRef<AstNode>`-keyed maps become small vectors compared with
//! [`astutil::same_tree`].

use carc_ast::{Ast, NodeId, NodeKind, VAccess, VEdgeType, VVarType};
use carc_passes::Ctx;
use carc_util::code::Code;
use carc_util::error::Severity;

use crate::astutil::{self as au, UniqueNames, cmethod};

/// V3SenExprBuilder.h:36 `SenExprBuilder::Results`.
#[derive(Default, Debug)]
pub struct Results {
    /// Initialization statements for previous values
    pub inits: Vec<NodeId>,
    /// Pre update assignments
    pub pre_updates: Vec<NodeId>,
    /// Post update assignments
    pub post_updates: Vec<NodeId>,
    /// Aliases of destructive post updates (for example event clearFired) that may need to
    /// run once before entering a fresh dynamic wait loop.
    pub destructive_post_updates: Vec<NodeId>,
    /// Created temporary variables
    pub vars: Vec<NodeId>,
}

/// V3SenExprBuilder.h:29 `class SenExprBuilder`.
pub struct SenExprBuilder {
    scopep: NodeId,
    results: Results,
    prev: Vec<(NodeId, NodeId)>,
    curr: Vec<(NodeId, NodeId)>,
    has_pre_update: Vec<NodeId>,
    has_post_update: Vec<NodeId>,
    prev_names: UniqueNames,
}

fn lookup(ast: &Ast, v: &[(NodeId, NodeId)], key: NodeId) -> Option<NodeId> {
    v.iter()
        .find(|(k, _)| au::same_tree(ast, Some(*k), Some(key)))
        .map(|(_, val)| *val)
}

impl SenExprBuilder {
    /// V3SenExprBuilder.h:383 constructor.
    pub fn new(scopep: NodeId) -> Self {
        SenExprBuilder {
            scopep,
            results: Results::default(),
            prev: Vec::new(),
            curr: Vec::new(),
            has_pre_update: Vec::new(),
            has_post_update: Vec::new(),
            prev_names: UniqueNames::new("__Vtrigprevexpr"),
        }
    }

    // V3SenExprBuilder.h:58
    fn is_supported_dtype(ast: &Ast, dtypep: NodeId) -> bool {
        let dtypep = au::skip_refp(ast, dtypep);
        match ast.kind(dtypep) {
            NodeKind::BasicDType | NodeKind::PackArrayDType => true,
            NodeKind::UnpackArrayDType => {
                let sub = au::sub_dtype(ast, dtypep);
                sub.is_some_and(|s| Self::is_supported_dtype(ast, s))
            }
            // All are packed at the moment
            NodeKind::StructDType | NodeKind::UnionDType => true,
            // Per IEEE, detects reference object pointer changes, not contents
            NodeKind::ClassRefDType => true,
            _ => false,
        }
    }

    // V3SenExprBuilder.h:69
    fn is_simple_expr(ast: &Ast, exprp: NodeId) -> bool {
        au::forall(ast, exprp, &mut |n| {
            let k = ast.kind(n);
            k == NodeKind::Const
                || k.is_node_var_ref()
                || k == NodeKind::Sel
                || k.is_node_sel()
                || k == NodeKind::MemberSel
                || k == NodeKind::CMethodHard
        })
    }

    // V3SenExprBuilder.h:78 Whether a reference may be null: a class reference or a virtual interface
    fn is_nullable_ref(ast: &Ast, refp: NodeId) -> bool {
        let Some(d) = ast.dtype(refp) else {
            return false;
        };
        let d = au::skip_refp(ast, d);
        ast.kind(d) == NodeKind::ClassRefDType
            || (ast.kind(d) == NodeKind::IfaceRefDType && ast.iface_ref_d_type_data(d).virtual_)
    }

    // V3SenExprBuilder.h:87
    fn has_nullable_member_access(ast: &Ast, exprp: Option<NodeId>) -> bool {
        exprp.is_some_and(|e| {
            au::exists(ast, e, &mut |n| {
                ast.kind(n) == NodeKind::MemberSel
                    && ast.op(n, 1).is_some_and(|f| Self::is_nullable_ref(ast, f))
            })
        })
    }

    // V3SenExprBuilder.h:98 Returns a pointer into the original tree - caller must clone
    fn get_base_nullable_ref(ast: &Ast, mut exprp: Option<NodeId>) -> Option<NodeId> {
        while let Some(e) = exprp {
            if ast.kind(e) == NodeKind::MemberSel {
                let fromp = ast.op(e, 1).expect("fromp");
                if Self::is_nullable_ref(ast, fromp) {
                    // Check if the base itself has a member access through a nullable reference
                    if Self::has_nullable_member_access(ast, Some(fromp)) {
                        exprp = Some(fromp);
                        continue;
                    }
                    return Some(fromp);
                }
                exprp = Some(fromp);
            } else {
                return None;
            }
        }
        None
    }

    // V3SenExprBuilder.h:120
    fn crate_temp(&mut self, ast: &mut Ast, exprp: NodeId) -> NodeId {
        // For readability, use the scoped signal name if the trigger is a simple AstVarRef
        let name = if ast.kind(exprp) == NodeKind::VarRef {
            let vscp = ast.var_ref_data(exprp).var_scopep.expect("varScopep");
            let scopep = ast.var_scope_data(vscp).scopep.expect("scopep");
            let varp = ast.var_scope_data(vscp).varp.expect("varp");
            let n = format!(
                "__{}__{}",
                au::scope_name_dotless(ast, scopep),
                ast.var_data(varp).name
            );
            self.prev_names.get(&n)
        } else {
            self.prev_names.get_node(ast, Some(exprp))
        };
        // Not shared between instances, as the users might move the variables into processes
        let flp = ast.fileline(self.scopep);
        let dt = ast.dtype(exprp).expect("dtype");
        let varp = au::new_var(ast, flp, VVarType::MODULETEMP, &name, dt);
        ast.var_data_mut(varp).is_internal = true;
        let modp = ast.scope_data(self.scopep).modp;
        ast.add_op(modp.expect("modp"), 1, varp);
        let vscp = au::new_var_scope(ast, flp, self.scopep, varp);
        au::scope_add_varsp(ast, self.scopep, vscp);
        self.results.vars.push(varp);
        vscp
    }

    // V3SenExprBuilder.h:143 Helper to wrap a statement with a null check: if (baseRef != null) stmt
    fn wrap_stmt_with_null_check(
        ast: &mut Ast,
        netlist: NodeId,
        flp: carc_util::FileLineId,
        stmtp: NodeId,
        base_refp: Option<NodeId>,
    ) -> NodeId {
        let Some(base) = base_refp else { return stmtp };
        let nullp = au::new_const_null(ast, netlist, flp);
        let cl = ast.clone_tree(base, false);
        let checkp = au::new_binary(ast, netlist, NodeKind::Neq, flp, cl, nullp);
        au::new_if(ast, flp, checkp, Some(stmtp), None)
    }

    // V3SenExprBuilder.h:156 (baseRef != null) ? expr : 0
    fn wrap_expr_with_null_check(
        ast: &mut Ast,
        netlist: NodeId,
        flp: carc_util::FileLineId,
        exprp: NodeId,
        base_refp: Option<NodeId>,
    ) -> NodeId {
        let Some(base) = base_refp else { return exprp };
        let nullp = au::new_const_null(ast, netlist, flp);
        let cl = ast.clone_tree(base, false);
        let checkp = au::new_binary(ast, netlist, NodeKind::Neq, flp, cl, nullp);
        let falsep = au::new_const_bit_false(ast, netlist, flp);
        let condp = au::new_cond(ast, flp, checkp, exprp, falsep);
        au::dtype_set_basic(ast, netlist, condp, carc_ast::VBasicDTypeKwd::BIT);
        condp
    }

    // V3SenExprBuilder.h:171
    fn get_curr(&mut self, ast: &mut Ast, netlist: NodeId, exprp: NodeId) -> NodeId {
        // For simple expressions like varrefs or selects, just use them directly
        if Self::is_simple_expr(ast, exprp) {
            return ast.clone_tree(exprp, false);
        }

        // Create the 'current value' variable
        let flp = ast.fileline(exprp);
        let currp = match lookup(ast, &self.curr, exprp) {
            Some(c) => c,
            None => {
                let c = self.crate_temp(ast, exprp);
                self.curr.push((exprp, c));
                c
            }
        };

        // Check if we need null guards for a member access through a nullable reference
        let base_refp = if Self::has_nullable_member_access(ast, Some(exprp)) {
            Self::get_base_nullable_ref(ast, Some(exprp))
        } else {
            None
        };

        // Add pre update if it does not exist yet in this round
        if !self.has_pre_update.contains(&currp) {
            self.has_pre_update.push(currp);
            let w = au::new_var_ref(ast, flp, currp, VAccess::WRITE);
            let c = ast.clone_tree(exprp, false);
            let asn = au::new_assign(ast, flp, w, c);
            let s = Self::wrap_stmt_with_null_check(ast, netlist, flp, asn, base_refp);
            self.results.pre_updates.push(s);
        }
        au::new_var_ref(ast, flp, currp, VAccess::READ)
    }

    // V3SenExprBuilder.h:196
    fn get_prev(&mut self, ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx, exprp: NodeId) -> NodeId {
        let flp = ast.fileline(exprp);

        // Check if we need null guards for a member access through a nullable reference
        let base_refp = if Self::has_nullable_member_access(ast, Some(exprp)) {
            Self::get_base_nullable_ref(ast, Some(exprp))
        } else {
            None
        };

        let mut scope_exprp = exprp;
        if ast.kind(exprp) == NodeKind::VarRef {
            scope_exprp = ast.var_ref_data(exprp).var_scopep.expect("varScopep");
        }
        // Create the 'previous value' variable
        let prevp = match lookup(ast, &self.prev, scope_exprp) {
            Some(p) => p,
            None => {
                let prevp = self.crate_temp(ast, exprp);
                self.prev.push((scope_exprp, prevp));
                // Add the initializer init (guarded if through a nullable reference)
                let w = au::new_var_ref(ast, flp, prevp, VAccess::WRITE);
                let c = ast.clone_tree(exprp, false);
                let initp = au::new_assign(ast, flp, w, c);
                let s = Self::wrap_stmt_with_null_check(ast, netlist, flp, initp, base_refp);
                self.results.inits.push(s);
                prevp
            }
        };

        // Add post update if it does not exist yet
        if !self
            .has_post_update
            .iter()
            .any(|k| au::same_tree(ast, Some(*k), Some(exprp)))
        {
            self.has_post_update.push(exprp);
            let expr_dtp = au::skip_refp(ast, ast.dtype(exprp).expect("dtype"));
            if !Self::is_supported_dtype(ast, expr_dtp) {
                let msg = format!(
                    "Unsupported: Cannot detect changes on expression of complex type {}\n{}... May be caused by combinational cycles reported with UNOPTFLAT",
                    au::pretty_dtype_name_q(ast, expr_dtp),
                    "        : "
                );
                ctx.diag
                    .emit(Severity::Error, Some(Code::E_UNSUPPORTED), flp, &msg);
                return prevp;
            }
            if ast.kind(expr_dtp) == NodeKind::UnpackArrayDType {
                let wr = au::new_var_ref(ast, flp, prevp, VAccess::WRITE);
                let rd = self.get_curr(ast, netlist, exprp);
                let cmhp = au::new_cmethod_hard(ast, flp, wr, cmethod::UNPACKED_ASSIGN, Some(rd));
                au::dtype_set_void(ast, netlist, cmhp);
                let st = au::make_stmt(ast, cmhp);
                let s = Self::wrap_stmt_with_null_check(ast, netlist, flp, st, base_refp);
                self.results.post_updates.push(s);
            } else {
                let wr = au::new_var_ref(ast, flp, prevp, VAccess::WRITE);
                let rd = self.get_curr(ast, netlist, exprp);
                let asn = au::new_assign(ast, flp, wr, rd);
                let s = Self::wrap_stmt_with_null_check(ast, netlist, flp, asn, base_refp);
                self.results.post_updates.push(s);
            }
        }

        prevp
    }

    // V3SenExprBuilder.h:244
    fn create_term(
        &mut self,
        ast: &mut Ast,
        netlist: NodeId,
        ctx: &mut Ctx,
        sen_itemp: NodeId,
    ) -> (Option<NodeId>, bool) {
        let flp = ast.fileline(sen_itemp);
        let senp = ast.op(sen_itemp, 1).expect("sensp");

        // Check if the sensitivity expression involves accessing through a class reference
        // that may be null. If so, we need to guard against null pointer dereference.
        let base_refp = if Self::has_nullable_member_access(ast, Some(senp)) {
            Self::get_base_nullable_ref(ast, Some(senp))
        } else {
            None
        };

        macro_rules! currp {
            () => {
                self.get_curr(ast, netlist, senp)
            };
        }
        macro_rules! prevp {
            () => {{
                let p = self.get_prev(ast, netlist, ctx, senp);
                au::new_var_ref(ast, flp, p, VAccess::READ)
            }};
        }
        macro_rules! lsb {
            ($opp:expr) => {{
                let o = $opp;
                au::new_sel(ast, netlist, flp, o, 0, 1)
            }};
        }
        macro_rules! wrap {
            ($e:expr) => {{
                let e = $e;
                Self::wrap_expr_with_null_check(ast, netlist, flp, e, base_refp)
            }};
        }

        // All event signals should be 1-bit at this point
        match ast.sen_item_data(sen_itemp).edge_type {
            VEdgeType::CHANGED | VEdgeType::HYBRID => {
                let senp_dt = au::skip_refp(ast, ast.dtype(senp).expect("dtype"));
                if ast.kind(senp_dt) == NodeKind::UnpackArrayDType {
                    // operand order reversed to avoid calling neq() method on non-VlUnpacked
                    // type, see issue #5125
                    let pv = prevp!();
                    let cv = currp!();
                    let resultp =
                        au::new_cmethod_hard(ast, flp, pv, cmethod::UNPACKED_NEQ, Some(cv));
                    au::dtype_set_basic(ast, netlist, resultp, carc_ast::VBasicDTypeKwd::BIT);
                    return (Some(wrap!(resultp)), true);
                }
                let cv = currp!();
                let pv = prevp!();
                let neq = au::new_binary(ast, netlist, NodeKind::Neq, flp, cv, pv);
                (Some(wrap!(neq)), true)
            }
            VEdgeType::BOTHEDGE => {
                let cv = currp!();
                let pv = prevp!();
                let x = au::new_binary(ast, netlist, NodeKind::Xor, flp, cv, pv);
                let s = lsb!(x);
                (Some(wrap!(s)), false)
            }
            VEdgeType::POSEDGE => {
                let cv = currp!();
                let pv = prevp!();
                let n = au::new_not(ast, flp, pv);
                let a = au::new_binary(ast, netlist, NodeKind::And, flp, cv, n);
                let s = lsb!(a);
                (Some(wrap!(s)), false)
            }
            VEdgeType::NEGEDGE => {
                let cv = currp!();
                let n = au::new_not(ast, flp, cv);
                let pv = prevp!();
                let a = au::new_binary(ast, netlist, NodeKind::And, flp, n, pv);
                let s = lsb!(a);
                (Some(wrap!(s)), false)
            }
            VEdgeType::EVENT => {
                // Clear 'fired' state when done (guarded if through a nullable reference)
                // The event is modified, so the select (e.g. assoc array) must be an lvalue
                let clear_fromp = currp!();
                if let Some(r) = au::get_vaccess_target_recurse(ast, clear_fromp) {
                    if ast.kind(r).is_node_var_ref() {
                        match ast.kind(r) {
                            NodeKind::VarRef => ast.var_ref_data_mut(r).access = VAccess::WRITE,
                            _ => ast.var_x_ref_data_mut(r).access = VAccess::WRITE,
                        }
                    }
                }
                // Dynamic array and queue selects were already made as read-only 'at'
                let mut selp = clear_fromp;
                loop {
                    if ast.kind(selp) == NodeKind::CMethodHard {
                        let m = ast.c_method_hard_data(selp).method;
                        if m == cmethod::ARRAY_AT {
                            ast.c_method_hard_data_mut(selp).method = cmethod::ARRAY_AT_WRITE;
                        } else if m == cmethod::ARRAY_AT_BACK {
                            ast.c_method_hard_data_mut(selp).method =
                                cmethod::DYN_AT_WRITE_APPEND_BACK;
                        }
                        selp = ast.op(selp, 1).expect("fromp");
                    } else if ast.kind(selp).is_node_sel() {
                        selp = ast.op(selp, 1).expect("fromp");
                    } else {
                        break;
                    }
                }
                let clearp =
                    au::new_cmethod_hard(ast, flp, clear_fromp, cmethod::EVENT_CLEAR_FIRED, None);
                au::dtype_set_void(ast, netlist, clearp);
                let cst = au::make_stmt(ast, clearp);
                let clear_stmtp =
                    Self::wrap_stmt_with_null_check(ast, netlist, flp, cst, base_refp);
                self.results.post_updates.push(clear_stmtp);
                self.results.destructive_post_updates.push(clear_stmtp);

                // Get 'fired' state
                let cv = currp!();
                let callp = au::new_cmethod_hard(ast, flp, cv, cmethod::EVENT_IS_FIRED, None);
                au::dtype_set_basic(ast, netlist, callp, carc_ast::VBasicDTypeKwd::BIT);
                let firedp = wrap!(callp);
                if ast.kind(senp) == NodeKind::VarRef {
                    // The private NBA event must run so pending assignments finish settling.
                    if ast.var_ref_data(senp).var_scopep == ast.netlist_data(netlist).nba_eventp {
                        return (Some(firedp), false);
                    }
                }
                // Do not trigger user named-event processes after $finish.
                let not_finishp = au::new_cexpr(
                    ast,
                    netlist,
                    flp,
                    "VL_LIKELY(!vlSymsp->_vm_contextp__->gotFinish() && !vlSymsp->_vm_contextp__->finishPending())",
                    1,
                );
                let la = au::new_binary(ast, netlist, NodeKind::LogAnd, flp, not_finishp, firedp);
                (Some(la), false)
            }
            VEdgeType::TRUE => (Some(currp!()), false),
            VEdgeType::INITIAL_NBA => (Some(au::new_const_bit_false(ast, netlist, flp)), true),
            e => panic!("Unknown edge type {e:?}"),
        }
    }

    /// V3SenExprBuilder.h:337 `build(const AstSenItem*)`: the expression computing the
    /// trigger, and whether this trigger should fire on the first evaluation.
    pub fn build_item(
        &mut self,
        ast: &mut Ast,
        netlist: NodeId,
        ctx: &mut Ctx,
        sen_itemp: NodeId,
    ) -> (Option<NodeId>, bool) {
        let mut term = self.create_term(ast, netlist, ctx, sen_itemp);
        if let Some(condp) = ast.op(sen_itemp, 2) {
            let fl = ast.fileline(sen_itemp);
            let c = ast.clone_tree(condp, false);
            let first = term.0.expect("term");
            term.0 = Some(au::new_binary(ast, netlist, NodeKind::And, fl, c, first));
        }
        term
    }

    /// V3SenExprBuilder.h:346 `build(const AstSenTree*)`.
    pub fn build_tree(
        &mut self,
        ast: &mut Ast,
        netlist: NodeId,
        ctx: &mut Ctx,
        sen_treep: NodeId,
    ) -> (Option<NodeId>, bool) {
        let flp = ast.fileline(sen_treep);
        let mut resultp: Option<NodeId> = None;
        let mut fired_at_initialization = false;
        let mut cur = ast.op(sen_treep, 1);
        while let Some(item) = cur {
            let pair = self.build_item(ast, netlist, ctx, item);
            if let Some(termp) = pair.0 {
                resultp = Some(match resultp {
                    Some(r) => au::new_binary(ast, netlist, NodeKind::Or, flp, r, termp),
                    None => termp,
                });
                fired_at_initialization |= pair.1;
            }
            cur = ast.next(item);
        }
        (resultp, fired_at_initialization)
    }

    /// V3SenExprBuilder.h:362 `getResultsAndClearUpdates`.
    pub fn get_results_and_clear_updates(&mut self) -> Results {
        self.has_pre_update.clear();
        self.has_post_update.clear();
        std::mem::take(&mut self.results)
    }

    /// V3SenExprBuilder.h:370 `getAndClearResults`.
    pub fn get_and_clear_results(&mut self) -> Results {
        self.curr.clear();
        self.prev.clear();
        self.has_pre_update.clear();
        self.has_post_update.clear();
        std::mem::take(&mut self.results)
    }
}
