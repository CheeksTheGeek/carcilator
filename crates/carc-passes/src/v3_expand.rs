// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Expand.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Expands the `verilated.h` macros into RTL micro operations: wide assignments become one
//! assignment per 32-bit word (`WordSel`), narrow `Sel`/`Concat`/`Replicate`/`Extend`/reductions
//! become shift-and-mask trees, and selects out of wide values become word-indexed shifts. All
//! of it exists so later passes (V3Subst, V3Const) can see inside the values.
//!
//! C++-emission-motivated: the whole pass. It splits a wide value (`VlWide<N>`, an array of
//! `EData` words that C++ cannot operate on with plain operators) into words, inserts `CCast`
//! for quad/long conversions, and uses the 32-bit `EData` word size (`VL_EDATASIZE`) as the
//! unit of every shift amount and mask. Nothing here changes four-state semantics (four-state
//! numbers are rejected as unsupported).
//!
//! Not ported / approximated:
//! * `V3Const::constifyEditCpp` is the identity placeholder in `v3_const.rs` until lane
//!   p4-const lands. Every call site below uses it exactly where V3Expand.cpp does, so the
//!   folds the reference performs (`newWordGrabShift`, `tryFold`, the whole-`CFunc` eager fold)
//!   are missing; tests whose reference needs them are `#[ignore = "needs V3Const"]`.
//! * `v3warn(E_UNSUPPORTED, "4-state numbers in this context")` is a panic (it is marked
//!   `LCOV_EXCL_LINE // impossible?` upstream).
//! * `AstNode::user1()` is copied by `clone()` in Verilator (the default copy constructor
//!   copies `m_user1u` and its generation counter); `clone_pure` here copies the user1 mark of
//!   the original onto each cloned node so already-processed nodes are not re-expanded.
//! * `cloneTreePure`'s purity check is not re-run (the callers already test `isImpure`).

use std::collections::HashSet;

use carc_ast::{
    Ast, DTypeTable, NodeId, NodeKind, V3Number, VAccess, VBasicDTypeKwd, VSigning, VVarType,
    Visitor,
};

use carc_util::FileLineId;

use crate::Ctx;
use crate::late_util::{
    dtype_chg_width, dtype_chg_width_signed, dtype_set_bit_unsized, dtype_table, is_pure,
    new_assign, new_const_number, new_const_u32, new_const_widthed, new_var, new_var_ref, op_named,
};
use crate::v3_const::constify_edit_cpp;
use crate::v3_premit::{exists_node, sc_var_recurse};

const VL_EDATASIZE: i32 = 32;
const VL_QUADSIZE: i32 = 64;
const VL_EDATASIZE_LOG2: u32 = 5;

/// `VL_BITWORD_E`.
fn vl_bitword_e(bit: u32) -> u32 {
    bit >> VL_EDATASIZE_LOG2
}
/// `VL_BITBIT_E`.
fn vl_bitbit_e(bit: u32) -> u32 {
    bit & (VL_EDATASIZE as u32 - 1)
}
/// `VL_MASK_E` (verilatedos.h `VL_MASK_I`).
fn vl_mask_e(nbits: i32) -> u32 {
    let b = (nbits as u32) & (VL_EDATASIZE as u32 - 1);
    if b != 0 { (1u32 << b) - 1 } else { !0 }
}

// V3Expand.cpp:45 FOR_EACH_EXPAND_PATTERN, in the same (sorted) order.
const ASSIGN_AND: usize = 0;
const ASSIGN_ARRAYSEL: usize = 1;
const ASSIGN_CONCAT: usize = 2;
const ASSIGN_COND: usize = 3;
const ASSIGN_CONST: usize = 4;
const ASSIGN_EXTEND: usize = 5;
const ASSIGN_NOT: usize = 6;
const ASSIGN_OR: usize = 7;
const ASSIGN_REPLICATE: usize = 8;
const ASSIGN_SEL_ALIGNED: usize = 9;
const ASSIGN_SEL_UNALIGNED: usize = 10;
const ASSIGN_SHIFTL: usize = 11;
const ASSIGN_SHIFTR: usize = 12;
const ASSIGN_TO_SEL_CONST_NARROW: usize = 13;
const ASSIGN_TO_SEL_CONST_WIDE: usize = 14;
const ASSIGN_TO_SEL_VAR_NARROW: usize = 15;
const ASSIGN_TO_SEL_VAR_WIDE_ONE_BIT: usize = 16;
const ASSIGN_VARREF: usize = 17;
const ASSIGN_XOR: usize = 18;
const CONCAT: usize = 19;
const REDAND_TO_EQ: usize = 20;
const REDOR_TO_NEQ: usize = 21;
const REPLICATE: usize = 22;
const REPLICATE_ONE_BIT: usize = 23;
const SEL_FROM_NARROW: usize = 24;
const SEL_FROM_WIDE: usize = 25;
const WORDIZE_EQ: usize = 26;
const WORDIZE_NEQ: usize = 27;
const WORDIZE_REDAND: usize = 28;
const WORDIZE_REDOR: usize = 29;
const WORDIZE_REDXOR: usize = 30;
const PATTERN_NAMES: [&str; 31] = [
    "ASSIGN_AND",
    "ASSIGN_ARRAYSEL",
    "ASSIGN_CONCAT",
    "ASSIGN_COND",
    "ASSIGN_CONST",
    "ASSIGN_EXTEND",
    "ASSIGN_NOT",
    "ASSIGN_OR",
    "ASSIGN_REPLICATE",
    "ASSIGN_SEL_ALIGNED",
    "ASSIGN_SEL_UNALIGNED",
    "ASSIGN_SHIFTL",
    "ASSIGN_SHIFTR",
    "ASSIGN_TO_SEL_CONST_NARROW",
    "ASSIGN_TO_SEL_CONST_WIDE",
    "ASSIGN_TO_SEL_VAR_NARROW",
    "ASSIGN_TO_SEL_VAR_WIDE_ONE_BIT",
    "ASSIGN_VARREF",
    "ASSIGN_XOR",
    "CONCAT",
    "REDAND_TO_EQ",
    "REDOR_TO_NEQ",
    "REPLICATE",
    "REPLICATE_ONE_BIT",
    "SEL_FROM_NARROW",
    "SEL_FROM_WIDE",
    "WORDIZE_EQ",
    "WORDIZE_NEQ",
    "WORDIZE_REDAND",
    "WORDIZE_REDOR",
    "WORDIZE_REDXOR",
];

//######################################################################
// Find nodes with side effects, to mark as non-expandable (V3Expand.cpp:107 ExpandOkVisitor)

/// `ExpandOkVisitor::visit(AstNode*)`: returns whether `nodep` or anything under it is impure
/// and records the impure nodes (`user2`) in `impure`.
fn expand_ok_visit(ast: &Ast, nodep: NodeId, impure: &mut HashSet<NodeId>) -> bool {
    let mut self_impure = !is_pure(ast, nodep);
    for n in 1..=4 {
        let mut cur = ast.op(nodep, n);
        while let Some(c) = cur {
            self_impure |= expand_ok_visit(ast, c, impure);
            cur = ast.next(c);
        }
    }
    if self_impure {
        impure.insert(nodep);
    }
    self_impure
}

//######################################################################
// Expand state, as a visitor of each AstNode (V3Expand.cpp:138)

struct ExpandVisitor<'a> {
    ctx: &'a mut Ctx,
    dtt: DTypeTable,
    // NODE STATE
    user1: HashSet<NodeId>,  // Processed
    impure: HashSet<NodeId>, // user2: see expand_ok_visit
    // STATE - for current visit position (use VL_RESTORER)
    stmtp: Option<NodeId>,
    // STATE - across all visitors
    funcp: Option<NodeId>,
    stat_impure: f64,
    stat_wides: f64,
    stat_wide_words: f64,
    stat_wide_limited: f64,
    stat_temps: f64,
    stat_patterns: [f64; 31],
    // STATE - for current function
    n_tmps: usize,
    // options
    expand_limit: i64,
    const_eager: bool,
}

