// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Route slang diagnostics into `carc_util::Diag`.
//!
//! Each slang diagnostic becomes `(Severity, Option<Code>, FileLineId, message)`.
//! Diagnostics that have a row in [`crate::routing_table::ROUTES`] take the row's
//! Verilator code and severity; the rest keep slang's text, take the severity slang
//! assigned and carry no code. slang notes and ignored diagnostics are dropped
//! (a note is only printed when a row routes it, e.g. `$info`).
//!
//! Locations: `sv_lang::Diagnostic` already carries the resolved `file:line:column`
//! (binding-guide T11 concerns CST nodes and symbols, not diagnostics), so no
//! `SourceLoc` resolution is needed here.

use std::collections::{HashMap, HashSet};

use carc_util::{Code, Diag, FileLineId, Severity};
use sv_lang::kinds::{DiagSeverity, diag};
use sv_lang::{Design, Diagnostic};

use crate::lint_pragmas::LintPragmas;
use crate::routing_table;

/// The result of routing one slang diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routed {
    pub severity: Severity,
    pub code: Option<Code>,
    pub message: String,
}

/// What to do with slang diagnostics that have no Verilator row.
#[derive(Clone, Copy, Debug, Default)]
pub struct RoutePolicy {
    /// Print unmapped slang warnings as non-fatal `-Info:` lines (`-Wall`). Default: drop them,
    /// because Verilator has no such warning and must not fail or change its output.
    pub show_slang_only: bool,
    /// Keep the errors slang reports where the LRM says the code is illegal but Verilator accepts
    /// it (a `chandle` used as an integer, `docs/divergences.md`). Set unless `--verilator-compat`.
    pub lrm_strict: bool,
}

pub struct DiagRouter;

impl DiagRouter {
    /// Emit every diagnostic of `design` (parse, preprocess and semantic) through `diag`.
    pub fn route(design: &Design, diag: &mut Diag, policy: RoutePolicy) {
        let diags = crate::with_diag_format_lock(|| design.diagnostics());
        Self::route_items(diags.items(), diag, policy);
    }

    /// [`DiagRouter::route`] over an explicit list.
    pub fn route_items(items: &[Diagnostic], diag: &mut Diag, policy: RoutePolicy) {
        let mut registered: HashSet<String> = HashSet::new();
        let mut pragmas: HashMap<String, LintPragmas> = HashMap::new();
        for d in items {
            let Some(routed) = Self::classify(d, policy) else {
                continue;
            };
            // Warnings, and the codes Verilator prints as errors but lets `lint_off` silence
            // (V3Error.h:277 `pretendError`: MODMISSING, PINNOTFOUND, ENUMVALUE, ...).
            if let Some(code) = routed.code
                && (routed.severity == Severity::Warning
                    || (routed.severity == Severity::Error && code.pretend_error()))
            {
                // A diagnostic inside a macro expansion carries no buffer text; the pragma
                // comments are still in the file it points at.
                let p = pragmas.entry(d.file.clone()).or_insert_with(|| {
                    match d
                        .source
                        .as_deref()
                        .map(str::to_string)
                        .or_else(|| std::fs::read_to_string(&d.file).ok())
                    {
                        Some(src) => LintPragmas::scan(&src),
                        None => LintPragmas::default(),
                    }
                });
                if p.suppressed(d.line, code) {
                    continue;
                }
            }
            let file = display_file(&d.file);
            if let Some(src) = &d.source
                && registered.insert(file.clone())
            {
                diag.files.set_source(&file, src);
            }
            let fl = Self::file_line(d, diag);
            diag.emit(routed.severity, routed.code, fl, &routed.message);
        }
    }

