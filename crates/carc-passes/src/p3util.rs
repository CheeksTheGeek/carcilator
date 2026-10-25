// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Helpers shared by the V3Dead / V3Active / V3Split / V3Reorder / V3Inline / V3Life ports:
//! named-operand accessors, `AstNode::exists`, `isPure` and `isTimingControl`.
//! (Same semantics as the p1-elab `astutil` helpers of the same names; the integrator can
//! drop one copy.)

use carc_ast::{Ast, NodeId, NodeKind, VAccess, VDirection, VLifetime};

/// `VAccess::isWriteOrRW`.
pub fn is_write_or_rw(a: VAccess) -> bool {
    a == VAccess::WRITE || a == VAccess::READWRITE
}

/// The generated named-operand accessor `nodep->NAMEp()` (e.g. `"stmtsp"`).
pub fn child(ast: &Ast, id: NodeId, name: &str) -> Option<NodeId> {
    let n = Ast::op_index(ast.kind(id), name)
        .unwrap_or_else(|| panic!("{:?} has no operand `{name}`", ast.kind(id)));
    ast.op(id, n)
}

/// The list in the named operand, in order.
pub fn children(ast: &Ast, id: NodeId, name: &str) -> Vec<NodeId> {
    match child(ast, id, name) {
        Some(f) => ast.op_list_from(f),
        None => Vec::new(),
    }
}

/// The generated `addNAMEp(newp)` (append to the list in the named operand).
pub fn add_child(ast: &mut Ast, id: NodeId, name: &str, newp: NodeId) {
    let n = Ast::op_index(ast.kind(id), name)
        .unwrap_or_else(|| panic!("{:?} has no operand `{name}`", ast.kind(id)));
    ast.add_op(id, n, newp);
}

/// The generated `NAMEp(newp)` setter for a single-node operand.
pub fn set_child(ast: &mut Ast, id: NodeId, name: &str, newp: NodeId) {
    let n = Ast::op_index(ast.kind(id), name)
        .unwrap_or_else(|| panic!("{:?} has no operand `{name}`", ast.kind(id)));
    ast.set_op(id, n, newp);
}

/// `AstNode::exists(pred)` (V3Ast.h:1297): true if `pred` holds for `id` or any node below it
/// (the `nextp()` chain of `id` itself is not visited, those of its children are).
pub fn exists(ast: &Ast, id: NodeId, pred: &mut dyn FnMut(&Ast, NodeId) -> bool) -> bool {
    if pred(ast, id) {
        return true;
    }
    for n in 1..=4 {
        if let Some(first) = ast.op(id, n) {
            for c in ast.op_list_from(first) {
                if exists(ast, c, pred) {
                    return true;
                }
            }
        }
    }
    false
}

/// `AstNode::isPure()` (V3Ast.h:1038 and the per-class overrides in V3AstNode*.h /
/// V3AstNodes.cpp). Purity caches (`VIsCached`) are not kept; the recursion guard of
/// `AstNodeFTaskRef::isPure` is a visited set.
pub fn is_pure(ast: &Ast, id: NodeId) -> bool {
    is_pure_rec(ast, id, &mut Vec::new())
}

