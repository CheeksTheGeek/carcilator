// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Interface of V3Order.cpp / V3Order.h (Verilator 5.053 rev 1838b6ed0).
//!
//! The ordering algorithm is built on V3Graph, which is not available on this branch
//! (lane p3-graph). `order` is therefore an unimplemented stub that panics; it exists so
//! the ported scheduler driver (`v3_sched`) calls it exactly where V3Sched.cpp does.

use std::collections::BTreeSet;

use carc_ast::{Ast, NodeId};
use carc_passes::Ctx;

use crate::sched_h::{CovergroupRefBindings, LogicByScope};
use crate::v3_sched_trigger::TriggerKit;

/// `V3Order::ExternalTriggersProvider`: adds the trigger indices of externally driven
/// (non-design) writers of a variable.
pub type ExternalTriggersProvider<'a> = dyn Fn(&Ast, NodeId, &mut BTreeSet<u32>) + 'a;

/// `V3Order::order` (V3Order.h). Orders the given logic into a new function and returns it.
#[allow(clippy::too_many_arguments)]
pub fn order(
    _ast: &mut Ast,
    _netlist: NodeId,
    _ctx: &mut Ctx,
    _lbsps: &mut [&mut LogicByScope],
    _trig_kit: &TriggerKit,
    _trig_vscp: Option<NodeId>,
    _cg_ref_bindings: &CovergroupRefBindings,
    _tag: &str,
    _parallel: bool,
    _slow: bool,
    _external_triggers: &ExternalTriggersProvider<'_>,
) -> NodeId {
    unimplemented!("V3Order::order needs V3Graph (lane p3-graph)")
}
