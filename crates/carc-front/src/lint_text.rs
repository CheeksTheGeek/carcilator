// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Verilator lints that depend only on the source text of one file (keywords, meta-comments,
//! file layout). Same contract as [`crate::own_lints`]: each check fires only on shapes that
//! cannot be anything else, findings carry a byte offset, `lint_off` pragmas apply.
//!
//! * EOFNEWLINE (`V3PreProc.cpp:945`): the file does not end in a newline; reported one column
//!   past the last character.
//! * DEFPARAM (`V3LinkDot.cpp:2561`): every `name = value` of a `defparam` list, at the `=`.
//! * INCABSPATH (`V3PreShell.cpp:119`): `` `include "/..." `` with an absolute path, at the
//!   string.
//! * DEPRECATED (`verilog.l:855,867`): `/*verilator sc_clock*/` and `/*verilator fsm_reset_arc*/`.
//! * BADVLTPRAGMA (`V3ParseImp.cpp:252`, `verilog.l:820-885`): a `/*verilator word ...*/` whose
//!   word is not a meta-comment the lexer knows.
//! * CASEX (`V3Case.cpp:84`): every `casex` statement, at the keyword.
//! * PREPROCZERO (`V3PreProc.cpp:1242`): a symbol in an `` `ifdef ( expr ) `` expression whose
//!   `` `define`` value is `0`. Defines are tracked per file in text order (no `` `include``).
//! * DECLFILENAME (`V3LinkCells.cpp:497-510`): the first top-level design element of a file whose
//!   name differs from the file's base name.
//!
//! Departure: the `... note: In instance` line is never printed (no elaboration here) and the
//! file list is the user's files, so an `` `include``d file is not checked for EOFNEWLINE.

use crate::own_lints::Finding;
use crate::src_text::{is_ident_byte, mask_comments, matching_close, take_ident};
use carc_util::Code;

/// Meta-comment words `verilog.l` (and the preprocessor) accept after `/*verilator`.
const KNOWN_VLT_COMMENTS: &[&str] = &[
    "clock_enable",
    "clocker",
    "coverage_block_off",
    "coverage_off",
    "coverage_on",
    "dpi_c_decl",
    "forceable",
    "fsm_arc_include_cond",
    "fsm_arc_include_cond_auto",
    "fsm_arc_include_cond_auto_expand",
    "fsm_arc_include_cond_full",
    "fsm_reset_arc",
    "fsm_state",
    "fsm_state_auto",
    "fsm_state_auto_expand",
    "fsm_state_full",
    "full_case",
    "hier_block",
    "inline_module",
    "isolate_assignments",
    "lint_off",
    "lint_on",
    "lint_restore",
    "lint_save",
    "no_clocker",
    "no_inline_module",
    "no_inline_task",
    "parallel_case",
    "public",
    "public_flat",
    "public_flat_on",
    "public_flat_rd",
    "public_flat_rd_on",
    "public_flat_rw",
    "public_flat_rw_on",
    "public_flat_rw_on_sns",
    "public_module",
    "public_off",
    "public_on",
    "sc_biguint",
    "sc_bv",
    "sc_clock",
    "sformat",
    "split_var",
    "tag",
    "timing_off",
    "timing_on",
    "tracing_off",
    "tracing_on",
    "unroll_disable",
    "unroll_full",
];

/// Design-element keywords checked by DECLFILENAME, with `typeName()` of the AST node.
const DECL_KEYWORDS: &[(&str, &str)] = &[
    ("module", "MODULE"),
    ("macromodule", "MODULE"),
    ("interface", "INTERFACE"),
    ("package", "PACKAGE"),
    ("program", "PROGRAM"),
];

/// Run every text lint on `src` (`file_stem` is the base name without extension).
pub fn scan(src: &str, file_stem: &str) -> Vec<Finding> {
    let mut out = Vec::new();
    scan_eof_newline(src, &mut out);
    scan_vlt_comments(src, &mut out);
    let m = mask_comments(src);
    scan_defparam(&m, &mut out);
    scan_include_abs(src, &m, &mut out);
    scan_casex(&m, &mut out);
    scan_declfilename(&m, file_stem, &mut out);
    scan_preproczero(&m, &mut out);
    crate::covergroup_lints::scan(&m, &mut out);
    out
}

