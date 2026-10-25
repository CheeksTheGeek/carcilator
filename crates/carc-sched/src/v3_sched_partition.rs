// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Interface of V3SchedPartition.cpp (Verilator 5.053 rev 1838b6ed0).
//!
//! `partition` needs V3Graph (lane p3-graph), which is not available on this branch.

use carc_ast::{Ast, NodeId};
use carc_passes::Ctx;

use crate::sched_h::{LogicByScope, LogicRegions};

/// `V3Sched::partition`.
pub fn partition(
    _ast: &mut Ast,
    _netlist: NodeId,
    _ctx: &mut Ctx,
    _clocked: &mut LogicByScope,
    _combinational: &mut LogicByScope,
    _hybrid: &mut LogicByScope,
) -> LogicRegions {
    unimplemented!("V3Sched::partition needs V3Graph (lane p3-graph)")
}
