// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `isPure`, `isPredictOptimizable` (V3Ast.h:1036-1040 and the per-class overrides in
//! V3AstNode*.h / V3AstNodes.cpp).
//!
//! Verilator caches `isPure` of some classes in a `VIsCached` field; the cache is only an
//! optimisation (`broken()` checks it equals the recomputed value), so these functions always
//! recompute.

use carc_ast::{Ast, NodeId, NodeKind};

use super::astx::{
    access_is_write_or_rw, direction_is_inout_or_ref, is_timing_control, lifetime_is_static, opt,
    varref_access, varref_varp,
};

/// `VCMethod::isPure()` indexed by enumerator ordinal (V3AstAttr.h:898 `FOR_EACH_CMETHOD`).
const CMETHOD_PURE: [bool; 173] = [
    false, true, true, true, true, true, true, true, true, true, false, true, false, true, true,
    true, false, false, false, false, false, false, false, false, true, true, true, true, true,
    false, true, false, true, true, false, false, true, false, false, true, false, false, false,
    false, false, false, false, false, false, false, false, false, false, false, false, false,
    false, false, false, true, false, false, false, false, false, false, false, false, false,
    false, false, false, false, true, false, true, false, false, false, false, false, false, true,
    true, false, false, false, false, false, false, false, false, false, false, false, false,
    false, false, false, false, false, false, false, false, false, false, false, false, false,
    false, false, false, false, true, true, false, false, false, true, true, false, false, false,
    true, true, false, true, true, true, false, false, false, false, false, false, false, false,
    false, false, false, false, false, false, false, false, false, false, false, false, false,
    false, false, false, true, false, false, true, true, false, false, false, false, false, false,
    false, false, false, false, false, false, false, false, true,
];

/// `VCFunction::isPure()` (V3AstAttr.h:1150): only `RANDOMIZER_TO_SOLVER_HEX` is pure.
fn cfunction_is_pure(ordinal: u32) -> bool {
    ordinal == 1
}

fn next_list_pure(ast: &Ast, first: Option<NodeId>) -> bool {
    let mut cur = first;
    while let Some(c) = cur {
        if !is_pure(ast, c) {
            return false;
        }
        cur = ast.next(c);
    }
    true
}

/// `AstNodeFTask::getPurityRecurse` (V3AstNodes.cpp:3174).
fn ftask_get_purity_recurse(ast: &Ast, taskp: NodeId) -> bool {
    if ast.kind(taskp) == NodeKind::Func || ast.kind(taskp) == NodeKind::Task {
        let (dpi_import, dpi_pure) = match ast.kind(taskp) {
            NodeKind::Func => {
                let d = ast.func_data(taskp);
                (d.dpi_import, d.dpi_pure)
            }
            _ => {
                let d = ast.task_data(taskp);
                (d.dpi_import, d.dpi_pure)
            }
        };
        if dpi_import {
            return dpi_pure;
        }
    }
    let mut stmt = opt(ast, taskp, "stmtsp");
    while let Some(stmtp) = stmt {
        if ast.kind(stmtp) == NodeKind::Var
            && direction_is_inout_or_ref(ast.var_data(stmtp).direction)
        {
            return false;
        }
        if !is_pure(ast, stmtp) {
            return false;
        }
        let bad = super::astx::exists(ast, stmtp, &mut |a, n| {
            if matches!(a.kind(n), NodeKind::VarRef | NodeKind::VarXRef)
                && let Some(v) = varref_varp(a, n)
            {
                let d = a.var_data(v);
                return (!d.func_local || lifetime_is_static(d.lifetime))
                    && access_is_write_or_rw(varref_access(a, n));
            }
            !is_pure(a, n)
        });
        if bad {
            return false;
        }
        stmt = ast.next(stmtp);
    }
    true
}

/// `AstNodeExpr::isLValue()` (V3AstNodes.cpp:3050-3090): the access of the expression that
/// decides about it, found by recursing through selects, struct selects and concats.
pub fn is_lvalue(ast: &Ast, id: NodeId) -> bool {
    use NodeKind as K;
    match ast.kind(id) {
        K::VarRef | K::VarXRef => access_is_write_or_rw(varref_access(ast, id)),
        K::MemberSel => access_is_write_or_rw(ast.member_sel_data(id).access),
        K::SelBit => access_is_write_or_rw(ast.sel_bit_data(id).access),
        K::Sel | K::ArraySel | K::AssocSel | K::WildcardSel | K::WordSel | K::StructSel => {
            opt(ast, id, "fromp").is_some_and(|f| is_lvalue(ast, f))
        }
        K::Concat => opt(ast, id, "lhsp").is_some_and(|f| is_lvalue(ast, f)),
        _ => false,
    }
}

