// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! V3Const: constant folding and tree simplification (`V3Const.h`/`V3Const.cpp`).
//!
//! Port of V3Const.cpp (Verilator 5.053 rev 1838b6ed0).

// The helper layers (`astx`, `mk`) and a few ported-but-unreferenced C++ members (operandConst,
// operandIfIf, replaceAllOnes, m_concswapNames counter) mirror the C++ API one to one.
#![allow(dead_code)]

mod assign;
mod astx;
mod bitop;
mod mk;
mod numop;
mod operands;
mod purity;
mod replace;
mod rules_gen;
mod visitor;
mod visits;

use carc_ast::{Ast, NodeId, NodeKind};

use crate::Ctx;
use visitor::{ConstVisitor, ProcMode};

/// `CONCAT_MERGABLE_MAX_DEPTH` (V3Const.cpp:~930).
const CONCAT_MERGABLE_MAX_DEPTH: u32 = 10;
/// `SAME_TREE_MAX_NODES`: node budget of `operandsSameTree`.
const SAME_TREE_MAX_NODES: i32 = 16;
/// Largest RHS (in nodes) `ifMergeAdjacent` will merge.
const CONCAT_ASSIGN_MAX_RHS_NODES: u32 = 16;

/// Params-family entry (V3Const.cpp:4750-4790): `widthParamsEdit` is provided by the
/// elaboration lane, so only the constification step is performed here.
fn params_edit(ast: &mut Ast, nodep: NodeId, ctx: &mut Ctx, mode: ProcMode) -> NodeId {
    let mut visitor = ConstVisitor::new(ast, nodep, ctx, mode, false);
    let result = if ast.kind(nodep) == NodeKind::Var {
        // Only the initial value is folded; the variable itself stays
        if let Some(valuep) = astx::opt(ast, nodep, "valuep") {
            visitor.main_accept_edit(ast, valuep);
        }
        nodep
    } else {
        visitor.main_accept_edit(ast, nodep)
    };
    visitor.finish();
    result
}

fn edit(ast: &mut Ast, nodep: NodeId, ctx: &mut Ctx, mode: ProcMode) -> NodeId {
    let mut visitor = ConstVisitor::new(ast, nodep, ctx, mode, false);
    let result = visitor.main_accept_edit(ast, nodep);
    visitor.finish();
    result
}

fn global(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx, mode: ProcMode) {
    let mut visitor = ConstVisitor::new(ast, netlist, ctx, mode, true);
    visitor.main_accept_edit(ast, netlist);
    visitor.finish();
}

/// `V3Const::constifyParamsEdit`.
pub fn constify_params_edit(ast: &mut Ast, nodep: NodeId, ctx: &mut Ctx) -> NodeId {
    params_edit(ast, nodep, ctx, ProcMode::Params)
}
/// `V3Const::constifyParamsNoWarnEdit`.
pub fn constify_params_no_warn_edit(ast: &mut Ast, nodep: NodeId, ctx: &mut Ctx) -> NodeId {
    params_edit(ast, nodep, ctx, ProcMode::ParamsNoWarn)
}
/// `V3Const::constifyGenerateParamsEdit`.
pub fn constify_generate_params_edit(ast: &mut Ast, nodep: NodeId, ctx: &mut Ctx) -> NodeId {
    params_edit(ast, nodep, ctx, ProcMode::Generate)
}
/// `V3Const::constifyAllLive`.
pub fn constify_all_live(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    global(ast, netlist, ctx, ProcMode::Live);
}
/// `V3Const::constifyAll`.
pub fn constify_all(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    global(ast, netlist, ctx, ProcMode::VExpensive);
}
/// `V3Const::constifyAllLint`.
pub fn constify_all_lint(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    global(ast, netlist, ctx, ProcMode::VWarn);
}
/// `V3Const::constifyCpp`.
pub fn constify_cpp(ast: &mut Ast, netlist: NodeId, ctx: &mut Ctx) {
    global(ast, netlist, ctx, ProcMode::Cpp);
}
/// `V3Const::constifyEditCpp`.
pub fn constify_edit_cpp(ast: &mut Ast, nodep: NodeId, ctx: &mut Ctx) -> NodeId {
    edit(ast, nodep, ctx, ProcMode::Cpp)
}
/// `V3Const::constifyEdit`.
pub fn constify_edit(ast: &mut Ast, nodep: NodeId, ctx: &mut Ctx) -> NodeId {
    edit(ast, nodep, ctx, ProcMode::VNoWarn)
}
/// `V3Const::constifyExpensiveEdit`.
pub fn constify_expensive_edit(ast: &mut Ast, nodep: NodeId, ctx: &mut Ctx) -> NodeId {
    edit(ast, nodep, ctx, ProcMode::VExpensive)
}
