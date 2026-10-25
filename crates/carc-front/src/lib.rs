// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! sv-lang (slang) front end: compiles the sources and routes slang's diagnostics
//! into Verilator-format messages.
#![forbid(unsafe_op_in_unsafe_fn)]

pub mod compile;
pub mod diag_router;
pub mod routing_table;

pub use compile::compile;
pub use diag_router::DiagRouter;