impl ExpandVisitor<'_> {
    // ---- tiny helpers -------------------------------------------------------------------
    fn u1_set_once(&mut self, id: NodeId) -> bool {
        !self.user1.insert(id)
    }

    fn o(ast: &Ast, id: NodeId, n: usize) -> NodeId {
        ast.op(id, n).expect("missing operand")
    }

    fn is_const(ast: &Ast, id: NodeId) -> bool {
        ast.kind(id) == NodeKind::Const
    }

    fn const_u32(ast: &Ast, id: NodeId) -> u32 {
        ast.const_data(id).num.to_uint()
    }

    fn fourstate_or_no_dtype(ast: &Ast, id: NodeId) -> bool {
        match ast.dtype(id) {
            None => true,
            Some(dt) => ast.skip_refp(dt).is_none_or(|s| ast.is_fourstate_dtype(s)),
        }
    }

    /// `AstNode::cloneTree(cloneNext, true)` including the copy of the `user1` mark that the
    /// C++ default copy constructor performs.
    fn clone_pure(&mut self, ast: &mut Ast, id: NodeId, clone_next: bool) -> NodeId {
        let c = ast.clone_tree(id, clone_next);
        self.copy_user1(ast, id, clone_next);
        c
    }
    fn copy_user1(&mut self, ast: &Ast, id: NodeId, follow_next: bool) {
        let mut cur = Some(id);
        while let Some(n) = cur {
            if self.user1.contains(&n)
                && let Some(c) = ast.clonep(n)
            {
                self.user1.insert(c);
            }
            for i in 1..=4 {
                if let Some(f) = ast.op(n, i) {
                    self.copy_user1(ast, f, true);
                }
            }
            cur = if follow_next { ast.next(n) } else { None };
        }
    }

    // ---- node constructors (V3AstNodeExpr.h) ---------------------------------------------
    fn c32(&mut self, ast: &mut Ast, fl: FileLineId, v: u32) -> NodeId {
        new_const_u32(ast, &mut self.dtt, fl, v)
    }
    /// `new AstConst{fl, AstConst::SizedEData{}, num}` (V3AstNodeExpr.h:1091).
    fn sized_edata(&mut self, ast: &mut Ast, fl: FileLineId, num: u64) -> NodeId {
        let c = ast.new_node(NodeKind::Const, fl);
        let mut n = V3Number::new(VL_EDATASIZE);
        n.set_quad(num);
        ast.const_data_mut(c).num = n;
        // dtypeSetBitSized(VL_EDATASIZE, UNSIGNED)
        dtype_set_bit_unsized(
            ast,
            &mut self.dtt,
            c,
            VL_EDATASIZE,
            VL_EDATASIZE,
            VSigning::UNSIGNED,
        );
        c
    }
    fn const_num(&mut self, ast: &mut Ast, fl: FileLineId, n: V3Number) -> NodeId {
        new_const_number(ast, &mut self.dtt, fl, n)
    }
    /// Binary node whose constructor does `dtypeFrom(lhsp)` (And/Or/Xor/Add/Sub).
    fn mk_biop(
        &mut self,
        ast: &mut Ast,
        kind: NodeKind,
        fl: FileLineId,
        l: NodeId,
        r: NodeId,
    ) -> NodeId {
        let n = ast.new_node(kind, fl);
        ast.set_op1p(n, l);
        ast.set_op2p(n, r);
        ast.dtype_from(n, l);
        n
    }
    fn and(&mut self, ast: &mut Ast, fl: FileLineId, l: NodeId, r: NodeId) -> NodeId {
        self.mk_biop(ast, NodeKind::And, fl, l, r)
    }
    fn or(&mut self, ast: &mut Ast, fl: FileLineId, l: NodeId, r: NodeId) -> NodeId {
        self.mk_biop(ast, NodeKind::Or, fl, l, r)
    }
    fn xor(&mut self, ast: &mut Ast, fl: FileLineId, l: NodeId, r: NodeId) -> NodeId {
        self.mk_biop(ast, NodeKind::Xor, fl, l, r)
    }
    fn add(&mut self, ast: &mut Ast, fl: FileLineId, l: NodeId, r: NodeId) -> NodeId {
        self.mk_biop(ast, NodeKind::Add, fl, l, r)
    }
    fn sub(&mut self, ast: &mut Ast, fl: FileLineId, l: NodeId, r: NodeId) -> NodeId {
        self.mk_biop(ast, NodeKind::Sub, fl, l, r)
    }
    /// Eq/Neq/Gte: `dtypeSetBitOrLogic(isFourstateOrNoDtype(lhsp, rhsp))`.
    fn mk_cmp(
        &mut self,
        ast: &mut Ast,
        kind: NodeKind,
        fl: FileLineId,
        l: NodeId,
        r: NodeId,
    ) -> NodeId {
        let n = ast.new_node(kind, fl);
        ast.set_op1p(n, l);
        ast.set_op2p(n, r);
        let four = Self::fourstate_or_no_dtype(ast, l) || Self::fourstate_or_no_dtype(ast, r);
        let kwd = if four {
            VBasicDTypeKwd::LOGIC
        } else {
            VBasicDTypeKwd::BIT
        };
        let dt = self.dtt.find_basic(ast, fl, kwd);
        ast.set_dtype(n, Some(dt));
        n
    }
    /// `AstShiftL`/`AstShiftR` constructors (V3AstNodeExpr.h:4172, 4234).
    fn mk_shift(
        &mut self,
        ast: &mut Ast,
        kind: NodeKind,
        fl: FileLineId,
        l: NodeId,
        r: NodeId,
        setwidth: i32,
    ) -> NodeId {
        let n = ast.new_node(kind, fl);
        ast.set_op1p(n, l);
        ast.set_op2p(n, r);
        let four = Self::fourstate_or_no_dtype(ast, l) || Self::fourstate_or_no_dtype(ast, r);
        let info = ast
            .dtype(l)
            .map(|dt| ast.dtype_info_of(dt).expect("dtype info"));
        let set = |ast: &mut Ast, dtt: &mut DTypeTable, w: i32, wm: i32, num: VSigning| {
            let dt = if four {
                dtt.find_logic(ast, fl, w, wm, num)
            } else {
                dtt.find_bit(ast, fl, w, wm, num)
            };
            ast.set_dtype(n, Some(dt));
        };
        if setwidth != 0 {
            let num = info.map_or(VSigning::UNSIGNED, |i| i.2);
            set(ast, &mut self.dtt, setwidth, 0, num);
        } else if let Some((w, wm, num, _)) = info {
            set(ast, &mut self.dtt, w, wm, num);
        }
        n
    }
    fn shl(&mut self, ast: &mut Ast, fl: FileLineId, l: NodeId, r: NodeId, w: i32) -> NodeId {
        self.mk_shift(ast, NodeKind::ShiftL, fl, l, r, w)
    }
    fn shr(&mut self, ast: &mut Ast, fl: FileLineId, l: NodeId, r: NodeId, w: i32) -> NodeId {
        self.mk_shift(ast, NodeKind::ShiftR, fl, l, r, w)
    }
    fn mk_cond(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        c: NodeId,
        t: NodeId,
        e: NodeId,
    ) -> NodeId {
        let n = ast.new_node(NodeKind::Cond, fl);
        ast.set_op1p(n, c);
        ast.set_op2p(n, t);
        ast.set_op3p(n, e);
        ast.dtype_from(n, t);
        n
    }
    fn mk_uniop_from(
        &mut self,
        ast: &mut Ast,
        kind: NodeKind,
        fl: FileLineId,
        l: NodeId,
    ) -> NodeId {
        let n = ast.new_node(kind, fl);
        ast.set_op1p(n, l);
        ast.dtype_from(n, l);
        n
    }
    fn not(&mut self, ast: &mut Ast, fl: FileLineId, l: NodeId) -> NodeId {
        self.mk_uniop_from(ast, NodeKind::Not, fl, l)
    }
    fn negate(&mut self, ast: &mut Ast, fl: FileLineId, l: NodeId) -> NodeId {
        self.mk_uniop_from(ast, NodeKind::Negate, fl, l)
    }
    fn red_xor(&mut self, ast: &mut Ast, fl: FileLineId, l: NodeId) -> NodeId {
        let n = ast.new_node(NodeKind::RedXor, fl);
        ast.set_op1p(n, l);
        let kwd = if Self::fourstate_or_no_dtype(ast, l) {
            VBasicDTypeKwd::LOGIC
        } else {
            VBasicDTypeKwd::BIT
        };
        let dt = self.dtt.find_basic(ast, fl, kwd);
        ast.set_dtype(n, Some(dt));
        n
    }
    /// `new AstCCast{fl, lhsp, setwidth, minwidth}`.
    fn ccast_width(&mut self, ast: &mut Ast, fl: FileLineId, l: NodeId, setwidth: i32) -> NodeId {
        let n = ast.new_node(NodeKind::CCast, fl);
        ast.set_op1p(n, l);
        ast.c_cast_data_mut(n).size = setwidth;
        if setwidth != 0 {
            dtype_set_bit_unsized(
                ast,
                &mut self.dtt,
                n,
                setwidth,
                setwidth,
                VSigning::UNSIGNED,
            );
        }
        n
    }
    /// `new AstCCast{fl, lhsp, typeFromp}`.
    fn ccast_from(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        l: NodeId,
        type_fromp: NodeId,
    ) -> NodeId {
        let n = ast.new_node(NodeKind::CCast, fl);
        ast.set_op1p(n, l);
        ast.dtype_from(n, type_fromp);
        ast.c_cast_data_mut(n).size = ast.width(n);
        n
    }
    /// `new AstWordSel{fl, fromp, bitp}`: `dtypeSetUInt32()`.
    fn word_sel(&mut self, ast: &mut Ast, fl: FileLineId, fromp: NodeId, bitp: NodeId) -> NodeId {
        let n = ast.new_node(NodeKind::WordSel, fl);
        ast.set_op1p(n, fromp);
        ast.set_op2p(n, bitp);
        let dt = self.dtt.find_basic(ast, fl, VBasicDTypeKwd::UINT32);
        ast.set_dtype(n, Some(dt));
        n
    }

    // ---- V3Expand.cpp:160 METHODS --------------------------------------------------------
    // Note the application of the given expansion pattern to 'nodep'
    fn did_pattern(&mut self, pattern: usize) {
        self.stat_patterns[pattern] += 1.0;
    }

    // Use state that ExpandOkVisitor calculated
    fn is_impure(&self, nodep: NodeId) -> bool {
        self.impure.contains(&nodep)
    }

    fn do_expand_wide(&mut self, ast: &Ast, nodep: NodeId) -> bool {
        if self.is_impure(nodep) {
            self.stat_impure += 1.0;
            return false;
        }
        if i64::from(ast.width_words(nodep)) <= self.expand_limit {
            self.stat_wides += 1.0;
            self.stat_wide_words += f64::from(ast.width_words(nodep));
            true
        } else {
            self.stat_wide_limited += 1.0;
            false
        }
    }

    fn long_or_quad_width(ast: &Ast, nodep: NodeId) -> i32 {
        (ast.width(nodep) + (VL_EDATASIZE - 1)) & !(VL_EDATASIZE - 1)
    }
    fn not_wide_mask(ast: &Ast, nodep: NodeId) -> V3Number {
        V3Number::from_u64(VL_EDATASIZE, u64::from(!vl_mask_e(ast.width_min(nodep))))
    }
    fn word_mask(ast: &Ast, nodep: NodeId) -> V3Number {
        if ast.is_wide(nodep) {
            V3Number::from_u64(VL_EDATASIZE, u64::from(vl_mask_e(ast.width_min(nodep))))
        } else {
            let mut mask = V3Number::new(Self::long_or_quad_width(ast, nodep));
            mask.set_mask(ast.width_min(nodep), 0);
            mask
        }
    }

    fn insert_before(&mut self, ast: &mut Ast, placep: NodeId, newp: NodeId) {
        self.user1.insert(newp); // Already processed, don't need to re-iterate
        ast.add_here_this_as_next(placep, newp);
    }
    fn replace_with_delete(&mut self, ast: &mut Ast, nodep: NodeId, newp: NodeId) {
        self.user1.insert(newp); // Already processed, don't need to re-iterate
        if ast.width(newp) != ast.width(nodep) {
            assert!(
                ast.width_min(newp) == ast.width_min(nodep),
                "Replacement width mismatch"
            );
            let (w, wm) = (ast.width(nodep), ast.width_min(nodep));
            dtype_chg_width(ast, &mut self.dtt, newp, w, wm);
        }
        ast.replace_with(nodep, newp);
        ast.delete_tree(nodep);
    }
    fn new_word_assign(
        &mut self,
        ast: &mut Ast,
        placep: NodeId,
        word: i32,
        lhsp: NodeId,
        rhsp: NodeId,
    ) -> NodeId {
        let fl = ast.fileline(placep);
        let lc = self.clone_pure(ast, lhsp, true);
        let wc = self.c32(ast, fl, word as u32);
        let ws = self.word_sel(ast, fl, lc, wc);
        new_assign(ast, fl, ws, rhsp)
    }
    fn add_word_assign_to(
        &mut self,
        ast: &mut Ast,
        placep: NodeId,
        word: i32,
        lhsp: NodeId,
        rhsp: NodeId,
    ) {
        let a = self.new_word_assign(ast, placep, word, lhsp, rhsp);
        self.insert_before(ast, placep, a);
    }
    fn add_word_assign(&mut self, ast: &mut Ast, placep: NodeId, word: i32, rhsp: NodeId) {
        let lhsp = Self::o(ast, placep, 2);
        self.add_word_assign_to(ast, placep, word, lhsp, rhsp);
    }

    fn add_local_tmp(
        &mut self,
        ast: &mut Ast,
        placep: NodeId,
        namep: &str,
        valuep: NodeId,
    ) -> NodeId {
        let name = format!("__V{}_{}", namep, self.n_tmps);
        let flp = ast.fileline(placep);
        let dt = ast.dtype(valuep).expect("temp value without dtype");
        let tmpp = new_var(ast, flp, VVarType::STMTTEMP, &name, dt);
        {
            let d = ast.var_data_mut(tmpp);
            d.func_local = true;
            d.is_internal = true;
            d.no_reset = true;
            d.subst_const_only = true;
        }
        let funcp = self.funcp.expect("temporary outside CFunc");
        let vi = Ast::op_index(NodeKind::CFunc, "varsp").expect("CFunc varsp");
        ast.add_op(funcp, vi, tmpp);
        let wr = new_var_ref(ast, flp, tmpp, VAccess::WRITE);
        let a = new_assign(ast, flp, wr, valuep);
        self.insert_before(ast, placep, a);
        self.stat_temps += 1.0;
        tmpp
    }

    fn fix_clone_lvalue(ast: &mut Ast, nodep: NodeId) {
        // In AstSel transforms, we call clone() on VarRefs that were lvalues,
        // but are now being used on the RHS of the assignment
        if ast.kind(nodep) == NodeKind::VarRef {
            ast.var_ref_data_mut(nodep).access = VAccess::READ;
        }
        // Iterate
        for n in 1..=4 {
            if let Some(refp) = ast.op(nodep, n) {
                Self::fix_clone_lvalue(ast, refp);
            }
        }
    }

    fn new_ast_word_sel_clone(&mut self, ast: &mut Ast, nodep: NodeId, word: i32) -> NodeId {
        // Get the specified word number from a wide array
        // Or, if it's a long/quad, do appropriate conversion to wide
        // Concat may pass negative word numbers, that means it wants a zero
        let fl = ast.fileline(nodep);
        if ast.is_wide(nodep) && word >= 0 && word < ast.width_words(nodep) {
            let c = self.clone_pure(ast, nodep, true);
            let k = self.c32(ast, fl, word as u32);
            self.word_sel(ast, fl, c, k)
        } else if ast.is_quad(nodep) && word == 0 {
            let quadfromp = self.clone_pure(ast, nodep, true);
            let wm = ast.width_min(quadfromp);
            dtype_set_bit_unsized(
                ast,
                &mut self.dtt,
                quadfromp,
                VL_QUADSIZE,
                wm,
                VSigning::UNSIGNED,
            );
            self.ccast_width(ast, fl, quadfromp, VL_EDATASIZE)
        } else if ast.is_quad(nodep) && word == 1 {
            let quadfromp = self.clone_pure(ast, nodep, true);
            let wm = ast.width_min(quadfromp);
            dtype_set_bit_unsized(
                ast,
                &mut self.dtt,
                quadfromp,
                VL_QUADSIZE,
                wm,
                VSigning::UNSIGNED,
            );
            let k = self.c32(ast, fl, VL_EDATASIZE as u32);
            let sh = self.shr(ast, fl, quadfromp, k, VL_EDATASIZE);
            self.ccast_width(ast, fl, sh, VL_EDATASIZE)
        } else if !ast.is_wide(nodep) && !ast.is_quad(nodep) && word == 0 {
            self.clone_pure(ast, nodep, true)
        } else {
            // Out of bounds
            self.c32(ast, fl, 0)
        }
    }

    fn new_word_grab_shift(
        &mut self,
        ast: &mut Ast,
        fl: FileLineId,
        word: i32,
        lhsp: NodeId,
        shift: i32,
    ) -> NodeId {
        // Extract the expression to grab the value for the specified word, if it's the shift
        // of shift bits from lhsp
        // Negative word numbers requested for lhs when it's "before" what we want.
        // We get a 0 then.
        let othword = word - shift / VL_EDATASIZE;
        let lop = self.new_ast_word_sel_clone(ast, lhsp, othword);
        let lo_shift = vl_bitbit_e(shift as u32);
        if lo_shift == 0 {
            return lop;
        }
        let hip = self.new_ast_word_sel_clone(ast, lhsp, othword - 1);
        let hi_shift = VL_EDATASIZE as u32 - lo_shift; // Complement offset
        let hk = self.c32(ast, fl, hi_shift);
        let h = self.shr(ast, fl, hip, hk, VL_EDATASIZE);
        let lk = self.c32(ast, fl, lo_shift);
        let l = self.shl(ast, fl, lop, lk, VL_EDATASIZE);
        let newp = self.or(ast, fl, h, l);
        constify_edit_cpp(ast, newp, self.ctx)
    }

    // Return expression indexing the word that contains 'lsbp' + the given word offset
    fn new_word_index(&mut self, ast: &mut Ast, lsbp: NodeId, word_offset: u32) -> NodeId {
        // This is indexing a WordSel, so a 32 bit constants are fine
        let flp = ast.fileline(lsbp);
        if Self::is_const(ast, lsbp) {
            let v = word_offset + vl_bitword_e(Self::const_u32(ast, lsbp));
            return self.c32(ast, flp, v);
        }
        let lsbp = if ast.back(lsbp).is_some() {
            self.clone_pure(ast, lsbp, false)
        } else {
            lsbp
        };
        let wwl2p = self.c32(ast, flp, VL_EDATASIZE_LOG2); // Word width log 2
        let mut indexp = self.shr(ast, flp, lsbp, wwl2p, VL_EDATASIZE);
        if word_offset != 0 {
            let k = self.c32(ast, flp, word_offset);
            indexp = self.add(ast, flp, k, indexp);
        }
        indexp
    }

    // Return word of fromp that contains word indexp + the given word offset.
    fn new_word_sel_word(
        &mut self,
        ast: &mut Ast,
        flp: FileLineId,
        fromp: NodeId,
        indexp: NodeId,
        mut word_offset: u32,
    ) -> NodeId {
        assert!(ast.is_wide(fromp), "Only need AstWordSel on wide from's");
        let mut indexp = Some(indexp);
        if let Some(i) = indexp
            && Self::is_const(ast, i)
        {
            word_offset += Self::const_u32(ast, i);
            indexp = None;
        }

        // e.g. "logic [95:0] var[0]; logic [0] sel; out = var[sel];"
        // Squash before C++ to avoid getting a C++ compiler warning
        // (even though code would be unreachable as presumably a
        // AstCond is protecting above this node.
        if word_offset >= ast.width_words(fromp) as u32 {
            return self.sized_edata(ast, flp, 0);
        }

        let fromp = if ast.back(fromp).is_some() {
            self.clone_pure(ast, fromp, false)
        } else {
            fromp
        };

        // If indexp was constant, just use it
        let Some(mut indexp) = indexp else {
            let k = self.c32(ast, flp, word_offset);
            return self.word_sel(ast, flp, fromp, k);
        };

        // Otherwise compute at runtime
        if ast.back(indexp).is_some() {
            indexp = self.clone_pure(ast, indexp, false);
        }
        if word_offset != 0 {
            let k = self.c32(ast, flp, word_offset);
            indexp = self.add(ast, flp, k, indexp);
        }
        self.word_sel(ast, flp, fromp, indexp)
    }

    // Return word of fromp that contains bit lsbp + the given word offset.
    fn new_word_sel_bit(
        &mut self,
        ast: &mut Ast,
        flp: FileLineId,
        fromp: NodeId,
        lsbp: NodeId,
        word_offset: u32,
    ) -> NodeId {
        let indexp = self.new_word_index(ast, lsbp, word_offset);
        let word_selp = self.new_word_sel_word(ast, flp, fromp, indexp, 0);
        if ast.back(indexp).is_none() {
            ast.delete_tree(indexp);
        }
        word_selp
    }

    fn new_sel_bit_bit(&mut self, ast: &mut Ast, lsbp: NodeId) -> NodeId {
        // Return equation to get the VL_BITBIT of a constant or non-constant
        let fl = ast.fileline(lsbp);
        if Self::is_const(ast, lsbp) {
            let v = vl_bitbit_e(Self::const_u32(ast, lsbp));
            self.c32(ast, fl, v)
        } else {
            let k = self.c32(ast, fl, VL_EDATASIZE as u32 - 1);
            let c = self.clone_pure(ast, lsbp, true);
            self.and(ast, fl, k, c)
        }
    }

    //====================

    fn expand_wide_const(&mut self, ast: &mut Ast, nodep: NodeId, rhsp: NodeId) -> bool {
        if !self.do_expand_wide(ast, nodep) {
            return false;
        }
        self.did_pattern(ASSIGN_CONST);
        // -> {for each_word{ ASSIGN(WORDSEL(wide,#),WORDSEL(CONST,#))}}
        assert!(
            !ast.const_data(rhsp).num.is_four_state(),
            "Unsupported: 4-state numbers in this context"
        );
        let fl = ast.fileline(nodep);
        for w in 0..ast.width_words(nodep) {
            let word = ast.const_data(rhsp).num.edata_word(w);
            let c = self.sized_edata(ast, fl, u64::from(word));
            self.add_word_assign(ast, nodep, w, c);
        }
        true
    }
    //-------- Uniops
    fn expand_wide_var_ref(&mut self, ast: &mut Ast, nodep: NodeId, rhsp: NodeId) -> bool {
        // Special case: do not expand assignment of constant pool variables.
        // V3Subst undestands these directly.
        let varp = ast.var_ref_data(rhsp).varp.expect("unlinked VarRef");
        if ast.var_data(varp).const_pool_entry {
            return false;
        }
        if !self.do_expand_wide(ast, nodep) {
            return false;
        }
        self.did_pattern(ASSIGN_VARREF);
        for w in 0..ast.width_words(nodep) {
            let s = self.new_ast_word_sel_clone(ast, rhsp, w);
            self.add_word_assign(ast, nodep, w, s);
        }
        true
    }
    fn expand_wide_array_sel(&mut self, ast: &mut Ast, nodep: NodeId, rhsp: NodeId) -> bool {
        let dt = ast.dtype(nodep).and_then(|d| ast.skip_refp(d));
        assert!(
            !dt.is_some_and(|d| ast.kind(d) == NodeKind::UnpackArrayDType),
            "ArraySel with unpacked arrays should have been removed in V3Slice"
        );
        if !self.do_expand_wide(ast, nodep) {
            return false;
        }
        self.did_pattern(ASSIGN_ARRAYSEL);
        for w in 0..ast.width_words(nodep) {
            let s = self.new_ast_word_sel_clone(ast, rhsp, w);
            self.add_word_assign(ast, nodep, w, s);
        }
        true
    }
    fn expand_wide_not(&mut self, ast: &mut Ast, nodep: NodeId, rhsp: NodeId) -> bool {
        // -> {for each_word{ ASSIGN(WORDSEL(wide,#),NOT(WORDSEL(lhs,#))) }}
        if !self.do_expand_wide(ast, nodep) {
            return false;
        }
        self.did_pattern(ASSIGN_NOT);
        let fl = ast.fileline(rhsp);
        let l = Self::o(ast, rhsp, 1);
        for w in 0..ast.width_words(nodep) {
            let s = self.new_ast_word_sel_clone(ast, l, w);
            let n = self.not(ast, fl, s);
            self.add_word_assign(ast, nodep, w, n);
        }
        true
    }
    //-------- Biops
    fn expand_wide_biop(
        &mut self,
        ast: &mut Ast,
        nodep: NodeId,
        rhsp: NodeId,
        kind: NodeKind,
        pattern: usize,
    ) -> bool {
        if !self.do_expand_wide(ast, nodep) {
            return false;
        }
        self.did_pattern(pattern);
        let fl = ast.fileline(nodep);
        let (l, r) = (Self::o(ast, rhsp, 1), Self::o(ast, rhsp, 2));
        for w in 0..ast.width_words(nodep) {
            let a = self.new_ast_word_sel_clone(ast, l, w);
            let b = self.new_ast_word_sel_clone(ast, r, w);
            let n = self.mk_biop(ast, kind, fl, a, b);
            self.add_word_assign(ast, nodep, w, n);
        }
        true
    }
    fn expand_wide_shift(
        &mut self,
        ast: &mut Ast,
        nodep: NodeId,
        rhsp: NodeId,
        is_left_shift: bool,
    ) -> bool {
        if !self.do_expand_wide(ast, nodep) {
            return false;
        }

        // Simplify the shift amount, in case it becomes a constant
        let amount = Self::o(ast, rhsp, 2);
        constify_edit_cpp(ast, amount, self.ctx);

        // If it's a constant shift by whole words, expand it so V3Subst can substitute it
        let amount = Self::o(ast, rhsp, 2);
        if Self::is_const(ast, amount) {
            let shift_bits = Self::const_u32(ast, amount);
            if vl_bitbit_e(shift_bits) == 0 {
                let width_words = ast.width_words(nodep);
                let shift_words = (vl_bitword_e(shift_bits) as i32).min(width_words);
                let flp = ast.fileline(rhsp);
                let lhsp = Self::o(ast, rhsp, 1);
                if is_left_shift {
                    self.did_pattern(ASSIGN_SHIFTL);
                    // Low words of the result are zero
                    for w in 0..shift_words {
                        let z = self.sized_edata(ast, flp, 0);
                        self.add_word_assign(ast, nodep, w, z);
                    }
                    // High words of the result are copied from higher words of the source
                    for w in shift_words..width_words {
                        let s = self.new_ast_word_sel_clone(ast, lhsp, w - shift_words);
                        self.add_word_assign(ast, nodep, w, s);
                    }
                } else {
                    self.did_pattern(ASSIGN_SHIFTR);
                    // Low words of the result are copied from higher words of the source
                    for w in 0..width_words - shift_words {
                        let s = self.new_ast_word_sel_clone(ast, lhsp, w + shift_words);
                        self.add_word_assign(ast, nodep, w, s);
                    }
                    // High words of the result are zero
                    for w in width_words - shift_words..width_words {
                        let z = self.sized_edata(ast, flp, 0);
                        self.add_word_assign(ast, nodep, w, z);
                    }
                }
                return true;
            }
        }

        false
    }

    //-------- Triops
    fn expand_wide_cond(&mut self, ast: &mut Ast, nodep: NodeId, rhsp: NodeId) -> bool {
        if !self.do_expand_wide(ast, nodep) {
            return false;
        }
        self.did_pattern(ASSIGN_COND);
        let fl = ast.fileline(nodep);
        let (c, t, e) = (
            Self::o(ast, rhsp, 1),
            Self::o(ast, rhsp, 2),
            Self::o(ast, rhsp, 3),
        );
        for w in 0..ast.width_words(nodep) {
            let cc = self.clone_pure(ast, c, true);
            let tw = self.new_ast_word_sel_clone(ast, t, w);
            let ew = self.new_ast_word_sel_clone(ast, e, w);
            let n = self.mk_cond(ast, fl, cc, tw, ew);
            self.add_word_assign(ast, nodep, w, n);
        }
        true
    }

    fn expand_wide_extend(&mut self, ast: &mut Ast, nodep: NodeId, rhsp: NodeId) -> bool {
        if !self.do_expand_wide(ast, nodep) {
            return false;
        }
        self.did_pattern(ASSIGN_EXTEND);
        let rlhsp = Self::o(ast, rhsp, 1);
        for w in 0..ast.width_words(rlhsp) {
            let s = self.new_ast_word_sel_clone(ast, rlhsp, w);
            self.add_word_assign(ast, nodep, w, s);
        }
        let fl = ast.fileline(nodep);
        for w in ast.width_words(rlhsp)..ast.width_words(nodep) {
            let z = self.sized_edata(ast, fl, 0);
            self.add_word_assign(ast, nodep, w, z);
        }
        true
    }

    fn expand_wide_sel(&mut self, ast: &mut Ast, nodep: NodeId, rhsp: NodeId) -> bool {
        assert!(
            ast.width_min(nodep) == ast.sel_data(rhsp).width_const,
            "Width mismatch"
        );
        if !self.do_expand_wide(ast, nodep) {
            return false;
        }

        // Simplify the index, in case it becomes a constant
        let l = Self::o(ast, rhsp, 2);
        constify_edit_cpp(ast, l, self.ctx);

        // If it's a constant select and aligned, we can just copy the words
        let lsb_node = Self::o(ast, rhsp, 2);
        if Self::is_const(ast, lsb_node) {
            let lsb = Self::const_u32(ast, lsb_node);
            if vl_bitbit_e(lsb) == 0 {
                self.did_pattern(ASSIGN_SEL_ALIGNED);
                let word = vl_bitword_e(lsb) as i32;
                let fromp = Self::o(ast, rhsp, 1);
                for w in 0..ast.width_words(nodep) {
                    let s = self.new_ast_word_sel_clone(ast, fromp, w + word);
                    self.add_word_assign(ast, nodep, w, s);
                }
                return true;
            }
        }

        self.did_pattern(ASSIGN_SEL_UNALIGNED);
        let flp = ast.fileline(rhsp);

        // Use fresh set of temporaries
        self.n_tmps += 1;

        // Compute word index of LSB, store to temporary if not constant
        let rl = Self::o(ast, rhsp, 2);
        let word_lsbp = self.clone_pure(ast, rl, false);
        let mut word_idxp = self.new_word_index(ast, word_lsbp, 0);
        if ast.back(word_lsbp).is_none() {
            ast.delete_tree(word_lsbp);
        }
        word_idxp = constify_edit_cpp(ast, word_idxp, self.ctx);
        if !Self::is_const(ast, word_idxp) {
            let tmpp = self.add_local_tmp(ast, nodep, "ExpandSel_WordIdx", word_idxp);
            word_idxp = new_var_ref(ast, flp, tmpp, VAccess::READ);
        }

        // Compute shift amounts and mask, store to temporaries if not constants
        let lo_shftp;
        let hi_shftp;
        let mut hi_maskp: Option<NodeId> = None;
        let rl = Self::o(ast, rhsp, 2);
        if Self::is_const(ast, rl) {
            let bit_offset = vl_bitbit_e(Self::const_u32(ast, rl));
            // Must be unaligned, otherwise we would have handled it above
            assert!(bit_offset != 0, "Missed aligned wide select");
            lo_shftp = self.c32(ast, flp, bit_offset);
            hi_shftp = self.c32(ast, flp, VL_EDATASIZE as u32 - bit_offset);
        } else {
            // Compute Low word shift amount: bottom bits of lsb index
            let lsbp = self.clone_pure(ast, rl, false);
            let k = self.c32(ast, flp, VL_EDATASIZE as u32 - 1);
            let lo = self.and(ast, flp, k, lsbp);
            let lo_tmpp = self.add_local_tmp(ast, nodep, "ExpandSel_LoShift", lo);
            let lo_shftp_v = new_var_ref(ast, flp, lo_tmpp, VAccess::READ);

            // Compute if aligned: Low word shift amount is 0
            let zerop = self.c32(ast, flp, 0);
            let lc = self.clone_pure(ast, lo_shftp_v, false);
            let alignedp = self.mk_cmp(ast, NodeKind::Eq, flp, zerop, lc);
            let aligned_tmpp = self.add_local_tmp(ast, nodep, "ExpandSel_Aligned", alignedp);
            let alignedp = new_var_ref(ast, flp, aligned_tmpp, VAccess::READ);

            // Computed High word shift amount: 0 if aligned else VL_EDATASIZE - Low word shift
            let edsp = self.c32(ast, flp, VL_EDATASIZE as u32);
            let lc = self.clone_pure(ast, lo_shftp_v, false);
            let subp = self.sub(ast, flp, edsp, lc);
            let z = self.c32(ast, flp, 0);
            let hi = self.mk_cond(ast, flp, alignedp, z, subp);
            let hi_tmpp = self.add_local_tmp(ast, nodep, "ExpandSel_HiShift", hi);
            let hi_shftp_v = new_var_ref(ast, flp, hi_tmpp, VAccess::READ);

            // Compute the High word mask: 0 if aligned, ones otherwise
            let ac = self.clone_pure(ast, alignedp, false);
            let z0 = self.sized_edata(ast, flp, 0);
            let z1 = self.sized_edata(ast, flp, u64::MAX);
            let mask = self.mk_cond(ast, flp, ac, z0, z1);
            let mask_tmpp = self.add_local_tmp(ast, nodep, "ExpandSel_HiMask", mask);
            hi_maskp = Some(new_var_ref(ast, flp, mask_tmpp, VAccess::READ));
            lo_shftp = lo_shftp_v;
            hi_shftp = hi_shftp_v;
        }

        // Create each word of the selected result
        let fromp = Self::o(ast, rhsp, 1);
        let sel_words = ast.width_words(nodep);
        for w in 0..sel_words {
            // Grab bits from word 'VL_BITWORD_E(lsb) + w'
            let ffl = ast.fileline(fromp);
            let lo_word = self.new_word_sel_word(ast, ffl, fromp, word_idxp, w as u32);
            let lc = self.clone_pure(ast, lo_shftp, false);
            let lop = self.shr(ast, flp, lo_word, lc, VL_EDATASIZE);
            // Grab bits from word 'VL_BITWORD_E(lsb) + w + 1'
            let mut hi_word = self.new_word_sel_word(ast, ffl, fromp, word_idxp, (w + 1) as u32);
            // For the last word of the result, avoid an OOB access when the Sel is not OOB
            if w == sel_words - 1 {
                let max = (ast.width_words(fromp) - w - 1) as u32;
                let maxp = self.c32(ast, flp, max);
                let wc = self.clone_pure(ast, word_idxp, false);
                let condp = self.mk_cmp(ast, NodeKind::Gte, flp, wc, maxp);
                let zerop = self.sized_edata(ast, flp, 0);
                hi_word = self.mk_cond(ast, flp, condp, zerop, hi_word);
            }
            let hc = self.clone_pure(ast, hi_shftp, false);
            let hi_part = self.shl(ast, flp, hi_word, hc, VL_EDATASIZE);
            let hip = if let Some(m) = hi_maskp {
                let mc = self.clone_pure(ast, m, false);
                self.and(ast, flp, hi_part, mc)
            } else {
                hi_part
            };
            // Combine them
            let nfl = ast.fileline(nodep);
            let or = self.or(ast, nfl, hip, lop);
            self.add_word_assign(ast, nodep, w, or);
        }

        // Delete parts not captured during construction
        if ast.back(word_idxp).is_none() {
            ast.delete_tree(word_idxp);
        }
        if ast.back(lo_shftp).is_none() {
            ast.delete_tree(lo_shftp);
        }
        if ast.back(hi_shftp).is_none() {
            ast.delete_tree(hi_shftp);
        }
        if let Some(m) = hi_maskp
            && ast.back(m).is_none()
        {
            ast.delete_tree(m);
        }

        true
    }

    fn expand_lhs(&mut self, ast: &mut Ast, nodep: NodeId, lhsp: NodeId) -> bool {
        // Possibilities
        //      destp: wide or narrow
        //      rhsp:  wide (destp must be wide), narrow, or 1 bit wide
        //      rhsp:  may be allones and can remove AND NOT gate
        //      lsbp:  constant or variable
        // Yuk.
        if self.is_impure(nodep) {
            return false;
        }
        let nfl = ast.fileline(nodep);
        let lfl = ast.fileline(lhsp);
        let fromp0 = Self::o(ast, lhsp, 1);
        let destwide = ast.is_wide(fromp0);
        let ones = {
            let r = Self::o(ast, nodep, 1);
            Self::is_const(ast, r) && {
                let wm = ast.width_min(r);
                ast.const_data(r).num.is_eq_all_ones(wm)
            }
        };
        let lsbp0 = Self::o(ast, lhsp, 2);
        if Self::is_const(ast, lsbp0) {
            // The code should work without this constant test, but it won't
            // constify as nicely as we'd like.
            let mut rhsp = self.unlink(ast, Self::o(ast, nodep, 1));
            let destp = self.unlink(ast, Self::o(ast, lhsp, 1));
            let lsb = ast.const_data(lsbp0).num.to_sint();
            let msb = lsb + ast.sel_data(lhsp).width_const - 1;
            let mut maskset = V3Number::new(ast.width_min(destp));
            maskset.set_mask(msb + 1 - lsb, lsb);
            let mut maskold = V3Number::new(ast.width_min(destp));
            maskold.op_not(&maskset);
            if destwide {
                self.did_pattern(ASSIGN_TO_SEL_CONST_WIDE);
                for w in 0..ast.width_words(destp) {
                    if w >= vl_bitword_e(lsb as u32) as i32 && w <= vl_bitword_e(msb as u32) as i32
                    {
                        // else we would just be setting it to the same exact value
                        let mut oldvalp = self.new_ast_word_sel_clone(ast, destp, w);
                        Self::fix_clone_lvalue(ast, oldvalp);
                        if !ones {
                            let m = self.sized_edata(ast, lfl, u64::from(maskold.edata_word(w)));
                            oldvalp = self.and(ast, lfl, m, oldvalp);
                        }

                        // Appropriate word of new value to insert:
                        let mut newp = self.new_word_grab_shift(ast, lfl, w, rhsp, lsb);

                        // Apply cleaning at the top word of the destination
                        // (no cleaning to do if dst's width is a whole number
                        // of words).
                        if w == ast.width_words(destp) - 1
                            && vl_bitbit_e(ast.width_min(destp) as u32) != 0
                        {
                            let mut cleanmask = V3Number::new(VL_EDATASIZE);
                            cleanmask.set_mask(vl_bitbit_e(ast.width_min(destp) as u32) as i32, 0);
                            let cm = self.const_num(ast, lfl, cleanmask);
                            newp = self.and(ast, lfl, newp, cm);
                        }
                        let orp = self.or(ast, lfl, oldvalp, newp);
                        let orp = constify_edit_cpp(ast, orp, self.ctx);
                        self.add_word_assign_to(ast, nodep, w, destp, orp);
                    }
                }
                ast.delete_tree(rhsp);
                ast.delete_tree(destp);
            } else {
                self.did_pattern(ASSIGN_TO_SEL_CONST_NARROW);
                if ast.is_quad(destp) && !ast.is_quad(rhsp) {
                    rhsp = self.ccast_from(ast, nfl, rhsp, nodep);
                }
                let mut oldvalp = self.clone_pure(ast, destp, true);
                Self::fix_clone_lvalue(ast, oldvalp);
                if !ones {
                    let m = self.const_num(ast, lfl, maskold);
                    oldvalp = self.and(ast, lfl, m, oldvalp);
                }

                // The bit-select can refer to bits outside the width of nodep
                // which we aren't allowed to assign to.  This is a mask of the
                // valid range of nodep which we apply to the new shifted RHS.
                let mut cleanmask = V3Number::new(ast.width_min(destp));
                cleanmask.set_mask(ast.width_min(destp), 0);
                let k = self.c32(ast, lfl, lsb as u32);
                let dw = ast.width(destp);
                let shifted = self.shl(ast, lfl, rhsp, k, dw);
                let cm = self.const_num(ast, lfl, cleanmask);
                let cleaned = self.and(ast, lfl, shifted, cm);
                let orp = self.or(ast, lfl, oldvalp, cleaned);
                let orp = constify_edit_cpp(ast, orp, self.ctx);
                let a = new_assign(ast, nfl, destp, orp);
                self.insert_before(ast, nodep, a);
            }
            true
        } else {
            // non-const select offset
            if destwide && ast.sel_data(lhsp).width_const == 1 {
                self.did_pattern(ASSIGN_TO_SEL_VAR_WIDE_ONE_BIT);
                let rhsp = self.unlink(ast, Self::o(ast, nodep, 1));
                let destp = self.unlink(ast, Self::o(ast, lhsp, 1));
                let lsbp = Self::o(ast, lhsp, 2);
                let dc = self.clone_pure(ast, destp, false);
                let mut oldvalp = self.new_word_sel_bit(ast, lfl, dc, lsbp, 0);
                Self::fix_clone_lvalue(ast, oldvalp);
                if !ones {
                    let one = self.c32(ast, nfl, 1);
                    // newSelBitBit may exceed the MSB of this variable.
                    // That's ok as we'd just AND with a larger value,
                    // but oldval would clip the upper bits to sanity
                    let bb = self.new_sel_bit_bit(ast, lsbp);
                    let sh = self.shl(ast, lfl, one, bb, VL_EDATASIZE);
                    let nt = self.not(ast, lfl, sh);
                    oldvalp = self.and(ast, lfl, nt, oldvalp);
                }
                // Restrict the shift amount to 0-31, see bug804.
                let lc = self.clone_pure(ast, lsbp, true);
                let k = self.c32(ast, nfl, VL_EDATASIZE as u32 - 1);
                let shiftp = self.and(ast, nfl, lc, k);
                let sh = self.shl(ast, lfl, rhsp, shiftp, VL_EDATASIZE);
                let orp = self.or(ast, lfl, oldvalp, sh);
                let ws = self.new_word_sel_bit(ast, nfl, destp, lsbp, 0);
                let newp = new_assign(ast, nfl, ws, orp);
                self.insert_before(ast, nodep, newp);
                true
            } else if destwide {
                // For wide destp, we can either form a equation for every destination word,
                // with the appropriate long equation of if it's being written or not.
                // Or, we can use a LHS variable arraysel with
                // non-constant index to set the vector.
                // Doing the variable arraysel is better for globals and large arrays,
                // doing every word is better for temporaries and if we're setting most words
                // since it may result in better substitution optimizations later.
                // This results in so much code, we're better off leaving a function call.
                // Reconsider if we get subexpression elimination.
                false
            } else {
                self.did_pattern(ASSIGN_TO_SEL_VAR_NARROW);
                let mut rhsp = self.unlink(ast, Self::o(ast, nodep, 1));
                let destp = self.unlink(ast, Self::o(ast, lhsp, 1));
                let mut oldvalp = self.clone_pure(ast, destp, true);
                Self::fix_clone_lvalue(ast, oldvalp);

                let mut maskwidth = V3Number::new(ast.width_min(destp));
                maskwidth.set_mask(ast.sel_data(lhsp).width_const, 0);

                if ast.is_quad(destp) && !ast.is_quad(rhsp) {
                    rhsp = self.ccast_from(ast, nfl, rhsp, nodep);
                }
                let lsbp = Self::o(ast, lhsp, 2);
                let dw = ast.width(destp);
                if !ones {
                    let mk = self.const_num(ast, nfl, maskwidth);
                    let lc = self.clone_pure(ast, lsbp, true);
                    let sh = self.shl(ast, lfl, mk, lc, dw);
                    let nt = self.not(ast, lfl, sh);
                    oldvalp = self.and(ast, lfl, nt, oldvalp);
                }
                let lc = self.clone_pure(ast, lsbp, true);
                let mut newp = self.shl(ast, lfl, rhsp, lc, dw);
                // Apply cleaning to the new value being inserted.  Mask is
                // slightly wider than necessary to avoid an AND with all ones
                // being optimized out.  No need to clean if destp is
                // quad-sized as there are no extra bits to contaminate
                if ast.width_min(destp) != 64 {
                    let mut cleanmask = V3Number::new(ast.width_min(destp) + 1);
                    cleanmask.set_mask(ast.width_min(destp), 0);
                    let cm = self.const_num(ast, lfl, cleanmask);
                    newp = self.and(ast, lfl, newp, cm);
                }

                let orp = self.or(ast, lfl, oldvalp, newp);
                let a = new_assign(ast, nfl, destp, orp);
                self.insert_before(ast, nodep, a);
                true
            }
        }
    }

    /// `unlinkFrBack()` of an operand.
    fn unlink(&mut self, ast: &mut Ast, id: NodeId) -> NodeId {
        ast.unlink_fr_back_nolink(id)
    }

    fn visit_eq_neq(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.u1_set_once(nodep) {
            return; // Process once
        }
        ast.iterate_children(self, nodep);
        let (l, r) = (Self::o(ast, nodep, 1), Self::o(ast, nodep, 2));
        let is_stream = |ast: &Ast, n: NodeId| {
            ast.dtype(n)
                .and_then(|d| ast.skip_refp(d))
                .is_some_and(|d| ast.kind(d) == NodeKind::StreamDType)
        };
        if ast.is_wide(l) && !(is_stream(ast, l) || is_stream(ast, r)) {
            if self.is_impure(nodep) {
                return;
            }
            if !self.do_expand_wide(ast, l) {
                return;
            }
            if !self.do_expand_wide(ast, r) {
                return;
            }
            let is_neq = ast.kind(nodep) == NodeKind::Neq;
            self.did_pattern(if is_neq { WORDIZE_NEQ } else { WORDIZE_EQ });
            // -> (0=={or{for each_word{WORDSEL(lhs,#)^WORDSEL(rhs,#)}}}
            let fl = ast.fileline(nodep);
            let mut newp: Option<NodeId> = None;
            for w in 0..ast.width_words(l) {
                let a = self.new_ast_word_sel_clone(ast, l, w);
                let b = self.new_ast_word_sel_clone(ast, r, w);
                let eqp = self.xor(ast, fl, a, b);
                newp = Some(match newp {
                    Some(p) => self.or(ast, fl, p, eqp),
                    None => eqp,
                });
            }
            let z = self.sized_edata(ast, fl, 0);
            let kind = if is_neq { NodeKind::Neq } else { NodeKind::Eq };
            let newp = self.mk_cmp(ast, kind, fl, z, newp.expect("wide with no words"));
            self.replace_with_delete(ast, nodep, newp);
        }
    }
}

