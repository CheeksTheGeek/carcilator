// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! sv-lang (slang) front end: compiles the sources and routes slang's diagnostics
//! into Verilator-format messages.
#![forbid(unsafe_op_in_unsafe_fn)]

pub mod build;
pub mod compile;
pub mod covergroup_lints;
pub mod diag_router;
pub mod fsm_spec;
pub mod hier_types;
pub mod inline_c;
pub mod inline_spec;
pub mod lint_pragmas;
pub mod lint_text;
pub mod multitop;
pub mod notiming;
pub mod own_lints;
pub mod procasswire;
pub mod public_spec;
pub mod routing_table;
pub mod slang_accepts;
pub mod slang_quirks;
pub mod slang_reroute;
pub mod slang_reword;
pub mod src_text;
pub mod strength_unsup;
pub mod trace_spec;
pub mod vlt_config;

pub use build::build_netlist;
pub use compile::{
    AnalysisHook, ItemFilter, compile, compile_with, compile_with_filter, preprocess_only,
};
pub use diag_router::{DiagRouter, RoutePolicy};