/// `AstNode::isPure()`.
pub fn is_pure(ast: &Ast, id: NodeId) -> bool {
    use NodeKind as K;
    let k = ast.kind(id);
    match k {
        // Explicit `return false` overrides.
        K::ReadMem
        | K::WriteMem
        | K::AssertCtl
        | K::CStmt
        | K::CStmtUser
        | K::CoverInc
        | K::Display
        | K::DumpCtl
        | K::FClose
        | K::FFlush
        | K::Finish
        | K::FinishFork
        | K::MonitorOff
        | K::PrintTimeScale
        | K::StackTraceT
        | K::Stop
        | K::SystemT
        | K::TimeFormat
        | K::TraceInc
        | K::ElabDisplay
        | K::SystemCSection
        | K::FError
        | K::FOpen
        | K::FOpenMcd
        | K::FRead
        | K::FRewind
        | K::FScanF
        | K::FSeek
        | K::FTell
        | K::SScanF
        | K::StackTraceF
        | K::SysIgnore
        | K::SystemF
        | K::CastDynamic
        | K::FGetS
        | K::FUngetC
        | K::URandomRange
        | K::New
        | K::FEof
        | K::FGetC => false,
        K::StmtExpr => opt(ast, id, "exprp").is_none_or(|e| is_pure(ast, e)),
        K::ExprStmt => {
            // AstNode::afterCommentp(stmtsp()): first non-Comment statement.
            let mut s = opt(ast, id, "stmtsp");
            while let Some(c) = s {
                if ast.kind(c) != K::Comment {
                    return false;
                }
                s = ast.next(c);
            }
            opt(ast, id, "resultp").is_none_or(|r| is_pure(ast, r))
        }
        K::CExpr => ast.c_expr_data(id).pure,
        K::CExprUser => ast.c_expr_user_data(id).pure,
        K::Rand => opt(ast, id, "seedp").is_none(),
        K::ValuePlusArgs => opt(ast, id, "outp").is_none(),
        K::AssocSel => !is_lvalue(ast, id),
        K::CFuncHard => {
            cfunction_is_pure(ast.c_func_hard_data(id).function.0)
                && next_list_pure(ast, opt(ast, id, "pinsp"))
        }
        K::CMethodHard => {
            let d = ast.c_method_hard_data(id);
            let method = d.method;
            let name = method.ascii();
            if name == "atWriteAppend" || name == "atWriteAppendBack" {
                // V3AstNodes.cpp:921: pure if the argument is a loop iterator.
                return opt(ast, id, "pinsp").is_some_and(|a| {
                    ast.kind(a) == K::VarRef
                        && varref_varp(ast, a).is_some_and(|v| ast.var_data(v).used_loop_idx)
                });
            }
            CMETHOD_PURE
                .get(method.0 as usize)
                .copied()
                .unwrap_or(false)
                && opt(ast, id, "fromp").is_none_or(|f| is_pure(ast, f))
                && next_list_pure(ast, opt(ast, id, "pinsp"))
        }
        K::JumpBlock => next_list_pure(ast, opt(ast, id, "stmtsp")),
        k if k.is_node_c_call() => {
            let funcp = ast.c_call_data(id).funcp;
            funcp.is_some_and(|f| ast.c_func_data(f).dpi_pure)
        }
        k if k.is_node_f_task_ref() => {
            let taskp = match k {
                K::FuncRef => ast.func_ref_data(id).taskp,
                K::TaskRef => ast.task_ref_data(id).taskp,
                _ => ast.method_call_data(id).taskp,
            };
            match taskp {
                None => false,
                Some(t) => {
                    next_list_pure(ast, opt(ast, id, "pinsp")) && ftask_get_purity_recurse(ast, t)
                }
            }
        }
        k if k.is_node_biop()
            || k.is_node_uniop()
            || k.is_node_triop()
            || k.is_node_quadop()
            || k.is_node_pre_sel() =>
        {
            (1..=4).all(|n| ast.op(id, n).is_none_or(|c| is_pure(ast, c)))
        }
        _ => true,
    }
}

/// `AstNode::isPredictOptimizable()`.
pub fn is_predict_optimizable(ast: &Ast, id: NodeId) -> bool {
    use NodeKind as K;
    let k = ast.kind(id);
    match k {
        K::ReadMem
        | K::WriteMem
        | K::AssertCtl
        | K::CStmt
        | K::CStmtUser
        | K::ConstraintBefore
        | K::ConstraintExpr
        | K::ConstraintUnique
        | K::CoverInc
        | K::Display
        | K::DumpCtl
        | K::FClose
        | K::FFlush
        | K::Finish
        | K::FinishFork
        | K::MonitorOff
        | K::PrintTimeScale
        | K::StackTraceT
        | K::Stop
        | K::SystemT
        | K::TimeFormat
        | K::TraceInc
        | K::Constraint
        | K::ElabDisplay
        | K::Pragma
        | K::FError
        | K::FOpen
        | K::FOpenMcd
        | K::FRead
        | K::FRewind
        | K::FScanF
        | K::FSeek
        | K::FTell
        | K::Rand
        | K::RandRNG
        | K::SScanF
        | K::StackTraceF
        | K::SysIgnore
        | K::SystemF
        | K::TestPlusArgs
        | K::ValuePlusArgs
        | K::FUngetC
        | K::URandomRange
        | K::AssocSel
        | K::WildcardSel
        | K::Time
        | K::TimeD
        | K::FEof
        | K::FGetC => false,
        K::SFormat | K::GetInitialRandomSeed | K::CoverToggle | K::ArraySel => true,
        K::CExpr => ast.c_expr_data(id).pure,
        K::CExprUser => ast.c_expr_user_data(id).pure,
        k if k.is_node_c_call() || k.is_node_cover_decl() => false,
        _ => !is_timing_control(ast, id),
    }
}