fn scan_eof_newline(src: &str, out: &mut Vec<Finding>) {
    if !src.is_empty() && !src.ends_with('\n') {
        out.push(Finding {
            offset: src.len(),
            code: Code::EOFNEWLINE,
            message: "Missing newline at end of file (POSIX 3.206).\n... Suggest add newline."
                .into(),
        });
    }
}

/// Offsets of each whole-word occurrence of `kw` in masked text `m`.
fn keyword_offsets<'a>(m: &'a str, kw: &'a str) -> impl Iterator<Item = usize> + 'a {
    let b = m.as_bytes();
    m.match_indices(kw).filter_map(move |(i, _)| {
        let end = i + kw.len();
        let before_ok = i == 0 || !is_ident_byte(b[i - 1]);
        let after_ok = end >= b.len() || !is_ident_byte(b[end]);
        (before_ok && after_ok).then_some(i)
    })
}

fn scan_vlt_comments(src: &str, out: &mut Vec<Finding>) {
    let m = mask_comments(src);
    let b = src.as_bytes();
    let mut i = 0;
    while i + 1 < b.len() {
        // Only real comments: masked text has spaces where a comment (or string) was.
        if b[i] == b'/' && b[i + 1] == b'*' && m.as_bytes()[i] == b' ' && !in_string(&m, src, i) {
            let Some(rel) = src[i + 2..].find("*/") else {
                return;
            };
            let end = i + 2 + rel + 2;
            let body = &src[i + 2..end - 2];
            let t = body.trim_start();
            if let Some(rest) = t.strip_prefix("verilator")
                && !body.contains('*')
                && rest.starts_with(|c: char| c.is_ascii_whitespace())
            {
                let word: String = rest
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                    .collect();
                let text = &src[i..end];
                if word == "sc_clock" {
                    out.push(Finding {
                        offset: i,
                        code: Code::DEPRECATED,
                        message: "sc_clock is ignored".into(),
                    });
                } else if word == "fsm_reset_arc" {
                    out.push(Finding {
                        offset: i,
                        code: Code::DEPRECATED,
                        message: "/*verilator fsm_reset_arc*/ is deprecated and aliases \
                                  /*verilator fsm_state*/"
                            .into(),
                    });
                } else if !word.is_empty() && !KNOWN_VLT_COMMENTS.contains(&word.as_str()) {
                    out.push(Finding {
                        offset: i,
                        code: Code::BADVLTPRAGMA,
                        message: format!("Unknown verilator comment: '{text}'"),
                    });
                }
            }
            i = end;
        } else {
            i += 1;
        }
    }
}

/// `src[at..]` starts a comment, but `at` may sit inside a string literal on the same line.
fn in_string(_m: &str, src: &str, at: usize) -> bool {
    let line_start = src[..at].rfind('\n').map_or(0, |p| p + 1);
    let mut inside = false;
    let mut esc = false;
    for c in src[line_start..at].bytes() {
        if esc {
            esc = false;
        } else if c == b'\\' {
            esc = inside;
        } else if c == b'"' {
            inside = !inside;
        }
    }
    inside
}

fn scan_defparam(m: &str, out: &mut Vec<Finding>) {
    for at in keyword_offsets(m, "defparam") {
        let end = m[at..].find(';').map_or(m.len(), |p| at + p);
        let mut depth = 0i32;
        for (k, c) in m[at..end].bytes().enumerate() {
            match c {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth -= 1,
                b'=' if depth == 0 => {
                    let name = defparam_name(&m[at + 8..at + k]);
                    out.push(Finding {
                        offset: at + k,
                        code: Code::DEFPARAM,
                        message: format!(
                            "defparam is deprecated (IEEE 1800-2023 C.4.1)\n... Suggest use \
                             instantiation with #(.{name}(...etc...))"
                        ),
                    });
                }
                _ => {}
            }
        }
    }
}

