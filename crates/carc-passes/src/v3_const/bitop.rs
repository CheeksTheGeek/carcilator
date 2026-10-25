// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `ConstBitOpTreeVisitor` (V3Const.cpp:104-925).
//!
//! The C++ visitor mutates a `LeafInfo*` that lives in its callers' frames.  Here the current
//! leaf is an owned `Option<LeafInfo>` that callers swap in and out around the nested
//! iteration (`VL_RESTORER(m_leafp)`).  `Restorer` objects become explicit `save`/`restore`
//! pairs; every early return that would have run the destructor restores first.

use std::collections::BTreeMap;

use carc_ast::{Ast, Group, NodeId, NodeKind as K, VBasicDTypeKwd, VSigning};
use carc_number::Number;

use super::ConstVisitor;
use super::astx as ax;
use super::mk::Mk;

const VL_EDATASIZE: i32 = 32;
const VL_IDATASIZE: i32 = 32;

/// `VL_MASK_Q(nbits)`
fn vl_mask_q(nbits: i32) -> u64 {
    if nbits <= 0 {
        0
    } else {
        u64::MAX >> (64 - nbits)
    }
}

/// `AstNodeDType::isIntegralOrPacked()` of `skipRefp()`
fn is_integral_or_packed(ast: &Ast, dt: NodeId) -> bool {
    let s = ax::skip_refp(ast, dt);
    match ast.kind(s) {
        K::BasicDType => {
            use VBasicDTypeKwd as W;
            [
                W::BIT,
                W::BYTE,
                W::INT,
                W::INTEGER,
                W::INTEGER2STATE,
                W::LOGIC,
                W::LOGIC2STATE,
                W::LONGINT,
                W::SHORTINT,
                W::UINT32,
                W::UINT64,
                W::TIME,
                W::TIME2STATE,
            ]
            .contains(&ast.basic_d_type_data(s).keyword)
        }
        K::PackArrayDType | K::StructDType | K::UnionDType => true,
        _ => false,
    }
}

/// `LeafInfo`: leaf node (either AstConst or AstVarRef)
#[derive(Clone, Default)]
struct LeafInfo {
    polarity: bool,
    lsb: i32,
    msb: i32,
    /// -1 means AstWordSel is not used.
    word_idx: i32,
    refp: Option<NodeId>,
    constp: Option<NodeId>,
}

impl LeafInfo {
    fn empty() -> LeafInfo {
        LeafInfo {
            polarity: true,
            lsb: 0,
            msb: 0,
            word_idx: -1,
            refp: None,
            constp: None,
        }
    }

    fn with_lsb(lsb: i32) -> LeafInfo {
        LeafInfo {
            lsb,
            ..LeafInfo::empty()
        }
    }

    fn set_leaf_ref(&mut self, ast: &Ast, refp: NodeId) {
        assert!(
            self.refp.is_none() && self.constp.is_none(),
            "Must be called just once"
        );
        self.refp = Some(refp);
        let varp = ax::varref_varp(ast, refp).expect("Unlinked VarRef");
        self.msb = ax::width_min(ast, varp) - 1;
    }

    fn set_leaf_const(&mut self, ast: &Ast, constp: NodeId) {
        assert!(
            self.refp.is_none() && self.constp.is_none(),
            "Must be called just once"
        );
        self.constp = Some(constp);
        self.msb = ax::width_min(ast, constp) - 1;
    }

    // updateBitRange(), limitBitRangeToLsb(), and polarity() must be called during ascending
    // back to the root.
    fn update_bit_range(&mut self, new_lsb: i32, new_msb: i32) {
        if (self.lsb <= self.msb && new_lsb > new_msb)
            || (self.lsb > self.msb && self.lsb < new_lsb)
        {
            // When the new bit range is out of m_refp, clear polarity because nodes below is
            // shifted out to zero.
            // This kind of clear may happen several times. e.g. (!(1'b1 >> 1)) >> 1
            self.polarity = true;
        }
        self.lsb = new_lsb;
        self.msb = new_msb;
    }

    fn update_bit_range_ccast(&mut self, ast: &Ast, castp: NodeId) {
        let w = ax::width(ast, castp);
        self.update_bit_range(self.lsb, self.msb.min(self.lsb + w - 1));
    }

    fn update_bit_range_shift(&mut self, ast: &Ast, shiftp: NodeId) {
        let amount = ax::const_to_uint(ast, ax::rhsp(ast, shiftp)) as i32;
        self.update_bit_range(self.lsb + amount, self.msb);
    }

    fn limit_bit_range_to_lsb(&mut self) {
        self.update_bit_range(self.lsb, self.msb.min(self.lsb));
    }

    fn missing_word_sel(&self, ast: &Ast) -> bool {
        // When V3Expand is skipped, WordSel is not inserted.
        ax::is_wide(ast, self.refp.expect("refp")) && self.word_idx == -1
    }

    fn msb(&self, ast: &Ast) -> i32 {
        self.msb.min(self.var_width(ast) - 1)
    }

