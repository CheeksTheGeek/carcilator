// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Interface of V3SchedReplicate.cpp (Verilator 5.053 rev 1838b6ed0).
//!
//! `replicateLogic` needs V3Graph (lane p3-graph), which is not available on this branch.

use carc_ast::{Ast, NodeId};
use carc_passes::Ctx;

use crate::sched_h::{LogicRegions, LogicReplicas};

/// `V3Sched::replicateLogic`.
pub fn replicate_logic(
    _ast: &mut Ast,
    _netlist: NodeId,
    _ctx: &mut Ctx,
    _regions: &mut LogicRegions,
) -> LogicReplicas {
    unimplemented!("V3Sched::replicateLogic needs V3Graph (lane p3-graph)")
}
