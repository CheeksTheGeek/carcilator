// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Cast.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Insert `AstCCast` nodes where the C++ integer promotion rules would otherwise
//! produce a wrong width (e.g. `CData x; (QData)(x << 30)`), and `AstNullCheck`
//! around class-handle dereferences.
//!
//! C++-emission-motivated: nearly everything. The casts exist only to defeat C's
//! implicit promotion/sign rules on `CData`/`SData`/`IData`/`QData`; the
//! `NullCheck` insertion and the class `Cond` casts are semantic (null-deref
//! protection and class-handle conversions).

use std::collections::HashSet;

use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, VBasicDTypeKwd, VSigning, Visitor};

use crate::Ctx;
use crate::expr_props::*;
use crate::late_util::{dtype_set_bit_unsized, dtype_table, is_integral_or_packed};

const VL_IDATASIZE: i32 = 32;
const VL_QUADSIZE: i32 = 64;

/// V3Cast.cpp:44 `CastVisitor`.
struct CastVisitor {
    dtt: DTypeTable,
    /// `AstNode::user1()`: node is of known size.
    user1: HashSet<NodeId>,
}

impl CastVisitor {
    fn u1(&self, id: NodeId) -> bool {
        self.user1.contains(&id)
    }
    fn set_u1(&mut self, id: NodeId, v: bool) {
        if v {
            self.user1.insert(id);
        } else {
            self.user1.remove(&id);
        }
    }

    // V3Cast.cpp:55 `insertCast`: we'll insert ABOVE passed node
    fn insert_cast(&mut self, ast: &mut Ast, nodep: NodeId, needsize: i32) {
        let width_min = ast.width_min(nodep);
        let fl = ast.fileline(nodep);
        let (_, relink) = ast.unlink_fr_back(nodep);
        // new AstCCast{fl, nodep, needsize, nodep->widthMin()}
        let castp = ast.new_node(NodeKind::CCast, fl);
        ast.c_cast_data_mut(castp).size = needsize;
        if needsize != 0 {
            let wmin = if width_min == -1 { needsize } else { width_min };
            dtype_set_bit_unsized(
                ast,
                &mut self.dtt,
                castp,
                needsize,
                wmin,
                VSigning::UNSIGNED,
            );
        }
        ast.set_op1p(castp, nodep);
        relink.relink(ast, castp);
        //
        self.ensure_lower32_cast(ast, castp);
        self.set_u1(nodep, true); // Now must be of known size
    }

    // V3Cast.cpp:67
    fn cast_size_width(width: i32) -> i32 {
        if width > VL_IDATASIZE && width <= VL_QUADSIZE {
            VL_QUADSIZE
        } else if width <= 8 {
            8
        } else if width <= 16 {
            16
        } else {
            VL_IDATASIZE
        }
    }
    fn cast_size(ast: &Ast, nodep: NodeId) -> i32 {
        Self::cast_size_width(ast.width(nodep))
    }

    // V3Cast.cpp:79
    fn ensure_cast(&mut self, ast: &mut Ast, nodep: NodeId) {
        let backp = ast.back(nodep).expect("operand has no backp");
        if Self::cast_size(ast, backp) != Self::cast_size(ast, nodep) || !self.u1(nodep) {
            let is_null = ast.kind(nodep) == NodeKind::Const && ast.const_data(nodep).num.is_null();
            if !is_null && !ast.is_string(nodep) && !ast.is_double(nodep) {
                let sz = Self::cast_size(ast, backp);
                self.insert_cast(ast, nodep, sz);
            }
        }
    }

    // V3Cast.cpp:88 `ensureCastValue`
    fn ensure_cast_value(&mut self, ast: &mut Ast, valuep: NodeId, dtypep: NodeId) {
        let Some(dtypep) = ast.skip_refp_opt(dtypep) else {
            return;
        };
        if is_integral_or_packed(ast, dtypep) && ast.width(dtypep) <= VL_QUADSIZE {
            let sz = Self::cast_size_width(ast.width(dtypep));
            self.insert_cast(ast, valuep, sz);
        }
    }

    // V3Cast.cpp:95 `ensureLower32Cast`
    fn ensure_lower32_cast(&mut self, ast: &mut Ast, nodep: NodeId) {
        // If we have uint64 = CAST(uint64(x)) then the upcasting
        // really needs to be CAST(uint64(CAST(uint32(x))).
        // Otherwise a (uint64)(a>b) would return wrong value, as
        // less than has nondeterministic signedness.
        let lhsp = ast.op(nodep, 1).expect("CCast without lhs");
        if ast.is_quad(nodep) && !ast.is_quad(lhsp) && ast.kind(lhsp) != NodeKind::CCast {
            self.insert_cast(ast, lhsp, VL_IDATASIZE);
        }
    }