impl Visitor for ExpandVisitor<'_> {
    // VISITORS
    fn visit_netlist(&mut self, ast: &mut Ast, nodep: NodeId) {
        if let Some(m) = op_named(ast, nodep, "modulesp") {
            ast.iterate_and_next(self, m);
        }
    }

    fn visit_c_func(&mut self, ast: &mut Ast, nodep: NodeId) {
        let (saved_func, saved_tmps) = (self.funcp, self.n_tmps);
        self.funcp = Some(nodep);
        self.n_tmps = 0;
        let stat_wides_before = self.stat_wides;
        ast.iterate_children(self, nodep);

        // Constant fold here if anything was expanded, as Ast size can likely be reduced
        if self.const_eager && self.stat_wides != stat_wides_before {
            let editedp = constify_edit_cpp(ast, nodep, self.ctx);
            assert!(editedp == nodep, "Should not have replaced CFunc");
        }
        self.funcp = saved_func;
        self.n_tmps = saved_tmps;
    }

    fn visit_extend(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.u1_set_once(nodep) {
            return; // Process once
        }
        ast.iterate_children(self, nodep);
        if ast.is_wide(nodep) {
            // See under ASSIGN(EXTEND)
        } else {
            if self.is_impure(nodep) {
                return;
            }
            let lhsp = self.unlink(ast, Self::o(ast, nodep, 1));
            let mut newp = lhsp;
            if ast.is_quad(nodep) {
                if ast.is_quad(lhsp) {
                    ast.dtype_from(lhsp, nodep); // Just mark it, else nop
                } else if ast.is_wide(lhsp) {
                    panic!("extending larger thing into smaller?");
                } else {
                    let fl = ast.fileline(nodep);
                    newp = self.ccast_from(ast, fl, lhsp, nodep);
                }
            } else {
                // Long
                assert!(
                    !(ast.is_quad(lhsp) || ast.is_wide(lhsp)),
                    "extending larger thing into smaller?"
                );
                ast.dtype_from(lhsp, nodep); // Just mark it, else nop
            }
            self.replace_with_delete(ast, nodep, newp);
        }
    }

    fn visit_sel(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.u1_set_once(nodep) {
            return; // Process once
        }
        ast.iterate_children(self, nodep);

        let width = ast.sel_data(nodep).width_const as u32;
        assert!(ast.width_min(nodep) == width as i32, "Width mismatch");

        // Skip if Sel is an LHS assignment select
        if let Some(assignp) = ast.back(nodep)
            && ast.kind(assignp).is_node_assign()
            && ast.op(assignp, 2) == Some(nodep)
        {
            return;
        }

        // Skip if wide: See under ASSIGN(WIDE)
        if ast.is_wide(nodep) {
            return;
        }

        // Skip Sel from stream or queue
        let fromp = Self::o(ast, nodep, 1);
        if let Some(dt) = ast.dtype(fromp) {
            if ast.kind(dt) == NodeKind::StreamDType {
                return;
            }
            if ast.kind(dt) == NodeKind::QueueDType {
                return;
            }
        }

        // Result must be non-wide after skipping all the above
        assert!(width <= 64, "Inconsistent result width");

        if ast.is_wide(fromp) {
            // Long/Quad from Wide
            if self.is_impure(nodep) {
                return;
            }
            self.did_pattern(SEL_FROM_WIDE);
            self.sel_from_wide(ast, nodep, fromp, width);
        } else {
            // Long/Quad from Long/Quad
            // No isImpure() check - can handle side effects in below
            self.did_pattern(SEL_FROM_NARROW);
            let fl = ast.fileline(nodep);
            let mut fromp = self.unlink(ast, Self::o(ast, nodep, 1));
            let lsbp = self.unlink(ast, Self::o(ast, nodep, 2));
            if ast.is_quad(nodep) && !ast.is_quad(fromp) {
                fromp = self.ccast_from(ast, fl, fromp, nodep);
            }
            // {large}>>32 requires 64-bit shift operation; then cast
            let fw = ast.width(fromp);
            let mut newp = self.shr(ast, fl, fromp, lsbp, fw);
            ast.dtype_from(newp, fromp);
            if !ast.is_quad(nodep) && ast.is_quad(fromp) {
                newp = self.ccast_from(ast, fl, newp, nodep);
            }
            ast.dtype_from(newp, nodep);
            self.replace_with_delete(ast, nodep, newp);
        }
    }

    fn visit_concat(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.u1_set_once(nodep) {
            return; // Process once
        }
        ast.iterate_children(self, nodep);
        if ast.is_wide(nodep) {
            // See under ASSIGN(WIDE)
        } else {
            // No isImpure() check - can handle side effects in below
            self.did_pattern(CONCAT);
            let fl = ast.fileline(nodep);
            let mut lhsp = self.unlink(ast, Self::o(ast, nodep, 1));
            let mut rhsp = self.unlink(ast, Self::o(ast, nodep, 2));
            let rhsshift = ast.width_min(rhsp) as u32;
            if ast.is_quad(nodep) && !ast.is_quad(lhsp) {
                lhsp = self.ccast_from(ast, fl, lhsp, nodep);
            }
            if ast.is_quad(nodep) && !ast.is_quad(rhsp) {
                rhsp = self.ccast_from(ast, fl, rhsp, nodep);
            }
            let k = self.c32(ast, fl, rhsshift);
            let nw = ast.width(nodep);
            let sh = self.shl(ast, fl, lhsp, k, nw);
            let newp = self.or(ast, fl, sh, rhsp);
            ast.dtype_from(newp, nodep); // Unsigned
            self.replace_with_delete(ast, nodep, newp);
        }
    }

    fn visit_replicate(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.u1_set_once(nodep) {
            return; // Process once
        }
        ast.iterate_children(self, nodep);
        if ast.is_wide(nodep) {
            // See under ASSIGN(WIDE)
        } else {
            if self.is_impure(nodep) {
                return;
            }
            let fl = ast.fileline(nodep);
            let countp = Self::o(ast, nodep, 2);
            let mut lhsp = self.unlink(ast, Self::o(ast, nodep, 1));
            let newp;
            let lhswidth = ast.width_min(lhsp);
            if lhswidth == 1 {
                self.did_pattern(REPLICATE_ONE_BIT);
                newp = self.negate(ast, fl, lhsp);
            } else {
                self.did_pattern(REPLICATE);
                assert!(
                    Self::is_const(ast, countp),
                    "Replication value isn't a constant.  Checked earlier!"
                );
                let times = Self::const_u32(ast, countp);
                if ast.is_quad(nodep) && !ast.is_quad(lhsp) {
                    lhsp = self.ccast_from(ast, fl, lhsp, nodep);
                }
                let mut np = self.clone_pure(ast, lhsp, true);
                for repnum in 1..times {
                    let rhsshift = repnum as i32 * lhswidth;
                    let lc = self.clone_pure(ast, lhsp, true);
                    let k = self.c32(ast, fl, rhsshift as u32);
                    let nw = ast.width(nodep);
                    let sh = self.shl(ast, fl, lc, k, nw);
                    np = self.or(ast, fl, sh, np);
                    ast.dtype_from(np, nodep); // Unsigned
                }
                ast.delete_tree(lhsp); // Never used
                newp = np;
            }
            ast.dtype_from(newp, nodep); // Unsigned
            self.replace_with_delete(ast, nodep, newp);
        }
    }

    fn visit_eq(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_eq_neq(ast, nodep);
    }
    fn visit_neq(&mut self, ast: &mut Ast, nodep: NodeId) {
        self.visit_eq_neq(ast, nodep);
    }

    fn visit_red_or(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.u1_set_once(nodep) {
            return; // Process once
        }
        ast.iterate_children(self, nodep);
        let fl = ast.fileline(nodep);
        let l = Self::o(ast, nodep, 1);
        if ast.is_wide(l) {
            if self.is_impure(nodep) {
                return;
            }
            if !self.do_expand_wide(ast, l) {
                return;
            }
            self.did_pattern(WORDIZE_REDOR);
            // -> (0!={or{for each_word{WORDSEL(lhs,#)}}}
            let mut newp: Option<NodeId> = None;
            for w in 0..ast.width_words(l) {
                let eqp = self.new_ast_word_sel_clone(ast, l, w);
                newp = Some(match newp {
                    Some(p) => self.or(ast, fl, p, eqp),
                    None => eqp,
                });
            }
            let z = self.sized_edata(ast, fl, 0);
            let newp = self.mk_cmp(ast, NodeKind::Neq, fl, z, newp.expect("wide with no words"));
            self.replace_with_delete(ast, nodep, newp);
        } else {
            // No isImpure() check - can handle side effects in below
            self.did_pattern(REDOR_TO_NEQ);
            let lhsp = self.unlink(ast, l);
            let w = Self::long_or_quad_width(ast, nodep);
            let z = new_const_widthed(ast, &mut self.dtt, fl, w, 0);
            let newp = self.mk_cmp(ast, NodeKind::Neq, fl, z, lhsp);
            self.replace_with_delete(ast, nodep, newp);
        }
    }

    fn visit_red_and(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.u1_set_once(nodep) {
            return; // Process once
        }
        ast.iterate_children(self, nodep);
        let fl = ast.fileline(nodep);
        let l = Self::o(ast, nodep, 1);
        if ast.is_wide(l) {
            if self.is_impure(nodep) {
                return;
            }
            if !self.do_expand_wide(ast, l) {
                return;
            }
            self.did_pattern(WORDIZE_REDAND);
            // -> (0!={and{for each_word{WORDSEL(lhs,#)}}}
            let mut newp: Option<NodeId> = None;
            for w in 0..ast.width_words(l) {
                let mut eqp = self.new_ast_word_sel_clone(ast, l, w);
                if w == ast.width_words(l) - 1 {
                    // Rather than doing a (slowish) ==##, we OR in the
                    // bits that aren't part of the mask
                    let m = Self::not_wide_mask(ast, l);
                    let mk = self.const_num(ast, fl, m);
                    eqp = self.or(ast, fl, mk, eqp);
                }
                newp = Some(match newp {
                    Some(p) => self.and(ast, fl, p, eqp),
                    None => eqp,
                });
            }
            let ones = self.sized_edata(ast, fl, u64::from(vl_mask_e(VL_EDATASIZE)));
            let newp = self.mk_cmp(
                ast,
                NodeKind::Eq,
                fl,
                ones,
                newp.expect("wide with no words"),
            );
            self.replace_with_delete(ast, nodep, newp);
        } else {
            // No isImpure() check - can handle side effects in below
            self.did_pattern(REDAND_TO_EQ);
            let lhsp = self.unlink(ast, l);
            let m = Self::word_mask(ast, lhsp);
            let mk = self.const_num(ast, fl, m);
            let newp = self.mk_cmp(ast, NodeKind::Eq, fl, mk, lhsp);
            self.replace_with_delete(ast, nodep, newp);
        }
    }

    fn visit_red_xor(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.u1_set_once(nodep) {
            return; // Process once
        }
        ast.iterate_children(self, nodep);
        let l = Self::o(ast, nodep, 1);
        if ast.is_wide(l) {
            if self.is_impure(nodep) {
                return;
            }
            if !self.do_expand_wide(ast, l) {
                return;
            }
            self.did_pattern(WORDIZE_REDXOR);
            // -> (0!={redxor{for each_word{XOR(WORDSEL(lhs,#))}}}
            let fl = ast.fileline(nodep);
            let mut newp: Option<NodeId> = None;
            for w in 0..ast.width_words(l) {
                let eqp = self.new_ast_word_sel_clone(ast, l, w);
                newp = Some(match newp {
                    Some(p) => self.xor(ast, fl, p, eqp),
                    None => eqp,
                });
            }
            let newp = self.red_xor(ast, fl, newp.expect("wide with no words"));
            self.replace_with_delete(ast, nodep, newp);
        }
        // We don't reduce non-wide XORs, as its more efficient to use a temp register,
        // which the inlined function does nicely.
    }

    fn visit_node_stmt(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.u1_set_once(nodep) {
            return; // Process once
        }
        let saved = self.stmtp;
        self.stmtp = Some(nodep);
        ast.iterate_children(self, nodep);
        self.stmtp = saved;
    }

    fn visit_node_assign(&mut self, ast: &mut Ast, nodep: NodeId) {
        if self.u1_set_once(nodep) {
            return; // Process once
        }
        if let Some(dt) = ast.dtype(nodep).and_then(|d| ast.skip_refp(d))
            && ast.kind(dt) == NodeKind::UnpackArrayDType
        {
            return; // Skip for UnpackArrayDType
        }

        let saved = self.stmtp;
        self.stmtp = Some(nodep);
        ast.iterate_children(self, nodep);
        let mut did = false;
        let (lhsp, rhsp) = (Self::o(ast, nodep, 2), Self::o(ast, nodep, 1));
        if ast.is_wide(nodep)
            && matches!(ast.kind(lhsp), NodeKind::VarRef | NodeKind::ArraySel)
            && !sc_var_recurse(ast, lhsp) // Need special function for SC
            && !sc_var_recurse(ast, rhsp)
        {
            did = match ast.kind(rhsp) {
                NodeKind::Const => self.expand_wide_const(ast, nodep, rhsp),
                NodeKind::VarRef => self.expand_wide_var_ref(ast, nodep, rhsp),
                NodeKind::Sel => self.expand_wide_sel(ast, nodep, rhsp),
                NodeKind::ArraySel => self.expand_wide_array_sel(ast, nodep, rhsp),
                NodeKind::Concat => self.expand_wide_concat(ast, nodep, rhsp),
                NodeKind::Extend => self.expand_wide_extend(ast, nodep, rhsp),
                NodeKind::Replicate => self.expand_wide_replicate(ast, nodep, rhsp),
                NodeKind::And => self.expand_wide_biop(ast, nodep, rhsp, NodeKind::And, ASSIGN_AND),
                NodeKind::Or => self.expand_wide_biop(ast, nodep, rhsp, NodeKind::Or, ASSIGN_OR),
                NodeKind::Not => self.expand_wide_not(ast, nodep, rhsp),
                NodeKind::Xor => self.expand_wide_biop(ast, nodep, rhsp, NodeKind::Xor, ASSIGN_XOR),
                NodeKind::ShiftL => self.expand_wide_shift(ast, nodep, rhsp, true),
                NodeKind::ShiftR => self.expand_wide_shift(ast, nodep, rhsp, false),
                NodeKind::Cond => self.expand_wide_cond(ast, nodep, rhsp),
                _ => false,
            };
        } else if ast.kind(lhsp) == NodeKind::Sel {
            did = self.expand_lhs(ast, nodep, lhsp);
        }
        // Cleanup common code
        if did {
            let u = ast.unlink_fr_back_nolink(nodep);
            ast.delete_tree(u);
        }
        self.stmtp = saved;
    }

    //--------------------
    fn visit_var(&mut self, _ast: &mut Ast, _nodep: NodeId) {} // Don't hit varrefs under vars
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        ast.iterate_children(self, nodep);
    }
}

