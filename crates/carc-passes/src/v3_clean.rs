// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Clean.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! For each expression that requires a clean operand (upper bits zero) whose operand is dirty,
//! insert an `AND` with a mask. Resize every expression's dtype to the C++ 32/64/wide storage
//! widths (`widthMin` keeps the original width so RANGE etc. can still see it).
//!
//! C++-emission-motivated: the whole pass. Clean/dirty exists because generated C++ keeps
//! values in `CData`/`SData`/`IData`/`QData`/`VlWide` containers where the bits above the
//! logical width may hold garbage; the storage-width dtype rewrite (`setCppWidth`) is only
//! meaningful to the C++ emitter. Nothing here changes four-state/semantic behavior.
//!
//! Not ported: `m_modp` is only saved/restored by the C++ visitor and never read, so the
//! `AstNodeModule` visit is a plain `iterateChildren`. `UINFO` output is dropped.

use std::collections::{HashMap, HashSet};

use carc_ast::{Ast, DTypeTable, NodeId, NodeKind, V3Number, Visitor};

use crate::Ctx;
use crate::expr_props::*;
use crate::late_util::{dtype_chg_width, dtype_table, new_const_number, op_named};

const VL_IDATASIZE: i32 = 32;
const VL_QUADSIZE: i32 = 64;
const VL_EDATASIZE: i32 = 32;

/// V3Clean.cpp:47 `CleanState`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CleanState {
    Clean,
    Dirty,
}

/// V3Clean.cpp:36 `CleanVisitor`.
struct CleanVisitor {
    dtt: DTypeTable,
    /// `AstNode::user1()`: `CleanState`; absent is `CS_UNKNOWN`.
    user1: HashMap<NodeId, CleanState>,
    /// `AstNode::user2()`: widthMin has been propagated.
    user2: HashSet<NodeId>,
    /// `AstNodeDType::user3p()`: alternative dtype with C size.
    user3p: HashMap<NodeId, NodeId>,
}

impl CleanVisitor {
    // V3Clean.cpp:55 `cppWidth`
    fn cpp_width(ast: &Ast, nodep: NodeId) -> i32 {
        let w = ast.width(nodep);
        if w <= VL_IDATASIZE {
            VL_IDATASIZE
        } else if w <= VL_QUADSIZE {
            VL_QUADSIZE
        } else {
            ast.width_words(nodep) * VL_EDATASIZE
        }
    }

    // V3Clean.cpp:64 `setCppWidth`
    fn set_cpp_width(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.user2.insert(nodep); // Don't resize it again
        let old_dtypep = ast.dtype(nodep).expect("setCppWidth without dtype");
        let width = Self::cpp_width(ast, nodep); // widthMin is unchanged
        if ast.width(old_dtypep) != width {
            // Since any given dtype's cppWidth() is the same, we can just
            // remember one conversion for each, and reuse it
            if let Some(&new_dtypep) = self.user3p.get(&old_dtypep) {
                ast.set_dtype(nodep, Some(new_dtypep));
            } else {
                let wmin = ast.width_min(nodep);
                dtype_chg_width(ast, &mut self.dtt, nodep, width, wmin);
                let new_dtypep2 = ast.dtype(nodep).unwrap();
                assert!(
                    new_dtypep2 != old_dtypep,
                    "Dtype didn't change when width changed"
                );
                self.user3p.insert(old_dtypep, new_dtypep2); // Remember for next time
            }
        }
    }

    // V3Clean.cpp:82 `computeCppWidth`
    fn compute_cpp_width(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.user2.contains(&nodep) || !ast.has_dtype(nodep) {
            return;
        }
        let k = ast.kind(nodep);
        let Some(dt) = ast.dtype(nodep) else { return };
        let skipped = ast.skip_refp_opt(dt);
        let sk = skipped.map(|s| ast.kind(s));
        let excluded = k == NodeKind::Var
            || k.is_node_d_type() // Don't want to change variable widths!
            || k.is_node_sel() // Array selects should reflect variable widths
            || k == NodeKind::SFormatArg // Retain the logical argument type, not storage width
            || matches!(
                sk,
                Some(
                    NodeKind::AssocArrayDType // Or arrays
                        | NodeKind::WildcardArrayDType
                        | NodeKind::DynArrayDType
                        | NodeKind::ClassRefDType
                        | NodeKind::QueueDType
                        | NodeKind::StreamDType
                        | NodeKind::UnpackArrayDType
                        | NodeKind::CoverCrossDType
                        | NodeKind::CoverpointDType
                        | NodeKind::VoidDType
                )
            );
        if excluded {
            return;
        }
        let packed = match (skipped, sk) {
            (Some(s), Some(NodeKind::StructDType)) => Some(ast.struct_d_type_data(s).packed),
            (Some(s), Some(NodeKind::UnionDType)) => Some(ast.union_d_type_data(s).packed),
            _ => None, // not a NodeUOrStructDType
        };
        if packed.unwrap_or(true) {
            self.set_cpp_width(ast, nodep);
        }
    }

