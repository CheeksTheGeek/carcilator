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

use std::collections::HashSet;

use carc_util::{Code, Diag, FileLineId, Severity};
use sv_lang::kinds::DiagSeverity;
use sv_lang::{Design, Diagnostic};

use crate::routing_table;

/// The result of routing one slang diagnostic.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routed {
    pub severity: Severity,
    pub code: Option<Code>,
    pub message: String,
}

pub struct DiagRouter;

impl DiagRouter {
    /// Emit every diagnostic of `design` (parse, preprocess and semantic) through `diag`.
    pub fn route(design: &Design, diag: &mut Diag) {
        let diags = design.diagnostics();
        Self::route_items(diags.items(), diag);
    }

    /// [`DiagRouter::route`] over an explicit list.
    pub fn route_items(items: &[Diagnostic], diag: &mut Diag) {
        let mut registered: HashSet<String> = HashSet::new();
        for d in items {
            let Some(routed) = Self::classify(d) else {
                continue;
            };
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

    /// Map one slang diagnostic; `None` for notes and ignored diagnostics that no row routes.
    pub fn classify(d: &Diagnostic) -> Option<Routed> {
        if let Some(row) = routing_table::lookup(d.code) {
            return Some(Routed {
                severity: row.severity,
                code: Some(row.code),
                message: d.message.clone(),
            });
        }
        let severity = match d.severity {
            DiagSeverity::Fatal => Severity::Fatal,
            DiagSeverity::Error => Severity::Error,
            DiagSeverity::Warning => Severity::Warning,
            DiagSeverity::Note | DiagSeverity::Ignored => return None,
        };
        Some(Routed {
            severity,
            code: None,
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
