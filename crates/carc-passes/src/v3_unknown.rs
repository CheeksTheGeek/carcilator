//! Port of V3Unknown.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Remove X/Z from the design (two-state conversion) and add bounds guards to selects.
//! Ported: `UnknownVisitor` and `V3Unknown::unknownAll` (V3Unknown.cpp:43-565).
//!
//! `V3Const::constifyEdit` is the placeholder identity until lane p4 lands, so the guard
//! conditions built for selects are not folded.

use carc_ast::V3Number as Number;
use carc_ast::{
    Ast, DTypeTable, NodeId, NodeKind, UserGuard, VAccess, VBranchPred, VLifetime, VSigning,
    VVarType, Visitor,
};
use carc_util::{Code, Severity};

use crate::Ctx;
use crate::astutil::{
    UniqueNames, base_fromp, exists, is_pure, is_timing_control, new_assign, new_var, new_var_ref,
    prepend_child, set_child,
};
use crate::v3_const::constify_edit;

fn lhsp(ast: &Ast, id: NodeId) -> NodeId {
    ast.op(id, 1).expect("lhsp")
}
fn rhsp(ast: &Ast, id: NodeId) -> NodeId {
    ast.op(id, 2).expect("rhsp")
}

struct UnknownVisitor<'a> {
    ctx: &'a mut Ctx,
    dt: DTypeTable,
    /// `AstSel::user1` / `AstArraySel::user1`: already processed.
    user1: UserGuard<1, bool>,
    /// `AstNode::user2p`: inserted If for conditional.
    user2: UserGuard<2, Option<NodeId>>,
    stat_unk_vars: f64,
    stat_elses: f64,
    lvbound_names: UniqueNames,
    xrand_names: UniqueNames,
    modp: Option<NodeId>,
    ftaskp: Option<NodeId>,
    const_x_cvt: bool,
    allow_x_unique: bool,
}

const XRAND_PREFIX: &str = "__Vxrand";

