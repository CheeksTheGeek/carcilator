// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Small `AstNode` method mirrors shared by the late (post-schedule) passes.
//!
//! These stand in for virtual methods of `V3Ast.h` / `V3AstNode*.h` that the
//! generated `carc-ast` payloads do not expose as functions
//! (`isUnlikely`, `isPure`, `width`, typed op accessors, ...).

use carc_ast::{Ast, NODE_INFO, NodeId, NodeKind};

/// Typed op accessor by C++ accessor name (`thensp`, `lhsp`, `stmtsp`, ...).
/// Panics if `id`'s class has no such accessor (a port bug, as in C++ it would
/// not compile).
pub fn op_named(ast: &Ast, id: NodeId, name: &str) -> Option<NodeId> {
    let kind = ast.kind(id);
    let slot = Ast::op_index(kind, name)
        .unwrap_or_else(|| panic!("{} has no accessor `{name}`", NODE_INFO[kind as usize].name));
    ast.op(id, slot)
}

/// `AstNodeCCall::funcp()` for any of the three CCall classes.
pub fn ccall_funcp(ast: &Ast, id: NodeId) -> Option<NodeId> {
    match ast.kind(id) {
        NodeKind::CCall => ast.c_call_data(id).funcp,
        NodeKind::CMethodCall => ast.c_method_call_data(id).funcp,
        NodeKind::CNew => ast.c_new_data(id).funcp,
        k => panic!("{k:?} is not an AstNodeCCall"),
    }
}

/// `AstNode::isUnlikely()`: statements meaning "an enclosing IF is probably not
/// taken" ($stop, $finish, $display, file ops, unlikely functions).
pub fn is_unlikely(ast: &Ast, id: NodeId) -> bool {
    let k = ast.kind(id);
    if k == NodeKind::CFunc {
        return ast.c_func_data(id).unlikely;
    }
    if k.is_node_c_call() {
        return ccall_funcp(ast, id).is_some_and(|f| ast.c_func_data(f).unlikely);
    }
    k.is_node_read_write_mem()
        || matches!(
            k,
            NodeKind::ElabDisplay
                | NodeKind::Display
                | NodeKind::FClose
                | NodeKind::FFlush
                | NodeKind::Finish
                | NodeKind::FinishFork
                | NodeKind::StackTraceT
                | NodeKind::Stop
                | NodeKind::SystemT
                | NodeKind::FOpen
                | NodeKind::FOpenMcd
                | NodeKind::FRewind
                | NodeKind::FTell
        )
}