    fn var_width(&self, ast: &Ast) -> i32 {
        let refp = self.refp.expect("m_refp should be set");
        let varp = ax::varref_varp(ast, refp).expect("Unlinked VarRef");
        let width = ax::width_min(ast, varp);
        if !ax::is_wide(ast, refp) {
            assert!(self.word_idx == -1, "Bad word index into non-wide");
            width
        } else {
            if self.missing_word_sel(ast) {
                return width;
            }
            assert!(self.word_idx >= 0, "Bad word index into wide");
            let bits_in_msw = if width & 31 != 0 {
                width & 31
            } else {
                VL_EDATASIZE
            };
            let words = (ax::width(ast, refp) + 31) / 32;
            if self.word_idx == words - 1 {
                bits_in_msw
            } else {
                VL_EDATASIZE
            }
        }
    }
}

/// `BitPolarityEntry`: found bit polarity during iterate()
struct BitPolarityEntry {
    info: LeafInfo,
    polarity: bool,
    bit: i32,
}

/// `FrozenNodeInfo`: context when a frozen node is found; ordered by lsb then polarity
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct FrozenNodeInfo {
    lsb: i32,
    polarity: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tree {
    And,
    Or,
    Xor,
    None,
}

/// `VarInfo`: collect information for each Variable to transform
struct VarInfo {
    /// -1: result is not known, 0 or 1: result of this tree
    known_result: i32,
    refp: NodeId,
    width: i32,
    /// Coefficient of each bit
    bit_polarity: Number,
}

type ResultTerm = (NodeId, u32, bool);

impl VarInfo {
    fn new(refp: NodeId, width: i32) -> VarInfo {
        let mut bit_polarity = Number::new(width);
        bit_polarity.set_all_bits_x();
        VarInfo {
            known_result: -1,
            refp,
            width,
            bit_polarity,
        }
    }

    fn has_const_result(&self) -> bool {
        self.known_result >= 0 || self.bit_polarity.is_all_x()
    }

    /// The constant result. Only valid if `has_const_result()` returned true.
    fn const_result(&self) -> bool {
        // Note that this condition covers m_knownResult == -1 but m_bitPolarity.isAllX(),
        // in which case the result is 0
        self.known_result == 1
    }

    fn set_polarity(&mut self, tree: Tree, comp_bit: bool, bit: i32) {
        // Ignore if already determined a known reduction
        if self.known_result >= 0 {
            return;
        }
        assert!(
            bit < self.width,
            "Bit index out of range: {} width: {}",
            bit,
            self.width
        );
        if self.bit_polarity.bit_is_x(bit) {
            // The bit is not yet marked with either polarity
            self.bit_polarity.set_bit(bit, u8::from(comp_bit));
        } else {
            // The bit has already been marked with some polarity
            let same_flag = self.bit_polarity.bit_is1(bit) == comp_bit;
            if tree == Tree::Xor {
                assert!(comp_bit && same_flag, "Only true is set in Xor tree");
                // a ^ a ^ b == b so we can ignore a
                self.bit_polarity.set_bit(bit, b'x');
            } else {
                // And, Or
                // Can ignore this nodep as the bit is already marked with the same polarity
                if same_flag {
                    return; // a & a == a, b | b == b
                }
                // Otherwise result is constant (a & ~a == 0) or (a | ~a == 1)
                self.known_result = if tree == Tree::And { 0 } else { 1 };
                self.bit_polarity.set_all_bits_x(); // The variable is not referred anymore
            }
        }
    }

    /// Return reduction term for this VarInfo, together with the number of ops in the term,
    /// and a boolean indicating if the term is clean (1-bit vs multi-bit value)
    fn result_term(&self, ast: &mut Ast, mk: &mut Mk, tree: Tree) -> ResultTerm {
        assert!(
            !self.has_const_result(),
            "getTerm on reduction that yields constant"
        );
        let refp = self.refp;
        let fl = ast.fileline(refp);
        let varp = ax::varref_varp(ast, refp).expect("Unlinked VarRef");

        // Get the term we are referencing (the WordSel, if wide, otherwise just the VarRef)
        let mut srcp = refp;
        if let Some(b) = ast.back(refp)
            && ast.kind(b) == K::WordSel
        {
            srcp = b;
        }
        let srcp = ast.clone_tree(srcp, false);

        // Signed variables might have redundant sign bits that need masking.
        let width = self.width;
        let has_redundant_sign_bits = ax::is_signed(ast, varp)
            && (if ax::is_wide(ast, refp) {
                width != VL_EDATASIZE
            } else {
                width < 8 || !(width as u32).is_power_of_two()
            });

        // Get the mask that selects the bits that are relevant in this term
        let mut mask_num = Number::with_value(width, 0, true);
        mask_num.op_bits_non_xz(&self.bit_polarity); // 'x' -> 0, 0->1, 1->1
        let mask_val = mask_num.to_uquad();
        assert!(
            mask_val != 0,
            "Should have been recognized as having const 0 result"
        );

        // Parts of the return value
        let mut resultp = srcp; // The tree for this term
        let mut ops = 0u32; // Number of ops in this term
        let clean; // Whether the term is clean (has value 0 or 1)

        if mask_val.is_power_of_two() {
            // If we only want a single bit, shift it out instead of a masked compare. Shifts
            // don't go through the flags register on x86 and are hence faster. This is also
            // always fewer or same ops as mask and compare, but with shorter instructions on
            // x86.

            // Find the index of the bit we want.
            let bit = mask_val.trailing_zeros() as i32;
            // If we want something other than the bottom bit, shift it out
            if bit != 0 {
                let amount = mk.const_u32(ast, fl, bit as u32);
                resultp = mk.shift(ast, K::ShiftR, fl, resultp, amount, width);
                ops += 1;
            }
            // Negate it if necessary
            let negate = self.bit_polarity.bit_is0(bit);
            if negate {
                resultp = mk.expr(ast, K::Not, fl, &[resultp]);
                ops += 1;
            }
            // Clean if MSB of unsigned value, and not negated
            clean = (bit == width - 1) && !has_redundant_sign_bits && !negate;
        } else {
            // We want multiple bits. Go ahead and extract them.

            // Check if masking is required, and if so apply it
            let needs_masking = mask_val != vl_mask_q(width) || has_redundant_sign_bits;
            if needs_masking {
                let m = mk.const_num(ast, fl, &mask_num);
                resultp = mk.expr(ast, K::And, fl, &[m, resultp]);
                ops += 1;
            }

            // Create the sub-expression for this term
            if tree == Tree::Xor {
                if needs_masking {
                    // Reduce the masked term to the minimum known width,
                    // to use the smallest RedXor formula
                    let width_min = mask_num.width_to_fit();
                    chg_width(ast, mk, resultp, width_min, width_min);
                }
                resultp = mk.expr(ast, K::RedXor, fl, &[resultp]);
                ops += 1;
                clean = false;
                // VL_REDXOR_* returns IData, set width accordingly to avoid unnecessary casts
                chg_width(ast, mk, resultp, VL_IDATASIZE, 1);
            } else if tree == Tree::And {
                let mut comp_num = Number::with_value(width, 0, true);
                comp_num.op_bits_one(&self.bit_polarity); // 'x'->0, 0->0, 1->1
                let c = mk.const_num(ast, fl, &comp_num);
                resultp = mk.expr(ast, K::Eq, fl, &[c, resultp]);
                ops += 1;
                clean = true;
            } else {
                // Or
                let mut comp_num = Number::with_value(width, 0, true);
                comp_num.op_bits_one(&self.bit_polarity); // 'x'->0, 0->0, 1->1
                let copy = comp_num.clone();
                comp_num.op_xor(&copy, &mask_num);
                let c = mk.const_num(ast, fl, &comp_num);
                resultp = mk.expr(ast, K::Neq, fl, &[c, resultp]);
                ops += 1;
                clean = true;
            }
        }
        (resultp, ops, clean)
    }
}

/// `dtypeChgWidth(width, widthMin)`: keep the current signedness
fn chg_width(ast: &mut Ast, mk: &mut Mk, id: NodeId, width: i32, width_min: i32) {
    let dt = ast.dtype(id).expect("No dtype when changing width");
    let numeric = ax::dtype_meta(ast, dt).2;
    mk.chg_width_signed(ast, id, width, width_min, numeric);
}

/// Saved visitor state of a `Restorer`
struct Saved {
    polarities: usize,
    frozen: usize,
    ops: u32,
    polarity: bool,
}

/// The analysis half of `ConstBitOpTreeVisitor`
struct Analyzer<'a> {
    ast: &'a Ast,
    failed: bool,
    /// Flip when AstNot comes
    polarity: bool,
    /// Number of operations such as And, Or, Xor, Sel...
    ops: u32,
    /// Current LSB
    lsb: i32,
    /// AstConst or AstVarRef that currently looking for
    leaf: Option<LeafInfo>,
    rootp: NodeId,
    root_kind: K,
    /// Nodes that cannot be optimized
    frozen: Vec<(NodeId, FrozenNodeInfo)>,
    /// Polarity of bits found during iterate()
    bit_pols: Vec<BitPolarityEntry>,
    /// VarInfo for each variable, [0] is None
    var_infos: Vec<Option<VarInfo>>,
    /// Base index of var_infos keyed by VarScope/Var, zero means not set yet.
    base_idxs: std::collections::HashMap<NodeId, usize>,
}

