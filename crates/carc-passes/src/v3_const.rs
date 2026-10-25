// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! V3Const: constant folding and tree simplification (`V3Const.h`/`V3Const.cpp`).
//!
//! PLACEHOLDER: the API below matches `V3Const.h` so other passes can call it
//! while the port is in progress (lane p4-const). Until then every function is
//! the identity, so pass-equivalence tests whose Verilator reference depends on
//! an embedded `V3Const::constifyEdit` call will show differences; mark such
//! tests `#[ignore = "needs V3Const"]`.

mod astx;
mod mk;
mod numop;
mod purity;

use carc_ast::{Ast, NodeId};

use crate::Ctx;

/// `V3Const::constifyParamsEdit`.
pub fn constify_params_edit(_ast: &mut Ast, nodep: NodeId, _ctx: &mut Ctx) -> NodeId {
    nodep
}
/// `V3Const::constifyParamsNoWarnEdit`.
pub fn constify_params_no_warn_edit(_ast: &mut Ast, nodep: NodeId, _ctx: &mut Ctx) -> NodeId {
    nodep
}
/// `V3Const::constifyGenerateParamsEdit`.
pub fn constify_generate_params_edit(_ast: &mut Ast, nodep: NodeId, _ctx: &mut Ctx) -> NodeId {
    nodep
}
/// `V3Const::constifyAllLive`.
pub fn constify_all_live(_ast: &mut Ast, _netlist: NodeId, _ctx: &mut Ctx) {}
/// `V3Const::constifyAll`.
pub fn constify_all(_ast: &mut Ast, _netlist: NodeId, _ctx: &mut Ctx) {}
/// `V3Const::constifyAllLint`.
pub fn constify_all_lint(_ast: &mut Ast, _netlist: NodeId, _ctx: &mut Ctx) {}
/// `V3Const::constifyCpp`.
pub fn constify_cpp(_ast: &mut Ast, _netlist: NodeId, _ctx: &mut Ctx) {}
/// `V3Const::constifyEditCpp`.
pub fn constify_edit_cpp(_ast: &mut Ast, nodep: NodeId, _ctx: &mut Ctx) -> NodeId {
    nodep
}
/// `V3Const::constifyEdit`.
pub fn constify_edit(_ast: &mut Ast, nodep: NodeId, _ctx: &mut Ctx) -> NodeId {
    nodep
}
/// `V3Const::constifyExpensiveEdit`.
pub fn constify_expensive_edit(_ast: &mut Ast, nodep: NodeId, _ctx: &mut Ctx) -> NodeId {
    nodep
}
