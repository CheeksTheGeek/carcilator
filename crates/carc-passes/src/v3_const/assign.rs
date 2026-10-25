// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Assignment rewrites of `ConstVisitor` (V3Const.cpp:2385-2905): `replaceAssignMultiSel`,
//! `replaceAssignSFormatF`, `varNotReferenced`, `replaceNodeAssign`.

#![allow(clippy::if_same_then_else)]
use carc_ast::{Ast, NodeId, NodeKind as K, VAccess, VLifetime, VVarType};
use carc_util::FileLineId;

use super::CONCAT_ASSIGN_MAX_RHS_NODES;
use super::ConstVisitor;
use super::astx as ax;
use super::purity::is_pure;

/// `new AstVarRef{fl, varp, access}`
pub(super) fn new_var_ref(ast: &mut Ast, fl: FileLineId, varp: NodeId, access: VAccess) -> NodeId {
    let id = ast.new_node(K::VarRef, fl);
    let name = ast.var_data(varp).name.clone();
    {
        let d = ast.var_ref_data_mut(id);
        d.varp = Some(varp);
        d.access = access;
        d.name = name;
    }
    ast.dtype_from(id, varp);
    id
}

/// `cloneType(lhsp, rhsp)`: a new assignment of the same flavor (V3AstNodeStmt.h:1490-1577);
/// the intra-assignment timing control is cloned for every flavor except `AssignForce`.
pub(super) fn clone_type(ast: &mut Ast, nodep: NodeId, lhsp: NodeId, rhsp: NodeId) -> NodeId {
    let kind = ast.kind(nodep);
    let fl = ast.fileline(nodep);
    let timing = if kind == K::AssignForce {
        None
    } else {
        ax::opt(ast, nodep, "timingControlp")
    };
    let controlp = timing.map(|t| ast.clone_tree(t, false));
    let newp = ast.new_node(kind, fl);
    ast.set_op(newp, ax::op_slot(kind, "rhsp"), rhsp);
    ast.set_op(newp, ax::op_slot(kind, "lhsp"), lhsp);
    if let Some(c) = controlp {
        ast.set_op(newp, ax::op_slot(kind, "timingControlp"), c);
    }
    ast.dtype_from(newp, lhsp);
    newp
}