impl<'a> Analyzer<'a> {
    fn is_and_tree(&self) -> bool {
        self.root_kind == K::And
    }
    fn is_or_tree(&self) -> bool {
        self.root_kind == K::Or
    }
    fn is_xor_tree(&self) -> bool {
        self.root_kind == K::Xor || self.root_kind == K::RedXor
    }
    fn tree(&self) -> Tree {
        if self.is_and_tree() {
            Tree::And
        } else if self.is_or_tree() {
            Tree::Or
        } else if self.is_xor_tree() {
            Tree::Xor
        } else {
            Tree::None
        }
    }

    /// `CONST_BITOP_RETURN_IF(cond, ...)`: true when the caller must return
    fn ret_if(&mut self, cond: bool) -> bool {
        self.set_failed(cond)
    }

    /// `setFailed`
    fn set_failed(&mut self, fail: bool) -> bool {
        if fail && !self.failed {
            self.failed = true;
        }
        self.failed
    }

    fn incr_ops(&mut self) {
        self.ops += 1;
    }

    fn save(&self) -> Saved {
        Saved {
            polarities: self.bit_pols.len(),
            frozen: self.frozen.len(),
            ops: self.ops,
            polarity: self.polarity,
        }
    }

    fn restore(&mut self, s: &Saved) {
        assert!(
            self.bit_pols.len() >= s.polarities,
            "m_bitPolarities must grow monotonically"
        );
        assert!(
            self.frozen.len() >= s.frozen,
            "m_frozenNodes must grow monotonically"
        );
        self.bit_pols.truncate(s.polarities);
        self.frozen.truncate(s.frozen);
        self.ops = s.ops;
        self.polarity = s.polarity;
    }

