// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `ConstBitOpTreeVisitor` (V3Const.cpp:104-925).

use carc_ast::{Ast, NodeId};

use super::ConstVisitor;

/// `ConstBitOpTreeVisitor::simplify`
pub(super) fn simplify(
    _v: &mut ConstVisitor<'_>,
    _ast: &mut Ast,
    _rootp: NodeId,
    _width: i32,
    _external_ops: u32,
) -> Option<NodeId> {
    None
}
