// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Stand-in for V3Hasher.cpp / V3Hash.h: a stable structural hash of a tree.
//!
//! Only equality-consistency matters to the passes using it (hash-bucketed
//! duplicate search, `V3UniqueNames::get(AstNode*)` suffixes); the numeric
//! values are not Verilator's (those depend on `std::hash<std::string>` and
//! `VNType::hash()`), and compiler-temporary names (`__V...`) are normalised
//! away by the tree comparison.

use carc_ast::{Ast, NodeId, NodeKind};

/// `V3Hash`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct V3Hash(pub u32);

impl V3Hash {
    /// `V3Hash::combine`.
    fn combine(a: u32, b: u32) -> u32 {
        a ^ b
            .wrapping_add(0x9e37_79b9)
            .wrapping_add(a << 6)
            .wrapping_add(a >> 2)
    }

    fn add_u32(&mut self, v: u32) {
        self.0 = Self::combine(self.0, v);
    }

    fn add_str(&mut self, s: &str) {
        // FNV-1a
        let mut h: u32 = 0x811c_9dc5;
        for b in s.bytes() {
            h ^= u32::from(b);
            h = h.wrapping_mul(0x0100_0193);
        }
        self.add_u32(h);
    }

    /// `V3Hash::toString`.
    pub fn to_string_hex(self) -> String {
        format!("h{:08x}", self.0)
    }
}

/// `V3Hasher::uncachedHash`.
pub fn uncached_hash(ast: &Ast, nodep: NodeId) -> V3Hash {
    let mut visited = Vec::new();
    hash_node(ast, nodep, &mut visited)
}

fn hash_list(ast: &Ast, first: Option<NodeId>, visited: &mut Vec<NodeId>, h: &mut V3Hash) {
    let mut cur = first;
    while let Some(n) = cur {
        h.add_u32(hash_node(ast, n, visited).0);
        cur = ast.next(n);
    }
}

fn hash_node(ast: &Ast, nodep: NodeId, visited: &mut Vec<NodeId>) -> V3Hash {
    let kind = ast.kind(nodep);
    let mut h = V3Hash(kind as u32);
    if visited.contains(&nodep) {
        return h;
    }
    visited.push(nodep);
    match kind {
        NodeKind::Const => {
            let num = &ast.const_data(nodep).num;
            h.add_u32(num.width() as u32);
            for w in 0..num.words() {
                h.add_u32(num.edata_word(w as i32));
            }
        }
        NodeKind::VarRef => {
            if let Some(v) = ast.var_ref_data(nodep).varp {
                h.add_str(&ast.var_data(v).name);
            }
        }
        NodeKind::Var => h.add_str(&ast.var_data(nodep).name),
        _ => {}
    }
    if let Some(dt) = ast.dtype(nodep)
        && dt != nodep
    {
        h.add_u32(ast.width(nodep) as u32);
        h.add_u32(u32::from(ast.is_signed(nodep)));
    }
    if !kind.is_node_d_type() {
        for n in 1..=4 {
            hash_list(ast, ast.op(nodep, n), visited, &mut h);
        }
    }
    visited.pop();
    h
}