    fn get_var_info(&mut self, leaf: &LeafInfo) -> usize {
        let ast = self.ast;
        let refp = leaf.refp.expect("null varref in And/Or/Xor optimization");
        let key = ast
            .var_ref_data(refp)
            .var_scopep
            .or_else(|| ax::varref_varp(ast, refp))
            .expect("Unlinked VarRef");
        let base = *self.base_idxs.entry(key).or_insert(0);
        let base = if base == 0 {
            // Not set yet
            let base = self.var_infos.len();
            self.base_idxs.insert(key, base);
            let dt = ast.dtype(refp).expect("VarRef without dtype");
            let num_words = if ax::dtype_width(ast, dt) > 64 {
                ((ax::dtype_width(ast, dt) + 31) / 32) as usize
            } else {
                1
            };
            self.var_infos.resize_with(base + num_words, || None);
            base
        } else {
            base
        };
        let idx = base + leaf.word_idx.max(0) as usize;
        if self.var_infos[idx].is_none() {
            self.var_infos[idx] = Some(VarInfo::new(refp, leaf.var_width(ast)));
            if leaf.missing_word_sel(ast) {
                // ConstBitOpTreeVisitor makes some constants for masks and its type is
                // uint64_t. That's why V3Expand, that inserts WordSel, is needed.
                self.set_failed(true); // "V3Expand is skipped"
            }
        } else {
            let other = self.var_infos[idx].as_ref().unwrap().refp;
            if !ax::same_node(ast, other, refp) {
                self.set_failed(true); // "different var (scope?)"
            }
        }
        idx
    }

    /// Traverse down to see AstConst or AstVarRef
    fn find_leaf(&mut self, nodep: NodeId, expect_const: bool) -> LeafInfo {
        let ast = self.ast;
        if !ast
            .dtype(nodep)
            .is_some_and(|d| is_integral_or_packed(ast, d))
        {
            return LeafInfo::empty();
        }
        let saved = self.leaf.replace(LeafInfo::with_lsb(self.lsb));
        self.visit(nodep);
        let info = std::mem::replace(&mut self.leaf, saved).expect("leaf");
        let mut ok = !self.failed;
        if expect_const {
            ok &= info.refp.is_none() && info.constp.is_some();
        } else {
            ok &= info.refp.is_some() && info.constp.is_none();
        }
        if ok { info } else { LeafInfo::empty() }
    }

    fn iterate_children(&mut self, nodep: NodeId) {
        let ast = self.ast;
        for n in 1..=4 {
            let mut cur = ast.op(nodep, n);
            while let Some(c) = cur {
                self.visit(c);
                cur = ast.next(c);
            }
        }
    }

    fn visit(&mut self, nodep: NodeId) {
        let ast = self.ast;
        match ast.kind(nodep) {
            K::CCast => self.visit_c_cast(nodep),
            K::ShiftR => self.visit_shift_r(nodep),
            K::Not => self.visit_not(nodep),
            K::WordSel => self.visit_word_sel(nodep),
            K::VarRef => {
                if self.ret_if(self.leaf.is_none()) {
                    return;
                }
                self.leaf.as_mut().unwrap().set_leaf_ref(ast, nodep);
            }
            K::Const => {
                if self.ret_if(self.leaf.is_none()) {
                    return;
                }
                self.leaf.as_mut().unwrap().set_leaf_const(ast, nodep);
            }
            K::RedXor => self.visit_red_xor(nodep),
            k if k.is_group(Group::NodeBiop) => self.visit_node_biop(nodep),
            _ => {
                // Hit unexpected op
                self.set_failed(true);
            }
        }
    }

    fn visit_c_cast(&mut self, nodep: NodeId) {
        self.iterate_children(nodep);
        let ast = self.ast;
        if let Some(l) = self.leaf.as_mut() {
            l.update_bit_range_ccast(ast, nodep);
        }
    }

    fn visit_shift_r(&mut self, nodep: NodeId) {
        let ast = self.ast;
        if self.ret_if(self.leaf.is_none()) {
            return;
        }
        let rhsp = ax::rhsp(ast, nodep);
        if self.ret_if(ast.kind(rhsp) != K::Const) {
            return;
        }
        let amount = ax::const_to_uint(ast, rhsp) as i32;
        self.lsb += amount;
        self.incr_ops();
        self.visit(ax::lhsp(ast, nodep));
        self.leaf
            .as_mut()
            .unwrap()
            .update_bit_range_shift(ast, nodep);
        self.lsb -= amount;
    }

