// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Operand predicates and `match*` helpers of `ConstVisitor` (V3Const.cpp:1097-1950, 2908,
//! 3042-3132).  Predicates named `operandX` only inspect the tree; `matchX` helpers may
//! edit it and return whether the original node was consumed.

use carc_ast::{Ast, NodeId, NodeKind as K};
use carc_util::Code;

use super::ConstVisitor;
use super::astx as ax;
use super::{CONCAT_MERGABLE_MAX_DEPTH, SAME_TREE_MAX_NODES};

fn is_biop(ast: &Ast, id: NodeId) -> bool {
    ast.kind(id).is_group(carc_ast::Group::NodeBiop)
}
fn is_bicom_asv(ast: &Ast, id: NodeId) -> bool {
    ast.kind(id).is_group(carc_ast::Group::NodeBiComAsv)
}
fn is_node_if(ast: &Ast, id: NodeId) -> bool {
    ast.kind(id).is_group(carc_ast::Group::NodeIf)
}

impl ConstVisitor<'_> {
    /// `operandConst`
    pub(super) fn operand_const(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        ax::is_const(ast, nodep)
    }

    /// `operandAsvConst` (V3Const.cpp:1098)
    pub(super) fn operand_asv_const(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // BIASV(CONST, BIASV(CONST,...)) -> BIASV( BIASV_CONSTED(a,b), ...)
        if !is_bicom_asv(ast, nodep) {
            return false;
        }
        if !ax::is_const(ast, ax::lhsp(ast, nodep)) {
            return false;
        }
        let rnodep = ax::rhsp(ast, nodep);
        if !is_bicom_asv(ast, rnodep) {
            return false;
        }
        if ast.kind(rnodep) != ast.kind(nodep) {
            return false;
        }
        if ax::width(ast, rnodep) != ax::width(ast, nodep) {
            return false;
        }
        if ax::width(ast, ax::lhsp(ast, rnodep)) != ax::width(ast, ax::lhsp(ast, nodep)) {
            return false;
        }
        ax::is_const(ast, ax::lhsp(ast, rnodep))
    }

    /// `operandAsvSame` (V3Const.cpp:1111)
    pub(super) fn operand_asv_same(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // BIASV(SAMEa, BIASV(SAMEb,...)) -> BIASV( BIASV(SAMEa,SAMEb), ...)
        if !is_bicom_asv(ast, nodep) {
            return false;
        }
        let rnodep = ax::rhsp(ast, nodep);
        if !is_bicom_asv(ast, rnodep) {
            return false;
        }
        if ast.kind(rnodep) != ast.kind(nodep) {
            return false;
        }
        if ax::width(ast, rnodep) != ax::width(ast, nodep) {
            return false;
        }
        self.operands_same(ast, ax::lhsp(ast, nodep), ax::lhsp(ast, rnodep))
    }

    /// `operandAsvLUp` (V3Const.cpp:1121)
    pub(super) fn operand_asv_l_up(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // BIASV(BIASV(CONSTll,lr),r) -> BIASV(CONSTll,BIASV(lr,r)) ?
        if !is_bicom_asv(ast, nodep) {
            return false;
        }
        let lnodep = ax::lhsp(ast, nodep);
        if !is_bicom_asv(ast, lnodep) {
            return false;
        }
        if ast.kind(lnodep) != ast.kind(nodep) {
            return false;
        }
        if ax::width(ast, lnodep) != ax::width(ast, nodep) {
            return false;
        }
        ax::is_const(ast, ax::lhsp(ast, lnodep))
    }

    /// `operandAsvRUp` (V3Const.cpp:1140)
    pub(super) fn operand_asv_r_up(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // BIASV(l,BIASV(CONSTrl,rr)) -> BIASV(CONSTrl,BIASV(l,rr)) ?
        if !is_bicom_asv(ast, nodep) {
            return false;
        }
        let rnodep = ax::rhsp(ast, nodep);
        if !is_bicom_asv(ast, rnodep) {
            return false;
        }
        if ast.kind(rnodep) != ast.kind(nodep) {
            return false;
        }
        if ax::width(ast, rnodep) != ax::width(ast, nodep) {
            return false;
        }
        ax::is_const(ast, ax::lhsp(ast, rnodep))
    }

    /// `operandSubAdd` (V3Const.cpp:1150)
    pub(super) fn operand_sub_add(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // SUB( ADD(CONSTx,y), CONSTz) -> ADD(SUB(CONSTx,CONSTz), y)
        let lp = ax::lhsp(ast, nodep);
        is_biop(ast, lp)
            && ax::is_const(ast, ax::lhsp(ast, lp))
            && ax::is_const(ast, ax::rhsp(ast, nodep))
            && ax::width(ast, lp) == ax::width(ast, nodep)
    }

    /// `matchRedundantClean` (V3Const.cpp:1157)
    pub(super) fn match_redundant_clean(&mut self, ast: &mut Ast, andp: NodeId) -> bool {
        // Remove And with constant one inserted by V3Clean
        // 1 & (a == b)  -> (IData)(a == b)
        let constp = ax::lhsp(ast, andp);
        assert!(
            ax::is_const(ast, constp) && ax::is_one(ast, constp),
            "TREEOPC must meet this condition"
        );
        let rhsp = ax::rhsp(ast, andp);
        let is_eq_or_neq = |ast: &Ast, n: NodeId| matches!(ast.kind(n), K::Eq | K::Neq);
        let mut ccastp = None;
        if is_eq_or_neq(ast, rhsp) {
            let child = ast.unlink_fr_back_nolink(rhsp);
            ccastp = Some(self.mk_ccast(ast, child, andp));
        } else if ast.kind(rhsp) == K::CCast {
            let tmpp = rhsp;
            let tl = ax::lhsp(ast, tmpp);
            if is_eq_or_neq(ast, tl) {
                if ax::width(ast, tmpp) == ax::width(ast, andp) {
                    ast.unlink_fr_back_nolink(tmpp);
                    ccastp = Some(tmpp);
                } else {
                    let child = ast.unlink_fr_back_nolink(tl);
                    ccastp = Some(self.mk_ccast(ast, child, andp));
                }
            }
        }
        if let Some(c) = ccastp {
            ast.replace_with_keep_dtype(andp, c);
            ast.push_deletep(andp);
            return true;
        }
        false
    }

    /// `operandAndOrSame` (V3Const.cpp:1188)
    pub(super) fn operand_and_or_same(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // OR( AND(VAL,x), AND(VAL,y)) -> AND(VAL,OR(x,y))
        // OR( AND(x,VAL), AND(y,VAL)) -> AND(OR(x,y),VAL)
        let lp = ax::lhsp(ast, nodep);
        let rp = ax::rhsp(ast, nodep);
        is_biop(ast, lp)
            && is_biop(ast, rp)
            && ax::width(ast, lp) == ax::width(ast, rp)
            && ast.kind(lp) == ast.kind(rp)
            && (self.operands_same(ast, ax::lhsp(ast, lp), ax::lhsp(ast, rp))
                || self.operands_same(ast, ax::rhsp(ast, lp), ax::rhsp(ast, rp)))
    }

    /// `matchOrAndNot` (V3Const.cpp:1197)
    pub(super) fn match_or_and_not(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // AstOr{$a, AstAnd{AstNot{$b}, $c}} if $a.width1, $a==$b => AstOr{$a,$c}
        let (andp, ap);
        if ast.kind(ax::lhsp(ast, nodep)) == K::And {
            andp = ax::lhsp(ast, nodep);
            ap = ax::rhsp(ast, nodep);
        } else if ast.kind(ax::rhsp(ast, nodep)) == K::And {
            andp = ax::rhsp(ast, nodep);
            ap = ax::lhsp(ast, nodep);
        } else {
            return false;
        }
        let (notp, cp);
        if ast.kind(ax::lhsp(ast, andp)) == K::Not {
            notp = ax::lhsp(ast, andp);
            cp = ax::rhsp(ast, andp);
        } else if ast.kind(ax::rhsp(ast, andp)) == K::Not {
            notp = ax::rhsp(ast, andp);
            cp = ax::lhsp(ast, andp);
        } else {
            return false;
        }
        let bp = ax::lhsp(ast, notp);
        if !self.operands_same(ast, ap, bp) {
            return false;
        }
        // Do it
        ast.unlink_fr_back_nolink(cp);
        let a = ast.unlink_fr_back_nolink(andp);
        ast.push_deletep(a);
        // Replace whichever branch is now dangling
        if ax::rhsp_opt(ast, nodep).is_some() {
            ast.set_op(nodep, ax::op_slot(ast.kind(nodep), "lhsp"), cp);
        } else {
            ast.set_op(nodep, ax::op_slot(ast.kind(nodep), "rhsp"), cp);
        }
        true
    }

    /// `matchAndCond` (V3Const.cpp:1238)
    pub(super) fn match_and_cond(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // Push down a AND into conditional, when one side of conditional is constant
        let condp = ax::rhsp(ast, nodep);
        if ast.kind(condp) != K::Cond {
            return false;
        }
        if !ax::is_const(ast, ax::thenp(ast, condp)) && !ax::is_const(ast, ax::elsep(ast, condp)) {
            return false;
        }
        let maskp = ax::lhsp(ast, nodep);
        if !ax::is_const(ast, maskp) {
            return false;
        }
        let fl = ast.fileline(nodep);
        let cfl = ast.fileline(condp);
        let c = ax::condp(ast, condp);
        let c = ast.unlink_fr_back_nolink(c);
        let m1 = ast.clone_tree(maskp, false);
        let t = ax::thenp(ast, condp);
        let t = ast.unlink_fr_back_nolink(t);
        let and1 = self.mk.expr(ast, K::And, fl, &[m1, t]);
        let m2 = ast.clone_tree(maskp, false);
        let e = ax::elsep(ast, condp);
        let e = ast.unlink_fr_back_nolink(e);
        let and2 = self.mk.expr(ast, K::And, fl, &[m2, e]);
        let newp = self.mk.expr(ast, K::Cond, cfl, &[c, and1, and2]);
        // As And might have been to change widths
        ast.dtype_from(and1, nodep);
        ast.dtype_from(and2, nodep);
        ast.replace_with_keep_dtype(nodep, newp);
        ast.push_deletep(nodep);
        true
    }

    /// `matchCondCond` (V3Const.cpp:1262)
    pub(super) fn match_cond_cond(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // Same condition on either leg of a condition means that
        // expression is either always true or always false
        if ast.back(nodep).is_some_and(|b| ast.kind(b) == K::Cond) {
            return false; // Was checked when visited parent
        }
        if ast.kind(ax::thenp(ast, nodep)) != K::Cond && ast.kind(ax::elsep(ast, nodep)) != K::Cond
        {
            return false; // Short circuit
        }
        let mut truesp = Vec::new();
        let mut falsesp = Vec::new();
        self.match_cond_cond_recurse(ast, nodep, &mut truesp, &mut falsesp);
        false // Can optimize further
    }

    fn match_cond_cond_recurse(
        &mut self,
        ast: &mut Ast,
        nodep: NodeId,
        truesp: &mut Vec<NodeId>,
        falsesp: &mut Vec<NodeId>,
    ) {
        // Avoid O(n^2) compares
        if truesp.len() > 4 || falsesp.len() > 4 {
            return;
        }
        if !super::purity::is_pure(ast, ax::condp(ast, nodep)) {
            return;
        }
        let mut replaced = false;
        for &condp in truesp.clone().iter() {
            if replaced {
                break;
            }
            if !self.operands_same(ast, ax::condp(ast, nodep), condp) {
                continue;
            }
            let c = ax::condp(ast, nodep);
            self.replace_num(ast, c, 1);
            replaced = true;
            self.stat_cond_expr_redundant += 1.0;
        }
        for &condp in falsesp.clone().iter() {
            if replaced {
                break;
            }
            if !self.operands_same(ast, ax::condp(ast, nodep), condp) {
                continue;
            }
            let c = ax::condp(ast, nodep);
            self.replace_zero(ast, c);
            replaced = true;
            self.stat_cond_expr_redundant += 1.0;
        }
        let sub = ax::thenp(ast, nodep);
        if ast.kind(sub) == K::Cond {
            if !replaced {
                truesp.push(ax::condp(ast, nodep));
            }
            self.match_cond_cond_recurse(ast, sub, truesp, falsesp);
            if !replaced {
                truesp.pop();
            }
        }
        let sub = ax::elsep(ast, nodep);
        if ast.kind(sub) == K::Cond {
            if !replaced {
                falsesp.push(ax::condp(ast, nodep));
            }
            self.match_cond_cond_recurse(ast, sub, truesp, falsesp);
            if !replaced {
                falsesp.pop();
            }
        }
    }

    /// `matchIfCondCond` (V3Const.cpp:1307)
    pub(super) fn match_if_cond_cond(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Same condition on either leg of a condition means that
        // expression is either always true or always false
        if ast.back(nodep).is_some_and(|b| ast.kind(b) == K::If) {
            return; // Was checked when visited parent
        }
        let thens = ax::opt(ast, nodep, "thensp");
        let elses = ax::opt(ast, nodep, "elsesp");
        let is_if = |ast: &Ast, n: Option<NodeId>| n.is_some_and(|n| ast.kind(n) == K::If);
        if !is_if(ast, thens) && !is_if(ast, elses) {
            return; // Short circuit
        }
        let mut truesp = Vec::new();
        let mut falsesp = Vec::new();
        self.match_if_cond_cond_recurse(ast, nodep, &mut truesp, &mut falsesp);
    }

    fn match_if_cond_cond_recurse(
        &mut self,
        ast: &mut Ast,
        nodep: NodeId,
        truesp: &mut Vec<NodeId>,
        falsesp: &mut Vec<NodeId>,
    ) {
        // Avoid O(n^2) compares
        if truesp.len() > 4 || falsesp.len() > 4 {
            return;
        }
        if !super::purity::is_pure(ast, ax::condp(ast, nodep)) {
            return;
        }
        // A constant condition is folded by visit(AstNodeIf), once statements can be deleted
        if ax::is_const(ast, ax::condp(ast, nodep)) {
            return;
        }
        let mut replaced = false;
        for &condp in truesp.clone().iter() {
            if replaced {
                break;
            }
            if !self.operands_same(ast, ax::condp(ast, nodep), condp) {
                continue;
            }
            let c = ax::condp(ast, nodep);
            self.replace_num(ast, c, 1);
            replaced = true;
            self.stat_if_cond_expr_redundant += 1.0;
        }
        for &condp in falsesp.clone().iter() {
            if replaced {
                break;
            }
            if !self.operands_same(ast, ax::condp(ast, nodep), condp) {
                continue;
            }
            let c = ax::condp(ast, nodep);
            self.replace_zero(ast, c);
            replaced = true;
            self.stat_if_cond_expr_redundant += 1.0;
        }
        // We only check the first statement of parent IF is an If
        // So we don't need to check for effects in the executing thensp/elsesp
        // altering the child't condition.  e.g. 'if (x) begin x=1; if (x) end'
        if let Some(sub) = ax::opt(ast, nodep, "thensp").filter(|s| is_node_if(ast, *s)) {
            if !replaced {
                truesp.push(ax::condp(ast, nodep));
            }
            self.match_if_cond_cond_recurse(ast, sub, truesp, falsesp);
            if !replaced {
                truesp.pop();
            }
        }
        if let Some(sub) = ax::opt(ast, nodep, "elsesp").filter(|s| is_node_if(ast, *s)) {
            if !replaced {
                falsesp.push(ax::condp(ast, nodep));
            }
            self.match_if_cond_cond_recurse(ast, sub, truesp, falsesp);
            if !replaced {
                falsesp.pop();
            }
        }
    }

    /// `matchIfSameLast` (V3Const.cpp:1356)
    pub(super) fn match_if_same_last(&mut self, ast: &mut Ast, nodep: NodeId) {
        let (Some(thens), Some(elses)) =
            (ax::opt(ast, nodep, "thensp"), ax::opt(ast, nodep, "elsesp"))
        else {
            return;
        };
        if !self.can_delete_statements() {
            return;
        }
        // Iterate bodies in reverse
        let mut tp = ast
            .headtail(thens)
            .or(Some(thens))
            .map(|t| self.list_last(ast, t));
        let mut ep = ast
            .headtail(elses)
            .or(Some(elses))
            .map(|t| self.list_last(ast, t));
        while let (Some(t), Some(e)) = (tp, ep) {
            if !ax::same_tree(ast, t, e) {
                break;
            }
            assert!(
                ast.next(t).is_none() && ast.next(e).is_none(),
                "Expected no nextp"
            );
            let t_prev = ast.prev(t).filter(|p| ast.next(*p) == Some(t));
            let e_prev = ast.prev(e).filter(|p| ast.next(*p) == Some(e));
            let tu = ast.unlink_fr_back_nolink(t);
            ast.add_next_here(nodep, tu);
            let eu = ast.unlink_fr_back_nolink(e);
            ast.push_deletep(eu);
            tp = t_prev;
            ep = e_prev;
        }
    }

    /// `lastp()` of the list containing `n`.
    pub(super) fn list_last(&self, ast: &Ast, n: NodeId) -> NodeId {
        let mut cur = n;
        while let Some(nx) = ast.next(cur) {
            cur = nx;
        }
        cur
    }

    /// `matchMaskedOr` (V3Const.cpp:1375)
    pub(super) fn match_masked_or(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // Masking an OR with terms that have no bits set under the mask is replaced with masking
        // only the remaining terms.
        let constp = ax::lhsp(ast, nodep);
        let significant_bits = ast.const_data(constp).num.width_to_fit() as u32;
        let orp = ax::rhsp(ast, nodep);
        let check_bottom_clear = |ast: &Ast, n: NodeId| -> bool {
            if ast.kind(n) == K::ShiftL {
                let r = ax::rhsp(ast, n);
                if ax::is_const(ast, r) {
                    return ast.const_data(r).num.to_uint() >= significant_bits;
                }
            }
            false
        };
        let or_l_redundant = check_bottom_clear(ast, ax::lhsp(ast, orp));
        let or_r_redundant = check_bottom_clear(ast, ax::rhsp(ast, orp));
        if or_l_redundant && or_r_redundant {
            let dt = ast.dtype(nodep).expect("And has dtype");
            let fl = ast.fileline(nodep);
            let z = self.mk.const_dtyped(ast, fl, dt);
            ast.replace_with_keep_dtype(nodep, z);
            ast.push_deletep(nodep);
            true
        } else if or_l_redundant {
            let r = ax::rhsp(ast, orp);
            let r = ast.unlink_fr_back_nolink(r);
            ast.replace_with_keep_dtype(orp, r);
            ast.push_deletep(orp);
            false // input node is still valid, keep going
        } else if or_r_redundant {
            let l = ax::lhsp(ast, orp);
            let l = ast.unlink_fr_back_nolink(l);
            ast.replace_with_keep_dtype(orp, l);
            ast.push_deletep(orp);
            false
        } else {
            false
        }
    }

    /// `matchMaskedShift` (V3Const.cpp:1417)
    pub(super) fn match_masked_shift(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // Drop redundant masking of shift results.
        let w = ax::width(ast, nodep);
        let rhs = ax::rhsp(ast, nodep);
        let mask = if ast.kind(rhs) == K::ShiftR && ax::is_const(ast, ax::rhsp(ast, rhs)) {
            let scp = ax::rhsp(ast, rhs);
            let mut m = carc_ast::V3Number::new(w);
            m.set_mask(w.wrapping_sub(ast.const_data(scp).num.to_uint() as i32), 0);
            m
        } else if ast.kind(rhs) == K::ShiftL && ax::is_const(ast, ax::rhsp(ast, rhs)) {
            let scp = ax::rhsp(ast, rhs);
            let mut m = carc_ast::V3Number::new(w);
            let sh = ast.const_data(scp).num.to_uint();
            m.set_mask(w.wrapping_sub(sh as i32), sh as i32);
            m
        } else {
            return false;
        };
        let constp = ax::lhsp(ast, nodep);
        if ast.const_data(constp).num.is_case_eq(&mask) {
            ast.unlink_fr_back_nolink(rhs);
            ast.replace_with_keep_dtype(nodep, rhs);
            ast.push_deletep(nodep);
            return true;
        }
        false
    }

    /// `matchMaskedZero` (V3Const.cpp:1454)
    pub(super) fn match_masked_zero(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // Turn masking of known zero bits into constant zero.
        let maskp = ax::lhsp(ast, nodep);
        let rhsp = ax::rhsp(ast, nodep);
        let msb_p1 = ast.const_data(maskp).num.most_set_bit_p1();
        if msb_p1 == 0 {
            return false; // Don't rewrite, separate rule matches for this
        }
        let msb = msb_p1 - 1;
        let lsb = ast.const_data(maskp).num.least_set_bit_p1().wrapping_sub(1);
        match ast.kind(rhsp) {
            K::ShiftL => {
                // 'a << S' forces the low S bits to zero
                let scp = ax::rhsp(ast, rhsp);
                if ax::is_const(ast, scp) {
                    let n = &ast.const_data(scp).num;
                    return n.fits_in_uint() && n.to_uint() > msb;
                }
            }
            K::ShiftR => {
                // 'a >> S' forces the high S bits to zero (width(), not widthMin()).
                let scp = ax::rhsp(ast, rhsp);
                if ax::is_const(ast, scp) {
                    let n = &ast.const_data(scp).num;
                    return n.fits_in_uint()
                        && lsb.wrapping_add(n.to_uint())
                            >= ax::width(ast, ax::lhsp(ast, rhsp)) as u32;
                }
            }
            _ => {}
        }
        if ast.kind(rhsp) == K::Mul {
            // 'C * a' forces the low N bits to zero where 'C' has low zero bits
            let cp = ax::lhsp(ast, rhsp);
            if ax::is_const(ast, cp) {
                return ast.const_data(cp).num.least_set_bit_p1() > msb + 1;
            }
        }
        if ast.kind(rhsp) == K::Extend {
            // Zero-extension forces the bits above the source width to zero
            return lsb >= ax::width(ast, ax::lhsp(ast, rhsp)) as u32;
        }
        false
    }

    /// `matchBitOpTree` (V3Const.cpp:1494)
    pub(super) fn match_bit_op_tree(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        if ax::width_min(ast, nodep) != 1 {
            return false;
        }
        if !self.ctx.opts.fopt("const-bit-op-tree") {
            return false;
        }
        let width = ax::width(ast, nodep);
        let mut rootp = nodep;
        let mut external_ops = 0u32;
        // Reach past a plain making AND
        if ast.kind(nodep) == K::And && self.is_const_n(ast, ax::lhsp(ast, nodep), 1) {
            rootp = ax::rhsp(ast, nodep);
            external_ops = 1;
        }
        // Only optimize if rootp is in fact the root of a tree of identical operations
        let back = ast.back(nodep).expect("expression has a parent");
        if ast.kind(rootp) == ast.kind(back) {
            return false;
        }
        let newp = super::bitop::simplify(self, ast, rootp, width, external_ops);
        if let Some(newp) = newp {
            ast.replace_with_keep_dtype(nodep, newp);
            ast.push_deletep(nodep);
            return true;
        }
        false
    }

    /// `isConst(nodep, value)` (V3Const.cpp:~80): constant with exactly this value.
    pub(super) fn is_const_n(&self, ast: &Ast, n: NodeId, value: u32) -> bool {
        ax::is_const(ast, n) && ast.const_data(n).num.to_uint() == value
    }

    /// `operandShiftSame` (V3Const.cpp:1541)
    pub(super) fn operand_shift_same(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        let l = ax::lhsp(ast, nodep);
        let r = ax::rhsp(ast, nodep);
        for k in [K::ShiftL, K::ShiftR] {
            if ast.kind(l) == k && ast.kind(r) == k {
                return ax::width(ast, l) == ax::width(ast, r)
                    && ax::width(ast, ax::lhsp(ast, l)) == ax::width(ast, ax::lhsp(ast, r))
                    && self.operands_same(ast, ax::rhsp(ast, l), ax::rhsp(ast, r));
            }
        }
        false
    }

    /// `operandHugeShiftL` (V3Const.cpp:1561)
    pub(super) fn operand_huge_shift_l(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        let r = ax::rhsp(ast, nodep);
        ax::is_const(ast, r)
            && !ast.const_data(r).num.is_four_state()
            && (!ast.const_data(r).num.fits_in_uint()
                || ast.const_data(r).num.to_uint() >= ax::width(ast, nodep) as u32)
            && super::purity::is_pure(ast, ax::lhsp(ast, nodep))
    }

    /// `operandHugeShiftR` (V3Const.cpp:1568)
    pub(super) fn operand_huge_shift_r(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        let r = ax::rhsp(ast, nodep);
        let l = ax::lhsp(ast, nodep);
        ax::is_const(ast, r)
            && !ast.const_data(r).num.is_four_state()
            && (!ast.const_data(r).num.fits_in_uint()
                || ast.const_data(r).num.to_uint() >= ax::width(ast, l) as u32)
            && super::purity::is_pure(ast, l)
            && !ast
                .dtype(l)
                .is_some_and(|d| ast.kind(ax::skip_refp(ast, d)) == K::StreamDType)
    }

    /// `operandIsTwo` (V3Const.cpp:1576)
    pub(super) fn operand_is_two(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        if !ax::is_const(ast, nodep) {
            return false; // not constant
        }
        let num = &ast.const_data(nodep).num;
        if num.is_four_state() {
            return false; // four-state
        }
        if ax::width(ast, nodep) > 64 {
            return false; // too wide
        }
        if ax::is_signed(ast, nodep) && num.is_negative() {
            return false; // signed and negative
        }
        num.to_uquad() == 2
    }

    /// `operandIsTwostate` (V3Const.cpp:1584)
    pub(super) fn operand_is_twostate(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        ax::is_const(ast, nodep) && !ast.const_data(nodep).num.is_four_state()
    }

    /// `operandIsPowTwo` (V3Const.cpp:1587)
    pub(super) fn operand_is_pow_two(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        if !self.operand_is_twostate(ast, nodep) {
            return false;
        }
        ast.const_data(nodep).num.count_ones() == 1
    }

    /// `operandShiftOp` (V3Const.cpp:1591)
    pub(super) fn operand_shift_op(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        if !ax::is_const(ast, ax::rhsp(ast, nodep)) {
            return false;
        }
        let lhsp = ax::lhsp(ast, nodep);
        if !is_biop(ast, lhsp) || !matches!(ast.kind(lhsp), K::And | K::Or | K::Xor) {
            return false;
        }
        let w = ax::width(ast, nodep);
        if w != ax::width(ast, lhsp)
            || w != ax::width(ast, ax::lhsp(ast, lhsp))
            || w != ax::width(ast, ax::rhsp(ast, lhsp))
        {
            return false;
        }
        // Only do it if we can further reduce one of the sides if pulling the shift through:
        // - Either operands are constants
        if ax::is_const(ast, ax::lhsp(ast, lhsp)) || ax::is_const(ast, ax::rhsp(ast, lhsp)) {
            return true;
        }
        // - Const shift on either side
        let llp = ax::lhsp(ast, lhsp);
        if is_biop(ast, llp) {
            return matches!(ast.kind(llp), K::ShiftL | K::ShiftR)
                && ax::is_const(ast, ax::rhsp(ast, llp));
        }
        let lrp = ax::rhsp(ast, lhsp);
        if is_biop(ast, lrp) {
            return matches!(ast.kind(lrp), K::ShiftL | K::ShiftR)
                && ax::is_const(ast, ax::rhsp(ast, lrp));
        }
        // Otherwise we would increase logic size
        false
    }

    /// `operandShiftShift` (V3Const.cpp:1613)
    pub(super) fn operand_shift_shift(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        let lhsp = ax::lhsp(ast, nodep);
        if !is_biop(ast, lhsp) || !matches!(ast.kind(lhsp), K::ShiftL | K::ShiftR) {
            return false;
        }
        let r = ax::rhsp(ast, nodep);
        let lr = ax::rhsp(ast, lhsp);
        if !(ax::is_const(ast, r) && ax::is_const(ast, lr)) {
            return false;
        }
        if ast.const_data(r).num.is_four_state() || ast.const_data(lr).num.is_four_state() {
            return false;
        }
        if ax::width(ast, nodep) != ax::width(ast, lhsp) {
            return false;
        }
        ax::width(ast, nodep) == ax::width(ast, ax::lhsp(ast, lhsp))
    }

    /// `operandWordOOB` (V3Const.cpp:1627)
    pub(super) fn operand_word_oob(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        let bitp = ax::opt(ast, nodep, "bitp").expect("WordSel bitp");
        let fromp = ax::fromp(ast, nodep);
        if !(ax::is_const(ast, bitp)
            && ast.kind(fromp).is_group(carc_ast::Group::NodeVarRef)
            && ax::varref_access(ast, fromp) == carc_ast::VAccess::READ)
        {
            return false;
        }
        let Some(varp) = ax::varref_varp(ast, fromp) else {
            return false;
        };
        (ast.const_data(bitp).num.to_uint() as i32) >= (ax::width(ast, varp) + 31) / 32
    }

    /// `operandSelFull` (V3Const.cpp:1636)
    pub(super) fn operand_sel_full(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        let l = ax::lsbp(ast, nodep);
        ax::is_const(ast, l)
            && ast.const_data(l).num.to_sint() == 0
            && ast.sel_data(nodep).width_const == ax::width(ast, ax::fromp(ast, nodep))
    }

    /// `operandSelExtend` (V3Const.cpp:1640)
    pub(super) fn operand_sel_extend(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        if !self.do_v {
            return false;
        }
        let extendp = ax::fromp(ast, nodep);
        if ast.kind(extendp) != K::Extend {
            return false;
        }
        let lsbp = ax::lsbp(ast, nodep);
        if !ax::is_const(ast, lsbp) {
            return false;
        }
        let width = ast.sel_data(nodep).width_const;
        let lsb = ast.const_data(lsbp).num.to_sint();
        let msb = lsb + width - 1;
        let lhsp = ax::lhsp(ast, extendp);
        if !super::purity::is_pure(ast, lhsp) {
            return false;
        }
        let lw = ax::width(ast, lhsp);
        // Selecting the entire extended expression, replace with that
        if lsb == 0 && msb == lw - 1 {
            ast.unlink_fr_back_nolink(lhsp);
            ast.replace_with_keep_dtype(nodep, lhsp);
            ast.push_deletep(nodep);
            return true;
        }
        // Select entirely in the extended part - replace with zero
        if lsb >= lw {
            self.replace_zero(ast, nodep);
            return true;
        }
        let fl = ast.fileline(nodep);
        // Select entirely in the extended expression - replace with select from that
        if msb < lw {
            ast.unlink_fr_back_nolink(lhsp);
            ast.unlink_fr_back_nolink(lsbp);
            let newp = self.mk.sel_expr(ast, fl, lhsp, lsbp, width);
            ast.replace_with_keep_dtype(nodep, newp);
            ast.push_deletep(nodep);
            return true;
        }
        // Select straddles both sides, but is just a shorter extend
        if lsb == 0 {
            ast.unlink_fr_back_nolink(lhsp);
            let newp = self.mk.extend(ast, fl, lhsp, 0, 0);
            ast.replace_with_keep_dtype(nodep, newp);
            ast.push_deletep(nodep);
            return true;
        }
        false
    }

    /// `operandSelBiLower` (V3Const.cpp:1682)
    pub(super) fn operand_sel_bi_lower(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // SEL(ADD(a,b),(width-1),0) -> ADD(SEL(a),SEL(b))
        let bip = ax::fromp(ast, nodep);
        let lsbp = ax::lsbp(ast, nodep);
        if !(self.do_v
            && is_biop(ast, bip)
            && ax::is_const(ast, lsbp)
            && ast.const_data(lsbp).num.to_sint() == 0)
        {
            return false;
        }
        let fl = ast.fileline(nodep);
        let wc = ast.sel_data(nodep).width_const;
        let bilhsp = ax::lhsp(ast, bip);
        let bilhsp = ast.unlink_fr_back_nolink(bilhsp);
        let birhsp = ax::rhsp(ast, bip);
        let birhsp = ast.unlink_fr_back_nolink(birhsp);
        let ls = self.mk.sel_lsb(ast, fl, bilhsp, 0, wc, 0);
        let rs = self.mk.sel_lsb(ast, fl, birhsp, 0, wc, 0);
        ast.set_op(bip, ax::op_slot(ast.kind(bip), "lhsp"), ls);
        ast.set_op(bip, ax::op_slot(ast.kind(bip), "rhsp"), rs);
        self.replace_w_child(ast, nodep, bip);
        true
    }

    /// `operandSelShiftLower` (V3Const.cpp:1696)
    pub(super) fn operand_sel_shift_lower(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // SEL(SHIFTR({a},{b}),{lsb},{width}) -> SEL({a},{lsb+b},{width})
        let shiftp = ax::fromp(ast, nodep);
        if !(self.do_v
            && ast.kind(shiftp) == K::ShiftR
            && ax::is_const(ast, ax::rhsp(ast, shiftp))
            && ax::is_const(ast, ax::lsbp(ast, nodep)))
        {
            return false;
        }
        let ap = ax::lhsp(ast, shiftp);
        let bp = ax::rhsp(ast, shiftp);
        let lp = ax::lsbp(ast, nodep);
        {
            let (bn, ln) = (&ast.const_data(bp).num, &ast.const_data(lp).num);
            if ax::is_wide(ast, bp)
                || bn.is_four_state()
                || bn.is_negative()
                || ax::is_wide(ast, lp)
                || ln.is_four_state()
                || ln.is_negative()
            {
                return false;
            }
        }
        let new_lsb = ast.const_data(lp).num.to_sint() + ast.const_data(bp).num.to_sint();
        let wc = ast.sel_data(nodep).width_const;
        if new_lsb + wc > ax::width(ast, ap) {
            return false;
        }
        let fl = ast.fileline(nodep);
        let ap = ast.unlink_fr_back_nolink(ap);
        let newp = self.mk.sel_lsb(ast, fl, ap, new_lsb, wc, 0);
        ast.replace_with_keep_dtype(nodep, newp);
        ast.push_deletep(nodep);
        true
    }

    /// `operandBiExtendConstShrink` (V3Const.cpp:1724)
    pub(super) fn operand_bi_extend_const_shrink(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // EQ(const{width32}, EXTEND(xx{width3})) -> EQ(const{3}, xx{3})
        let extendp = ax::rhsp(ast, nodep);
        if ast.kind(extendp) != K::Extend {
            return false;
        }
        let smallerp = ax::lhsp(ast, extendp);
        let subsize = ax::width(ast, smallerp);
        let constp = ax::lhsp(ast, nodep);
        if !ax::is_const(ast, constp) {
            return false;
        }
        let cw = ax::width(ast, constp);
        if !ast.const_data(constp).num.is_bits_zero(cw - 1, subsize) {
            return false;
        }
        ast.unlink_fr_back_nolink(smallerp);
        let e = ast.unlink_fr_back_nolink(extendp); // aka nodep->lhsp.
        ast.push_deletep(e);
        let rslot = ax::op_slot(ast.kind(nodep), "rhsp");
        ast.set_op(nodep, rslot, smallerp);
        ast.unlink_fr_back_nolink(constp);
        let num = carc_ast::V3Number::with_width_of(subsize, &ast.const_data(constp).num);
        let cfl = ast.fileline(constp);
        let newc = self.mk.const_num(ast, cfl, &num);
        let lslot = ax::op_slot(ast.kind(nodep), "lhsp");
        ast.set_op(nodep, lslot, newc);
        ast.push_deletep(constp);
        false // input node is still valid, keep going
    }

    /// `operandBiExtendConstOver` (V3Const.cpp:1748)
    pub(super) fn operand_bi_extend_const_over(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // EQ(const{width32}, EXTEND(xx{width3})) -> constant
        let extendp = ax::rhsp(ast, nodep);
        if ast.kind(extendp) != K::Extend {
            return false;
        }
        let subsize = ax::width(ast, ax::lhsp(ast, extendp));
        let constp = ax::lhsp(ast, nodep);
        if !ax::is_const(ast, constp) {
            return false;
        }
        let cw = ax::width(ast, constp);
        !ast.const_data(constp).num.is_bits_zero(cw - 1, subsize)
    }

    /// `warnSelect` (V3Const.cpp:1763)
    pub(super) fn warn_select(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        if self.do_generate {
            // Never checked yet: V3Width::widthParamsEdit is not ported (see v3_const.rs).
            self.iterate_children(ast, nodep); // May need "constifying"
        }
        let lsbp = ax::lsbp(ast, nodep);
        if self.warn && ax::is_const(ast, lsbp) {
            let sel = ast.sel_data(nodep).clone();
            let el = sel.decl_el_width;
            let hi_max_select = if sel.decl_range.lo() < 0 {
                sel.decl_range.hi() - sel.decl_range.lo()
            } else {
                sel.decl_range.hi()
            };
            let max_decl_bit = hi_max_select * el + (el - 1);
            let fl = ast.fileline(nodep);
            let lsb_num = ast.const_data(lsbp).num.clone();
            let msb_const = lsb_num.to_sint() + sel.width_const - 1;
            let lsb_const = lsb_num.to_sint();
            if lsb_num.is_four_state() {
                let msg = format!(
                    "Selection index is constantly unknown or tristated: lsb={} width={}",
                    ast.const_data(lsbp).num.ascii(),
                    sel.width_const
                );
                self.ctx
                    .diag
                    .emit(carc_util::Severity::Error, None, fl, &msg);
                // Replacing nodep will make a mess above, so we replace the offender
                self.replace_zero(ast, lsbp);
            } else if sel.decl_range.ranged
                && (msb_const > max_decl_bit || lsb_const > max_decl_bit)
            {
                // See also warning in V3Width
                let msb_lsb_protected = if el == 0 {
                    format!("(nodep->declElWidth() == 0) {msb_const}:{lsb_const}")
                } else {
                    format!("{}:{}", msb_const / el, lsb_const / el)
                };
                let adj = if sel.decl_range.lo() >= 0 {
                    String::new()
                } else {
                    format!(
                        " (adjusted +{} to account for negative lsb)",
                        -sel.decl_range.lo()
                    )
                };
                let msg = format!(
                    "Selection index out of range: {} outside {}:0{}",
                    msb_lsb_protected, hi_max_select, adj
                );
                self.ctx
                    .diag
                    .emit(carc_util::Severity::Warning, Some(Code::SELRANGE), fl, &msg);
                // Don't replace with zero, we'll do it later
            }
        }
        false // Not a transform, so NOP
    }

    /// `operandsSame` (V3Const.cpp:1811)
    pub(super) fn operands_same(&self, ast: &Ast, node1p: NodeId, node2p: NodeId) -> bool {
        // For now we just detect constants & simple vars, though it could be more generic
        if ax::is_const(ast, node1p) && ax::is_const(ast, node2p) {
            let mut r = carc_ast::V3Number::with_value(1, 0, true);
            r.op_eq(&ast.const_data(node1p).num, &ast.const_data(node2p).num);
            return r.is_eq_one();
        }
        if ast.kind(node1p) == K::VarRef && ast.kind(node2p) == K::VarRef {
            return ax::same_node(ast, node1p, node2p);
        }
        // Pattern created by coverage-line/branch
        if ast.kind(node1p) == K::And && ast.kind(node2p) == K::And {
            let (l1, r1) = (ax::lhsp(ast, node1p), ax::rhsp(ast, node1p));
            let (l2, r2) = (ax::lhsp(ast, node2p), ax::rhsp(ast, node2p));
            let nv = |n: NodeId| ast.kind(n).is_group(carc_ast::Group::NodeVarRef);
            if ax::is_const(ast, l1) && nv(r1) && ax::is_const(ast, l2) && nv(r2) {
                return ax::same_gate_tree(ast, node1p, node2p);
            }
        }
        false
    }

    /// `operandsSameTree` (V3Const.cpp:1837)
    pub(super) fn operands_same_tree(&self, ast: &Ast, node1p: NodeId, node2p: NodeId) -> bool {
        // Not for reassociation, where cancelling can fold a legal comb loop into 'x = x'
        self.operands_same(ast, node1p, node2p)
            || (!ax::is_larger_than(ast, node1p, SAME_TREE_MAX_NODES)
                && ax::same_gate_tree(ast, node1p, node2p)
                && super::purity::is_pure(ast, node1p))
    }

    /// `ifSameAssign` (V3Const.cpp:1842)
    pub(super) fn if_same_assign(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        let g = carc_ast::Group::NodeAssign;
        let (Some(thensp), Some(elsesp)) =
            (ax::opt(ast, nodep, "thensp"), ax::opt(ast, nodep, "elsesp"))
        else {
            return false;
        };
        if !ast.kind(thensp).is_group(g) || ast.next(thensp).is_some() {
            return false; // Must be SINGLE statement
        }
        if !ast.kind(elsesp).is_group(g) || ast.next(elsesp).is_some() {
            return false;
        }
        if ast.kind(thensp) != ast.kind(elsesp) {
            return false; // Can't mix an assigndly with assign
        }
        if !ax::same_gate_tree(ast, ax::lhsp(ast, thensp), ax::lhsp(ast, elsesp)) {
            return false;
        }
        let (trhs, erhs) = (ax::rhsp(ast, thensp), ax::rhsp(ast, elsesp));
        if !ax::gate_tree(ast, trhs) || !ax::gate_tree(ast, erhs) {
            return false;
        }
        // Must not create an expression with unpacked array type
        for r in [trhs, erhs] {
            if ast
                .dtype(r)
                .is_some_and(|d| ast.kind(ax::skip_refp(ast, d)) == K::UnpackArrayDType)
            {
                return false;
            }
        }
        if self.under_rec_func {
            return false; // This optimization may lead to infinite recursion
        }
        if self.do_cpp {
            // Do not combine ifs created by V3Premit
            let tl = ax::lhsp(ast, thensp);
            if ast.kind(tl) == K::VarRef && ax::is_wide(ast, tl) {
                return false;
            }
        }
        // Only do it if not calls and both pure, otherwise undoes V3LiftExpr
        !ast.kind(trhs).is_group(carc_ast::Group::NodeFTaskRef)
            && !ast.kind(erhs).is_group(carc_ast::Group::NodeFTaskRef)
            && super::purity::is_pure(ast, trhs)
            && super::purity::is_pure(ast, erhs)
    }

    /// `operandIfIf` (V3Const.cpp:1864)
    pub(super) fn operand_if_if(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        if ax::opt(ast, nodep, "elsesp").is_some() {
            return false;
        }
        let Some(lower) = ax::opt(ast, nodep, "thensp").filter(|n| is_node_if(ast, *n)) else {
            return false;
        };
        if ast.next(lower).is_some() {
            return false;
        }
        if ast.kind(nodep) != ast.kind(lower) {
            return false;
        }
        if let Some(e) = ax::opt(ast, lower, "elsesp")
            && self.after_commentp(ast, e).is_some()
        {
            return false;
        }
        true
    }

    /// `AstNode::afterCommentp`: first node of the list that is not an `AstComment`.
    pub(super) fn after_commentp(&self, ast: &Ast, first: NodeId) -> Option<NodeId> {
        let mut cur = Some(first);
        while let Some(c) = cur {
            if ast.kind(c) != K::Comment {
                return Some(c);
            }
            cur = ast.next(c);
        }
        None
    }

    /// `ifConcatMergeableBiop` (V3Const.cpp:1872)
    pub(super) fn if_concat_mergeable_biop(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        matches!(ast.kind(nodep), K::And | K::Or | K::Xor)
    }

    /// `ifAdjacentSel` (V3Const.cpp:1875); operands are `AstSel` or something else (-> false).
    pub(super) fn if_adjacent_sel(&mut self, ast: &mut Ast, lhsp: NodeId, rhsp: NodeId) -> bool {
        if !self.ctx.opts.fopt("assemble") {
            return false; // opt disabled
        }
        if ast.kind(lhsp) != K::Sel || ast.kind(rhsp) != K::Sel {
            return false;
        }
        let lfromp = ax::fromp(ast, lhsp);
        let rfromp = ax::fromp(ast, rhsp);
        if !ax::same_gate_tree(ast, lfromp, rfromp) {
            return false;
        }
        let lstart = ax::lsbp(ast, lhsp);
        let rstart = ax::lsbp(ast, rhsp);
        if !ax::is_const(ast, lstart) || !ax::is_const(ast, rstart) {
            return false; // too complicated
        }
        let rend = ast.const_data(rstart).num.to_sint() + ast.sel_data(rhsp).width_const;
        rend == ast.const_data(lstart).num.to_sint()
    }

    /// `ifMergeAdjacent` (V3Const.cpp:1887)
    pub(super) fn if_merge_adjacent(&mut self, ast: &mut Ast, lhsp: NodeId, rhsp: NodeId) -> bool {
        // Called by concatmergeable to determine if {lhsp, rhsp} make sense
        if !self.ctx.opts.fopt("assemble") {
            return false; // opt disabled
        }
        // Two same varref
        if self.operands_same(ast, lhsp, rhsp) {
            return true;
        }
        let lselp = (ast.kind(lhsp) == K::Sel).then_some(lhsp);
        let rselp = (ast.kind(rhsp) == K::Sel).then_some(rhsp);
        if lselp.is_none() && rselp.is_none() {
            return false;
        }
        if lselp.is_some_and(|l| !ax::is_const(ast, ax::lsbp(ast, l))) {
            return false;
        }
        if rselp.is_some_and(|r| !ax::is_const(ast, ax::lsbp(ast, r))) {
            return false;
        }
        // a[i:j] {a[j-1:k], b}
        if lselp.is_some() && rselp.is_none() && ast.kind(rhsp) == K::Concat {
            let rl = ax::lhsp(ast, rhsp);
            return self.if_merge_adjacent(ast, lhsp, rl);
        }
        // {b, a[j:k]} a[k-1:i]
        if rselp.is_some() && lselp.is_none() && ast.kind(lhsp) == K::Concat {
            let lr = ax::rhsp(ast, lhsp);
            return self.if_merge_adjacent(ast, lr, rhsp);
        }
        // a a[msb:j]
        let lfromp = match lselp {
            Some(l) => Some(ax::fromp(ast, l)),
            None => {
                if ax::same_gate_tree(ast, lhsp, ax::fromp(ast, rselp.expect("rsel"))) {
                    Some(lhsp)
                } else {
                    None
                }
            }
        };
        // a[i:0] a
        let rfromp = match rselp {
            Some(r) => Some(ax::fromp(ast, r)),
            None => {
                if ax::same_gate_tree(ast, rhsp, ax::fromp(ast, lselp.expect("lsel"))) {
                    Some(rhsp)
                } else {
                    None
                }
            }
        };
        let (Some(lfromp), Some(rfromp)) = (lfromp, rfromp) else {
            return false;
        };
        if !ax::same_gate_tree(ast, lfromp, rfromp) {
            return false;
        }
        let lsb_const = |ast: &Ast, s: NodeId| ast.const_data(ax::lsbp(ast, s)).num.to_sint();
        let lstart = lselp.map_or(0, |l| lsb_const(ast, l));
        let rstart = rselp.map_or(0, |r| lsb_const(ast, r));
        let rend =
            rstart + rselp.map_or_else(|| ax::width(ast, rhsp), |r| ast.sel_data(r).width_const);
        // a[i:j] a[j-1:k]
        if rend == lstart {
            return true;
        }
        // a[i:0] a[msb:j]
        rend == ax::width(ast, rfromp) && lstart == 0
    }

    /// `concatMergeable` (V3Const.cpp:1922)
    pub(super) fn concat_mergeable(
        &mut self,
        ast: &mut Ast,
        lhsp: NodeId,
        rhsp: NodeId,
        depth: u32,
    ) -> bool {
        // Determine if {a OP b, c OP d} => {a, c} OP {b, d} is advantageous
        if !self.ctx.opts.fopt("assemble") {
            return false; // opt disabled
        }
        if ast.kind(lhsp) != ast.kind(rhsp) {
            return false;
        }
        if !self.if_concat_mergeable_biop(ast, lhsp) {
            return false;
        }
        if depth > CONCAT_MERGABLE_MAX_DEPTH {
            return false; // As worse case O(n^2) algorithm
        }
        if !is_biop(ast, lhsp) || !is_biop(ast, rhsp) {
            return false;
        }
        let (ll, lr) = (ax::lhsp(ast, lhsp), ax::rhsp(ast, lhsp));
        let (rl, rr) = (ax::lhsp(ast, rhsp), ax::rhsp(ast, rhsp));
        // {a[]&b[], a[]&b[]}
        let lad = self.if_merge_adjacent(ast, ll, rl);
        let rad = self.if_merge_adjacent(ast, lr, rr);
        if lad && rad {
            return true;
        }
        // {a[] & b[]&c[], a[] & b[]&c[]}
        if lad && self.concat_mergeable(ast, lr, rr, depth + 1) {
            return true;
        }
        // {a[]&b[] & c[], a[]&b[] & c[]}
        if rad && self.concat_mergeable(ast, ll, rl, depth + 1) {
            return true;
        }
        // {(a[]&b[])&(c[]&d[]), (a[]&b[])&(c[]&d[])}
        self.concat_mergeable(ast, ll, rl, depth + 1)
            && self.concat_mergeable(ast, lr, rr, depth + 1)
    }

    /// `operandsSameWidth` (V3Const.cpp:1947)
    pub(super) fn operands_same_width(&self, ast: &Ast, lhsp: NodeId, rhsp: NodeId) -> bool {
        ax::width(ast, lhsp) == ax::width(ast, rhsp)
    }

    /// `operandBoolShift` (V3Const.cpp:2908)
    pub(super) fn operand_bool_shift(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // boolean test of AND(const,SHIFTR(x,const)) -> test of AND(SHIFTL(x,const), x)
        if ast.kind(nodep) != K::And {
            return false;
        }
        if !ax::is_const(ast, ax::lhsp(ast, nodep)) {
            return false;
        }
        let shiftp = ax::rhsp(ast, nodep);
        if ast.kind(shiftp) != K::ShiftR {
            return false;
        }
        let sr = ax::rhsp(ast, shiftp);
        if !ax::is_const(ast, sr) {
            return false;
        }
        if (ax::width(ast, nodep) as u32) <= ast.const_data(sr).num.to_uint() {
            return false;
        }
        true
    }

    /// `operandConcatMove` (V3Const.cpp:3082); returns 0 (ok), 1 or 2 (transform number).
    pub(super) fn operand_concat_move_n(&self, ast: &Ast, nodep: NodeId) -> i32 {
        let l = ax::lhsp(ast, nodep);
        let r = ax::rhsp(ast, nodep);
        let ab = ast.kind(l) == K::Concat;
        let bc = ast.kind(r) == K::Concat;
        if !ab && !bc {
            return 0;
        }
        if bc {
            let ap = l;
            let bp = ax::lhsp(ast, r);
            // If a+b == 32,64,96 etc, then we want to have a+b together on LHS
            if (ax::width(ast, ap) + ax::width(ast, bp)) & 31 == 0 {
                return 2; // Transform 2: to abConc
            }
        } else if ax::width(ast, l) & 31 != 0 {
            // Unless lhs is already 32 bits due to above, reorder it
            return 1; // Transform 1: to bcConc
        }
        0 // ok
    }

    /// `operandConcatMove` as the boolean the rule table tests.
    pub(super) fn operand_concat_move(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        self.operand_concat_move_n(ast, nodep) != 0
    }
}