/// `prettyName()` of the defparam: the last dotted component of the target.
fn defparam_name(target: &str) -> String {
    let t = target.trim();
    let t = t.rsplit(',').next().unwrap_or(t).trim();
    t.rsplit('.').next().unwrap_or(t).trim().to_string()
}

fn scan_include_abs(src: &str, m: &str, out: &mut Vec<Finding>) {
    let mb = m.as_bytes();
    for (at, _) in m.match_indices("`include") {
        if mb.get(at + 8).is_some_and(|&c| is_ident_byte(c)) {
            continue;
        }
        let rest = &src[at + 8..];
        let q = rest.len() - rest.trim_start().len();
        let Some(path) = rest[q..].strip_prefix('"') else {
            continue;
        };
        if path.starts_with(['/', '\\']) {
            let name: String = path.chars().take_while(|&c| c != '"').collect();
            out.push(Finding {
                offset: at + 8 + q,
                code: Code::INCABSPATH,
                message: format!(
                    "Suggest `include with absolute path be made relative, and use +include: {name}"
                ),
            });
        }
    }
}

fn scan_casex(m: &str, out: &mut Vec<Finding>) {
    for at in keyword_offsets(m, "casex") {
        // `casex (x) inside` is a parse error in Verilator, so no post-parse lint fires.
        let after = m[at + 5..].trim_start();
        if after.starts_with('(') {
            let open = m.len() - after.len();
            if let Some(end) = matching_close(m, open)
                && m[end..].trim_start().starts_with("inside")
            {
                continue;
            }
        }
        out.push(Finding {
            offset: at,
            code: Code::CASEX,
            message: "Suggest casez (with ?'s) in place of casex (with X's)".into(),
        });
    }
}

fn scan_declfilename(m: &str, stem: &str, out: &mut Vec<Finding>) {
    let mut starts: Vec<(usize, &str, &str)> = Vec::new();
    let mut ends: Vec<usize> = Vec::new();
    for &(kw, ty) in DECL_KEYWORDS {
        for at in keyword_offsets(m, kw) {
            starts.push((at, kw, ty));
        }
        let endkw = format!("end{kw}");
        for at in keyword_offsets(m, &endkw) {
            ends.push(at);
        }
    }
    starts.sort_unstable();
    ends.sort_unstable();
    let mut depth = 0usize;
    let (mut si, mut ei) = (0, 0);
    while si < starts.len() || ei < ends.len() {
        let take_start = ei >= ends.len() || (si < starts.len() && starts[si].0 < ends[ei]);
        if !take_start {
            depth = depth.saturating_sub(1);
            ei += 1;
            continue;
        }
        let (at, kw, ty) = starts[si];
        si += 1;
        let before = m[..at].trim_end();
        let prev = before
            .bytes()
            .rposition(|c| !is_ident_byte(c))
            .map_or(before, |i| &before[i + 1..]);
        let rest = &m[at + kw.len()..];
        let Some((mut name, mut tail)) = take_ident(rest) else {
            continue;
        };
        if matches!(name, "automatic" | "static") {
            let Some((n, t)) = take_ident(tail) else {
                continue;
            };
            name = n;
            tail = t;
        }
        // `virtual interface x`, `extern module`, `interface class`, `program` inside a
        // class-scope expression are not declarations.
        if matches!(prev, "virtual" | "extern" | "typedef") || name == "class" {
            continue;
        }
        if depth == 0 && name != stem {
            let off = m.len() - tail.len() - name.len();
            out.push(Finding {
                offset: off,
                code: Code::DECLFILENAME,
                message: format!("Filename '{stem}' does not match {ty} name: '{name}'"),
            });
            return;
        }
        depth += 1;
    }
}

/// Leading identifier of `s` (empty when none).
fn ident_prefix(s: &str) -> &str {
    let n = s.bytes().take_while(|&c| is_ident_byte(c)).count();
    &s[..n]
}

