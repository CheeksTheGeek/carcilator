// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! COVERIGN warnings for covergroup constructs Verilator parses and ignores. All of them are
//! decided by the grammar or by `V3LinkParse`, so they fire without `--coverage` and without
//! elaboration; the checks here read the (comment-masked) text of each `covergroup`.
//!
//! * `V3LinkParse.cpp:1488-1503`: an `option.X` / `type_option.X` assignment in a coverpoint
//!   body whose option is not `at_least`, `auto_bin_max` or `weight`: "Ignoring unsupported
//!   coverage option: 'X'", at the assignment. (`cross_auto_bin_max` is the deprecated NONSTD
//!   case, `V3LinkParse.cpp:1339`, and is skipped.)
//! * `V3LinkParse.cpp:1598-1604`: the same inside a `cross` body, where only `at_least` and
//!   `weight` are supported.
//! * `V3Width.cpp:2273-2281`: `type_option.distribute_first` assigned anything but a constant
//!   zero at covergroup level.
//! * `verilog.y:7237-7249,7259-7270,7312-7324`: `iff` on a transition or `default` bin (at the
//!   guard expression; a binary guard is reported at its top operator, like the AST node),
//!   `[*`, `[->` and `[=` in a transition (at the `[`), and a `wildcard` transition list (at
//!   `wildcard`).
//!
//! Departure: text based. A bin is a transition when its `=` is followed by `(`; nested
//! covergroup syntax this does not recognise is left alone (no finding).

use crate::own_lints::Finding;
use crate::src_text::{is_ident_byte, matching_close, take_ident};
use carc_util::Code;

pub fn scan(m: &str, out: &mut Vec<Finding>) {
    for start in word_offsets(m, "covergroup") {
        let Some(end) = word_offsets(&m[start..], "endgroup").next() else {
            continue;
        };
        scan_group(m, start, start + end, out);
    }
}

fn word_offsets<'a>(m: &'a str, kw: &'a str) -> impl Iterator<Item = usize> + 'a {
    let b = m.as_bytes();
    m.match_indices(kw).filter_map(move |(i, _)| {
        let end = i + kw.len();
        let before_ok = i == 0 || !is_ident_byte(b[i - 1]);
        let after_ok = end >= b.len() || !is_ident_byte(b[end]);
        (before_ok && after_ok).then_some(i)
    })
}

fn warn(out: &mut Vec<Finding>, offset: usize, message: String) {
    out.push(Finding {
        offset,
        code: Code::COVERIGN,
        message,
    });
}

fn scan_group(m: &str, start: usize, end: usize, out: &mut Vec<Finding>) {
    let mut bodies: Vec<(usize, usize, bool)> = Vec::new();
    let mut at = start;
    while let Some(rel) = next_item(&m[at..end]) {
        let (kw_off, is_cross) = (at + rel.0, rel.1);
        let kw_len = if is_cross {
            "cross".len()
        } else {
            "coverpoint".len()
        };
        let mut depth = 0i32;
        let mut open = None;
        for (i, c) in m[kw_off + kw_len..end].bytes().enumerate() {
            match c {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth -= 1,
                b';' if depth == 0 => break,
                b'{' if depth == 0 => {
                    open = Some(kw_off + kw_len + i);
                    break;
                }
                _ => {}
            }
        }
        at = kw_off + kw_len;
        let Some(open) = open else { continue };
        let Some(close) = matching_close(m, open) else {
            continue;
        };
        bodies.push((open + 1, close - 1, is_cross));
        scan_body(m, open + 1, close - 1, is_cross, out);
        at = close;
    }
    // Covergroup-level options (outside every coverpoint/cross body).
    for (s, stmt) in statements(m, start, end) {
        if bodies.iter().any(|&(a, b, _)| s >= a && s < b) {
            continue;
        }
        let Some(rest) = stmt.trim_start().strip_prefix("type_option.") else {
            continue;
        };
        let Some((name, after)) = take_ident(rest) else {
            continue;
        };
        let value = after.trim_start().strip_prefix('=').map_or("", str::trim);
        if name == "distribute_first" && value != "0" {
            warn(
                out,
                s,
                "Ignoring unsupported: 'type_option.distribute_first'; 'with' filters apply \
                 before values are distributed to bins"
                    .into(),
            );
        }
    }
}

/// The next `coverpoint` or `cross` keyword in `m` (offset, is_cross).
fn next_item(m: &str) -> Option<(usize, bool)> {
    let cp = word_offsets(m, "coverpoint").next();
    let cr = word_offsets(m, "cross").next();
    match (cp, cr) {
        (Some(a), Some(b)) if b < a => Some((b, true)),
        (Some(a), _) => Some((a, false)),
        (None, Some(b)) => Some((b, true)),
        (None, None) => None,
    }
}

/// `;`-separated statements of `m[from..to]` at brace/paren depth zero: (offset of the first
/// non-blank byte, text).
fn statements(m: &str, from: usize, to: usize) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut s = from;
    for (i, c) in m[from..to].bytes().enumerate() {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' => depth -= 1,
            b'}' => {
                depth -= 1;
                if depth <= 0 {
                    push_stmt(m, s, from + i + 1, &mut out);
                    s = from + i + 1;
                }
            }
            b';' if depth <= 0 => {
                push_stmt(m, s, from + i, &mut out);
                s = from + i + 1;
            }
            _ => {}
        }
    }
    push_stmt(m, s, to, &mut out);
    out
}

