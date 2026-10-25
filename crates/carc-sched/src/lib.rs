// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Ported Verilator scheduling and ordering (V3Sched, V3Order).
#![forbid(unsafe_op_in_unsafe_fn)]

pub mod astutil;
pub mod netlist_ext;
pub mod v3_sched_trigger;
pub mod v3_sched_util;
pub mod v3_sen_expr_builder;