    // V3Clean.cpp:107 clean-state accessors
    fn set_clean_state(&mut self, nodep: NodeId, clean: CleanState) {
        self.user1.insert(nodep, clean);
    }
    fn is_clean(&self, ast: &Ast, nodep: NodeId) -> bool {
        match self.user1.get(&nodep) {
            Some(CleanState::Clean) => true,
            Some(CleanState::Dirty) => false,
            None => panic!(
                "Unknown clean state on node: {:?} (node {:?})",
                ast.kind(nodep),
                nodep
            ),
        }
    }
    fn set_clean(&mut self, ast: &mut Ast, nodep: NodeId, is_clean: bool) {
        self.compute_cpp_width(ast, nodep); // Just to be sure it's in widthMin
        let wm = ast.width_min(nodep);
        let whole_uint = wm == VL_IDATASIZE || wm == VL_QUADSIZE || (wm % VL_EDATASIZE) == 0;
        self.set_clean_state(
            nodep,
            if is_clean || whole_uint {
                CleanState::Clean
            } else {
                CleanState::Dirty
            },
        );
    }

    // V3Clean.cpp:127 `insertClean`: we'll insert ABOVE passed node
    fn insert_clean(&mut self, ast: &mut Ast, nodep: NodeId) {
        let (_, relink) = ast.unlink_fr_back(nodep);
        //
        self.compute_cpp_width(ast, nodep);
        let mut mask = V3Number::new(Self::cpp_width(ast, nodep));
        mask.set_mask(ast.width_min(nodep), 0);
        let fl = ast.fileline(nodep);
        let maskp = new_const_number(ast, &mut self.dtt, fl, mask);
        // new AstAnd{fl, AstConst{mask}, nodep}
        let cleanp = ast.new_node(NodeKind::And, fl);
        ast.set_op1p(cleanp, maskp);
        ast.set_op2p(cleanp, nodep);
        ast.dtype_from(cleanp, nodep); // Otherwise the AND normally picks LHS
        relink.relink(ast, cleanp);
    }
    fn ensure_clean(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.compute_cpp_width(ast, nodep);
        if !self.is_clean(ast, nodep) {
            self.insert_clean(ast, nodep);
        }
    }
    fn ensure_clean_and_next(&mut self, ast: &mut Ast, nodep: Option<NodeId>) {
        // Editing list, careful looping!
        let mut argp = nodep;
        while let Some(a) = argp {
            let nextp = ast.next(a);
            if ast.kind(a).is_node_expr() {
                self.ensure_clean(ast, a);
            }
            argp = nextp;
        }
    }

    fn ops(ast: &Ast, nodep: NodeId, n: usize) -> NodeId {
        ast.op(nodep, n).expect("missing operand")
    }

    // V3Clean.cpp:154 `operandBiop`
    fn operand_biop(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.compute_cpp_width(ast, nodep);
        let k = ast.kind(nodep);
        if clean_lhs(k) {
            let l = Self::ops(ast, nodep, 1);
            self.ensure_clean(ast, l);
        }
        if clean_rhs(k) {
            let r = Self::ops(ast, nodep, 2);
            self.ensure_clean(ast, r);
        }
        // no setClean.. must do it in each user routine.
    }
    // V3Clean.cpp:169 `operandQuadop`
    fn operand_quadop(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.compute_cpp_width(ast, nodep);
        let k = ast.kind(nodep);
        for (n, f) in [
            (1usize, clean_lhs as fn(NodeKind) -> bool),
            (2, clean_rhs),
            (3, clean_ths),
            (4, clean_fhs),
        ] {
            if f(k) {
                let o = Self::ops(ast, nodep, n);
                self.ensure_clean(ast, o);
            }
        }
        // no setClean.. must do it in each user routine.
    }