    /// Map one slang diagnostic; `None` for notes and ignored diagnostics that no row routes,
    /// for errors Verilator accepts ([`routing_table::ACCEPTED_ERRORS`]) and, by default, for
    /// slang warnings with no Verilator equivalent (see [`RoutePolicy`]).
    pub fn classify(d: &Diagnostic, policy: RoutePolicy) -> Option<Routed> {
        if d.severity == DiagSeverity::Ignored {
            return None;
        }
        // LRM 13.5.2: a `ref` argument is illegal in a static subroutine; LRM 13.4.3: a constant
        // function references only parameters and what it declares itself. Verilator accepts both
        // (V3LinkParse.cpp:407-413, t_foreach_const); the default follows the LRM.
        if policy.lrm_strict
            && (d.code == diag::RefArgAutomaticFunc
                || d.code == diag::ConstEvalFunctionIdentifiersMustBeLocal
                // LRM 10.9.2: every member of a keyed structure pattern shall be covered
                || d.code == diag::AssignmentPatternNoMember
                // LRM 23.3.3.2: only a net can connect to an inout port
                || d.code == diag::InOutVarPortConn
                // LRM 11.4.12: unsized constant numbers shall not be allowed in concatenations. An
                // unbased unsized literal ('0, '1, 'x, 'z) is 1 bit wide in a self-determined context
                // (LRM 5.7.1), so it is legal there: slang reports it with "using a width of 1"
                // (OpenPiton's `{'0, '0, 1'b0}`).
                || (d.code == diag::UnsizedInConcat && !d.message.ends_with("width of 1")))
        {
            return Some(Routed {
                severity: Severity::Error,
                code: None,
                message: d.message.clone(),
            });
        }
        // LRM 22.11: a pragma_name the implementation does not recognise has no effect on the
        // source; Verilator reports BADSTDPRAGMA. `--verilator-compat` keeps the report.
        if policy.lrm_strict && d.code == diag::UnknownPragma {
            return None;
        }
        if let Some(routed) = crate::slang_reword::route(d) {
            return routed;
        }
        // LRM 6.5 / 10.3.2: a variable has one continuous driver and no procedural one. Verilator
        // does not check this; the default follows the LRM (`--verilator-compat` drops it).
        // The code test comes first: `checker_output_connection` masks the whole source buffer, so
        // running it for every diagnostic of a 40 MB design (XiangShan) took tens of minutes.
        if policy.lrm_strict
            && (d.code == diag::MultipleContAssigns
                || d.code == diag::MixedVarAssigns
                // LRM 7.4.6, 11.5.1: a part-select runs in the declared direction
                || d.code.name() == "RangeSelectReversed")
            && !crate::slang_accepts::checker_output_connection(d)
        {
            return Some(Routed {
                severity: Severity::Error,
                code: None,
                message: d.message.clone(),
            });
        }
        if let Some(row) = routing_table::lookup(d.code) {
            if crate::slang_quirks::is_false_positive(d) {
                return None;
            }
            return Some(Routed {
                severity: row.severity,
                code: Some(row.code),
                message: routing_table::MESSAGE_OVERRIDES
                    .iter()
                    .find(|(c, _)| *c == d.code)
                    .map_or_else(|| d.message.clone(), |(_, m)| (*m).to_string()),
            });
        }
        if routing_table::accepted_error(d.code).is_some() {
            return None;
        }
        if d.is_error()
            && !(policy.lrm_strict && crate::slang_accepts::verilator_only(d))
            && crate::slang_accepts::accepted(d).is_some()
        {
            return None;
        }
        let (severity, code) = match d.severity {
            DiagSeverity::Fatal => (Severity::Fatal, None),
            DiagSeverity::Error => (Severity::Error, None),
            // No Verilator equivalent: never affects the exit status or the default output.
            DiagSeverity::Warning if policy.show_slang_only => (Severity::Info, None),
            DiagSeverity::Warning => return None,
            DiagSeverity::Note | DiagSeverity::Ignored => return None,
        };
        Some(Routed {
            severity,
            code,
            message: d.message.clone(),
        })
    }

    /// Intern the diagnostic's primary location. The span ends on the first line
    /// (Verilator's `FileLine::ascii` prints the last line, and slang's primary
    /// line is the right one to show).
    fn file_line(d: &Diagnostic, diag: &mut Diag) -> FileLineId {
        if d.line == 0 || d.file.is_empty() {
            return FileLineId::NONE;
        }
        let line = d.line as u32;
        let col = d.column as u32;
        let mut end_col = col + d.byte_len.max(1) as u32;
        if let Some(src) = &d.source {
            let start = d.byte_offset.min(src.len());
            let rest = &src.as_bytes()[start..];
            let on_line = rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
            end_col = col + d.byte_len.min(on_line).max(1) as u32;
        }
        diag.files
            .intern(&display_file(&d.file), line, col, line, end_col)
    }
}

/// Verilator prints include-search hits without the `./` that slang's `-I .` adds.
fn display_file(file: &str) -> String {
    crate::compile::display_name(file.strip_prefix("./").unwrap_or(file))
}