    fn visit_not(&mut self, nodep: NodeId) {
        let ast = self.ast;
        if self.ret_if(ax::width_min(ast, nodep) != 1) {
            return;
        }
        let mut lhsp = ax::lhsp(ast, nodep);
        let castp = (ast.kind(lhsp) == K::CCast).then_some(lhsp);
        if let Some(c) = castp {
            lhsp = ax::lhsp(ast, c);
        }
        if self.ret_if(
            !self.is_xor_tree() && ast.kind(lhsp) != K::VarRef && ast.kind(lhsp) != K::ShiftR,
        ) {
            return;
        }
        self.incr_ops();
        self.polarity = !self.polarity;
        self.iterate_children(nodep);
        // Don't restore m_polarity for Xor as it counts parity of the entire tree
        if !self.is_xor_tree() {
            self.polarity = !self.polarity;
        }
        if let (Some(l), Some(c)) = (self.leaf.as_mut(), castp) {
            l.update_bit_range_ccast(ast, c);
        }
        if let Some(l) = self.leaf.as_mut() {
            l.polarity = !l.polarity;
        }
    }

    fn visit_word_sel(&mut self, nodep: NodeId) {
        let ast = self.ast;
        if self.ret_if(self.leaf.is_none()) {
            return;
        }
        let bitp = ax::opt(ast, nodep, "bitp").expect("WordSel without bitp");
        if self.ret_if(ast.kind(bitp) != K::Const) {
            return;
        }
        let leaf = self.leaf.as_mut().unwrap();
        assert!(leaf.word_idx == -1, "Unexpected nested WordSel");
        leaf.word_idx = ax::const_to_sint(ast, bitp);
        self.visit(ax::fromp(ast, nodep));
    }

    fn visit_red_xor(&mut self, nodep: NodeId) {
        let saved = self.save();
        if !self.red_xor_inner(nodep) {
            self.restore(&saved);
        }
    }

    /// Returns true when the `Restorer` was disabled (all checks passed)
    fn red_xor_inner(&mut self, nodep: NodeId) -> bool {
        let ast = self.ast;
        if self.ret_if(self.root_kind != K::Xor) {
            return false;
        }
        let mut lhsp = ax::lhsp(ast, nodep);
        let castp = (ast.kind(lhsp) == K::CCast).then_some(lhsp);
        if let Some(c) = castp {
            lhsp = ax::lhsp(ast, c);
        }
        if ast.kind(lhsp) == K::And {
            // '^(mask & leaf)'
            let andp = lhsp;
            let mask = self.find_leaf(ax::lhsp(ast, andp), true);
            if self.ret_if(mask.constp.is_none() || mask.lsb != 0) {
                return false;
            }
            let mut r = self.find_leaf(ax::rhsp(ast, andp), false);
            if self.ret_if(r.refp.is_none()) {
                return false;
            }
            if let Some(c) = castp {
                r.update_bit_range_ccast(ast, c);
            }
            // Now all subtree succeeded
            let mask_num = &ast.const_data(mask.constp.unwrap()).num;
            self.incr_ops();
            self.incr_ops();
            // Mark all bits checked in this reduction
            let max_bit_idx = (r.lsb + mask_num.width()).min(r.msb(ast) + 1);
            for bit_idx in r.lsb..max_bit_idx {
                let mask_idx = bit_idx - r.lsb;
                if mask_num.bit_is0(mask_idx) {
                    continue;
                }
                // Set true, m_polarity takes care of the entire parity
                self.bit_pols.push(BitPolarityEntry {
                    info: r.clone(),
                    polarity: true,
                    bit: bit_idx,
                });
            }
        } else {
            // '^leaf'
            let mut r = self.find_leaf(lhsp, false);
            if self.ret_if(r.refp.is_none()) {
                return false;
            }
            if let Some(c) = castp {
                r.update_bit_range_ccast(ast, c);
            }
            // Now all checks passed
            self.incr_ops();
            // Mark all bits checked by this comparison
            for bit_idx in r.lsb..=r.msb(ast) {
                self.bit_pols.push(BitPolarityEntry {
                    info: r.clone(),
                    polarity: true,
                    bit: bit_idx,
                });
            }
        }
        true
    }