    /// Shared body of the `Cons*` visitors that clean `defaultp()` (V3Clean.cpp:234-248).
    fn visit_cons_with_default(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        if let Some(d) = op_named(ast, nodep, "defaultp") {
            self.ensure_clean(ast, d);
        }
        self.set_clean(ast, nodep, true);
    }
}

impl Visitor for CleanVisitor {
    // V3Clean.cpp:180
    fn visit_node_module(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }
    // V3Clean.cpp:185
    fn visit_node_uniop(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.compute_cpp_width(ast, nodep);
        let k = ast.kind(nodep);
        if clean_lhs(k) {
            let l = Self::ops(ast, nodep, 1);
            self.ensure_clean(ast, l);
        }
        self.set_clean(ast, nodep, clean_out(k));
    }
    // V3Clean.cpp:191
    fn visit_node_biop(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.operand_biop(ast, nodep);
        self.set_clean(ast, nodep, clean_out(ast.kind(nodep)));
    }
    // V3Clean.cpp:195
    fn visit_and(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.operand_biop(ast, nodep);
        let (l, r) = (Self::ops(ast, nodep, 1), Self::ops(ast, nodep, 2));
        let c = self.is_clean(ast, l) || self.is_clean(ast, r);
        self.set_clean(ast, nodep, c);
    }
    // V3Clean.cpp:199
    fn visit_xor(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.operand_biop(ast, nodep);
        let (l, r) = (Self::ops(ast, nodep, 1), Self::ops(ast, nodep, 2));
        let c = self.is_clean(ast, l) && self.is_clean(ast, r);
        self.set_clean(ast, nodep, c);
    }
    // V3Clean.cpp:203
    fn visit_or(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.operand_biop(ast, nodep);
        let (l, r) = (Self::ops(ast, nodep, 1), Self::ops(ast, nodep, 2));
        let c = self.is_clean(ast, l) && self.is_clean(ast, r);
        self.set_clean(ast, nodep, c);
    }
    // V3Clean.cpp:207
    fn visit_node_quadop(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.operand_quadop(ast, nodep);
        self.set_clean(ast, nodep, clean_out(ast.kind(nodep)));
    }
    // V3Clean.cpp:211
    fn visit_expr_stmt(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.compute_cpp_width(ast, nodep);
        let resultp = op_named(ast, nodep, "resultp").expect("ExprStmt without resultp");
        let c = self.is_clean(ast, resultp);
        self.set_clean(ast, nodep, c);
    }
    // V3Clean.cpp:216
    fn visit_node_expr(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.compute_cpp_width(ast, nodep);
        self.set_clean(ast, nodep, clean_out(ast.kind(nodep)));
    }
    // V3Clean.cpp:221
    fn visit_node_assign(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.compute_cpp_width(ast, nodep);
        // AstNodeAssign::cleanRhs() is `true` for every assignment kind (V3AstNodeStmt.h:65).
        let rhsp = op_named(ast, nodep, "rhsp").expect("assign without rhsp");
        self.ensure_clean(ast, rhsp);
    }
    // V3Clean.cpp:226
    fn visit_scope_name(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.set_clean(ast, nodep, true);
    }
    // V3Clean.cpp:229
    fn visit_c_new(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.set_clean(ast, nodep, true);
    }
    // V3Clean.cpp:234 Constructor values are stored, so must be clean
    fn visit_cons_assoc(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_cons_with_default(ast, nodep);
    }
    // V3Clean.cpp:239
    fn visit_cons_dyn_array(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_cons_with_default(ast, nodep);
    }
    // V3Clean.cpp:244
    fn visit_cons_wildcard(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_cons_with_default(ast, nodep);
    }
    // V3Clean.cpp:249
    fn visit_node_cons_item(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let valuep = op_named(ast, nodep, "valuep").expect("ConsItem without valuep");
        self.ensure_clean(ast, valuep);
    }
    // V3Clean.cpp:253
    fn visit_match_masked(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let l = Self::ops(ast, nodep, 1);
        self.ensure_clean(ast, l);
        self.set_clean(ast, nodep, true);
    }
    // V3Clean.cpp:258
    fn visit_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.operand_biop(ast, nodep);
        self.set_clean(ast, nodep, clean_out(ast.kind(nodep)));
    }
    // V3Clean.cpp:262
    fn visit_c_expr_user(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.compute_cpp_width(ast, nodep);
        self.set_clean(ast, nodep, false);
        // We always clean, as we don't trust those pesky users.
        let backp_is_and = ast
            .back(nodep)
            .is_some_and(|b| ast.kind(b) == NodeKind::And);
        if !backp_is_and {
            self.insert_clean(ast, nodep);
        }
        let nodesp = op_named(ast, nodep, "nodesp");
        self.ensure_clean_and_next(ast, nodesp);
    }
    // V3Clean.cpp:270 Nothing to do here
    fn visit_trace_decl(&mut self, _ast: &mut Ast, _nodep: NodeId) {}
    // V3Clean.cpp:271
    fn visit_trace_inc(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let valuep = op_named(ast, nodep, "valuep");
        self.ensure_clean_and_next(ast, valuep);
    }
    // V3Clean.cpp:275 No cleaning, or would loose pointer to enum
    fn visit_typedef(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }
    // V3Clean.cpp:279
    fn visit_param_type_d_type(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }

    // Control flow operators
    // V3Clean.cpp:285
    fn visit_cond(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let (c, t, e) = (
            Self::ops(ast, nodep, 1),
            Self::ops(ast, nodep, 2),
            Self::ops(ast, nodep, 3),
        );
        self.ensure_clean(ast, c);
        let cl = self.is_clean(ast, t) && self.is_clean(ast, e);
        self.set_clean(ast, nodep, cl);
    }
    // V3Clean.cpp:290
    fn visit_loop(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }
    // V3Clean.cpp:291
    fn visit_loop_test(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let c = op_named(ast, nodep, "condp").expect("LoopTest without condp");
        self.ensure_clean(ast, c);
    }
    // V3Clean.cpp:295
    fn visit_node_if(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let c = Self::ops(ast, nodep, 1);
        self.ensure_clean(ast, c);
    }
    // V3Clean.cpp:299
    fn visit_s_format_arg(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let e = op_named(ast, nodep, "exprp");
        self.ensure_clean_and_next(ast, e);
        self.set_clean(ast, nodep, true);
    }
    // V3Clean.cpp:304
    fn visit_s_format_f(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let e = op_named(ast, nodep, "exprsp");
        self.ensure_clean_and_next(ast, e);
        self.set_clean(ast, nodep, true); // generates a string, so not relevant
    }
    // V3Clean.cpp:309
    fn visit_c_stmt(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let n = op_named(ast, nodep, "nodesp");
        self.ensure_clean_and_next(ast, n);
    }
    // V3Clean.cpp:313
    fn visit_c_stmt_user(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let n = op_named(ast, nodep, "nodesp");
        self.ensure_clean_and_next(ast, n);
    }
    // V3Clean.cpp:317
    fn visit_node_c_call(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let a = op_named(ast, nodep, "argsp");
        self.ensure_clean_and_next(ast, a);
        self.set_clean(ast, nodep, true);
    }
    // V3Clean.cpp:322
    fn visit_c_method_hard(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let p = op_named(ast, nodep, "pinsp");
        self.ensure_clean_and_next(ast, p);
        self.set_clean(ast, nodep, clean_out(ast.kind(nodep)));
    }
    // V3Clean.cpp:327
    fn visit_with(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.set_clean(ast, nodep, true);
    }
    // V3Clean.cpp:331
    fn visit_c_return(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        let l = Self::ops(ast, nodep, 1);
        self.ensure_clean(ast, l);
        self.set_clean(ast, nodep, true);
    }
    // V3Clean.cpp:336
    fn visit_intf_ref(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.set_clean(ast, nodep, true); // generates a string, so not relevant
    }

    //--------------------
    // Default: Just iterate
    // V3Clean.cpp:343
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
        self.compute_cpp_width(ast, nodep);
    }
}

/// `V3Clean::cleanAll` (V3Clean.cpp:357).
pub fn clean_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    let dtt = dtype_table(ast, netlist);
    let mut v = CleanVisitor {
        dtt,
        user1: HashMap::new(),
        user2: HashSet::new(),
        user3p: HashMap::new(),
    };
    ast.iterate_children(&mut v, netlist);
}
