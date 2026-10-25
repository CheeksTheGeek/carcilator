// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Ported Verilator scheduling and ordering (V3Sched, V3Order).
#![forbid(unsafe_op_in_unsafe_fn)]
// Faithful ports keep the C++ function signatures and control flow.
#![allow(
    clippy::too_many_arguments,
    clippy::type_complexity,
    clippy::collapsible_if,
    clippy::needless_range_loop,
    clippy::map_entry
)]

pub mod astutil;
pub mod netlist_ext;
pub mod sched_h;
pub mod v3_clock;
pub mod v3_order;
pub mod v3_sched;
pub mod v3_sched_acyclic;
pub mod v3_sched_partition;
pub mod v3_sched_replicate;
pub mod v3_sched_trigger;
pub mod v3_sched_util;
pub mod v3_sen_expr_builder;
