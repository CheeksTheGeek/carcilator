// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! MULTITOP: more than one uninstantiated top-level module (`V3LinkLevel.cpp:55-85`).
//!
//! Verilator complains at the second top in module order (files in command-line order, then
//! file order), "as first often intended". With `--lib-create` the same condition is a plain
//! error. `--top-module` selects one top, so nothing is reported then.
//!
//! The set of tops comes from slang's `top_instances()`; the order and the location of the
//! name come from a text scan of the module headers, because slang orders tops differently.

use crate::lint_pragmas::LintPragmas;
use crate::src_text::{is_ident_byte, mask_comments, take_ident};
use carc_options::options::Options;
use carc_util::{Code, Diag, FileLineId, Severity};
use std::collections::HashSet;

/// Report MULTITOP for `design` into `diag`.
pub fn run(opts: &Options, design: &sv_lang::Design, files: &[String], diag: &mut Diag) {
    if !opts.top_module.is_empty() {
        return;
    }
    let tops: HashSet<String> = design
        .top_instances()
        .map(|s| s.name().to_string())
        .collect();
    if tops.len() < 2 {
        return;
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut order: Vec<(String, usize, String)> = Vec::new();
    let mut masked: Vec<String> = Vec::new();
    for path in files {
        let Ok(src) = std::fs::read_to_string(path) else {
            continue;
        };
        let m = mask_comments(&src);
        masked.push(m.clone());
        let mut headers: Vec<(usize, String)> = Vec::new();
        for kw in ["module", "macromodule", "program"] {
            for p in crate::compile::word_positions(&m, kw) {
                let mut rest = &m[p + kw.len()..];
                for q in ["automatic", "static"] {
                    if let Some((w, r)) = take_ident(rest)
                        && w == q
                    {
                        rest = r;
                    }
                }
                let Some((name, _)) = take_ident(rest) else {
                    continue;
                };
                let name_off = m.len() - rest.len() + (rest.len() - rest.trim_start().len());
                // `endmodule` and `extern module` declare nothing here.
                if m[..p].trim_end().ends_with("extern") || !is_ident_start(name) {
                    continue;
                }
                headers.push((name_off, name.to_string()));
            }
        }
        headers.sort();
        for (off, name) in headers {
            if tops.contains(&name) && seen.insert(name.clone()) {
                order.push((path.clone(), off, name));
            }
        }
    }
    // slang drops an instance it cannot parse (`m1 #PAR m1();`, a Verilator extension), which
    // leaves the module looking uninstantiated; a textual instantiation also counts as use.
    order.retain(|(_, _, name)| !masked.iter().any(|m| instantiated_in(m, name)));
    if order.len() < 2 {
        return;
    }
    let (path, off, _) = &order[1];
    let Ok(src) = std::fs::read_to_string(path) else {
        return;
    };
    let line = src[..*off].matches('\n').count() + 1;
    let col = off - src[..*off].rfind('\n').map_or(0, |i| i + 1) + 1;
    let name = crate::compile::display_name(path.strip_prefix("./").unwrap_or(path));
    diag.files.set_source(&name, &src);
    let fl: FileLineId =
        diag.files
            .intern(&name, line as u32, col as u32, line as u32, col as u32 + 1);
    if !opts.lib_create.is_empty() {
        diag.emit(
            Severity::Error,
            None,
            fl,
            "--lib-create cannot be used with multiple top level modules",
        );
        return;
    }
    if LintPragmas::scan(&src).suppressed(line, Code::MULTITOP) {
        return;
    }
    diag.emit(
        Severity::Warning,
        Some(Code::MULTITOP),
        fl,
        "Multiple top level modules",
    );
}

/// `name #...` or `name ident (` outside a module/program/interface header.
fn instantiated_in(m: &str, name: &str) -> bool {
    crate::compile::word_positions(m, name).any(|p| {
        let before = m[..p].trim_end();
        let prev_word = before
            .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .next()
            .unwrap_or("");
        if matches!(
            prev_word,
            "module" | "macromodule" | "program" | "interface" | "extern" | "endmodule" | "package"
        ) {
            return false;
        }
        let rest = m[p + name.len()..].trim_start();
        if rest.starts_with('#') {
            return true;
        }
        take_ident(rest).is_some_and(|(_, r)| {
            let r = r.trim_start();
            r.starts_with('(') || r.starts_with('[')
        })
    })
}

fn is_ident_start(s: &str) -> bool {
    s.bytes()
        .next()
        .is_some_and(|c| is_ident_byte(c) && !c.is_ascii_digit())
}