    fn visit_node_biop(&mut self, nodep: NodeId) {
        let ast = self.ast;
        let kind = ast.kind(nodep);
        if kind == K::And && is_const_value(ast, ax::lhsp(ast, nodep), 1) {
            // 1 & _
            // Always reach past a plain making AND
            let saved = self.save();
            self.incr_ops();
            self.visit(ax::rhsp(ast, nodep));
            if let Some(l) = self.leaf.as_mut() {
                l.limit_bit_range_to_lsb();
            }
            if self.ret_if(self.failed) {
                self.restore(&saved);
            }
            // Now all checks passed
        } else if kind == self.root_kind {
            // And, Or, Xor
            // subtree under NOT can be optimized only in XOR tree.
            if self.ret_if(!self.polarity && !self.is_xor_tree()) {
                return;
            }
            self.incr_ops();
            for right in [false, true] {
                let saved_leaf = self.leaf.replace(LeafInfo::with_lsb(self.lsb));
                let saved = self.save();
                let mut opp = if right {
                    ax::rhsp(ast, nodep)
                } else {
                    ax::lhsp(ast, nodep)
                };
                let orig_failed = self.failed;
                self.visit(opp);
                let leaf_info = std::mem::replace(&mut self.leaf, saved_leaf).expect("leaf");
                if leaf_info.constp.is_some() || self.failed {
                    // Revert changes in leaf
                    self.restore(&saved);
                    // Reach past a cast then add to frozen nodes to be added to final reduction
                    if ast.kind(opp) == K::CCast {
                        opp = ax::lhsp(ast, opp);
                    }
                    let pol = self.is_xor_tree() || self.polarity; // Only AND/OR tree needs polarity
                    assert!(pol, "AND/OR tree expects m_polarity==true");
                    self.frozen.push((
                        opp,
                        FrozenNodeInfo {
                            lsb: self.lsb,
                            polarity: pol,
                        },
                    ));
                    self.failed = orig_failed;
                    continue;
                }
                // Now all checks passed
                if leaf_info.refp.is_some() {
                    // The conditional on the lsb being in range is necessary for some
                    // degenerate case, e.g.: (IData)((QData)wide[0] >> 32), or <1-bit-var> >> 1,
                    // which is just zero
                    if leaf_info.lsb <= leaf_info.msb(ast) {
                        let pol = self.is_xor_tree() || leaf_info.polarity;
                        let bit = leaf_info.lsb;
                        self.bit_pols.push(BitPolarityEntry {
                            info: leaf_info,
                            polarity: pol,
                            bit,
                        });
                    } else if (self.is_and_tree() && leaf_info.polarity)
                        || (self.is_or_tree() && !leaf_info.polarity)
                    {
                        // If there is a constant 0 term in an And tree or 1 term in an Or tree,
                        // we must include it. Fudge this by adding a bit with both polarities,
                        // which will simplify to zero or one respectively.
                        // Note that Xor tree does not need this kind of care, polarity of Xor
                        // tree is already cared when visitin AstNot. Taking xor with 1'b0 is
                        // nop.
                        self.bit_pols.push(BitPolarityEntry {
                            info: leaf_info.clone(),
                            polarity: true,
                            bit: 0,
                        });
                        self.bit_pols.push(BitPolarityEntry {
                            info: leaf_info,
                            polarity: false,
                            bit: 0,
                        });
                    }
                }
            }
        } else if (self.is_and_tree() && kind == K::Eq) || (self.is_or_tree() && kind == K::Neq) {
            let saved = self.save();
            if !self.eq_neq_inner(nodep) {
                self.restore(&saved);
            }
        } else {
            // Mixture of different ops cannot be optimized
            self.set_failed(true);
        }
    }

    /// Eq/Neq branch of `visit(AstNodeBiop*)`; returns true when the Restorer was disabled.
    fn eq_neq_inner(&mut self, nodep: NodeId) -> bool {
        let ast = self.ast;
        if self.ret_if(!self.polarity) {
            return false;
        }
        if self.ret_if(self.lsb != 0) {
            return false; // the result of EQ/NE is 1 bit width
        }
        let mut lhsp = ax::lhsp(ast, nodep);
        if ast.kind(lhsp) == K::CCast {
            lhsp = ax::lhsp(ast, lhsp);
        }
        if self.ret_if(ast.kind(lhsp) != K::Const) {
            return false;
        }
        let comp_num = ast.const_data(lhsp).num.clone();
        let rhs = ax::rhsp(ast, nodep);
        if ast.kind(rhs) == K::And {
            // comp == (mask & v)
            let andp = rhs;
            let mask = self.find_leaf(ax::lhsp(ast, andp), true);
            if self.ret_if(mask.constp.is_none() || mask.lsb != 0) {
                return false;
            }
            let r = self.find_leaf(ax::rhsp(ast, andp), false);
            if self.ret_if(r.refp.is_none()) {
                return false;
            }
            // Now all checks passed
            let mask_num = ast.const_data(mask.constp.unwrap()).num.clone();
            self.incr_ops();
            self.incr_ops();
            self.set_polarities(&comp_num, &r, Some(&mask_num));
        } else {
            // comp == v
            let r = self.find_leaf(rhs, false);
            if self.ret_if(r.refp.is_none()) {
                return false;
            }
            // Now all checks passed
            self.incr_ops();
            self.set_polarities(&comp_num, &r, None);
        }
        true
    }

    fn set_polarities(&mut self, comp_num: &Number, r: &LeafInfo, maskp: Option<&Number>) {
        let ast = self.ast;
        let mask_flip = self.is_and_tree() ^ r.polarity;
        let mut constant_width = comp_num.width();
        if let Some(m) = maskp {
            constant_width = constant_width.max(m.width());
        }
        let msb = r.msb(ast);
        let max_bit_idx = (r.lsb + constant_width).max(msb + 1);
        // Mark all bits checked by this comparison
        for bit_idx in r.lsb..max_bit_idx {
            let mask_idx = bit_idx - r.lsb;
            let mask0 = maskp.is_some_and(|m| m.bit_is0(mask_idx));
            let out_of_range = bit_idx > msb;
            if mask0 || out_of_range {
                // RHS is 0
                if comp_num.bit_is1(mask_idx) {
                    // LHS is 1
                    // And tree: 1 == 0 => always false, set v && !v
                    // Or tree : 1 != 0 => always true, set v || !v
                    self.bit_pols.push(BitPolarityEntry {
                        info: r.clone(),
                        polarity: true,
                        bit: 0,
                    });
                    self.bit_pols.push(BitPolarityEntry {
                        info: r.clone(),
                        polarity: false,
                        bit: 0,
                    });
                    break;
                } else {
                    // This bitIdx is irrelevant
                    continue;
                }
            }
            let polarity = comp_num.bit_is1(mask_idx) != mask_flip;
            self.bit_pols.push(BitPolarityEntry {
                info: r.clone(),
                polarity,
                bit: bit_idx,
            });
        }
    }

