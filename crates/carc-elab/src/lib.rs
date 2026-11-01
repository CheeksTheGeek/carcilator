// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Elaboration: slang design to CIR (`docs/cir-spec.md` section 7).
//!
//! # Phases
//!
//! 1. **Definitions (serial, cheap).** Walk the instance tree once. Instances whose bodies have the
//!    same type (`instance_body_has_same_type`: same definition and parameter values) share one
//!    [`carc_ir::Definition`]. For every definition record its variables, functions and children
//!    ([`defs::DefInfo`]) so that phase 2 can name any variable or callee without looking at
//!    another worker's output.
//! 2. **Bodies (parallel).** Each definition's bodies (initialisers, processes, functions and the
//!    port-connection bodies for its children) are lowered by a worker that owns a copy of the
//!    type table and a private diagnostic list. The frozen slang design is shared read-only
//!    (`Symbol`/`Expression` are `Send + Sync`).
//! 3. **Merge (serial).** Worker type tables and diagnostics are merged in definition order, so
//!    the result is byte-identical whether phase 2 ran on one thread or many. Instances and port
//!    bindings are assembled and the design is verified.
//!
//! # Departures from Verilator
//!
//! Verilator elaborates by cloning and parameter-specialising modules (`V3Param.cpp`) and lowers
//! expressions with its own width pass (`V3Width.cpp`). Here slang is authoritative for types,
//! widths and constants (`docs/lane-rules.md` rule 2): expressions are lowered with the types slang
//! already computed, implicit conversions slang inserted become explicit `ZExt`/`SExt`/`Trunc`/
//! `Cast` ops, and packed selects are turned into zero-based bit offsets here instead of being
//! interpreted by views at run time. Anything outside the supported subset is reported as
//! `%Error-CARC-UNSUPPORTED` with the slang location; elaboration never panics on user input.
#![forbid(unsafe_code)]

mod agg;
mod assertctl;
mod assertion;
mod class;
mod clocking;
mod codecov;
mod covergroup;
mod defs;
mod enummeth;
mod fsmcov;
mod expr;
mod loc;
mod prim;
pub mod randinit;
mod sampled;
mod stdclass;
mod stmt;
mod strops;
mod sva;
mod sva_ast;
mod sva_prop;
mod sys;
mod timing;
mod types;
mod zset;

use carc_ir::Design;
use carc_util::{Code, Diag, Severity};

pub use codecov::CodeCov;
pub use fsmcov::{AttrEntry as FsmAttrEntry, Expand as FsmExpand, VarAttr as FsmVarAttr};

/// Elaboration options.
#[derive(Clone, Copy, Debug)]
pub struct ElabOptions {
    /// Build the definitions on the rayon pool.
    pub parallel: bool,
    /// LRM four-state values (`--four-state`). The default is Verilator's two-state model:
    /// `logic`/`reg`/net types are lowered to two-state types and literal X/Z bits are replaced
    /// per `x_assign_ones`. Tri-state designs keep four-state nets (see `types::Mode`).
    pub four_state: bool,
    /// Two-state mode: literal X/Z bits become 1 (`--x-assign 1`) instead of 0.
    pub x_assign_ones: bool,
    /// `--x-assign unique`: every literal with X bits in two-state mode becomes a variable that
    /// holds a random value fixed per run (`V3Unknown.cpp:330-385`), see [`randinit`].
    pub x_assign_unique: bool,
    /// `--no-timing`: delays and intra-assignment delays are ignored, as in Verilator
    /// (`V3Width.cpp:915-925` for statements, `:7055-7067` for assignments).
    pub no_timing: bool,
    /// `--no-assert`: assertion checks are removed (V3Assert `assertOn()`).
    pub no_assert: bool,
    /// `--no-stop-fail`: a failing assertion reports but does not `$stop` (V3Assert
    /// `newFireAssertUnchecked`).
    pub no_stop_fail: bool,
    /// The model's instance name and a dot (`top.`) when the run gives the model a name: `%m` of
    /// a subroutine that no instance prefixes (package function, class method) starts with it.
    pub model_prefix: &'static str,
    /// `--coverage`: covergroups register in the coverage database and the run writes it.
    pub coverage: bool,
    /// `--coverage-user` (also implied by `--coverage`): the pass action of `cover` directives
    /// runs. Without it Verilator removes the whole `cover` (V3Assert.cpp:777-779).
    pub coverage_user: bool,
    /// `--coverage-max-bins`: the most bins a bin array may create (Verilator's default 1024).
    pub coverage_max_bins: u32,
    /// `--coverage-merge-instances`: the default of `type_option.merge_instances` is 1.
    pub coverage_merge_instances: bool,
    /// Code coverage kinds (`--coverage-line`, `-branch`, `-toggle`, ...), see [`codecov`].
    pub code_cov: CodeCov,
}

impl Default for ElabOptions {
    fn default() -> Self {
        ElabOptions {
            parallel: true,
            four_state: false,
            x_assign_ones: false,
            x_assign_unique: false,
            no_timing: false,
            no_assert: false,
            no_stop_fail: false,
            model_prefix: "",
            coverage: false,
            coverage_user: false,
            coverage_max_bins: 1024,
            coverage_merge_instances: false,
            code_cov: CodeCov::default(),
        }
    }
}

/// A diagnostic raised by a worker, emitted into the [`Diag`] at merge time.
#[derive(Clone, Debug)]
pub(crate) struct Msg {
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub text: String,
}

/// Elaborate `design` into CIR. Unsupported constructs are reported through `diag` as
/// `%Error-CARC-UNSUPPORTED` (the returned design is then incomplete and must not be run).
pub fn elaborate(design: &sv_lang::Design, diag: &mut Diag) -> Design {
    elaborate_with(design, diag, ElabOptions::default())
}

/// [`elaborate`] with explicit options.
pub fn elaborate_with(design: &sv_lang::Design, diag: &mut Diag, opts: ElabOptions) -> Design {
    let (d, msgs) = defs::elaborate(design, opts);
    for m in msgs {
        let fl = if m.line == 0 {
            carc_util::FileLineId::NONE
        } else {
            diag.files.intern(&m.file, m.line, m.col, m.line, m.col)
        };
        diag.emit(Severity::Error, Some(Code::Unsupported), fl, &m.text);
    }
    // `CARC_DUMP_CIR=<file>`: the design as printed CIR (to find the body a verification error
    // names, or to read how a construct was lowered).
    if let Some(p) = std::env::var_os("CARC_DUMP_CIR") {
        let _ = std::fs::write(p, carc_ir::print(&d));
    }
    if diag.error_count() == 0
        && let Err(errs) = carc_ir::verify(&d)
    {
        for e in errs {
            diag.emit(
                Severity::Error,
                None,
                carc_util::FileLineId::NONE,
                &format!("internal: CIR verification failed: {e}"),
            );
        }
    }
    d
}