fn is_pure_rec(ast: &Ast, id: NodeId, visiting: &mut Vec<NodeId>) -> bool {
    let k = ast.kind(id);
    let kids_pure = |ast: &Ast, visiting: &mut Vec<NodeId>, ops: &[usize]| {
        ops.iter()
            .all(|&n| ast.op(id, n).is_none_or(|c| is_pure_rec(ast, c, visiting)))
    };
    match k {
        NodeKind::ReadMem
        | NodeKind::WriteMem
        | NodeKind::AssertCtl
        | NodeKind::CStmt
        | NodeKind::CStmtUser
        | NodeKind::CoverInc
        | NodeKind::Display
        | NodeKind::DumpCtl
        | NodeKind::FClose
        | NodeKind::FFlush
        | NodeKind::Finish
        | NodeKind::FinishFork
        | NodeKind::MonitorOff
        | NodeKind::PrintTimeScale
        | NodeKind::StackTraceT
        | NodeKind::Stop
        | NodeKind::SystemT
        | NodeKind::TimeFormat
        | NodeKind::TraceInc
        | NodeKind::FError
        | NodeKind::FOpen
        | NodeKind::FOpenMcd
        | NodeKind::FRead
        | NodeKind::FRewind
        | NodeKind::FScanF
        | NodeKind::FSeek
        | NodeKind::FTell
        | NodeKind::SScanF
        | NodeKind::StackTraceF
        | NodeKind::SysIgnore
        | NodeKind::SystemF
        | NodeKind::CastDynamic
        | NodeKind::FGetS
        | NodeKind::FUngetC
        | NodeKind::URandomRange
        | NodeKind::New
        | NodeKind::FEof
        | NodeKind::FGetC
        | NodeKind::ElabDisplay
        | NodeKind::SystemCSection => false,
        NodeKind::Rand => ast.op(id, 1).is_none(),
        NodeKind::ValuePlusArgs => ast.op(id, 2).is_none(),
        _ if k.is_node_biop() => kids_pure(ast, visiting, &[1, 2]),
        _ if k.is_node_triop() => kids_pure(ast, visiting, &[1, 2, 3]),
        _ if k.is_node_quadop() => kids_pure(ast, visiting, &[1, 2, 3, 4]),
        _ if k.is_node_uniop() => kids_pure(ast, visiting, &[1]),
        _ if k.is_node_pre_sel() => kids_pure(ast, visiting, &[1, 2, 3]),
        NodeKind::StmtExpr => kids_pure(ast, visiting, &[1]),
        NodeKind::ExprStmt => {
            // V3AstNodeExpr.h:1462: any non-comment statement makes it impure
            let stmts = ast
                .op(id, 1)
                .map(|f| ast.op_list_from(f))
                .unwrap_or_default();
            if stmts.iter().any(|&s| ast.kind(s) != NodeKind::Comment) {
                return false;
            }
            ast.op(id, 2).is_none_or(|c| is_pure_rec(ast, c, visiting))
        }
        _ if k.is_node_f_task_ref() => {
            let Some(taskp) = ast.node_ftask_ref_taskp(id) else {
                return false; // not linked yet: assumed impure
            };
            if !kids_pure(ast, visiting, &[1, 2, 3, 4]) {
                return false;
            }
            if visiting.contains(&taskp) {
                return true;
            }
            visiting.push(taskp);
            let r = is_pure_ftask(ast, taskp, visiting);
            visiting.pop();
            r
        }
        _ if k.is_node_f_task() => is_pure_ftask(ast, id, visiting),
        NodeKind::JumpBlock => {
            let stmts = child(ast, id, "stmtsp")
                .map(|f| ast.op_list_from(f))
                .unwrap_or_default();
            stmts.iter().all(|&s| is_pure_rec(ast, s, visiting))
        }
        _ => true,
    }
}

/// `AstNodeFTask::getPurityRecurse` (V3AstNodes.cpp:3170).
fn is_pure_ftask(ast: &Ast, id: NodeId, visiting: &mut Vec<NodeId>) -> bool {
    let (dpi_import, dpi_pure) = match ast.kind(id) {
        NodeKind::Func => {
            let d = ast.func_data(id);
            (d.dpi_import, d.dpi_pure)
        }
        _ => {
            let d = ast.task_data(id);
            (d.dpi_import, d.dpi_pure)
        }
    };
    if dpi_import {
        return dpi_pure;
    }
    for stmtp in children(ast, id, "stmtsp") {
        if ast.kind(stmtp) == NodeKind::Var
            && matches!(
                ast.var_data(stmtp).direction,
                VDirection::INOUT | VDirection::REF | VDirection::CONSTREF
            )
        {
            return false;
        }
        if !is_pure_rec(ast, stmtp, visiting) {
            return false;
        }
        let impure = exists(ast, stmtp, &mut |a, n| {
            if a.kind(n).is_node_var_ref() {
                let varp = a.var_ref_data(n).varp.expect("unlinked VarRef");
                let vd = a.var_data(varp);
                return (!vd.func_local
                    || matches!(
                        vd.lifetime,
                        VLifetime::STATIC_EXPLICIT | VLifetime::STATIC_IMPLICIT
                    ))
                    && is_write_or_rw(a.var_ref_data(n).access);
            }
            !is_pure_rec(a, n, &mut Vec::new())
        });
        if impure {
            return false;
        }
    }
    true
}