impl ExpandVisitor<'_> {
    fn expand_wide_concat(&mut self, ast: &mut Ast, nodep: NodeId, rhsp: NodeId) -> bool {
        if !self.do_expand_wide(ast, rhsp) {
            return false;
        }
        self.did_pattern(ASSIGN_CONCAT);
        let fl = ast.fileline(rhsp);
        // Lhs or Rhs may be word, long, or quad.
        // newAstWordSelClone nicely abstracts the difference.
        let (l, r) = (Self::o(ast, rhsp, 1), Self::o(ast, rhsp, 2));
        let rhsshift = ast.width_min(r);
        // Sometimes doing the words backwards is preferable.
        // When we have x={x,foo} backwards is better, when x={foo,x} forward is better
        // However V3Subst tends to rip this up, so not worth optimizing now.
        for w in 0..ast.width_words(rhsp) {
            let g = self.new_word_grab_shift(ast, fl, w, l, rhsshift);
            let s = self.new_ast_word_sel_clone(ast, r, w);
            let or = self.or(ast, fl, g, s);
            self.add_word_assign(ast, nodep, w, or);
        }
        true
    }

    fn expand_wide_replicate(&mut self, ast: &mut Ast, nodep: NodeId, rhsp: NodeId) -> bool {
        if !self.do_expand_wide(ast, rhsp) {
            return false;
        }
        self.did_pattern(ASSIGN_REPLICATE);
        let fl = ast.fileline(nodep);
        let lhsp = Self::o(ast, rhsp, 1);
        let lhswidth = ast.width_min(lhsp);
        let countp = Self::o(ast, rhsp, 2);
        assert!(
            Self::is_const(ast, countp),
            "Replication value isn't a constant.  Checked earlier!"
        );
        let times = Self::const_u32(ast, countp);
        for w in 0..ast.width_words(rhsp) {
            let mut newp;
            if lhswidth == 1 {
                let c = self.clone_pure(ast, lhsp, true);
                newp = self.negate(ast, fl, c);
                // Replicate always unsigned
                dtype_chg_width_signed(
                    ast,
                    &mut self.dtt,
                    newp,
                    VL_EDATASIZE,
                    VL_EDATASIZE,
                    VSigning::UNSIGNED,
                );
            } else {
                newp = self.new_ast_word_sel_clone(ast, lhsp, w);
                let rfl = ast.fileline(rhsp);
                for repnum in 1..times {
                    let g = self.new_word_grab_shift(ast, rfl, w, lhsp, lhswidth * repnum as i32);
                    newp = self.or(ast, fl, g, newp);
                }
            }
            self.add_word_assign(ast, nodep, w, newp);
        }
        true
    }

    /// The `SEL_FROM_WIDE` arm of `visit(AstSel*)` (V3Expand.cpp:582-720).
    fn sel_from_wide(&mut self, ast: &mut Ast, nodep: NodeId, fromp: NodeId, width: u32) {
        let nfl = ast.fileline(nodep);
        let lfl = ast.fileline(Self::o(ast, nodep, 2));
        let ffl = ast.fileline(fromp);

        // To extract an up-to-64-bit value from a wide source, up to 3 words might be needed
        // from the source operand. Each word might need to be shifted by a different amount.
        // All word indices and shift amounts are derived from the LSB expression, so it might
        // be duplicated several times. The problem arises when the LSB expression itself is
        // a similar select, which results in an exponential size expansion.
        //
        // To avoid this, if the required expressions derived from the LSB expression are
        // large, and the LSB expression is required multiple times for the expansion, then
        // the LSB expression is evaluated into a temporary variable. This bounds the size
        // of the expansion on each Sel instance, hence the total expansion of nested Sels
        // is bounded linearly with the number of nested Sels (instead of exponentially).

        // Bit index of the selected LSB within its word
        let lsbp = Self::o(ast, nodep, 2);
        let e = self.new_sel_bit_bit(ast, lsbp);
        let mut l_bitp = self.try_fold(ast, e);
        let aligned =
            l_bitp.is_some_and(|b| Self::is_const(ast, b) && ast.const_data(b).num.is_eq_zero());

        // Which of the other 2 words the expansion might need
        let m_needed = width > 1 && !aligned;
        let h_needed = width > VL_EDATASIZE as u32;
        assert!(!h_needed || ast.is_quad(nodep), "Width mismatch");

        // Word indices
        let m_msb_offset = width.min(VL_EDATASIZE as u32) - 1;
        let h_msb_offset = width - 1;
        let lsbp = Self::o(ast, nodep, 2);
        let e = self.new_word_index(ast, lsbp, 0);
        let mut l_idxp = self.try_fold(ast, e);
        let mut m_idxp = if m_needed {
            let e = self.sel_word_idx(ast, nodep, lfl, m_msb_offset);
            self.try_fold(ast, e)
        } else {
            None
        };
        let mut h_idxp = if h_needed {
            let e = self.sel_word_idx(ast, nodep, lfl, h_msb_offset);
            self.try_fold(ast, e)
        } else {
            None
        };

        // If the LSB expression is needed multiple times, evaluate it into a temporary
        let n_copies = i32::from(l_bitp.is_none())
            + i32::from(l_idxp.is_none())
            + i32::from(m_needed && m_idxp.is_none())
            + i32::from(h_needed && h_idxp.is_none());
        if n_copies > 1
            && self.funcp.is_some()
            && let Some(stmtp) = self.stmtp
            && !self.is_impure(stmtp)
        {
            self.n_tmps += 1; // Use fresh set of temporaries
            let lsbp = self.unlink(ast, Self::o(ast, nodep, 2));
            let tmpp = self.add_local_tmp(ast, stmtp, "ExpandSel_Lsb", lsbp);
            let r = new_var_ref(ast, lfl, tmpp, VAccess::READ);
            ast.set_op2p(nodep, r);
        }

        // Rebuild remaining expressions derived from LSB if needed, now using the temporary
        let l_bitp = match l_bitp.take() {
            Some(b) => b,
            None => {
                let lsbp = Self::o(ast, nodep, 2);
                self.new_sel_bit_bit(ast, lsbp)
            }
        };
        let l_idxp = match l_idxp.take() {
            Some(b) => b,
            None => {
                let lsbp = Self::o(ast, nodep, 2);
                self.new_word_index(ast, lsbp, 0)
            }
        };
        if m_idxp.is_none() && m_needed {
            m_idxp = Some(self.sel_word_idx(ast, nodep, lfl, m_msb_offset));
        }
        if h_idxp.is_none() && h_needed {
            h_idxp = Some(self.sel_word_idx(ast, nodep, lfl, h_msb_offset));
        }

        // Construct term containing the bits of the low word - always needed
        let mut l_word = self.sel_word(ast, ffl, fromp, l_idxp);
        if ast.is_quad(nodep) {
            l_word = self.ccast_from(ast, nfl, l_word, nodep);
        }
        let lbc = self.clone_pure(ast, l_bitp, false);
        let nw = ast.width(nodep);
        let l_termp = self.shr(ast, nfl, l_word, lbc, nw);

        // Construct term containing the bits of the middle word - if needed
        let m_termp = if m_needed {
            let mut m_word = self.sel_word(ast, ffl, fromp, m_idxp.expect("mIdxp"));
            if ast.is_quad(nodep) {
                m_word = self.ccast_from(ast, nfl, m_word, nodep);
            }
            let k = self.c32(ast, lfl, VL_EDATASIZE as u32);
            let lbc = self.clone_pure(ast, l_bitp, false);
            let m_shiftp = self.sub(ast, lfl, k, lbc);
            // If we're selecting bit zero, then all 32 bits in the mid word
            // get shifted << by 32 bits, so ignore them.
            let zero = V3Number::new(Self::long_or_quad_width(ast, nodep));
            let z0 = self.c32(ast, nfl, 0);
            let lbc = self.clone_pure(ast, l_bitp, false);
            let eq = self.mk_cmp(ast, NodeKind::Eq, nfl, z0, lbc);
            let zc = self.const_num(ast, nfl, zero);
            let sh = self.shl(ast, nfl, m_word, m_shiftp, nw);
            Some(self.mk_cond(ast, nfl, eq, zc, sh))
        } else {
            None
        };

        // Construct term containing the bits of the high word - if needed
        let h_termp = if h_needed {
            let mut h_word = self.sel_word(ast, ffl, fromp, h_idxp.expect("hIdxp"));
            h_word = self.ccast_from(ast, nfl, h_word, nodep);
            let z0 = self.c32(ast, nfl, 0);
            let lbc = self.clone_pure(ast, l_bitp, false);
            let eq = self.mk_cmp(ast, NodeKind::Eq, nfl, z0, lbc);
            let k32 = self.c32(ast, lfl, VL_EDATASIZE as u32);
            let k64 = self.c32(ast, lfl, 64);
            let lbc = self.clone_pure(ast, l_bitp, false);
            let sub = self.sub(ast, lfl, k64, lbc);
            let h_shiftp = self.mk_cond(ast, nfl, eq, k32, sub);
            Some(self.shl(ast, nfl, h_word, h_shiftp, nw))
        } else {
            None
        };

        // Delete parts not captured during construction
        ast.delete_tree(l_bitp);
        ast.delete_tree(l_idxp);
        if let Some(m) = m_idxp {
            ast.delete_tree(m);
        }
        if let Some(h) = h_idxp {
            ast.delete_tree(h);
        }

        // Or reduce the terms
        let mut newp = l_termp;
        if let Some(m) = m_termp {
            newp = self.or(ast, nfl, m, newp);
        }
        if let Some(h) = h_termp {
            newp = self.or(ast, nfl, h, newp);
        }
        ast.dtype_from(newp, nodep);
        self.replace_with_delete(ast, nodep, newp);
    }

    /// `tryFold`: return simplified `exprp` if it simplifies to a small tree, otherwise None.
    fn try_fold(&mut self, ast: &mut Ast, exprp: NodeId) -> Option<NodeId> {
        // Size limit for inlining expressions (any arbitrary value results in
        // a bounded expansion. Picked a value to allow common simple forms.)
        const EXPAND_SEL_LSB_LIMIT: i32 = 8;
        // Simplify
        let exprp = constify_edit_cpp(ast, exprp, self.ctx);
        // Accept if not larger than the limit
        let mut count = 0;
        let larger = exists_node(ast, exprp, &mut |_, _| {
            count += 1;
            count > EXPAND_SEL_LSB_LIMIT
        });
        if !larger {
            return Some(exprp);
        }
        // Delete if rejected
        ast.delete_tree(exprp);
        None
    }

    /// `wordIdx`: the index of the word holding the bit 'offset' bits above the LSB.
    fn sel_word_idx(
        &mut self,
        ast: &mut Ast,
        nodep: NodeId,
        lfl: FileLineId,
        offset: u32,
    ) -> NodeId {
        let k = self.c32(ast, lfl, offset);
        let lsbp = Self::o(ast, nodep, 2);
        let lc = self.clone_pure(ast, lsbp, false);
        let msbp = self.add(ast, lfl, k, lc);
        let idxp = self.new_word_index(ast, msbp, 0);
        if ast.back(msbp).is_none() {
            ast.delete_tree(msbp);
        }
        idxp
    }

    /// `wordSel`: word 'idxp' of 'fromp', without consuming 'idxp'.
    fn sel_word(&mut self, ast: &mut Ast, ffl: FileLineId, fromp: NodeId, idxp: NodeId) -> NodeId {
        let clonep = self.clone_pure(ast, idxp, false);
        let wordp = self.new_word_sel_word(ast, ffl, fromp, clonep, 0);
        if ast.back(clonep).is_none() {
            ast.delete_tree(clonep);
        }
        wordp
    }
}

