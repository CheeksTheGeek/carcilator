// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Branch.cpp (Verilator 5.053 rev 1838b6ed0)
//!
//! Marks `if` branches likely/unlikely: a branch containing "excuses" (`$stop`,
//! `$finish`, `$display`, file operations, unlikely functions) is predicted not
//! taken.
//!
//! C++-emission-motivated: the whole pass. `branchPred` only becomes
//! `VL_LIKELY`/`VL_UNLIKELY` hints on the generated C++ `if`; a Rust emitter
//! could map it to `#[cold]` paths or ignore it.

use carc_ast::{Ast, NodeId, VBranchPred, Visitor};

use crate::Ctx;
use crate::late_util::{is_unlikely, op_named};

/// V3Branch.cpp:28 `BranchVisitor`.
struct BranchVisitor {
    /// Excuses for branch likely not taken.
    unlikely: i32,
}

impl Visitor for BranchVisitor {
    // V3Branch.cpp:32 `visit(AstNodeIf*)`
    fn visit_node_if(&mut self, ast: &mut Ast, nodep: NodeId) {
        let saved = self.unlikely;
        // Do then
        self.unlikely = 0;
        if let Some(thensp) = op_named(ast, nodep, "thensp") {
            ast.iterate_and_next(self, thensp);
        }
        let then_unlikely = self.unlikely;
        // Do else
        self.unlikely = 0;
        if let Some(elsesp) = op_named(ast, nodep, "elsesp") {
            ast.iterate_and_next(self, elsesp);
        }
        let else_unlikely = self.unlikely;
        // Compute
        if else_unlikely > then_unlikely {
            ast.if_data_mut(nodep).branch_pred = VBranchPred::LIKELY;
        } else if else_unlikely < then_unlikely {
            ast.if_data_mut(nodep).branch_pred = VBranchPred::UNLIKELY;
        } // else leave unknown
        self.unlikely = saved;
    }

    // V3Branch.cpp:52 `visit(AstNode*)`
    fn visit_node(&mut self, ast: &mut Ast, nodep: NodeId) {
        if is_unlikely(ast, nodep) {
            self.unlikely += 1;
        }
        ast.iterate_children(self, nodep);
    }
}

/// `V3Branch::branchAll` (V3Branch.cpp:72).
pub fn branch_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    let mut v = BranchVisitor { unlikely: 0 };
    ast.iterate_children(&mut v, netlist);
}