fn push_stmt<'a>(m: &'a str, s: usize, e: usize, out: &mut Vec<(usize, &'a str)>) {
    if s >= e {
        return;
    }
    let text = &m[s..e];
    let lead = text.len() - text.trim_start().len();
    if !text.trim().is_empty() {
        out.push((s + lead, &m[s + lead..e]));
    }
}

fn scan_body(m: &str, from: usize, to: usize, is_cross: bool, out: &mut Vec<Finding>) {
    for (s, stmt) in statements(m, from, to) {
        let opt = stmt
            .strip_prefix("option.")
            .or_else(|| stmt.strip_prefix("type_option."));
        if let Some(rest) = opt {
            let Some((name, _)) = take_ident(rest) else {
                continue;
            };
            let supported: &[&str] = if is_cross {
                &["at_least", "weight", "cross_auto_bin_max"]
            } else {
                &["at_least", "auto_bin_max", "weight", "cross_auto_bin_max"]
            };
            // Names outside IEEE 1800-2023 Table 19-1 are an error (not this warning).
            let known: &[&str] = if stmt.starts_with("option.") {
                &[
                    "name",
                    "weight",
                    "goal",
                    "comment",
                    "at_least",
                    "auto_bin_max",
                    "cross_num_print_missing",
                    "detect_overlap",
                    "per_instance",
                    "get_inst_coverage",
                ]
            } else {
                &[
                    "weight",
                    "goal",
                    "comment",
                    "strobe",
                    "merge_instances",
                    "distribute_first",
                ]
            };
            if known.contains(&name) && !supported.contains(&name) {
                let what = if is_cross {
                    "coverage cross option"
                } else {
                    "coverage option"
                };
                warn(out, s, format!("Ignoring unsupported {what}: '{name}'"));
            }
            continue;
        }
        if !is_cross {
            scan_bin(m, s, s + stmt.len(), out);
        }
    }
}

fn scan_bin(m: &str, s: usize, e: usize, out: &mut Vec<Finding>) {
    let stmt = &m[s..e];
    let (wild, body_off) = match stmt.strip_prefix("wildcard") {
        Some(r) if !r.starts_with(|c: char| is_ident_byte(c as u8)) => (true, s + 8),
        _ => (false, s),
    };
    let Some((kw, _)) = take_ident(&m[body_off..e]) else {
        return;
    };
    if !["bins", "ignore_bins", "illegal_bins"].contains(&kw) {
        return;
    }
    // The `=` of the bin (not one inside `[...]`).
    let mut depth = 0i32;
    let mut eq = None;
    for (i, c) in m[body_off..e].bytes().enumerate() {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'=' if depth == 0 => {
                eq = Some(body_off + i + 1);
                break;
            }
            _ => {}
        }
    }
    let Some(eq) = eq else { return };
    let rhs = m[eq..e].trim_start();
    let rhs_off = e - rhs.len();
    let is_default = take_ident(rhs).is_some_and(|(w, _)| w == "default");
    if !rhs.starts_with('(') && !is_default {
        return;
    }
    if wild && rhs.starts_with('(') {
        warn(
            out,
            s,
            "Unsupported: 'wildcard' transition list in cover bin".into(),
        );
    }
    let list_end = word_offsets(&m[rhs_off..e], "iff")
        .next()
        .map_or(e, |i| rhs_off + i);
    if rhs.starts_with('(') {
        for (pat, shown) in [("[*", "[*]"), ("[->", "[->"), ("[=", "[=]")] {
            for (i, _) in m[rhs_off..list_end].match_indices(pat) {
                warn(
                    out,
                    rhs_off + i,
                    format!("Unsupported: '{shown}' in cover transition"),
                );
            }
        }
    }
    if list_end < e {
        let after = &m[list_end + 3..e];
        let a = after.trim_start();
        if a.starts_with('(') {
            let inner_off = e - a.len() + 1;
            let inner_end = matching_close(m, e - a.len()).map_or(e, |c| c - 1);
            let at = expr_node_offset(m, inner_off, inner_end);
            let kind = if is_default { "default" } else { "transition" };
            warn(
                out,
                at,
                format!("Unsupported: 'iff' in {kind} cover bin (guard ignored)"),
            );
        }
    }
}

/// Where Verilator's AST node for the expression `m[from..to]` sits: the lowest-precedence
/// top-level binary operator (rightmost among equals), else the first character.
fn expr_node_offset(m: &str, from: usize, to: usize) -> usize {
    const LEVELS: &[&[&str]] = &[
        &["||"],
        &["&&"],
        &["|"],
        &["^"],
        &["&"],
        &["==", "!="],
        &["<=", ">=", "<", ">"],
        &["<<", ">>"],
        &["+", "-"],
        &["*", "/", "%"],
    ];
    const ALL: &[&str] = &[
        "||", "&&", "==", "!=", "<=", ">=", "<<", ">>", "|", "^", "&", "<", ">", "+", "-", "*",
        "/", "%",
    ];
    let t = &m[from..to];
    let first = from + (t.len() - t.trim_start().len());
    let b = t.as_bytes();
    // Top-level binary operator tokens: (offset, token).
    let mut ops: Vec<(usize, &str)> = Vec::new();
    let (mut depth, mut i) = (0i32, 0);
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ if depth == 0 => {
                if let Some(op) = ALL.iter().find(|op| t[i..].starts_with(**op)) {
                    let prev = t[..i].trim_end().bytes().last();
                    if prev.is_some_and(|p| is_ident_byte(p) || p == b')' || p == b']') {
                        ops.push((i, op));
                    }
                    i += op.len();
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    for level in LEVELS {
        if let Some(&(i, _)) = ops.iter().rev().find(|(_, op)| level.contains(op)) {
            return from + i;
        }
    }
    first
}
