// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! FileLine, diagnostics, statistics, graphs.
#![forbid(unsafe_op_in_unsafe_fn)]

pub mod code;
pub mod error;
pub mod fileline;
pub mod graph;
pub mod stats;

pub use code::Code;
pub use error::{Diag, Severity};
pub use fileline::{FileLineId, FileLineTable};
pub use stats::Stats;
