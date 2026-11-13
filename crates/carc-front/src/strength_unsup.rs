// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Parse-time `%Error-UNSUPPORTED` diagnostics of Verilator's grammar for drive strengths
//! (`verilog.y` `driveStrength`, `pulldown_strength`, `pullup_strength`):
//!
//! * `Unsupported: highz strength` at the `highz0`/`highz1` token of a drive strength on a net
//!   declaration, `assign` or gate (`driveStrength`).
//! * `Unsupported: pullup strength` / `pulldown strength` at the first strength token of
//!   `pullup (...)` / `pulldown (...)`.
//!
//! Like the other text lints this is a scan of the comment-masked source: a parenthesised group
//! made only of strength keywords and commas cannot be anything else. `-bbox-unsup` silences it.

use crate::src_text::{is_ident_byte, mask_comments, matching_close};
use carc_options::options::Options;
use carc_util::{Code, Diag, Severity};

/// One finding: byte offset and length of the token plus the message.
#[derive(Debug, PartialEq, Eq)]
pub struct Unsup {
    pub offset: usize,
    pub len: usize,
    pub message: &'static str,
}

const STRENGTHS: &[&str] = &[
    "highz0", "highz1", "strong0", "strong1", "pull0", "pull1", "weak0", "weak1", "supply0",
    "supply1",
];

/// Find the unsupported strength specifiers of `src`, in source order.
pub fn scan(src: &str) -> Vec<Unsup> {
    let m = mask_comments(src);
    let b = m.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'(' {
            i += 1;
            continue;
        }
        let Some(end) = matching_close(&m, i) else {
            break;
        };
        let inner = &m[i + 1..end - 1];
        // the tokens of the group, with their offsets
        let mut toks: Vec<(usize, &str)> = Vec::new();
        let mut pure = true;
        let mut j = 0;
        let ib = inner.as_bytes();
        while j < ib.len() {
            let c = ib[j];
            if c.is_ascii_whitespace() || c == b',' {
                j += 1;
            } else if is_ident_byte(c) {
                let s = j;
                while j < ib.len() && is_ident_byte(ib[j]) {
                    j += 1;
                }
                toks.push((i + 1 + s, &inner[s..j]));
            } else {
                pure = false;
                break;
            }
        }
        if !pure
            || toks.is_empty()
            || toks.len() > 2
            || !toks.iter().all(|t| STRENGTHS.contains(&t.1))
        {
            i += 1;
            continue;
        }
        // the word before the `(`
        let before = m[..i].trim_end();
        let wn = before
            .bytes()
            .rev()
            .take_while(|&c| is_ident_byte(c))
            .count();
        let word = &before[before.len() - wn..];
        let (first_off, first) = toks[0];
        match word {
            "pullup" => out.push(Unsup {
                offset: first_off,
                len: first.len(),
                message: "Unsupported: pullup strength",
            }),
            "pulldown" => out.push(Unsup {
                offset: first_off,
                len: first.len(),
                message: "Unsupported: pulldown strength",
            }),
            _ => {
                if let Some((off, t)) = toks.iter().find(|t| t.1.starts_with("highz")) {
                    out.push(Unsup {
                        offset: *off,
                        len: t.len(),
                        message: "Unsupported: highz strength",
                    });
                }
            }
        }
        i = end;
    }
    out
}

/// Emit the findings for `files` into `diag`; true if any were emitted. They are parse errors in
/// Verilator, which stops before linking, so the caller drops the later (link/width) diagnostics.
pub fn run(opts: &Options, files: &[String], diag: &mut Diag) -> bool {
    let mut any = false;
    // LRM 6.3.2.2 / 28.10: `highz0`/`highz1` and pullup/pulldown strengths are legal; only the
    // Verilator-compatible mode (`--no-lrm-strength`) rejects them.
    if opts.flag("bbox-unsup") || opts.flag("lrm-strength") {
        return false;
    }
    for path in files {
        let Ok(src) = std::fs::read_to_string(path) else {
            continue;
        };
        let found = scan(&src);
        if found.is_empty() {
            continue;
        }
        let name = crate::compile::display_name(path.strip_prefix("./").unwrap_or(path));
        diag.files.set_source(&name, &src);
        for f in found {
            let line = src[..f.offset].matches('\n').count() + 1;
            let col = f.offset - src[..f.offset].rfind('\n').map_or(0, |i| i + 1) + 1;
            let fl = diag.files.intern(
                &name,
                line as u32,
                col as u32,
                line as u32,
                (col + f.len) as u32,
            );
            diag.emit(Severity::Error, Some(Code::Unsupported), fl, f.message);
            any = true;
        }
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msgs(src: &str) -> Vec<(usize, &'static str)> {
        scan(src)
            .into_iter()
            .map(|u| (u.offset, u.message))
            .collect()
    }

    #[test]
    fn highz_is_reported_at_the_highz_token() {
        let src = "wire (weak0, highz1) a = 1;\nwire (highz0, pull1) c = 0;\n";
        assert_eq!(
            msgs(src),
            vec![
                (13, "Unsupported: highz strength"),
                (34, "Unsupported: highz strength")
            ]
        );
    }

    #[test]
    fn pull_strengths_are_reported_at_the_first_token() {
        let src = "pullup (supply1, supply0) u (a);\npulldown (weak0) d (a);\n";
        assert_eq!(
            msgs(src),
            vec![
                (8, "Unsupported: pullup strength"),
                (43, "Unsupported: pulldown strength")
            ]
        );
    }

    #[test]
    fn ordinary_strengths_and_comments_are_fine() {
        assert!(msgs("assign (strong0, weak1) a = b; // (highz0, weak1)\n").is_empty());
        assert!(msgs("pullup p (a);\nand (pull0, pull1) g (y, a, b);\n").is_empty());
    }
}
