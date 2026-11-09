// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Verilator lint diagnostics that need analysis of the elaborated design.
//!
//! Verilator runs these inside its pass pipeline (V3Undriven, V3Active, V3Case, V3Order, ...),
//! all of which operate on the elaborated netlist. Departure: this crate works on the slang
//! `Design` (symbols, statements, expressions, slang's analysis results) rather than on CIR,
//! because CIR loses the source structure the messages quote (the `always_comb` keyword
//! position, declaration order, per-statement locations), and because the lints must run in
//! `--lint-only` mode where nothing is elaborated into CIR.
//!
//! Entry point: [`hook`], installed through [`carc_front::compile_with`]. It receives slang's
//! analysis diagnostics, takes over the ones it re-expresses in Verilator's text and location,
//! and returns the rest for the generic router.

mod case;
mod chk17;
mod cmpconst;
mod concat;
mod constraint;
mod ctx;
mod exprs;
mod hidden;
mod impure;
mod init;
mod latch;
mod loops;
mod misc;
mod rsvd_words;
mod sem;
mod seq;
mod symrsvd;
mod timing;
mod unused;
mod width;

use carc_options::options::Options;
use carc_util::Diag;
use sv_lang::kinds::diag;
use sv_lang::{Analysis, Design, Diagnostic};

pub use ctx::Ctx;

/// The [`carc_front::AnalysisHook`] body.
pub fn hook(
    design: &Design,
    analysis: Option<&Analysis<'_>>,
    items: Vec<Diagnostic>,
    opts: &Options,
    diag: &mut Diag,
) -> Vec<Diagnostic> {
    let mut cx = Ctx::new(design, analysis, opts, diag);
    chk17::run(&mut cx);
    seq::run(&mut cx);
    misc::run(&mut cx);
    case::run(&mut cx);
    hidden::run(&mut cx);
    init::run(&mut cx);
    constraint::run(&mut cx);
    symrsvd::run(&mut cx);
    impure::run(&mut cx);
    timing::run(&mut cx);
    cmpconst::run(&mut cx);
    concat::run(&mut cx);
    loops::run(&mut cx);
    let latched = latch::run(&mut cx, items);
    let mut rest = unused::filter(&mut cx, latched);
    // Re-expressed by case.rs.
    rest.retain(|d| {
        ![
            diag::CaseIncomplete,
            diag::CaseEnum,
            diag::CaseEnumExplicit,
            diag::CaseOverlap,
            diag::CaseDup,
            diag::CaseUnreachable,
            diag::OutOfRangeCompare,
            diag::LimitCompare,
            diag::SelfCompare,
            diag::BitwiseCompare,
        ]
        .contains(&d.code)
    });
    cx.flush();
    rest
}

/// The [`carc_front::ItemFilter`] body: drops the elaboration diagnostics Verilator would not
/// raise (see [`width`]).
pub fn filter(
    design: &Design,
    items: Vec<Diagnostic>,
    opts: &Options,
    diag: &mut Diag,
) -> Vec<Diagnostic> {
    let mut cx = Ctx::new(design, None, opts, diag);
    width::filter(&mut cx, items)
}
