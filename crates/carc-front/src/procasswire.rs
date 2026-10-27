// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Narrow slang's `AssignToNet` to Verilator's PROCASSWIRE condition.
//!
//! Verilator warns only from `V3Undriven.cpp:575-583` (`visit(AstNodeVarRef*)`):
//! `m_inProcAssign && !varType().isProcAssignable() && !isDeclTyped() && !isClassMember()
//! && !isFuncLocal()`. Two consequences slang's rule (any procedural write to a net) misses,
//! each confirmed against the reference binary:
//!
//! 1. `visit(AstSel*)` (`V3Undriven.cpp:548-566`) records a select with a constant LSB as
//!    `drivenBit` and never visits the `VarRef` under it, so `w[0] = 1`, `w[1:0] = 1` and a
//!    genvar-indexed `w[g*2 +: 2] = 1` do not warn. A non-constant index (`w[i]`, a parameter
//!    `w[P]`, a procedural loop variable) and an unpacked-array element (`AstArraySel`,
//!    `V3Undriven.cpp:539-543`) still warn.
//! 2. `isDeclTyped` is `m_varDeclTyped`, set by `VARDTYPE` (`verilog.y:107-110`) when any ANSI
//!    port of the header has an explicit data type and cleared only by `VARRESET` at the start
//!    of the port list. Every later port of that header keeps the flag, so
//!    `(output logic x, input a, output o)` assigns `o` procedurally without a warning, even
//!    though IEEE 1800-2023 23.2.2.3 makes `o` a net. A deliberate leniency of the reference
//!    grammar that we copy (recorded in docs/divergences.md).

use crate::src_text::{is_ident_byte, mask_comments, matching_close, split_top_commas, take_ident};
use sv_lang::Diagnostic;

/// True when Verilator accepts the procedural write that slang's `AssignToNet` rejected.
pub fn accepted_by_verilator(d: &Diagnostic) -> bool {
    let Some(src) = d.source.as_deref() else {
        return false;
    };
    let m = mask_comments(src);
    let Some(rest) = m.get(d.byte_offset..) else {
        return false;
    };
    let Some((name, after)) = take_ident(rest) else {
        return false;
    };
    let name_start = d.byte_offset + (rest.len() - rest.trim_start().len());
    if select_has_constant_lsb(after, &m) && !has_unpacked_dims(&m, name) {
        return true;
    }
    // `isDeclTyped` exempts only a procedural assignment; a net passed to an output/inout
    // subroutine argument warns regardless (V3Undriven.cpp:592-597, t_lint_ftask_output_assign_bad).
    !is_call_argument(&m, name_start) && header_has_earlier_typed_port(&m, name_start, name)
}

/// `at` sits inside an unclosed `(` of a call (`f(x, name)`), looking back to the statement start.
fn is_call_argument(masked: &str, at: usize) -> bool {
    let b = masked.as_bytes();
    let mut depth = 0i32;
    let mut i = at.min(b.len());
    while i > 0 {
        i -= 1;
        match b[i] {
            b')' => depth += 1,
            b'(' if depth == 0 => {
                let head = masked[..i].trim_end();
                let w = head
                    .bytes()
                    .rposition(|c| !is_ident_byte(c))
                    .map_or(0, |k| k + 1);
                return w < head.len()
                    && !matches!(
                        &head[w..],
                        "if" | "while" | "for" | "foreach" | "case" | "repeat"
                    );
            }
            b'(' => depth -= 1,
            b';' => return false,
            _ => {}
        }
    }
    false
}

/// The text after a base name is exactly one bracket select and its LSB is constant for
/// `V3Undriven` (a literal expression or a genvar, which elaboration has already replaced).
fn select_has_constant_lsb(after: &str, masked: &str) -> bool {
    let a = after.trim_start();
    if !a.starts_with('[') {
        return false;
    }
    let Some(end) = matching_close(a, 0) else {
        return false;
    };
    // A second select (`a[i][j]`) is an ArraySel/Sel chain whose base is not a VarRef.
    if a[end..].trim_start().starts_with('[') {
        return false;
    }
    let inner = &a[1..end - 1];
    // `[hi:lo]` bounds must be constant for the select to elaborate at all.
    let mut depth = 0i32;
    let mut colon = None;
    for (i, c) in inner.bytes().enumerate() {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b':' if depth == 0 => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let lsb = match colon {
        // `x +: n` / `x -: n`: the LSB expression is `x`.
        Some(i) if inner[..i].trim_end().ends_with(['+', '-']) => {
            inner[..i].trim_end()[..inner[..i].trim_end().len() - 1].trim()
        }
        Some(_) => return true,
        None => inner.trim(),
    };
    expr_only_literals_and_genvars(lsb, masked)
}

fn expr_only_literals_and_genvars(e: &str, masked: &str) -> bool {
    let b = e.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_alphabetic() || b[i] == b'_' || b[i] == b'$' {
            let s = i;
            while i < b.len() && is_ident_byte(b[i]) {
                i += 1;
            }
            let id = &e[s..i];
            // Sized/based literal digits (`4'hF`) follow a `'`; skip them.
            if s > 0 && b[s - 1] == b'\'' {
                continue;
            }
            if !is_genvar(masked, id) {
                return false;
            }
        } else {
            i += 1;
        }
    }
    true
}