//######################################################################
// Expand class functions

/// `V3Expand::expandAll` (V3Expand.cpp:1299).
pub fn expand_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    // Verilator.cpp:555 gates the call on `v3Global.opt.fExpand()`.
    if !ctx.opts.fopt("expand") {
        return;
    }
    let mut impure = HashSet::new();
    expand_ok_visit(ast, netlist, &mut impure); // ExpandOkVisitor
    let dtt = dtype_table(ast, netlist);
    let expand_limit = ctx.opts.int("expand-limit");
    let const_eager = ctx.opts.fopt("const-eager");
    let mut v = ExpandVisitor {
        ctx,
        dtt,
        user1: HashSet::new(),
        impure,
        stmtp: None,
        funcp: None,
        stat_impure: 0.0,
        stat_wides: 0.0,
        stat_wide_words: 0.0,
        stat_wide_limited: 0.0,
        stat_temps: 0.0,
        stat_patterns: [0.0; 31],
        n_tmps: 0,
        expand_limit,
        const_eager,
    };
    ast.accept(&mut v, netlist);
    ast.do_deletes();
    // ~ExpandVisitor
    let (si, sw, sww, swl, st, sp) = (
        v.stat_impure,
        v.stat_wides,
        v.stat_wide_words,
        v.stat_wide_limited,
        v.stat_temps,
        v.stat_patterns,
    );
    let stats = &mut ctx.diag.stats;
    stats.add_sum("Optimizations, Expand, expanded wides", sw);
    stats.add_sum("Optimizations, Expand, expanded wide words", sww);
    stats.add_sum("Optimizations, Expand, not expanded impure", si);
    stats.add_sum("Optimizations, Expand, not expanded limit", swl);
    stats.add_sum("Optimizations, Expand, temporaries created", st);
    for (i, name) in PATTERN_NAMES.iter().enumerate() {
        let s: String = name
            .chars()
            .map(|c| {
                if c == '_' {
                    ' '
                } else {
                    c.to_ascii_lowercase()
                }
            })
            .collect();
        stats.add_sum(&format!("Optimizations, Expand, pattern {s}"), sp[i]);
    }
}