impl UnknownVisitor<'_> {
    /// `new AstBiop{fl, l, r}` without dtype.
    fn new_biop(
        ast: &mut Ast,
        kind: NodeKind,
        fl: carc_util::FileLineId,
        l: NodeId,
        r: NodeId,
    ) -> NodeId {
        let id = ast.new_node(kind, fl);
        ast.set_op(id, 1, l);
        ast.set_op(id, 2, r);
        id
    }

    /// `dtypeSetBitOrLogic(isFourstate)`.
    fn dtype_set_bit_or_logic(&mut self, ast: &mut Ast, id: NodeId, four: bool) {
        let fl = ast.fileline(id);
        let d = if four {
            self.dt.find_logic_default(ast, fl)
        } else {
            self.dt.find_bit_default(ast, fl)
        };
        ast.set_dtype(id, Some(d));
    }

    /// `new AstEq/AstNeq/AstGte/AstLogAnd{fl, l, r}`: `dtypeSetBitOrLogic(isFourstateOrNoDtype)`.
    fn new_bit_biop(
        &mut self,
        ast: &mut Ast,
        kind: NodeKind,
        fl: carc_util::FileLineId,
        l: NodeId,
        r: NodeId,
    ) -> NodeId {
        let four = ast.is_fourstate_or_no_dtype2(l, r);
        let id = Self::new_biop(ast, kind, fl, l, r);
        self.dtype_set_bit_or_logic(ast, id, four);
        id
    }

    /// `new AstAnd/AstOr{fl, l, r}`: `dtypeFrom(lhsp)`.
    fn new_same_biop(
        ast: &mut Ast,
        kind: NodeKind,
        fl: carc_util::FileLineId,
        l: NodeId,
        r: NodeId,
    ) -> NodeId {
        let id = Self::new_biop(ast, kind, fl, l, r);
        ast.dtype_from(id, l);
        id
    }

    /// `new AstCond{fl, c, t, e}`: `dtypeFrom(thenp)`.
    fn new_cond(
        ast: &mut Ast,
        fl: carc_util::FileLineId,
        c: NodeId,
        t: NodeId,
        e: NodeId,
    ) -> NodeId {
        let id = ast.new_node(NodeKind::Cond, fl);
        ast.set_op(id, 1, c);
        ast.set_op(id, 2, t);
        ast.set_op(id, 3, e);
        ast.dtype_from(id, t);
        id
    }

    fn new_const(&mut self, ast: &mut Ast, fl: carc_util::FileLineId, num: Number) -> NodeId {
        ast.new_const_num(&mut self.dt, fl, num)
    }

    fn new_const_widthed(
        &mut self,
        ast: &mut Ast,
        fl: carc_util::FileLineId,
        w: i32,
        v: u32,
    ) -> NodeId {
        ast.new_const_widthed(&mut self.dt, fl, w, v)
    }

    /// `AstConst` payload number.
    fn num(ast: &Ast, id: NodeId) -> Option<&Number> {
        (ast.kind(id) == NodeKind::Const).then(|| &ast.const_data(id).num)
    }

    // V3Unknown.cpp:63
    fn add_var(&mut self, ast: &mut Ast, varp: NodeId) {
        if let Some(ftaskp) = self.ftaskp {
            let d = ast.var_data_mut(varp);
            d.func_local = true;
            d.lifetime = VLifetime::AUTOMATIC_EXPLICIT;
            prepend_child(ast, ftaskp, "stmtsp", varp);
        } else {
            prepend_child(ast, self.modp.expect("module"), "stmtsp", varp);
        }
    }

    // V3Unknown.cpp:73
    fn replace_bound_lvalue(&mut self, ast: &mut Ast, nodep: NodeId, condp: NodeId) {
        // Spec says a out-of-range LHS SEL results in a NOP. We wrap the expression into IF
        let mut prep = nodep;
        // Scan back to put the condlvalue above all selects (IE top of the lvalue)
        while let Some(b) = ast.back(prep) {
            let k = ast.kind(b);
            if k.is_node_sel()
                || matches!(k, NodeKind::Sel | NodeKind::MemberSel | NodeKind::StructSel)
            {
                prep = b;
            } else {
                break;
            }
        }
        if let Some(b) = ast.back(prep)
            && matches!(ast.kind(b), NodeKind::AssignForce | NodeKind::Release)
        {
            {
                // The conversion done in this function breaks force and release statements
                let fl = ast.fileline(nodep);
                self.ctx.diag.emit(
                    Severity::Warning,
                    Some(Code::E_UNSUPPORTED),
                    fl,
                    "Unsupported: Force / release statement with complex select expression",
                );
                ast.delete_tree(condp);
                return;
            }
        }
        let fl = ast.fileline(nodep);

        // Already exists; rather than IF(a,... IF(b... optimize to IF(a&&b,
        if let Some(ifp) = self.user2.get(prep) {
            let oldcond = lhs_if_cond(ast, ifp);
            let (earliercondp, replace) = ast.unlink_fr_back(oldcond);
            let cfl = ast.fileline(condp);
            let newp = self.new_bit_biop(ast, NodeKind::LogAnd, cfl, condp, earliercondp);
            replace.relink(ast, newp);
        } else {
            let mut stmtp = ast.back(prep).expect("backp");
            while !ast.kind(stmtp).is_node_stmt() {
                stmtp = ast.back(stmtp).expect("backp");
            }
            let (orig_stmtp, replace_handle) = ast.unlink_fr_back(stmtp);
            let mut else_stmtp = None;
            let has_side_effects = exists(ast, orig_stmtp, &mut |a, n| {
                !is_pure(a, n) || is_timing_control(a, n)
            });
            if has_side_effects {
                // Copy original statement and replace `prep` with reference to tmp var to make
                // sure that side effect will take place
                self.stat_elses += 1.0;
                else_stmtp = Some(ast.clone_tree(orig_stmtp, false));
                let name = self.lvbound_names.get_node(ast, Some(prep));
                let dtp = ast.dtype(prep);
                let varp = new_var(ast, fl, VVarType::MODULETEMP, &name, dtp);
                self.add_var(ast, varp);
                let prep_copyp = ast.clonep(prep).expect("clonep");
                let vr = new_var_ref(ast, fl, varp, VAccess::WRITE);
                ast.replace_with(prep_copyp, vr);
                ast.push_deletep(prep_copyp);
            }
            let newp = ast.new_node(NodeKind::If, fl);
            ast.set_op(newp, 1, condp);
            ast.set_op(newp, 2, orig_stmtp);
            if let Some(e) = else_stmtp {
                ast.set_op(newp, 3, e);
            }
            replace_handle.relink(ast, newp);
            let d = ast.if_data_mut(newp);
            d.branch_pred = VBranchPred::LIKELY;
            d.is_bounds_check = true;
            self.user2.set(prep, Some(newp)); // Save so we may LogAnd it next time
        }
    }

    // V3Unknown.cpp:125
    fn create_add_temp(&mut self, ast: &mut Ast, nodep: NodeId) -> NodeId {
        let name = self.xrand_names.get_node(ast, Some(nodep));
        let fl = ast.fileline(nodep);
        let dtp = ast.dtype(nodep);
        let varp = new_var(ast, fl, VVarType::XTEMP, &name, dtp);
        self.add_var(ast, varp);
        varp
    }

    // V3Unknown.cpp:133
    /// Returns true if it is known at compile time that `msb_constp` is greater than or equal
    /// `exprp`.
    fn is_staticly_gte(ast: &Ast, msb_constp: NodeId, exprp: NodeId) -> bool {
        let msb = &ast.const_data(msb_constp).num;
        let ew = ast.width(exprp);
        if ast.width(msb_constp) >= ew && ew < 32 && msb.to_sint() >= (1i32 << ew) - 1 {
            return true;
        }
        if let Some(num) = Self::num(ast, exprp) {
            let mut r = Number::new(1);
            r.op_gte(msb, num);
            if r.is_neq_zero() {
                return true;
            }
        }
        false
    }

    // V3Unknown.cpp:146
    fn new_expr_stmt_or_clone(&mut self, ast: &mut Ast, exprp: &mut NodeId) -> NodeId {
        if !is_pure(ast, *exprp) {
            let varp = self.create_add_temp(ast, *exprp);
            let fl = ast.fileline(*exprp);
            let w = new_var_ref(ast, fl, varp, VAccess::WRITE);
            let assign = new_assign(ast, fl, w, *exprp);
            let r = new_var_ref(ast, fl, varp, VAccess::READ);
            let es = ast.new_node(NodeKind::ExprStmt, fl);
            ast.add_op(es, 1, assign);
            ast.set_op(es, 2, r);
            ast.dtype_from(es, r);
            *exprp = es;
            return new_var_ref(ast, fl, varp, VAccess::READ);
        }
        ast.clone_tree(*exprp, false)
    }

    // V3Unknown.cpp:176
    fn visit_eq_neq_case(&mut self, ast: &mut Ast, nodep: NodeId) {
        constify_edit(ast, lhsp(ast, nodep), self.ctx); // lhsp may change
        constify_edit(ast, rhsp(ast, nodep), self.ctx); // rhsp may change
        let (l0, r0) = (lhsp(ast, nodep), rhsp(ast, nodep));
        if ast.kind(l0) == NodeKind::Const && ast.kind(r0) == NodeKind::Const {
            // Both sides are constant, node can be constant
            constify_edit(ast, nodep, self.ctx);
            return;
        }
        let l = ast.unlink_fr_back_nolink(l0);
        let r = ast.unlink_fr_back_nolink(r0);
        let fl = ast.fileline(nodep);
        let four = |ast: &Ast, n: NodeId| Self::num(ast, n).is_some_and(|x| x.is_four_state());
        // If we got ==1'bx it can never be true (but 1'bx==1'bx can be!)
        let newp = if four(ast, l) || four(ast, r) {
            let v = u32::from(ast.kind(nodep) != NodeKind::EqCase);
            let n = self.new_const_widthed(ast, fl, 1, v);
            ast.delete_tree(l);
            ast.delete_tree(r);
            n
        } else if ast.kind(nodep) == NodeKind::EqCase {
            self.new_bit_biop(ast, NodeKind::Eq, fl, l, r)
        } else {
            self.new_bit_biop(ast, NodeKind::Neq, fl, l, r)
        };
        ast.replace_with(nodep, newp);
        ast.delete_tree(nodep);
        // Iterate tree now that we may have gotten rid of Xs
        ast.iterate_children(self, newp);
    }

    // V3Unknown.cpp:213
    fn visit_eq_neq_wild(&mut self, ast: &mut Ast, nodep: NodeId) {
        constify_edit(ast, lhsp(ast, nodep), self.ctx);
        constify_edit(ast, rhsp(ast, nodep), self.ctx);
        let (l0, r0) = (lhsp(ast, nodep), rhsp(ast, nodep));
        if ast.kind(l0) == NodeKind::Const && ast.kind(r0) == NodeKind::Const {
            constify_edit(ast, nodep, self.ctx);
            return;
        }
        let l = ast.unlink_fr_back_nolink(l0);
        let r = ast.unlink_fr_back_nolink(r0);
        let fl = ast.fileline(nodep);
        let is_eq = ast.kind(nodep) == NodeKind::EqWild;
        let newp = if ast.kind(r) != NodeKind::Const {
            if ast.is_fourstate(r) {
                self.ctx.diag.emit(
                    Severity::Warning,
                    Some(Code::E_UNSUPPORTED),
                    fl,
                    "Unsupported: RHS of ==? or !=? is fourstate but not a constant",
                );
            }
            self.new_bit_biop(ast, NodeKind::Eq, fl, l, r)
        } else {
            // X or Z's become mask, ala case statements.
            let w = ast.width(r);
            let rnum = ast.const_data(r).num.clone();
            let mut nummask = Number::new(w);
            nummask.op_bits_non_xz(&rnum);
            let mut numval = Number::new(w);
            numval.op_bits_one(&rnum);
            let maskp = self.new_const(ast, fl, nummask);
            let and1p = Self::new_same_biop(ast, NodeKind::And, fl, l, maskp);
            let and2p = self.new_const(ast, fl, numval);
            let newp = self.new_bit_biop(
                ast,
                if is_eq { NodeKind::Eq } else { NodeKind::Neq },
                fl,
                and1p,
                and2p,
            );
            ast.delete_tree(r);
            newp
        };
        ast.replace_with(nodep, newp);
        ast.delete_tree(nodep);
        // Iterate tree now that we may have gotten rid of the compare
        ast.iterate_children(self, newp);
    }
}

