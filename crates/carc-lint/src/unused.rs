// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! UNUSEDSIGNAL / UNDRIVEN suppressions that Verilator applies and slang does not.
//!
//! * `--unused-regexp` (default `*unused*`): V3Undriven.cpp:229 `unusedMatch` skips a variable
//!   whose pretty name matches the glob, for every used/driven report (:264, :270, :312-343).
//! * `/*verilator public*/` signals (`isSigPublic`, :525-531) count as both driven and used.
//! * `inout` ports are both driven (`isNonOutput`) and used (`isWritable`) on entry (:525-530),
//!   so they are never undriven or unused.

use sv_lang::kinds::{DiagCode, SymbolKind, diag};
use sv_lang::{ArgumentDirection, Diagnostic};

use crate::ctx::Ctx;

const REPORTS: [DiagCode; 9] = [
    diag::UnusedNet,
    diag::UnusedVariable,
    diag::UnusedPort,
    diag::UnusedButSetNet,
    diag::UnusedButSetVariable,
    diag::UnusedButSetPort,
    diag::UndrivenNet,
    diag::UndrivenPort,
    diag::UnassignedVariable,
];

const PORT_REPORTS: [DiagCode; 3] = [diag::UnusedPort, diag::UnusedButSetPort, diag::UndrivenPort];

/// VString::wildmatch: `*` any run, `?` any one character.
fn wildmatch(s: &str, pat: &str) -> bool {
    let (s, p): (Vec<char>, Vec<char>) = (s.chars().collect(), pat.chars().collect());
    fn go(s: &[char], p: &[char]) -> bool {
        match p.first() {
            None => s.is_empty(),
            Some('*') => (0..=s.len()).any(|i| go(&s[i..], &p[1..])),
            Some('?') => !s.is_empty() && go(&s[1..], &p[1..]),
            Some(c) => s.first() == Some(c) && go(&s[1..], &p[1..]),
        }
    }
    go(&s, &p)
}

fn quoted(msg: &str) -> Option<&str> {
    let a = msg.find('\'')? + 1;
    Some(&msg[a..a + msg[a..].find('\'')?])
}

/// Whether the declaration the diagnostic points at carries a `verilator public` comment before
/// its terminator.
fn declared_public(d: &Diagnostic) -> bool {
    let Some(src) = d.source.as_deref() else {
        return false;
    };
    let rest = &src[d.byte_offset.min(src.len())..];
    let end = rest.find([';', ',', ')']).unwrap_or(rest.len());
    let decl = &rest[..end];
    decl.contains("verilator public") || decl.contains("verilator sc_")
}

pub fn filter(cx: &mut Ctx<'_>, items: Vec<Diagnostic>) -> Vec<Diagnostic> {
    if !items.iter().any(|d| REPORTS.contains(&d.code)) {
        return items;
    }
    let pat = if cx.opts.unused_regexp.is_empty() {
        "*unused*".to_string()
    } else {
        cx.opts.unused_regexp.clone()
    };
    // Locations (file, line, column) of inout ports, built only when a port report exists.
    let mut inouts: Option<std::collections::HashSet<(String, usize, usize)>> = None;
    let mut keep = Vec::with_capacity(items.len());
    for d in items {
        if !REPORTS.contains(&d.code) {
            keep.push(d);
            continue;
        }
        if quoted(&d.message).is_some_and(|n| wildmatch(n, &pat)) || declared_public(&d) {
            continue;
        }
        if PORT_REPORTS.contains(&d.code) {
            let set = inouts.get_or_insert_with(|| {
                let mut set = std::collections::HashSet::new();
                for sc in cx.scopes() {
                    for m in sc.scope.members() {
                        if m.kind() != SymbolKind::Port
                            || m.port_direction() != ArgumentDirection::InOut
                        {
                            continue;
                        }
                        // ANSI ports declare the symbol in the port list; non-ANSI ones in a
                        // body declaration of the internal net or variable.
                        for sym in [Some(m), m.port_internal_symbol()].into_iter().flatten() {
                            if let Some(l) = cx.decl_loc(sym) {
                                set.insert((l.file, l.line, l.col));
                            }
                        }
                    }
                }
                set
            });
            // The syntax trees and the diagnostics spell the same file differently (relative,
            // `./`-prefixed, absolute): compare file names plus the exact line and column.
            let base = |f: &str| {
                std::path::Path::new(f)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
            };
            let dbase = base(&d.file);
            if set
                .iter()
                .any(|(f, l, c)| base(f) == dbase && *l == d.line && *c == d.column)
            {
                continue;
            }
        }
        keep.push(reworded(d));
    }
    keep
}

/// Verilator's wording (V3Undriven.cpp:319-336), which `-match` waivers and the golden logs
/// compare against: a signal that is written but never read is "not used", one neither written
/// nor read is "not driven, nor used", one read but never written is "not driven". A
/// declaration initializer counts as a write, and so does an input port.
fn reworded(mut d: Diagnostic) -> Diagnostic {
    let Some(name) = quoted(&d.message).map(str::to_string) else {
        return d;
    };
    let initialised = || {
        d.source.as_deref().is_some_and(|src| {
            let rest = &src[d.byte_offset.min(src.len())..];
            let end = rest.find([';', ',', ')']).unwrap_or(rest.len());
            rest[..end].contains('=')
        })
    };
    let text = if d.code == diag::UndrivenNet
        || d.code == diag::UndrivenPort
        || d.code == diag::UnassignedVariable
    {
        format!("Signal is not driven: '{name}'")
    } else if d.code == diag::UnusedNet || d.code == diag::UnusedVariable {
        if initialised() {
            format!("Signal is not used: '{name}'")
        } else {
            format!("Signal is not driven, nor used: '{name}'")
        }
    } else {
        format!("Signal is not used: '{name}'")
    };
    d.message = text;
    d
}
