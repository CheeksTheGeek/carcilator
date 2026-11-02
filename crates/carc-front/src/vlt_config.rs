// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `.vlt` warning control: `lint_off` / `lint_on` with `-rule`, `-file`, `-lines`,
//! `-match` and `-contents`.
//!
//! Verilator: `verilog.y:8421-8480` (`vltItem`, `vltOffFront`, `vltOnFront`) feeds
//! `V3Control::addIgnore` / `addIgnoreMatch` (`V3Control.cpp:925-937`); the waiver decision
//! itself is `Diag::vlt_waived` in carc-util. Every other `.vlt` command is skipped.

use carc_options::options::Options;
use carc_util::{Code, Diag};

/// Split `.vlt` text into words and quoted strings, dropping comments.
fn tokens(src: &str) -> Vec<String> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if src[i..].starts_with("//") {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if src[i..].starts_with("/*") {
            i = src[i + 2..].find("*/").map_or(b.len(), |p| i + 2 + p + 2);
        } else if c == b'"' {
            let mut s = String::new();
            i += 1;
            while i < b.len() && b[i] != b'"' {
                if b[i] == b'\\' && i + 1 < b.len() {
                    i += 1;
                }
                let ch = src[i..].chars().next().unwrap();
                s.push(ch);
                i += ch.len_utf8();
            }
            i += 1;
            out.push(s);
        } else {
            let st = i;
            while i < b.len() && !b[i].is_ascii_whitespace() && b[i] != b'"' {
                i += 1;
            }
            out.push(src[st..i].to_owned());
        }
    }
    out
}

/// Register every `lint_off`/`lint_on` of `opts.vlt_files` with `diag`.
pub fn apply(opts: &Options, diag: &mut Diag) {
    for f in &opts.vlt_files {
        let Ok(src) = std::fs::read_to_string(f) else {
            continue;
        };
        apply_text(&src, diag);
        wrapper_problems(&src, f, diag);
    }
    // Inline configuration: `` `verilator_config .. `verilog `` inside a source file
    // (t_vlt_warn). The block is read exactly like a .vlt file.
    for f in crate::compile::resolved_files(opts) {
        let Ok(src) = std::fs::read_to_string(&f) else {
            continue;
        };
        for block in inline_blocks(&src) {
            apply_text(block, diag);
        }
    }
}

/// Errors of `fsm_register_wrapper` commands (`V3Control::addFsmRegisterWrapper`).
fn wrapper_problems(src: &str, file: &str, diag: &mut Diag) {
    use carc_util::Severity;
    let (_, problems) = crate::fsm_spec::scan_vlt_wrappers(src);
    if problems.is_empty() {
        return;
    }
    let name = crate::compile::display_name(file);
    diag.files.set_source(&name, src);
    for p in problems {
        let fl = diag
            .files
            .intern(&name, p.line, p.col, p.line, p.col + p.len);
        if p.dup {
            diag.emit(Severity::Warning, Some(Code::BADVLTPRAGMA), fl, &p.msg);
        } else {
            diag.emit(Severity::Error, None, fl, &p.msg);
        }
    }
}

/// The text between each `` `verilator_config `` and the next `` `verilog `` (or end of file).
fn inline_blocks(src: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = src;
    while let Some(i) = rest.find("`verilator_config") {
        let body = &rest[i + "`verilator_config".len()..];
        let end = body.find("`verilog").unwrap_or(body.len());
        out.push(&body[..end]);
        rest = &body[end..];
    }
    out
}

fn apply_text(src: &str, diag: &mut Diag) {
    let t = tokens(src);
    let mut i = 0;
    while i < t.len() {
        let on = match t[i].as_str() {
            "lint_off" => false,
            "lint_on" => true,
            _ => {
                i += 1;
                continue;
            }
        };
        i += 1;
        let mut code = Code::I_LINT;
        let (mut file, mut contents, mut mat) = (None, None, None);
        let (mut min, mut max) = (0u32, 0u32);
        while i < t.len() && t[i].starts_with('-') {
            let opt = t[i].trim_start_matches('-').to_owned();
            let val = t.get(i + 1).cloned().unwrap_or_default();
            i += 2;
            match opt.as_str() {
                "rule" => {
                    let c = Code::from_name(&val);
                    if c == Code::EC_ERROR {
                        continue;
                    }
                    code = c;
                }
                "file" => file = Some(val),
                "lines" => {
                    let (a, b) = val.split_once('-').unwrap_or((&val, &val));
                    min = a.trim().parse().unwrap_or(0);
                    max = b.trim().parse().unwrap_or(min);
                }
                "match" => mat = Some(val),
                "contents" => contents = Some(val),
                _ => {}
            }
        }
        match (file, &mat, &contents) {
            (None, _, _) => diag.add_vlt_ignore(code, on, "*", 0, 0),
            (Some(f), None, None) => diag.add_vlt_ignore(code, on, &f, min, max),
            (Some(f), m, c) if !on => diag.add_vlt_waiver(
                code,
                &f,
                c.as_deref().unwrap_or(""),
                m.as_deref().unwrap_or("*"),
            ),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_config_blocks_are_extracted() {
        let src = "a\n`ifdef verilator\n `verilator_config\n lint_off -rule X\n `verilog\n`endif\nmodule m;\n";
        let b = inline_blocks(src);
        assert_eq!(b.len(), 1);
        assert!(b[0].contains("lint_off -rule X"));
        assert!(!b[0].contains("module"));
    }

    #[test]
    fn tokenizes_quotes_and_comments() {
        let t = tokens("lint_off -rule X // c\n -file \"a b\" /* z */ -lines 3-4");
        assert_eq!(
            t,
            ["lint_off", "-rule", "X", "-file", "a b", "-lines", "3-4"]
        );
    }
}
