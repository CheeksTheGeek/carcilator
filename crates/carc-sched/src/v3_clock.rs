// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Port of V3Clock.cpp (Verilator 5.053 rev 1838b6ed0): historic post-scheduling rewrites.
//!
//! Ported: `ClockVisitor::visit(AstSenTree*)` (V3Clock.cpp:93, delete the now unneeded
//! sensitivity trees) and `clockAll` (:107).
//!
//! Not ported: `visit(AstCoverToggle*)` and `ConvertWriteRefsToRead` (:30-90), which only
//! apply to designs with toggle coverage; such designs panic.

use carc_ast::{Ast, NodeId, NodeKind};
use carc_passes::Ctx;

use crate::astutil as au;

/// V3Clock.cpp:107 `V3Clock::clockAll`.
pub fn clock_all(ast: &mut Ast, netlist: NodeId, _ctx: &mut Ctx) {
    let mut sen_trees = Vec::new();
    au::foreach(ast, netlist, &mut |n| match ast.kind(n) {
        NodeKind::CoverToggle => {
            panic!("AstCoverToggle needs V3Clock coverage lowering (not ported)")
        }
        NodeKind::SenTree => sen_trees.push(n),
        _ => {}
    });
    // No longer needed
    for n in sen_trees {
        if ast.back(n).is_some() {
            ast.unlink_fr_back(n).1.discard();
        }
        ast.delete_tree(n);
    }
}