fn is_genvar(masked: &str, id: &str) -> bool {
    crate::compile::word_positions(masked, "genvar").any(|p| {
        let end = masked[p..].find(';').map_or(masked.len(), |e| p + e);
        masked[p + "genvar".len()..end]
            .split(',')
            .any(|n| n.split('=').next().is_some_and(|n| n.trim() == id))
    })
}

/// The declaration of `name` carries unpacked dimensions (`wire w [3:0]`, `output o [1:0]`),
/// so a select of it is an `AstArraySel` and the `VarRef` is visited.
fn has_unpacked_dims(masked: &str, name: &str) -> bool {
    const DECL_WORDS: &[&str] = &[
        "wire", "tri", "wand", "wor", "uwire", "tri0", "tri1", "supply0", "supply1", "logic",
        "reg", "bit", "output", "input", "inout", "signed", "unsigned", "var",
    ];
    crate::compile::word_positions(masked, name).any(|p| {
        if !masked[p + name.len()..].trim_start().starts_with('[') {
            return false;
        }
        let before = masked[..p].trim_end();
        if before.ends_with(']') {
            return true;
        }
        let w_start = before
            .bytes()
            .rposition(|c| !is_ident_byte(c))
            .map_or(0, |i| i + 1);
        DECL_WORDS.contains(&&before[w_start..])
    })
}

/// `name` is an ANSI port of the module header that encloses `at`, and an earlier port of the
/// same header has an explicit data type.
fn header_has_earlier_typed_port(masked: &str, at: usize, name: &str) -> bool {
    let head = &masked[..at.min(masked.len())];
    for kw in ["module", "macromodule", "interface", "program"] {
        for p in crate::compile::word_positions(head, kw)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            let Some(items) = header_items(masked, p + kw.len()) else {
                continue;
            };
            let Some(pos) = items.iter().position(|it| item_name(it) == Some(name)) else {
                continue;
            };
            return items[..pos].iter().any(|it| item_is_typed(it));
        }
    }
    false
}

/// The port items of the header that follows a `module` keyword ending at `after_kw`.
fn header_items(masked: &str, after_kw: usize) -> Option<Vec<&str>> {
    let rest = &masked[after_kw..];
    let (_, mut r) = take_ident(rest)?;
    let mut off = masked.len() - r.len();
    r = r.trim_start();
    if r.starts_with('#') {
        let open = off + (masked[off..].len() - r.len()) + 1;
        let close = matching_close(masked, open + masked[open..].find('(')?)?;
        off = close;
        r = masked[off..].trim_start();
    }
    if !r.starts_with('(') {
        return None;
    }
    let open = masked.len() - r.len();
    let close = matching_close(masked, open)?;
    Some(split_top_commas(&masked[open + 1..close - 1]))
}

fn strip_groups_and_default(item: &str) -> String {
    let mut s = String::new();
    let mut depth = 0i32;
    for c in item.chars() {
        match c {
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => depth -= 1,
            '=' if depth == 0 => break,
            c if depth == 0 => s.push(c),
            _ => {}
        }
    }
    s
}

fn item_name(item: &str) -> Option<&str> {
    let s = strip_groups_and_default(item);
    let last = s.split_whitespace().last()?.to_string();
    item.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
        .find(|w| *w == last)
}

const NOT_A_TYPE: &[&str] = &[
    "input", "output", "inout", "ref", "wire", "tri", "wand", "wor", "uwire", "tri0", "tri1",
    "supply0", "supply1", "trireg", "var", "signed", "unsigned",
];

fn item_is_typed(item: &str) -> bool {
    let s = strip_groups_and_default(item);
    let mut words: Vec<&str> = s.split_whitespace().collect();
    words.pop(); // the port name
    words.iter().any(|w| !NOT_A_TYPE.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_arguments() {
        assert!(is_call_argument("set_f(a, wire_out);", 9));
        assert!(!is_call_argument("if (c) wire_out = 1;", 8));
        assert!(!is_call_argument("x = 1; wire_out = 1;", 7));
    }

    #[test]
    fn typed_items() {
        assert!(item_is_typed(" output logic x"));
        assert!(item_is_typed(" output data_t data"));
        assert!(item_is_typed("output reg [3:0] r"));
        assert!(!item_is_typed(" input a"));
        assert!(!item_is_typed(" output wire [1:0] w"));
        assert!(!item_is_typed(" input signed [3:0] s"));
    }

    #[test]
    fn constant_lsb_forms() {
        let m = "genvar g;";
        assert!(select_has_constant_lsb("[0]", m));
        assert!(select_has_constant_lsb("[1:0]", m));
        assert!(select_has_constant_lsb("[4 * g +: 4]", m));
        assert!(select_has_constant_lsb("[N-1:0]", m));
        assert!(!select_has_constant_lsb("[i]", m));
        assert!(!select_has_constant_lsb("[P]", m));
        assert!(!select_has_constant_lsb("[i][j]", m));
        assert!(!select_has_constant_lsb(" = 1", m));
    }

    #[test]
    fn unpacked_detection() {
        assert!(has_unpacked_dims("wire w [1:0]; initial w[0] = 1;", "w"));
        assert!(has_unpacked_dims("wire [3:0] w [1:0];", "w"));
        assert!(!has_unpacked_dims("wire [1:0] w; initial w[0] = 1;", "w"));
    }
}
