// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `AstNode::sameTree` / `similarDType` family (verbatim from p2-lower 4f68d84; the integrator
//! keeps one copy).

use crate::{Ast, NodeId, NodeKind, VBasicDTypeKwd, VNumRange};

// ---------------------------------------------------------------------------------
// Tree comparison (V3Ast.cpp:1260 sameTreeIter, V3AstNodes.cpp similarDType)
// ---------------------------------------------------------------------------------
impl VBasicDTypeKwd {
    /// `VBasicDTypeKwd::isSameish`.
    pub fn is_sameish(self, other: VBasicDTypeKwd) -> bool {
        let group = |k: VBasicDTypeKwd| -> u8 {
            if k == VBasicDTypeKwd::LOGIC
                || k == VBasicDTypeKwd::LOGIC2STATE
                || k == VBasicDTypeKwd::LOGIC_IMPLICIT
            {
                1
            } else if k == VBasicDTypeKwd::INTEGER || k == VBasicDTypeKwd::INTEGER2STATE {
                2
            } else if k == VBasicDTypeKwd::TIME || k == VBasicDTypeKwd::TIME2STATE {
                3
            } else {
                0
            }
        };
        match group(other) {
            0 => self == other,
            g => group(self) == g,
        }
    }
}

impl Ast {
    /// `AstNodeDType::similarDType`. Implemented for the basic and array data types; any other
    /// kind compares equal only when it is the same node (conservative).
    pub fn similar_dtype(&self, a: NodeId, b: NodeId) -> bool {
        let a = self.skip_ref_to_non_refp(a);
        let b = self.skip_ref_to_non_refp(b);
        if a == b {
            return true;
        }
        if self.kind(a) != self.kind(b) {
            return false;
        }
        match self.kind(a) {
            NodeKind::BasicDType => {
                let (x, y) = (self.basic_d_type_data(a), self.basic_d_type_data(b));
                // AstBasicDType::sameNode (V3AstNodes.cpp:744)
                if x.keyword == y.keyword && x.nrange == y.nrange && x.numeric == y.numeric {
                    return self.same_basic_range(a, b);
                }
                // AstBasicDType::similarDTypeNode (V3AstNodes.cpp:751)
                if !x.keyword.is_sameish(y.keyword) {
                    return false;
                }
                if x.nrange.ranged != y.nrange.ranged {
                    return false;
                }
                let elems = |r: &VNumRange| r.left.abs_diff(r.right) as i64 + 1;
                if elems(&x.nrange) != elems(&y.nrange) {
                    return false;
                }
                if x.numeric.is_signed() != y.numeric.is_signed() {
                    return false;
                }
                self.same_basic_range(a, b)
            }
            NodeKind::PackArrayDType | NodeKind::UnpackArrayDType => {
                self.elements_const(a) == self.elements_const(b)
                    && match (self.sub_dtypep(a), self.sub_dtypep(b)) {
                        (Some(s), Some(t)) => self.similar_dtype(s, t),
                        _ => false,
                    }
            }
            _ => false,
        }
    }

    fn same_basic_range(&self, a: NodeId, b: NodeId) -> bool {
        match (self.op1p(a), self.op1p(b)) {
            (None, None) => true,
            (Some(r), Some(s)) => self.same_tree(r, s),
            _ => false,
        }
    }

    /// `AstNode::sameNode` for the node kinds whose C++ override carries state; every other
    /// kind uses the C++ default of `true`.
    pub fn same_node(&self, a: NodeId, b: NodeId) -> bool {
        match self.kind(a) {
            NodeKind::SenItem => self.sen_item_data(a).edge_type == self.sen_item_data(b).edge_type,
            NodeKind::VarRef => {
                // AstVarRef::sameNode (V3AstInlines.h:199)
                let (x, y) = (self.var_ref_data(a), self.var_ref_data(b));
                if x.var_scopep.is_some() {
                    x.var_scopep == y.var_scopep && x.access == y.access
                } else {
                    x.class_or_packagep == y.class_or_packagep
                        && x.access == y.access
                        && x.varp.is_some()
                        && x.varp == y.varp
                }
            }
            NodeKind::Const => self.const_data(a).num.is_case_eq(&self.const_data(b).num),
            _ => true,
        }
    }

    /// `AstNode::sameTree(node2p)` (V3Ast.cpp:1233): structural equality of the two trees
    /// (the `next` list is ignored; `sameTreeIter(.., ignNext=true)`).
    pub fn same_tree(&self, a: NodeId, b: NodeId) -> bool {
        self.same_tree_iter(Some(a), Some(b), true)
    }

    /// `AstNode::sameTreeIter`.
    pub fn same_tree_iter(
        &self,
        mut n1: Option<NodeId>,
        mut n2: Option<NodeId>,
        ign_next: bool,
    ) -> bool {
        loop {
            let (a, b) = match (n1, n2) {
                (None, None) => return true,
                (Some(a), Some(b)) => (a, b),
                _ => return false,
            };
            if self.kind(a) != self.kind(b) {
                return false;
            }
            match (self.dtype(a), self.dtype(b)) {
                (None, None) => {}
                (Some(x), Some(y)) => {
                    if !self.similar_dtype(x, y) {
                        return false;
                    }
                }
                _ => panic!("Comparison of a node with dtypep() with a node without dtypep()"),
            }
            if !self.same_node(a, b) {
                return false;
            }
            for n in 1..=4 {
                if !self.same_tree_iter(self.op(a, n), self.op(b, n), false) {
                    return false;
                }
            }
            if ign_next {
                return true;
            }
            n1 = self.next(a);
            n2 = self.next(b);
        }
    }
}
