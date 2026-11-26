// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! sv-lang (slang) front end: compiles the sources and routes slang's diagnostics
//! into Verilator-format messages.
#![forbid(unsafe_op_in_unsafe_fn)]

pub mod build;
pub mod compile;
pub mod covergroup_lints;
pub mod diag_router;
pub mod foreign;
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

/// Run `f`, a call that makes slang format diagnostic messages (`Design::diagnostics()`,
/// `Analysis::diagnostics()`), under a process-wide lock.
///
/// slang installs ONE `TypeArgFormatter` as the default for every `DiagnosticEngine` in the
/// process; it keeps mutable hash sets (`seenTypes`, `typesToDisambiguate`) that each formatted
/// message clears and refills. Two threads formatting messages with `const Type*` arguments at
/// once race on them and abort in boost `unchecked_rehash` (see `docs/spikes/v8-idxsel.md`).
pub fn with_diag_format_lock<R>(f: impl FnOnce() -> R) -> R {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    f()
}