    // V3Cast.cpp:103 `ensureNullChecked`
    fn ensure_null_checked(&mut self, ast: &mut Ast, nodep: NodeId) {
        let backp = ast.back(nodep);
        if backp.is_none_or(|b| ast.kind(b) != NodeKind::NullCheck) {
            let fl = ast.fileline(nodep);
            let (_, relink) = ast.unlink_fr_back(nodep);
            let np = ast.new_node(NodeKind::NullCheck, fl);
            ast.set_op1p(np, nodep);
            ast.dtype_from(np, nodep);
            relink.relink(ast, np);
        }
    }

    fn visit_triop_common(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let (l, r, t) = (
            ast.op(nodep, 1).unwrap(),
            ast.op(nodep, 2).unwrap(),
            ast.op(nodep, 3).unwrap(),
        );
        let u = self.u1(l) | self.u1(r) | self.u1(t);
        self.set_u1(nodep, u);
        let k = ast.kind(nodep);
        if size_matters_lhs(k) {
            self.ensure_cast(ast, l);
        }
        if size_matters_rhs(k) {
            self.ensure_cast(ast, r);
        }
        if size_matters_ths(k) {
            self.ensure_cast(ast, t);
        }
    }
}

impl Visitor for CastVisitor {
    // V3Cast.cpp:114
    fn visit_node_uniop(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let l = ast.op(nodep, 1).unwrap();
        let u = self.u1(l);
        self.set_u1(nodep, u);
        if size_matters_lhs(ast.kind(nodep)) {
            self.ensure_cast(ast, l);
        }
    }
    // V3Cast.cpp:119
    fn visit_node_biop(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let (l, r) = (ast.op(nodep, 1).unwrap(), ast.op(nodep, 2).unwrap());
        let u = self.u1(l) | self.u1(r);
        self.set_u1(nodep, u);
        let k = ast.kind(nodep);
        if size_matters_lhs(k) {
            self.ensure_cast(ast, l);
        }
        if size_matters_rhs(k) {
            self.ensure_cast(ast, r);
        }
    }
    // V3Cast.cpp:125
    fn visit_cond(&mut self, ast: &mut Ast, nodep: NodeId) {
        // All class types are castable to each other. If they are of different types,
        // a compilation error will be thrown, so an explicit cast is required.
        let class_of = |ast: &Ast, n: NodeId| -> Option<NodeId> {
            let dt = ast.dtype(n)?;
            let s = ast.skip_refp_opt(dt)?;
            (ast.kind(s) == NodeKind::ClassRefDType)
                .then(|| ast.class_ref_d_type_data(s).classp)
                .flatten()
        };
        let (thenp, elsep) = (ast.op(nodep, 2).unwrap(), ast.op(nodep, 3).unwrap());
        let then_class = class_of(ast, thenp);
        let else_class = class_of(ast, elsep);
        let cast_required = matches!((then_class, else_class), (Some(a), Some(b)) if a != b);
        if cast_required {
            let common = class_of(ast, nodep);
            for (slot, cls) in [(2usize, then_class), (3, else_class)] {
                if cls != common {
                    let oldp = ast.op(nodep, slot).unwrap();
                    let fl = ast.fileline(oldp);
                    let (_, relink) = ast.unlink_fr_back(oldp);
                    // new AstCCast{fl, oldp, nodep} (typeFromp)
                    let castp = ast.new_node(NodeKind::CCast, fl);
                    ast.dtype_from(castp, nodep);
                    let w = ast.width(castp);
                    ast.c_cast_data_mut(castp).size = w;
                    ast.set_op1p(castp, oldp);
                    relink.relink(ast, castp);
                }
            }
        }
        self.visit_triop_common(ast, nodep);
    }
    // V3Cast.cpp:152
    fn visit_node_triop(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_triop_common(ast, nodep);
    }
    // V3Cast.cpp:160
    fn visit_node_quadop(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let (l, r, t, f) = (
            ast.op(nodep, 1).unwrap(),
            ast.op(nodep, 2).unwrap(),
            ast.op(nodep, 3).unwrap(),
            ast.op(nodep, 4).unwrap(),
        );
        let u = self.u1(l) | self.u1(r) | self.u1(t) | self.u1(f);
        self.set_u1(nodep, u);
        let k = ast.kind(nodep);
        if size_matters_lhs(k) {
            self.ensure_cast(ast, l);
        }
        if size_matters_rhs(k) {
            self.ensure_cast(ast, r);
        }
        if size_matters_ths(k) {
            self.ensure_cast(ast, t);
        }
        if size_matters_fhs(k) {
            self.ensure_cast(ast, f);
        }
    }
    // V3Cast.cpp:170
    fn visit_c_cast(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.ensure_lower32_cast(ast, nodep);
        self.set_u1(nodep, true);
    }
    // V3Cast.cpp:175, 181, 193
    fn visit_cons_assoc(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_cons_default(ast, nodep);
    }
    fn visit_cons_dyn_array(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_cons_default(ast, nodep);
    }
    fn visit_cons_wildcard(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_cons_default(ast, nodep);
    }
    // V3Cast.cpp:187
    fn visit_cons_struct_item(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let valuep = ast.op(nodep, 2).unwrap();
        if let Some(m) = ast.cons_struct_item_data(nodep).memberp {
            self.ensure_cast_value(ast, valuep, m);
        }
    }
    // V3Cast.cpp:199
    fn visit_expr_stmt(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.set_u1(nodep, true);
    }
    // V3Cast.cpp:203
    fn visit_negate(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let l = ast.op(nodep, 1).unwrap();
        let u = self.u1(l);
        self.set_u1(nodep, u);
        if ast.width_min(l) == 1 && !ast.is_wide(l) {
            // We want to avoid a GCC "converting of negative value" warning
            // from our expansion of
            //    out = {32{a<b}}  =>   out = - (a<b)
            let sz = Self::cast_size(ast, nodep);
            self.insert_cast(ast, l, sz);
        } else if size_matters_lhs(ast.kind(nodep)) {
            self.ensure_cast(ast, l);
        }
    }
    // V3Cast.cpp:215
    fn visit_var_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        let backp = ast.back(nodep);
        let d = ast.var_ref_data(nodep);
        let (access, varp) = (d.access, d.varp);
        let mut do_cast = false;
        if let (true, Some(backp), Some(varp)) = (access == carc_ast::VAccess::READ, backp, varp) {
            let bk = ast.kind(backp);
            let basicp = ast.dtype(varp).and_then(|d| ast.basicp(d));
            let kwd = basicp.map(|b| ast.basic_d_type_data(b).keyword);
            if bk.is_node_expr()
                && bk != NodeKind::CCast
                && !bk.is_node_c_call()
                && bk != NodeKind::CMethodHard
                && bk != NodeKind::SFormatF
                && bk != NodeKind::ArraySel
                && bk != NodeKind::StructSel
                && bk != NodeKind::RedXor
                && kwd.is_some_and(|k| {
                    k != VBasicDTypeKwd::FORK_SYNC
                        && k != VBasicDTypeKwd::PROCESS_REFERENCE
                        && k != VBasicDTypeKwd::EVENT
                })
                && ast.width(backp) != 0
                && Self::cast_size(ast, nodep) != Self::cast_size(ast, varp)
            {
                do_cast = true;
            }
        }
        if do_cast {
            // Cast vars to IData first, else below has upper bits wrongly set
            //  CData x=3; out = (QData)(x<<30);
            let sz = Self::cast_size(ast, nodep);
            self.insert_cast(ast, nodep, sz);
        }
        self.set_u1(nodep, true);
    }
    // V3Cast.cpp:230
    fn visit_const(&mut self, ast: &mut Ast, nodep: NodeId) {
        // Constants are of unknown size if smaller than 33 bits, because
        // we're too lazy to wrap every constant in the universe in
        // ((IData)#).
        let v = ast.is_quad(nodep) || ast.is_wide(nodep) || ast.const_data(nodep).num.is_null();
        self.set_u1(nodep, v);
    }
    // Null dereference protection
    // V3Cast.cpp:238
    fn visit_null_check(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let l = ast.op(nodep, 1).unwrap();
        let u = self.u1(l);
        self.set_u1(nodep, u);
    }
    // V3Cast.cpp:242
    fn visit_c_method_call(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let fromp = ast.op(nodep, 1).unwrap();
        self.ensure_null_checked(ast, fromp);
        self.set_u1(nodep, true);
    }
    fn visit_c_method_hard(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.set_u1(nodep, true);
    }
    fn visit_member_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let fromp = ast.op(nodep, 1).unwrap();
        self.ensure_null_checked(ast, fromp);
        self.set_u1(nodep, true);
    }
    fn visit_struct_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.set_u1(nodep, true);
    }
    // NOPs
    fn visit_var(&mut self, _ast: &mut Ast, _nodep: NodeId) {}
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }
}

