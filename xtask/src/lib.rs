// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Developer-task library: reference Verilator build/dump driver and the
//! `.tree` structural comparator (re-exported from `carc-treediff`).

pub mod diff;
pub mod emit_check;
pub mod pipeline_diff;
pub mod refv;
pub mod regress;
pub mod v2diff;
pub use carc_treediff as treediff;