/// `AstNode::isTimingControl()` (V3AstNodeStmt.h:69, 305, 592, 711, 1469, 1477, 1578, 1627).
pub fn is_timing_control(ast: &Ast, id: NodeId) -> bool {
    match ast.kind(id) {
        NodeKind::CAwait | NodeKind::Delay | NodeKind::EventControl | NodeKind::Wait => true,
        NodeKind::WaitFork => true,
        NodeKind::AssignW => {
            child(ast, id, "timingControlp").is_some()
                || child(ast, id, "lhsp").is_some_and(|lhsp| {
                    exists(ast, lhsp, &mut |a, n| {
                        a.kind(n).is_node_var_ref()
                            && is_write_or_rw(a.var_ref_data(n).access)
                            && a.var_ref_data(n)
                                .varp
                                .is_some_and(|v| child(a, v, "delayp").is_some())
                    })
                })
        }
        k if k.is_node_assign() => child(ast, id, "timingControlp").is_some(),
        // 2 == JOIN_NONE
        NodeKind::Fork => ast.fork_data(id).join_type != carc_ast::VJoinType(2),
        _ => false,
    }
}

/// `VVarType::isSignal` (V3AstAttr.h:2421).
pub fn var_type_is_signal(t: carc_ast::VVarType) -> bool {
    use carc_ast::VVarType as T;
    [
        T::WIRE,
        T::WREAL,
        T::TRIWIRE,
        T::TRI0,
        T::TRI1,
        T::PORT,
        T::SUPPLY0,
        T::SUPPLY1,
        T::VAR,
        T::TRIOR,
        T::TRIAND,
    ]
    .contains(&t)
}

/// `VLifetime::isAutomatic` (V3AstAttr.h:1922).
pub fn lifetime_is_automatic(l: VLifetime) -> bool {
    l == VLifetime::AUTOMATIC_EXPLICIT || l == VLifetime::AUTOMATIC_IMPLICIT
}

/// `AstNode::prettyName(const string&)` (V3Ast.cpp:227).
pub fn pretty_name(namein: &str) -> String {
    let b = namein.as_bytes();
    let mut pretty: Vec<u8> = Vec::with_capacity(b.len());
    let mut pos = 0;
    let starts = |p: usize, s: &str| b[p..].starts_with(s.as_bytes());
    while pos < b.len() {
        if b[pos] == b'-' && b.get(pos + 1) == Some(&b'>') {
            pretty.push(b'.');
            pos += 2;
            continue;
        }
        if b[pos] == b'_' && b.get(pos + 1) == Some(&b'_') {
            let simple: [(&str, Option<u8>); 4] = [
                ("__BRA__", Some(b'[')),
                ("__KET__", Some(b']')),
                ("__DOT__", Some(b'.')),
                ("__PVT__", None),
            ];
            if let Some((s, c)) = simple.iter().find(|(s, _)| starts(pos, s)) {
                pretty.extend(c);
                pos += s.len();
                continue;
            }
            if starts(pos, "__LIB__") {
                pretty.clear(); // Trim library name before module name
                pos += 7;
                continue;
            }
            if starts(pos, "__Viftop") {
                pos += 8;
                continue;
            }
            if starts(pos, "__Vpkg") {
                pos += 6;
                continue;
            }
            if b.get(pos + 2) == Some(&b'0')
                && b.get(pos + 3).is_some_and(|c| c.is_ascii_hexdigit())
                && b.get(pos + 4).is_some_and(|c| c.is_ascii_hexdigit())
            {
                let hex = |c: u8| (c as char).to_digit(16).unwrap() as u8;
                pretty.push(16 * hex(b[pos + 3]) + hex(b[pos + 4]));
                pos += 5;
                continue;
            }
        }
        pretty.push(b[pos]);
        pos += 1;
    }
    let mut s = String::from_utf8_lossy(&pretty).into_owned();
    if let Some(r) = s.strip_prefix("TOP.") {
        s = r.to_string();
    } else if let Some(r) = s.strip_prefix("TOP->") {
        s = r.to_string();
    }
    s
}