impl CastVisitor {
    /// Shared body of the `AstConsAssoc`/`AstConsDynArray`/`AstConsWildcard` visits.
    fn visit_cons_default(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        if let Some(defaultp) = ast
            .op(nodep, 1)
            .filter(|_| ast.kind(nodep) != NodeKind::ConsDynArray)
        {
            self.cons_default_cast(ast, nodep, defaultp);
        } else if ast.kind(nodep) == NodeKind::ConsDynArray {
            // ConsDynArray: op1 sizep, op2 defaultp? resolve by name
            if let Some(defaultp) = crate::late_util::op_named(ast, nodep, "defaultp") {
                self.cons_default_cast(ast, nodep, defaultp);
            }
        }
        self.set_u1(nodep, true);
    }
    fn cons_default_cast(&mut self, ast: &mut Ast, nodep: NodeId, defaultp: NodeId) {
        let sub = ast
            .dtype(nodep)
            .and_then(|d| ast.skip_refp_opt(d))
            .and_then(|s| ast.sub_dtypep(s));
        if let Some(sub) = sub {
            self.ensure_cast_value(ast, defaultp, sub);
        }
    }
}

/// `V3Cast::castAll` (V3Cast.cpp:274).
pub fn cast_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    let dtt = dtype_table(ast, netlist);
    let mut v = CastVisitor {
        dtt,
        user1: HashSet::new(),
    };
    ast.iterate_children(&mut v, netlist);
}