impl ConstVisitor<'_> {
    /// `V3UniqueNames::get(name)` with the suffix counter of `m_concswapNames`.
    fn concswap_name(&mut self, ast: &Ast, nodep: NodeId) -> String {
        let key = super::visits::uncached_hash(ast, nodep);
        let num = self.concswap_mult.entry(key.clone()).or_insert(0);
        let n = *num;
        *num += 1;
        let mut result = String::new();
        if !self.concswap_prefix.is_empty() {
            result.push_str(&self.concswap_prefix);
            result.push('_');
        }
        result.push_str(&key);
        result.push_str("__");
        result.push_str(&n.to_string());
        result
    }

    /// `new AstVar{fl, BLOCKTEMP, name, dtypep}` added to `m_modp`, STATIC_EXPLICIT
    fn new_temp_var(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        name: String,
        dtypep: Option<NodeId>,
    ) -> NodeId {
        let varp = ast.new_node(K::Var, fl);
        {
            let d = ast.var_data_mut(varp);
            d.name = name.clone();
            d.orig_name = name;
            d.var_type = VVarType::BLOCKTEMP;
            // Static, as read right after written, also in a fork
            d.lifetime = VLifetime::STATIC_EXPLICIT;
        }
        ast.set_dtype(varp, dtypep);
        self.add_stmtsp(ast, varp);
        varp
    }

    /// `m_modp->addStmtsp(nodep)`
    fn add_stmtsp(&mut self, ast: &mut Ast, nodep: NodeId) {
        let modp = self.modp.expect("Not under module");
        let slot = ax::op_slot(ast.kind(modp), "stmtsp");
        ast.add_op(modp, slot, nodep);
    }

    /// `replaceAssignMultiSel` (V3Const.cpp:2385)
    pub(super) fn replace_assign_multi_sel(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // Multiple assignments to sequential bits can be concated
        // ASSIGN(SEL(a),aq), ASSIGN(SEL(a+1),bq) -> ASSIGN(SEL(a:b),CONCAT(aq,bq)
        // Skip if we're not const'ing an entire module (IE doing only one assign, etc)
        if self.modp.is_none() {
            return false;
        }
        let sel1p = ax::lhsp(ast, nodep);
        if ast.kind(sel1p) != K::Sel {
            return false;
        }
        let Some(nextp) = ast.next(nodep) else {
            return false;
        };
        if !ast.kind(nextp).is_group(carc_ast::Group::NodeAssign) {
            return false;
        }
        if ast.kind(nodep) != ast.kind(nextp) {
            return false;
        }
        let sel2p = ax::lhsp(ast, nextp);
        if ast.kind(sel2p) != K::Sel {
            return false;
        }
        let varref1p = ax::fromp(ast, sel1p);
        if ast.kind(varref1p) != K::VarRef {
            return false;
        }
        let varref2p = ax::fromp(ast, sel2p);
        if ast.kind(varref2p) != K::VarRef {
            return false;
        }
        if !ax::same_gate_tree(ast, varref1p, varref2p) {
            return false;
        }
        let con1p = ax::lsbp(ast, sel1p);
        if !ax::is_const(ast, con1p) {
            return false;
        }
        let con2p = ax::lsbp(ast, sel2p);
        if !ax::is_const(ast, con2p) {
            return false;
        }
        let var1 = ax::varref_varp(ast, varref1p).expect("Unlinked VarRef");
        let var2 = ax::varref_varp(ast, varref2p).expect("Unlinked VarRef");
        // We need to make sure there's no self-references involved in either
        // assignment.  For speed, we only look 3 deep, then give up.
        let r1 = ax::rhsp(ast, nodep);
        let r2 = ax::rhsp(ast, nextp);
        if !self.var_not_referenced(ast, Some(r1), var1, 0) {
            return false;
        }
        if !self.var_not_referenced(ast, Some(r2), var2, 0) {
            return false;
        }
        // If a variable is marked split_var, access to the variable should not be merged.
        if ast.var_data(var1).attr_split_var || ast.var_data(var2).attr_split_var {
            return false;
        }
        // Swap?
        let c1s = ax::const_to_sint(ast, con1p);
        let c2s = ax::const_to_sint(ast, con2p);
        let w1 = ax::width(ast, sel1p);
        let w2 = ax::width(ast, sel2p);
        if c1s != c2s + w2 && c2s != c1s + w1 {
            return false;
        }
        let lsb_first_assign = ax::const_to_uint(ast, con1p) < ax::const_to_uint(ast, con2p);
        let rhs1p = ast.unlink_fr_back_nolink(r1);
        let rhs2p = ast.unlink_fr_back_nolink(r2);
        let fl1 = ast.fileline(sel1p);
        let rfl = ast.fileline(rhs1p);
        let var_ref = ast.unlink_fr_back_nolink(varref1p);
        let (lsb, selw) = if lsb_first_assign {
            (c1s, w1 + w2)
        } else {
            (c2s, w1 + w2)
        };
        let sel = self.mk.sel_lsb(ast, fl1, var_ref, lsb, selw, 0);
        let concat = if lsb_first_assign {
            self.mk.expr(ast, K::Concat, rfl, &[rhs2p, rhs1p])
        } else {
            self.mk.expr(ast, K::Concat, rfl, &[rhs1p, rhs2p])
        };
        let newp = clone_type(ast, nodep, sel, concat);
        ast.replace_with(nodep, newp); // dypep intentionally changing
        ast.push_deletep(nodep);
        let nx = ast.unlink_fr_back_nolink(nextp);
        ast.push_deletep(nx);
        true
    }

    /// `replaceAssignSFormatF` (V3Const.cpp:2444)
    pub(super) fn replace_assign_s_format_f(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        // Rewrite 'x = sformatf(...)' into 'sformat(x, ...)'
        if ast.kind(nodep) != K::Assign {
            return false;
        }
        let lhsp = ax::lhsp(ast, nodep);
        if ast.kind(lhsp) != K::VarRef {
            return false;
        }
        let fmtp = ax::rhsp(ast, nodep);
        if ast.kind(fmtp) != K::SFormatF {
            return false;
        }
        let lhsp = ast.unlink_fr_back_nolink(lhsp);
        let fmtp = ast.unlink_fr_back_nolink(fmtp);
        let fl = ast.fileline(nodep);
        let newp = ast.new_node(K::SFormat, fl);
        ast.set_op(newp, ax::op_slot(K::SFormat, "fmtp"), fmtp);
        ast.set_op(newp, ax::op_slot(K::SFormat, "lhsp"), lhsp);
        ast.replace_with(nodep, newp);
        ast.push_deletep(nodep);
        true
    }

    /// `varNotReferenced` (V3Const.cpp:2460)
    pub(super) fn var_not_referenced(
        &self,
        ast: &Ast,
        nodep: Option<NodeId>,
        varp: NodeId,
        level: i32,
    ) -> bool {
        // Return true if varp never referenced under node.
        // Return false if referenced, or tree too deep to be worth it, or side effects
        let Some(nodep) = nodep else { return true };
        if level > 2 {
            return false;
        }
        if !is_pure(ast, nodep) {
            return false; // For example a $fgetc can't be reordered
        }
        if ast.kind(nodep).is_group(carc_ast::Group::NodeVarRef)
            && ax::varref_varp(ast, nodep) == Some(varp)
        {
            return false;
        }
        self.var_not_referenced(ast, ast.next(nodep), varp, level + 1)
            && (1..=4).all(|n| self.var_not_referenced(ast, ast.op(nodep, n), varp, level + 1))
    }

    /// `replaceNodeAssign` (V3Const.cpp:2474).  The stream/aggregate-lowering branches
    /// (C++ 2628-2898 except `replaceAssignMultiSel`/`replaceAssignSFormatF`) are not ported;
    /// assignments they would transform are left untouched.
    pub(super) fn replace_node_assign(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        let lhsp = ax::lhsp(ast, nodep);
        let rhsp = ax::rhsp(ast, nodep);
        let kind = ast.kind(nodep);
        if ast.kind(lhsp) == K::VarRef
            && ast.kind(rhsp) == K::VarRef
            && same_no_lvalue(ast, lhsp, rhsp)
            && kind != K::AssignDly
        {
            // X = X.  Quite pointless, though X <= X may override another earlier assignment
            if kind == K::AssignW {
                if !self.ctx.opts.pedantic {
                    self.v3error(
                        ast,
                        nodep,
                        "Wire inputs its own output, creating circular logic (wire x=x)",
                    );
                }
                return false; // Don't delete the assign, or V3Gate will freak out
            }
            let n = ast.unlink_fr_back_nolink(nodep);
            ast.push_deletep(n);
            return true;
        } else if self.do_v && ast.kind(lhsp) == K::Concat {
            return self.split_concat_assign(ast, nodep);
        } else if self.do_v
            && (matches!(
                ast.kind(rhsp),
                K::StreamR | K::StreamL | K::CvtPackedToArray
            ) || matches!(ast.kind(lhsp), K::StreamR | K::StreamL))
        {
            // Not ported: stream-operator and fixed-aggregate lowering (V3Const.cpp:2628-2898)
            return false;
        } else if self.do_v && self.replace_assign_multi_sel(ast, nodep) {
            return true;
        } else if self.replace_assign_s_format_f(ast, nodep) {
            return true;
        }
        false
    }

    /// The `m_doV && VN_IS(nodep->lhsp(), Concat)` branch of `replaceNodeAssign`
    /// (V3Const.cpp:2486-2626).
    fn split_concat_assign(&mut self, ast: &mut Ast, nodep: NodeId) -> bool {
        let kind = ast.kind(nodep);
        let rhsp0 = ax::rhsp(ast, nodep);
        let lhsp0 = ax::lhsp(ast, nodep);
        let mut need_temp = false;
        // A blocking assignment with an intra-assignment timing control evaluates its value,
        // then waits once (IEEE 1800-2023 9.4.5), here to assign a temporary for the parts
        let waits = kind == K::Assign && ax::opt(ast, nodep, "timingControlp").is_some();
        // Splitting copies the RHS once per part, so a large RHS would make the tree
        // grow with the product of the number of parts and the RHS size
        let need_temp_pure = !is_pure(ast, rhsp0)
            || waits
            || ax::is_larger_than(ast, rhsp0, CONCAT_ASSIGN_MAX_RHS_NODES as i32);
        if self.warn && kind != K::AssignDly && !need_temp_pure {
            // Is same var on LHS and RHS?
            let mut lhs_vars = std::collections::HashSet::new();
            ax::exists(ast, lhsp0, &mut |a, n| {
                if a.kind(n) == K::VarRef {
                    lhs_vars.insert(ax::varref_varp(a, n).expect("Unlinked VarRef"));
                }
                false
            });
            ax::exists(ast, rhsp0, &mut |a, n| {
                if a.kind(n) == K::VarRef
                    && lhs_vars.contains(&ax::varref_varp(a, n).expect("Unlinked VarRef"))
                {
                    need_temp = true;
                }
                false
            });
        }
        if need_temp_pure {
            // if the RHS is impure or large we need to create a temporary variable for it,
            // because further handling involves copying of the RHS.
            // ASSIGN(CONCAT(lc1,lc2),rhs) -> ASSIGN(temp,rhs),
            //                                ASSIGN(lc1,SEL(temp,{size1})),
            //                                ASSIGN(lc2,SEL(temp,{size2}))
            let rhsp = ast.unlink_fr_back_nolink(rhsp0);
            let rfl = ast.fileline(rhsp);
            let name = self.concswap_name(ast, rhsp);
            let dt = ast.dtype(rhsp);
            let temp_pure = self.new_temp_var(ast, rfl, name, dt);
            let temp_ref = new_var_ref(ast, rfl, temp_pure, VAccess::WRITE);
            let asnp = if kind == K::AssignDly {
                let a = ast.new_node(K::Assign, ast.fileline(nodep));
                ast.set_op(a, ax::op_slot(K::Assign, "rhsp"), rhsp);
                ast.set_op(a, ax::op_slot(K::Assign, "lhsp"), temp_ref);
                ast.dtype_from(a, temp_ref);
                a
            } else {
                clone_type(ast, nodep, temp_ref, rhsp)
            };
            ast.add_here_this_as_next(nodep, asnp);
            let rd = new_var_ref(ast, rfl, temp_pure, VAccess::READ);
            ast.set_op(nodep, ax::op_slot(kind, "rhsp"), rd);
            // Only the assignment of the temporary waits
            if waits && let Some(t) = ax::opt(ast, nodep, "timingControlp") {
                let t = ast.unlink_fr_back_nolink(t);
                ast.push_deletep(t);
            }
        }
        // The NBA evaluates its intra-assignment delay as it executes (IEEE 1800-2023 4.9.4),
        // so once for the NBAs to all parts
        let delayp = if kind == K::AssignDly {
            ax::opt(ast, nodep, "timingControlp").filter(|t| ast.kind(*t) == K::Delay)
        } else {
            None
        };
        if let Some(delayp) = delayp {
            let dl = ax::lhsp(ast, delayp);
            if !is_pure(ast, dl) {
                let flp = ast.fileline(nodep);
                let valuep = ast.unlink_fr_back_nolink(dl);
                let name = self.concswap_name(ast, valuep);
                let dt = ast.dtype(valuep);
                let tempp = self.new_temp_var(ast, flp, name, dt);
                let w = new_var_ref(ast, flp, tempp, VAccess::WRITE);
                let a = ast.new_node(K::Assign, flp);
                ast.set_op(a, ax::op_slot(K::Assign, "rhsp"), valuep);
                ast.set_op(a, ax::op_slot(K::Assign, "lhsp"), w);
                ast.dtype_from(a, w);
                ast.add_here_this_as_next(nodep, a);
                let r = new_var_ref(ast, flp, tempp, VAccess::READ);
                ast.set_op(delayp, ax::op_slot(K::Delay, "lhsp"), r);
            }
        }
        // Unlink the stuff
        let concp0 = ax::lhsp(ast, nodep);
        let lc1p = ast.unlink_fr_back_nolink(ax::lhsp(ast, concp0));
        let lc2p = ast.unlink_fr_back_nolink(ax::rhsp(ast, concp0));
        let conp = ast.unlink_fr_back_nolink(concp0);
        let rhsp = ast.unlink_fr_back_nolink(ax::rhsp(ast, nodep));
        let rhs2p = ast.clone_tree(rhsp, false);
        // Calc widths
        let lsb2 = 0;
        let msb2 = lsb2 + ax::width(ast, lc2p) - 1;
        let lsb1 = msb2 + 1;
        let msb1 = lsb1 + ax::width(ast, lc1p) - 1;
        assert_eq!(msb1, ax::width(ast, conp) - 1, "Width calc mismatch");
        // Form ranges
        let cfl = ast.fileline(conp);
        let sel1p = self.mk.sel_lsb(ast, cfl, rhsp, lsb1, msb1 - lsb1 + 1, 0);
        let sel2p = self.mk.sel_lsb(ast, cfl, rhs2p, lsb2, msb2 - lsb2 + 1, 0);
        // Make new assigns of same flavor as old one
        let newp: NodeId;
        if !need_temp {
            let asn1ap = clone_type(ast, nodep, lc1p, sel1p);
            let asn2ap = clone_type(ast, nodep, lc2p, sel2p);
            ast.dtype_from(asn1ap, sel1p);
            ast.dtype_from(asn2ap, sel2p);
            newp = ast.add_next(Some(asn1ap), asn2ap);
        } else {
            assert!(self.modp.is_some(), "Not under module");
            assert!(
                self.global_pass,
                "Should not reach here when not invoked on whole AstNetlist"
            );
            // We could create just one temp variable, but we'll get better optimization
            // if we make one per term.
            let f1 = ast.fileline(sel1p);
            let f2 = ast.fileline(sel2p);
            let n1 = self.concswap_name(ast, sel1p);
            let n2 = self.concswap_name(ast, sel2p);
            let temp1p = self.new_logic_packed_var(ast, f1, n1, msb1 - lsb1 + 1);
            let temp2p = self.new_logic_packed_var(ast, f2, n2, msb2 - lsb2 + 1);
            let t1w = new_var_ref(ast, f1, temp1p, VAccess::WRITE);
            let t2w = new_var_ref(ast, f2, temp2p, VAccess::WRITE);
            let asn1ap = clone_type(ast, nodep, t1w, sel1p);
            let asn2ap = clone_type(ast, nodep, t2w, sel2p);
            let t1r = new_var_ref(ast, f1, temp1p, VAccess::READ);
            let t2r = new_var_ref(ast, f2, temp2p, VAccess::READ);
            let asn1bp = clone_type(ast, nodep, lc1p, t1r);
            let asn2bp = clone_type(ast, nodep, lc2p, t2r);
            ast.dtype_from(asn1ap, temp1p);
            ast.dtype_from(asn1bp, temp1p);
            ast.dtype_from(asn2ap, temp2p);
            ast.dtype_from(asn2bp, temp2p);
            // This order matters
            let mut head = asn1ap;
            for n in [asn2ap, asn1bp, asn2bp] {
                head = ast.add_next(Some(head), n);
            }
            newp = head;
        }
        ast.add_next_here(nodep, newp);
        // Cleanup
        let n = ast.unlink_fr_back_nolink(nodep);
        ast.push_deletep(n);
        ast.push_deletep(conp);
        // Further reduce, either node may have more reductions.
        true
    }

    /// `new AstVar{fl, BLOCKTEMP, name, VFlagLogicPacked{}, width}` added to `m_modp`
    fn new_logic_packed_var(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        name: String,
        width: i32,
    ) -> NodeId {
        let varp = ast.new_node(K::Var, fl);
        {
            let d = ast.var_data_mut(varp);
            d.name = name.clone();
            d.orig_name = name;
            d.var_type = VVarType::BLOCKTEMP;
        }
        self.mk
            .set_logic_sized(ast, varp, width, carc_ast::VSigning::UNSIGNED);
        self.add_stmtsp(ast, varp);
        varp
    }
}

/// `AstVarRef::sameNoLvalue` (V3AstInlines.h:205).  Without a `VarScope` the C++ compares
/// `selfPointer()`s, which are empty before V3Scope/V3Descope, making the result false.
fn same_no_lvalue(ast: &Ast, a: NodeId, b: NodeId) -> bool {
    match ast.var_ref_data(a).var_scopep {
        Some(vs) => Some(vs) == ast.var_ref_data(b).var_scopep,
        None => false,
    }
}