fn lhs_if_cond(ast: &Ast, ifp: NodeId) -> NodeId {
    ast.op(ifp, 1).expect("condp")
}

impl Visitor for UnknownVisitor<'_> {
    // V3Unknown.cpp:156
    fn visit_node_module(&mut self, ast: &mut Ast, id: NodeId) {
        let (modp, cvt, allow) = (self.modp, self.const_x_cvt, self.allow_x_unique);
        let mut xrand = UniqueNames::new(XRAND_PREFIX);
        self.modp = Some(id);
        self.const_x_cvt = true;
        // Class X randomization causes Vxrand in strange places, so disable
        if ast.kind(id) == NodeKind::Class {
            self.allow_x_unique = false;
        }
        self.lvbound_names.reset();
        std::mem::swap(&mut xrand, &mut self.xrand_names);
        ast.iterate_children(self, id);
        std::mem::swap(&mut xrand, &mut self.xrand_names);
        self.modp = modp;
        self.const_x_cvt = cvt;
        self.allow_x_unique = allow;
    }

    // V3Unknown.cpp:171
    fn visit_node_f_task(&mut self, ast: &mut Ast, id: NodeId) {
        let saved = self.ftaskp;
        self.ftaskp = Some(id);
        ast.iterate_children(self, id);
        self.ftaskp = saved;
    }

    // V3Unknown.cpp:176
    fn visit_case_item(&mut self, ast: &mut Ast, id: NodeId) {
        let saved = self.const_x_cvt;
        self.const_x_cvt = false; // Avoid losing the X's in casex
        if let Some(c) = ast.op(id, 1) {
            ast.iterate_and_next(self, c);
        }
        self.const_x_cvt = true;
        if let Some(s) = ast.op(id, 2) {
            ast.iterate_and_next(self, s);
        }
        self.const_x_cvt = saved;
    }

    // V3Unknown.cpp:183
    fn visit_node_d_type(&mut self, ast: &mut Ast, id: NodeId) {
        let saved = self.const_x_cvt;
        self.const_x_cvt = false; // Avoid losing the X's in casex
        ast.iterate_children(self, id);
        self.const_x_cvt = saved;
    }

    // V3Unknown.cpp:189
    fn visit_var(&mut self, ast: &mut Ast, id: NodeId) {
        let saved = self.allow_x_unique;
        if ast.var_data(id).is_param() {
            self.allow_x_unique = false;
        }
        ast.iterate_children(self, id);
        self.allow_x_unique = saved;
    }

    fn visit_eq_case(&mut self, ast: &mut Ast, id: NodeId) {
        self.visit_eq_neq_case(ast, id);
    }
    fn visit_neq_case(&mut self, ast: &mut Ast, id: NodeId) {
        self.visit_eq_neq_case(ast, id);
    }
    fn visit_eq_wild(&mut self, ast: &mut Ast, id: NodeId) {
        self.visit_eq_neq_wild(ast, id);
    }
    fn visit_neq_wild(&mut self, ast: &mut Ast, id: NodeId) {
        self.visit_eq_neq_wild(ast, id);
    }

    // V3Unknown.cpp:271
    fn visit_is_unknown(&mut self, ast: &mut Ast, id: NodeId) {
        ast.iterate_children(self, id);
        // Ahh, we're two state, so this is easy
        let fl = ast.fileline(id);
        let newp = ast.new_const_bit(&mut self.dt, fl, false);
        ast.replace_with(id, newp);
        ast.delete_tree(id);
    }

    // V3Unknown.cpp:279
    fn visit_count_bits(&mut self, ast: &mut Ast, id: NodeId) {
        // Ahh, we're two state, so this is easy
        let any_x = |ast: &Ast, n: usize| {
            let c = ast.op(id, n).expect("operand");
            Self::num(ast, c).is_some_and(|x| x.is_any_x())
        };
        let dropop = [any_x(ast, 2), any_x(ast, 3), any_x(ast, 4)];
        let non_xp = if !dropop[0] {
            ast.op(id, 2)
        } else if !dropop[1] {
            ast.op(id, 3)
        } else if !dropop[2] {
            ast.op(id, 4)
        } else {
            // Was all X-s
            let fl = ast.fileline(id);
            let newp = ast.new_const_bit(&mut self.dt, fl, false);
            ast.replace_with(id, newp);
            ast.delete_tree(id);
            return;
        }
        .expect("non-X operand");
        for (i, &drop) in dropop.iter().enumerate() {
            if drop {
                let n = i + 2;
                let old = ast.op(id, n).expect("operand");
                let o = ast.unlink_fr_back_nolink(old);
                ast.delete_tree(o);
                let c = ast.clone_tree(non_xp, true);
                ast.set_op(id, n, c);
            }
        }
        ast.iterate_children(self, id);
    }

    // V3Unknown.cpp:329
    fn visit_const(&mut self, ast: &mut Ast, id: NodeId) {
        if !(self.const_x_cvt && ast.const_data(id).num.is_four_state()) {
            return;
        }
        // CONST(num) -> VARREF(newvarp)
        //          -> VAR(newvarp)
        //          -> INITIAL(VARREF(newvarp, OR(num_No_Xs,AND(random,num_1s_Where_X))
        let fl = ast.fileline(id);
        let w = ast.width(id);
        let num = ast.const_data(id).num.clone();
        let mut numb1 = Number::new(w);
        numb1.op_bits_one(&num);
        let mut numbx = Number::new(w);
        numbx.op_bits_xz(&num);
        let x_assign = self.ctx.opts.x_assign.clone();
        if !self.allow_x_unique || x_assign != "unique" {
            // All X bits just become 0; fastest simulation, but not nice
            let mut numnew = Number::new(numb1.width());
            if x_assign == "1" {
                numnew.op_or(&numb1, &numbx);
            } else {
                numnew.op_assign(&numb1);
            }
            let newp = self.new_const(ast, fl, numnew);
            ast.replace_with(id, newp);
            ast.delete_tree(id);
        } else {
            // Make a Vxrand variable. We use the special XTEMP type so it doesn't break pure
            // functions
            let modp = self.modp.expect("X number not under module");
            let name = self.xrand_names.get_node(ast, None);
            let dtp = self.dt.find_logic(ast, fl, w, w, VSigning::UNSIGNED);
            let newvarp = new_var(ast, fl, VVarType::XTEMP, &name, Some(dtp));
            ast.var_data_mut(newvarp).lifetime = VLifetime::STATIC_EXPLICIT;
            self.stat_unk_vars += 1.0;
            let (nodep, replace_handle) = ast.unlink_fr_back(id);
            let newref1p = new_var_ref(ast, fl, newvarp, VAccess::READ);
            replace_handle.relink(ast, newref1p); // Replace const with varref
            let wr = new_var_ref(ast, fl, newvarp, VAccess::WRITE);
            let c1 = self.new_const(ast, fl, numb1);
            let cx = self.new_const(ast, fl, numbx);
            let rd = new_var_ref(ast, fl, newvarp, VAccess::READ);
            let andp = Self::new_same_biop(ast, NodeKind::And, fl, cx, rd);
            let orp = Self::new_same_biop(ast, NodeKind::Or, fl, c1, andp);
            let assign = new_assign(ast, fl, wr, orp);
            let newinitp = ast.new_node(NodeKind::Initial, fl);
            set_child(ast, newinitp, "stmtsp", assign);
            // Add inits in front of other statement.
            // Must not unlink the statements, as one of them is being iterated
            let new_stmtsp = ast.add_next(Some(newvarp), newinitp);
            prepend_child(ast, modp, "stmtsp", new_stmtsp);
            ast.delete_tree(nodep);
        }
    }

    // V3Unknown.cpp:403
    fn visit_sel(&mut self, ast: &mut Ast, id: NodeId) {
        ast.iterate_children(self, id);
        if self.user1.get(id) {
            return;
        }
        self.user1.set(id, true);
        // Guard against reading/writing past end of bit vector array
        let basefromp = base_fromp(ast, id, true);
        let mut lvalue = false;
        if ast.kind(basefromp).is_node_var_ref() {
            lvalue = ast.var_ref_data(basefromp).access.is_write_or_rw();
        }
        // Find range of dtype we are selecting from
        // Similar code in V3Const::warnSelect
        let fromp = ast.op(id, 1).expect("fromp");
        let maxmsb = (ast.width(fromp) - 1) as u32;
        let fl = ast.fileline(id);
        // If (maxmsb >= selected), we're in bound
        let lsb0 = ast.op(id, 2).expect("lsbp");
        let lw = ast.width(lsb0);
        let max_msb_constp = self.new_const_widthed(ast, fl, lw, maxmsb);
        let lsb_un = ast.unlink_fr_back_nolink(lsb0);
        let mut lsbp = constify_edit(ast, lsb_un, self.ctx);
        if Self::is_staticly_gte(ast, max_msb_constp, lsbp) {
            // We don't need to add a conditional; we know the existing expression is ok
            ast.delete_tree(max_msb_constp);
            ast.set_op(id, 2, lsbp);
            return;
        }
        let link = self.new_expr_stmt_or_clone(ast, &mut lsbp);
        ast.set_op(id, 2, link);
        let gte = self.new_bit_biop(ast, NodeKind::Gte, fl, max_msb_constp, lsbp);
        let condp = constify_edit(ast, gte, self.ctx);
        if !lvalue {
            // SEL(...) -> COND(LTE(bit<=maxmsb), ARRAYSEL(...), {width{1'bx}})
            let (nodep, replace_handle) = ast.unlink_fr_back(id);
            let mut xnum = Number::new(ast.width(nodep));
            xnum.set_all_bits_x();
            let xexprp = self.new_const(ast, fl, xnum);
            let is_zero =
                ast.kind(condp) == NodeKind::Const && ast.const_data(condp).num.is_eq_zero();
            let newp = if is_zero {
                ast.delete_tree(condp);
                ast.delete_tree(nodep);
                xexprp
            } else {
                Self::new_cond(ast, fl, condp, nodep, xexprp)
            };
            // Link in conditional
            replace_handle.relink(ast, newp);
            // Added X's, tristate them too
            ast.accept(self, newp);
        } else {
            self.replace_bound_lvalue(ast, id, condp);
        }
    }

    // V3Unknown.cpp:466
    fn visit_array_sel(&mut self, ast: &mut Ast, id: NodeId) {
        ast.iterate_children(self, id);
        if self.user1.get(id) {
            return;
        }
        self.user1.set(id, true);
        // Guard against reading/writing past end of arrays
        let fromp = ast.op(id, 1).expect("fromp");
        let basefromp = base_fromp(ast, fromp, true);
        let mut lvalue = false;
        if ast.kind(basefromp).is_node_var_ref() {
            lvalue = ast.var_ref_data(basefromp).access.is_write_or_rw();
        }
        // Find range of dtype we are selecting from
        let dtypep = ast.skip_refp(ast.dtype(fromp).expect("Select of non-selectable type"));
        assert!(
            ast.kind(dtypep).is_node_array_d_type(),
            "Select from non-array"
        );
        let decl_elements = ast.elements_const(dtypep);

        // If value MODDIV constant, where constant <= declElements, known ok
        // V3Random makes these to intentionally prevent exceeding enum array bounds.
        let bitp0 = ast.op(id, 2).expect("bitp");
        if ast.kind(bitp0) == NodeKind::ModDiv {
            let m = rhsp(ast, bitp0);
            if let Some(n) = Self::num(ast, m)
                && ast.width(m) <= 32
                && n.to_uint() <= decl_elements as u32
            {
                return;
            }
        }

        // See if the condition is constant true
        let fl = ast.fileline(id);
        let bw = ast.width(bitp0);
        let decl_elementsp = self.new_const_widthed(ast, fl, bw, (decl_elements - 1) as u32);
        let bit_un = ast.unlink_fr_back_nolink(bitp0);
        let mut bitp = constify_edit(ast, bit_un, self.ctx);
        if Self::is_staticly_gte(ast, decl_elementsp, bitp) {
            // We don't need to add a conditional; we know the existing expression is ok
            ast.delete_tree(decl_elementsp);
            ast.set_op(id, 2, bitp);
            return;
        }
        let link = self.new_expr_stmt_or_clone(ast, &mut bitp);
        ast.set_op(id, 2, link);
        let condp = self.new_bit_biop(ast, NodeKind::Gte, fl, decl_elementsp, bitp);
        let node_dtp = ast.skip_refp(ast.dtype(id).expect("dtype"));
        if !lvalue
            // Making a scalar would break if we're making an array
            && ast.kind(node_dtp) == NodeKind::BasicDType
        {
            // ARRAYSEL(...) -> COND(LT(bit<maxbit), ARRAYSEL(...), {width{1'bx}})
            let (nodep, replace_handle) = ast.unlink_fr_back(id);
            let xnum = if ast.is_double_dtype(node_dtp) {
                Number::from_f64(0.0)
            } else if ast.is_string_dtype(node_dtp) {
                Number::from_str("")
            } else {
                let mut x = Number::new(ast.width(nodep));
                if ast.is_fourstate_dtype(node_dtp) {
                    x.set_all_bits_x();
                } else {
                    x.set_all_bits0();
                }
                x
            };
            let xc = self.new_const(ast, fl, xnum);
            let newp = Self::new_cond(ast, fl, condp, nodep, xc);
            // Link in conditional, can blow away temp xor
            replace_handle.relink(ast, newp);
            // Added X's, tristate them too
            ast.accept(self, newp);
        } else if !lvalue {
            // Mid-multidimension read, just use zero
            // ARRAYSEL(...) -> ARRAYSEL(COND(LT(bit<maxbit), bit, 0))
            let bit_now = ast.op(id, 2).expect("bitp");
            let (as_bitp, replace_handle) = ast.unlink_fr_back(bit_now);
            let bfl = ast.fileline(as_bitp);
            let bw = ast.width(as_bitp);
            let zero = self.new_const_widthed(ast, bfl, bw, 0);
            let newp = Self::new_cond(ast, bfl, condp, as_bitp, zero);
            // Added X's, tristate them too
            replace_handle.relink(ast, newp);
            ast.accept(self, newp);
        } else {
            self.replace_bound_lvalue(ast, id, condp);
        }
    }
}

/// `V3Unknown::unknownAll` (V3Unknown.cpp:556).
pub fn unknown_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    let dt = DTypeTable::new(ast.netlist_data(netlist).type_tablep.expect("typeTablep"));
    let mut v = UnknownVisitor {
        ctx,
        dt,
        user1: ast.user_in_use::<1, bool>(),
        user2: ast.user_in_use::<2, Option<NodeId>>(),
        stat_unk_vars: 0.0,
        stat_elses: 0.0,
        lvbound_names: UniqueNames::new("__Vlvbound"),
        xrand_names: UniqueNames::new(XRAND_PREFIX),
        modp: None,
        ftaskp: None,
        const_x_cvt: false,
        allow_x_unique: true,
    };
    ast.accept(&mut v, netlist);
    let (a, b) = (v.stat_unk_vars, v.stat_elses);
    v.ctx.diag.stats.add("Unknowns, variables created", a);
    v.ctx.diag.stats.add("Unknowns, else branches created", b);
}