    /// `ConstBitOpTreeVisitor(nodep, externalOps, ids)` constructor body
    fn run(&mut self) {
        let ast = self.ast;
        let nodep = self.rootp;
        // Fill nullptr at [0] because a base index of 0 means not set yet
        self.var_infos.push(None);
        if self.ret_if(self.tree() == Tree::None) {
            return;
        }
        if ast.kind(nodep).is_group(Group::NodeBiop) {
            self.visit(nodep);
        } else {
            assert!(ast.kind(nodep) == K::RedXor, "Must be RedXor");
            self.incr_ops();
            self.iterate_children(nodep);
        }
        let entries = std::mem::take(&mut self.bit_pols);
        let tree = self.tree();
        for entry in &entries {
            let idx = self.get_var_info(&entry.info);
            self.var_infos[idx]
                .as_mut()
                .expect("var info")
                .set_polarity(tree, entry.polarity, entry.bit);
        }
        self.bit_pols = entries;
        assert!(
            self.is_xor_tree() || self.polarity,
            "must be the original polarity"
        );
    }
}

/// `isConst(nodep, value)`
fn is_const_value(ast: &Ast, n: NodeId, value: u32) -> bool {
    ax::is_const(ast, n) && ast.const_data(n).num.to_uint() == value
}

/// `ConstBitOpTreeVisitor::simplify`
///
/// Transform as below.
/// v[0] & v[1] => 2'b11 == (2'b11 & v)
/// v[0] | v[1] => 2'b00 != (2'b11 & v)
/// v[0] ^ v[1] => ^{2'b11 & v}
/// (3'b011 == (3'b011 & v)) & v[2]  => 3'b111 == (3'b111 & v)
/// (3'b000 != (3'b011 & v)) | v[2]  => 3'b000 != (3'b111 & v)
/// Reduction ops are transformed in the same way.
/// &{v[0], v[1]} => 2'b11 == (2'b11 & v)
pub(super) fn simplify(
    v: &mut ConstVisitor<'_>,
    ast: &mut Ast,
    nodep: NodeId,
    result_width: i32,
    external_ops: u32,
) -> Option<NodeId> {
    assert!((1..=64).contains(&result_width), "resultWidth out of range");

    // Walk tree, gathering all terms referenced in expression
    let mut an = Analyzer {
        ast: &*ast,
        failed: false,
        polarity: true,
        ops: external_ops,
        lsb: 0,
        leaf: None,
        rootp: nodep,
        root_kind: ast.kind(nodep),
        frozen: Vec::new(),
        bit_pols: Vec::new(),
        var_infos: Vec::new(),
        base_idxs: std::collections::HashMap::new(),
    };
    an.run();
    let Analyzer {
        failed,
        polarity,
        ops: visitor_ops,
        frozen,
        var_infos,
        root_kind,
        ..
    } = an;
    let is_and = root_kind == K::And;
    let is_or = root_kind == K::Or;
    let is_xor = root_kind == K::Xor || root_kind == K::RedXor;
    let tree = if is_and {
        Tree::And
    } else if is_or {
        Tree::Or
    } else {
        Tree::Xor
    };

    // If failed on root node is not optimizable, or there are no variable terms, then done
    if failed || var_infos.len() == 1 {
        return None;
    }

    // FileLine used for constructing all new nodes in this function
    let fl = ast.fileline(nodep);
    let mk = &mut v.mk;

    // Get partial result each term referenced, count total number of ops and keep track of
    // whether we have clean/dirty terms. var_infos appears in deterministic order, so the
    // optimized tree is deterministic as well.
    let mut termps: Vec<NodeId> = Vec::with_capacity(var_infos.len() - 1);
    let mut result_ops = 0u32;
    let mut has_clean_term = false;
    let mut has_dirty_term = false;

    for vi in var_infos.iter().flatten() {
        if vi.has_const_result() {
            // If a constant term is known, we can either drop it or the whole tree is constant
            let resultp;
            if vi.const_result() {
                assert!(is_or, "Only OR tree can yield known 1 result");
                // Known 1 bit in OR tree, whole result is 1
                resultp = mk.const_bit(ast, fl, true);
            } else if is_and {
                // Known 0 bit in AND tree, whole result is 0
                resultp = mk.const_bit(ast, fl, false);
            } else {
                // Known 0 bit in OR or XOR tree. Ignore it.
                continue;
            }
            // Set width and widthMin precisely
            chg_width(ast, mk, resultp, result_width, 1);
            for t in &termps {
                ast.delete_tree(*t);
            }
            return Some(resultp);
        }
        let (termp, ops, clean) = vi.result_term(ast, mk, tree);
        termps.push(termp);
        result_ops += ops;
        if clean {
            has_clean_term = true;
        } else {
            has_dirty_term = true;
        }
    }

    // Group by FrozenNodeInfo
    let mut frozen_nodes: BTreeMap<FrozenNodeInfo, Vec<NodeId>> = BTreeMap::new();
    // Check if frozen terms are clean or not
    for (termp, info) in &frozen {
        // Comparison operators are clean
        if matches!(
            ast.kind(*termp),
            K::Eq | K::Neq | K::Lt | K::Lte | K::Gt | K::Gte
        ) && info.lsb == 0
        {
            has_clean_term = true;
        } else {
            // Otherwise, conservatively assume the frozen term is dirty
            has_dirty_term = true;
        }
        frozen_nodes.entry(*info).or_default().push(*termp);
    }

    // Figure out if a final negation is required
    let needs_flip = is_xor && !polarity;

    // Figure out if the final tree needs cleaning
    let needs_cleaning = if is_and {
        !has_clean_term
    } else {
        has_dirty_term
    };

    // Add size of reduction tree to op count
    result_ops = result_ops.wrapping_add((termps.len() as u32).wrapping_sub(1));
    for (info, nodes) in &frozen_nodes {
        if info.lsb > 0 {
            result_ops += 1; // Needs AstShiftR
        }
        if !info.polarity {
            result_ops += 1; // Needs AstNot
        }
        result_ops += nodes.len() as u32;
    }
    // Add final polarity flip in Xor tree
    if needs_flip {
        result_ops += 1;
    }
    // Add final cleaning AND
    if needs_cleaning {
        result_ops += 1;
    }

    // Sometimes we have no terms left after ignoring redundant terms
    // (all of which were zeroes)
    if termps.is_empty() && frozen.is_empty() {
        v.stat_bit_op_reduction += f64::from(visitor_ops);
        let resultp = mk.const_bit(ast, fl, needs_flip);
        chg_width(ast, mk, resultp, result_width, 1);
        return Some(resultp);
    }

    // Only substitute the result if beneficial as determined by operation count
    if visitor_ops <= result_ops {
        for t in &termps {
            ast.delete_tree(*t);
        }
        return None;
    }

    // Update statistics
    v.stat_bit_op_reduction += f64::from(visitor_ops - result_ops);

    // Reduction op to combine terms
    let reduce = |ast: &mut Ast, mk: &mut Mk, l: Option<NodeId>, r: NodeId| -> NodeId {
        let Some(l) = l else { return r };
        let kind = if is_and {
            K::And
        } else if is_or {
            K::Or
        } else {
            K::Xor
        };
        mk.expr(ast, kind, fl, &[l, r])
    };

    // Compute result by reducing all terms
    let mut resultp: Option<NodeId> = None;
    for t in &termps {
        resultp = Some(reduce(ast, mk, resultp, *t));
    }
    // Add any frozen terms to the reduction
    for (info, nodes) in &frozen_nodes {
        // nodes has same lsb and polarity
        let mut termp: Option<NodeId> = None;
        for item in nodes {
            let un = ast.unlink_fr_back_nolink(*item);
            termp = Some(reduce(ast, mk, termp, un));
        }
        let mut termp = termp.expect("frozen group is non-empty");
        if info.lsb > 0 {
            // LSB is not 0, so shiftR
            let dtypep = ast.dtype(termp);
            let tfl = ast.fileline(termp);
            let w = ax::width(ast, termp);
            let amount = mk.const_widthed(ast, tfl, w, info.lsb as u32);
            termp = mk.shift(ast, K::ShiftR, tfl, termp, amount, 0);
            ast.set_dtype(termp, dtypep);
        }
        if !info.polarity {
            // Polarity is inverted, so append Not
            let dtypep = ast.dtype(termp);
            let tfl = ast.fileline(termp);
            termp = mk.expr(ast, K::Not, tfl, &[termp]);
            ast.set_dtype(termp, dtypep);
        }
        resultp = Some(reduce(ast, mk, resultp, termp));
    }
    let mut resultp = resultp.expect("result");

    // Set width of masks to expected result width. This is required to prevent later removal
    // of the masking node e.g. by the "AND with all ones" rule. If the result width happens
    // to be 1, we still need to ensure the AstAnd is not dropped, so use a wider mask in this
    // special case.
    let mask_width = ax::width(ast, resultp).max(if result_width == 1 {
        VL_IDATASIZE
    } else {
        result_width
    });

    // Apply final polarity flip
    if needs_flip {
        if needs_cleaning {
            // Cleaning will be added below. Use a NOT which is a byte shorter on x86
            resultp = mk.expr(ast, K::Not, fl, &[resultp]);
        } else {
            // Keep result clean by using XOR(1, _)
            let maskp = mk.const_widthed(ast, fl, mask_width, 1);
            resultp = mk.expr(ast, K::Xor, fl, &[maskp, resultp]);
        }
    }

    // Apply final cleaning
    if needs_cleaning {
        let maskp = mk.const_widthed(ast, fl, mask_width, 1);
        resultp = mk.expr(ast, K::And, fl, &[maskp, resultp]);
    }

    // Cast back to original size if required
    if ax::width(ast, resultp) != result_width {
        let id = ast.new_node(K::CCast, fl);
        ast.set_op(id, 1, resultp);
        mk.set_bit_unsized(ast, id, result_width, 1, VSigning::UNSIGNED);
        ast.c_cast_data_mut(id).size = result_width;
        resultp = id;
    }

    // Set width and widthMin precisely
    chg_width(ast, mk, resultp, result_width, 1);

    Some(resultp)
}
