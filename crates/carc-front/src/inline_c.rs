// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `$c` calls with operands, for `--inline-rust`.
//!
//! Verilator's `$c` takes a list of strings and expressions (`verilog.y` `cStrList`); slang has no
//! variadic system function (`NonConstantFunction` has a fixed argument list), so a call with
//! more than one argument is rejected and its expression becomes the error type. The sources are
//! rewritten for the compile: `$c("a", x, "b")` becomes `$c({"a", x, "b"})`, one concatenation
//! argument whose operands the elaborator reads back in order (`carc-elab` `sys.rs`
//! `inline_c_call`). Line numbers do not change. Only calls with a top-level comma are touched.
//!
//! Limits: only the files named on the command line are rewritten (a `$c` in an included file
//! keeps the single-argument form), and an operand must be legal in a concatenation (no `real`).

use std::collections::BTreeMap;

use carc_options::options::Options;

use crate::src_text::{is_ident_byte, mask_comments};

/// `src` with every multi-argument `$c`/`$cN`/`$cpure` call wrapped in a concatenation, or `None`
/// when there is none.
pub fn rewrite(src: &str) -> Option<String> {
    let m = mask_comments(src);
    let b = m.as_bytes();
    let mut edits: Vec<(usize, char)> = Vec::new();
    let mut i = 0;
    while i + 1 < b.len() {
        if b[i] != b'$'
            || b[i + 1] != b'c'
            || (i > 0 && (is_ident_byte(b[i - 1]) || b[i - 1] == b'$'))
        {
            i += 1;
            continue;
        }
        let mut j = i + 2;
        if b[j..].starts_with(b"pure") {
            j += 4;
        } else {
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
        }
        if j < b.len() && is_ident_byte(b[j]) {
            i = j;
            continue;
        }
        let mut k = j;
        while k < b.len() && b[k].is_ascii_whitespace() {
            k += 1;
        }
        if k >= b.len() || b[k] != b'(' {
            i = j;
            continue;
        }
        // Find the matching `)` and any top-level comma.
        let (mut depth, mut comma, mut p) = (0i32, false, k);
        let mut close = None;
        while p < b.len() {
            match b[p] {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        close = Some(p);
                        break;
                    }
                }
                b',' if depth == 1 => comma = true,
                _ => {}
            }
            p += 1;
        }
        let Some(close) = close else { break };
        if comma {
            edits.push((k + 1, '{'));
            edits.push((close, '}'));
        }
        i = k + 1;
    }
    if edits.is_empty() {
        return None;
    }
    let mut out = src.to_string();
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    for (at, c) in edits {
        out.insert(at, c);
    }
    Some(out)
}

/// Shadow copies of the command-line sources that hold a multi-argument `$c`.
pub fn plan(opts: &Options) -> Option<crate::hier_types::Shadow> {
    crate::hier_types::shadow_from(&rewritten(opts))
}

/// The command-line files `plan` rewrites (`spelling -> text`).
pub fn rewritten(opts: &Options) -> BTreeMap<String, String> {
    if !opts.flag("inline-rust") {
        return BTreeMap::new();
    }
    let mut files: BTreeMap<String, String> = BTreeMap::new();
    for f in &opts.files {
        let path = crate::compile::resolve_file(opts, f).unwrap_or_else(|| f.clone());
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if !text.contains("$c") {
            continue;
        }
        if let Some(r) = rewrite(&text) {
            files.insert(f.clone(), r);
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::rewrite;

    #[test]
    fn wraps_only_calls_with_several_arguments() {
        let s = "a = $c8(x, \".w(1,2)\"); $c(\"one\"); // $c(a, b)\n$cpure (f(a, b), \"+ 1\"); \"$c(a,b)\"";
        let r = rewrite(s).unwrap();
        assert_eq!(
            r,
            "a = $c8({x, \".w(1,2)\"}); $c(\"one\"); // $c(a, b)\n$cpure ({f(a, b), \"+ 1\"}); \"$c(a,b)\""
        );
        assert!(rewrite("$c(\"a\"); x$c(a,b); $cx(a,b);").is_none());
    }
}