/// PREPROCZERO: `` `ifdef (A || B) `` style expressions naming a define whose value is 0.
fn scan_preproczero(m: &str, out: &mut Vec<Finding>) {
    use std::collections::HashMap;
    let mut defs: HashMap<String, String> = HashMap::new();
    let mut off = 0;
    let mut lines = m.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        let start = off;
        off += line.len();
        let t = line.trim_start();
        let Some(rest) = t.strip_prefix('`') else {
            continue;
        };
        let dir: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect();
        let after = rest[dir.len()..].trim_start();
        match dir.as_str() {
            "define" => {
                let name = ident_prefix(after);
                let tail = &after[name.len()..];
                let mut value = tail.trim_end_matches(['\n', '\r']).to_string();
                // Macros with arguments are not plain values.
                let has_args = tail.starts_with('(');
                while value.ends_with('\\') {
                    value.pop();
                    match lines.next() {
                        Some(l) => {
                            off += l.len();
                            value += l.trim_end_matches(['\n', '\r']);
                        }
                        None => break,
                    }
                }
                if !name.is_empty() && !has_args {
                    defs.insert(name.to_string(), value.trim().to_string());
                }
            }
            "undef" => {
                defs.remove(ident_prefix(after));
            }
            "undefineall" => defs.clear(),
            "ifdef" | "ifndef" | "elsif" if after.starts_with('(') => {
                let base = start + (line.len() - after.len());
                let b = after.as_bytes();
                let mut i = 0;
                let mut depth = 0;
                while i < b.len() {
                    match b[i] {
                        b'(' => depth += 1,
                        b')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        c if c.is_ascii_alphabetic() || c == b'_' => {
                            let id = ident_prefix(&after[i..]);
                            if let Some(v) = defs.get(id)
                                && v.split_whitespace().collect::<String>() == "0"
                            {
                                out.push(Finding {
                                    offset: base + i,
                                    code: Code::PREPROCZERO,
                                    message: format!(
                                        "Preprocessor expression evaluates define with 0: '{id}' with value '{v}'\n... Suggest change define '{id}' to non-zero value if used in preprocessor expression"
                                    ),
                                });
                            }
                            i += id.len();
                            continue;
                        }
                        _ => {}
                    }
                    i += 1;
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(src: &str, stem: &str) -> Vec<(Code, usize)> {
        scan(src, stem)
            .into_iter()
            .map(|f| (f.code, f.offset))
            .collect()
    }

    #[test]
    fn eof_newline_points_past_last_char() {
        let c = codes("module t;\nendmodule", "t");
        assert_eq!(c, vec![(Code::EOFNEWLINE, 19)]);
        assert!(codes("module t;\nendmodule\n", "t").is_empty());
    }

    #[test]
    fn defparam_each_assignment() {
        let c = codes("module t;\n defparam a.P = 1, b.Q = 2;\nendmodule\n", "t");
        assert_eq!(c.iter().filter(|x| x.0 == Code::DEFPARAM).count(), 2);
    }

    #[test]
    fn badvltpragma_only_unknown_words() {
        let c = codes(
            "/*verilator public*/ /*verilator lintt_off X*/ /* plain */\n",
            "t",
        );
        assert_eq!(c, vec![(Code::BADVLTPRAGMA, 21)]);
    }

    #[test]
    fn deprecated_metacomments() {
        let c = codes("input clk /*verilator sc_clock*/;\n", "t");
        assert_eq!(c, vec![(Code::DEPRECATED, 10)]);
    }

    #[test]
    fn casex_word_boundary() {
        let c = codes("always casex (a) endcase\nxcasex\n", "t");
        assert_eq!(c, vec![(Code::CASEX, 7)]);
    }

    #[test]
    fn declfilename_first_mismatch_only() {
        let c = codes("module a; endmodule\nmodule b; endmodule\n", "t");
        assert_eq!(c, vec![(Code::DECLFILENAME, 7)]);
        assert!(codes("module t; module u; endmodule endmodule\n", "t").is_empty());
        assert!(codes("module x; endmodule\n// module y\n", "x").is_empty());
    }
}
