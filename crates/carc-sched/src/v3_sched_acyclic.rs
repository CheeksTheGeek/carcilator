// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Interface of V3SchedAcyclic.cpp (Verilator 5.053 rev 1838b6ed0).
//!
//! `breakCycles` needs V3Graph (lane p3-graph), which is not available on this branch.

use carc_ast::{Ast, NodeId};
use carc_passes::Ctx;

use crate::sched_h::LogicByScope;

/// `V3Sched::breakCycles`: removes the cyclic combinational logic from `comb` and returns it
/// as hybrid logic.
pub fn break_cycles(
    _ast: &mut Ast,
    _netlist: NodeId,
    _ctx: &mut Ctx,
    _comb: &mut LogicByScope,
) -> LogicByScope {
    unimplemented!("V3Sched::breakCycles needs V3Graph (lane p3-graph)")
}
