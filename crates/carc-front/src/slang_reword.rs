// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! slang diagnostics that need Verilator's own code or wording, decided from the source text.
//!
//! Three kinds of case do not fit a static [`crate::routing_table`] row:
//!
//! 1. slang reports them as warnings (or not at all in the default configuration) but
//!    Verilator raises a plain error: duplicate declarations (`V3LinkDot.cpp` /
//!    `V3SymTable.h` `reportDuplicate`, "Duplicate declaration of KIND: 'name'"),
//!    `CannotIndexScalar` (V3Width `Illegal bit or array select`), a package import in a class
//!    (verilog.y `importDecl` in a class scope), `ref` arguments of a static subroutine
//!    (V3Task/V3Width "It is illegal to use argument passing by reference").
//! 2. the Verilator code depends on the value: `VectorLiteralOverflow` is WIDTHDIGITS or
//!    WIDTHTRUNC (`V3Number.cpp:254-262,296-300,2582-2594`).
//! 3. the message embeds a name slang does not print the same way (`ImplicitNet`).
//!
//! [`route`] returns the finished [`Routed`] for these; `None` leaves the diagnostic to the table.

use crate::diag_router::Routed;
use crate::src_text::{is_ident_byte, mask_comments};
use carc_util::{Code, Severity};
use sv_lang::Diagnostic;
use sv_lang::kinds::diag;

/// Slang warnings the router must ask slang to keep (they are `Ignored` under `-Wnone`).
pub fn needed_slang_warnings() -> [sv_lang::kinds::DiagCode; 6] {
    [
        diag::NonstandardStringConcat,
        diag::ConstantConversion,
        diag::ImplicitNet,
        diag::VectorLiteralOverflow,
        diag::MemberImplNotFound,
        diag::RedefinitionDifferentType,
    ]
}

/// The routed form of `d` when it needs a code or wording the table cannot express.
pub fn route(d: &Diagnostic) -> Option<Option<Routed>> {
    if d.code == diag::ConstantConversion {
        return Some(constant_conversion(d));
    }
    if let Some(r) = crate::slang_reroute::route(d) {
        return Some(r);
    }
    // Masking the whole file per diagnostic is quadratic on a file with thousands of
    // diagnostics (t_const_number_unsized_parse has 50000), so look at handled codes only.
    const HANDLED: [sv_lang::kinds::DiagCode; 8] = [
        diag::Redefinition,
        diag::RedefinitionDifferentType,
        diag::CannotIndexScalar,
        diag::PackageImportInClass,
        diag::RefArgAutomaticFunc,
        diag::ImplicitNet,
        diag::MemberImplNotFound,
        diag::VectorLiteralOverflow,
    ];
    if !HANDLED.contains(&d.code) {
        // Errors and warnings inside text Verilator never parses are dropped whatever their
        // code (t_extend: `unknown module 'uint32_t'` inside `systemc_interface`), but only
        // files that contain such a region pay for the masking.
        let src = d.source.as_deref()?;
        if !has_ignored_region(src) {
            return None;
        }
    }
    route_inner(d)
}

/// Whether `src` holds a region Verilator never parses. Cached per source buffer: a file with
/// tens of thousands of diagnostics (t_const_number_unsized_parse) must not be rescanned for each.
fn has_ignored_region(src: &str) -> bool {
    thread_local! {
        static LAST: std::cell::Cell<(usize, usize, bool)> = const { std::cell::Cell::new((0, 0, false)) };
    }
    let key = (src.as_ptr() as usize, src.len());
    let (p, l, v) = LAST.get();
    if (p, l) == key {
        return v;
    }
    let v = src.contains("`systemc_") || src.contains("`verilator_config");
    LAST.set((key.0, key.1, v));
    v
}

fn route_inner(d: &Diagnostic) -> Option<Option<Routed>> {
    let src = d.source.as_deref()?;
    let m = mask_comments(src);
    let off = d.byte_offset.min(m.len());
    // Text Verilator never parses (`systemc_* blocks, inline .vlt) carries none of these errors.
    if (d.is_error() || d.severity == sv_lang::kinds::DiagSeverity::Warning)
        && crate::slang_accepts::in_non_verilog_region(&m, off)
    {
        return Some(None);
    }
    let plain = |message: String| {
        Some(Some(Routed {
            severity: Severity::Error,
            code: None,
            message,
        }))
    };
    let coded = |severity, code, message: String| {
        Some(Some(Routed {
            severity,
            code: Some(code),
            message,
        }))
    };
    let name = crate::compile::quoted_name(&d.message);
    if d.code == diag::Redefinition || d.code == diag::RedefinitionDifferentType {
        let name = name?;
        // A bin named like a built-in covergroup method is not a duplicate for Verilator, which
        // has no such members (`bins start = ...`, t_covergroup_bin_counts).
        if [
            "start",
            "stop",
            "sample",
            "get_coverage",
            "get_inst_coverage",
            "set_inst_name",
        ]
        .contains(&name)
            && crate::slang_accepts::covergroup_contains(&m, off)
        {
            return Some(None);
        }
        // A function's own name is also its return variable: `function string other; string
        // other = ..` redeclares it in the body and Verilator accepts that (t_class_format).
        if enclosing_subroutine_name(&m, off) == Some(name) {
            return Some(None);
        }
        // Gate primitive instance names are never entered in the symbol table, so reusing one
        // is not a duplicate (t_gate_primitives_implicit_net: `xnor g_xor(..)` after `xor g_xor`).
        let head = &m[..off.min(m.len())];
        let stmt = &head[head.rfind([';', '{', '}']).map_or(0, |i| i + 1)..];
        if stmt
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .find(|w| !w.is_empty())
            .is_some_and(|w| GATE_PRIMITIVES.contains(&w))
        {
            return Some(None);
        }
        return plain(duplicate_message(&m, off, name));
    }
    if d.code == diag::CannotIndexScalar {
        return plain(format!(
            "Illegal bit or array select; type does not have a bit range, or bad dimension: \
             data type is '{}'",
            scalar_type_name(&m, off)
        ));
    }
    if d.code == diag::PackageImportInClass {
        return plain("Import statement directly within a class scope is illegal".into());
    }
    if d.code == diag::RefArgAutomaticFunc {
        // V3LinkParse.cpp:407-413: a port of a static subroutine is only made static (and
        // so reaches the V3Begin.cpp:300 error) when the body has timing control; otherwise
        // it is automatic and `ref` is fine (t_func_ref, t_queue, t_var_ref).
        if !subroutine_has_timing(&m, off) {
            return Some(None);
        }
        return plain(
            "It is illegal to use argument passing by reference for subroutines with a \
             lifetime of static (IEEE 1800-2023 13.5.2)"
                .into(),
        );
    }
    if d.code == diag::ImplicitNet {
        // V3LinkDot.cpp:3377-3383 (default_nettype wire).
        let name = name?;
        return coded(
            Severity::Warning,
            Code::IMPLICIT,
            format!("Signal definition not found, creating implicitly: '{name}'"),
        );
    }
    if d.code == diag::MemberImplNotFound {
        // V3LinkDot.cpp extern-prototype check: an `extern` method never defined.
        let name = name?;
        return coded(
            Severity::Error,
            Code::PROTOTYPEMIS,
            format!("Definition not found for extern prototype '{name}'"),
        );
    }
    if d.code == diag::VectorLiteralOverflow {
        return Some(literal_overflow(&m, off));
    }
    None
}

/// Start/end of the subroutine (`function`/`task` .. `endfunction`/`endtask`) around `off`.
fn enclosing_subroutine(m: &str, off: usize) -> Option<(usize, usize)> {
    let head = &m[..off.min(m.len())];
    let start = ["function", "task"]
        .iter()
        .filter_map(|kw| {
            crate::compile::word_positions(head, kw)
                .filter(|&p| {
                    // a `function` inside `extern`/`import "DPI"`/`typedef` has no body
                    let end_kw = if *kw == "function" {
                        "endfunction"
                    } else {
                        "endtask"
                    };
                    !head[p..].contains(end_kw)
                })
                .last()
        })
        .max()?;
    let end = ["endfunction", "endtask"]
        .iter()
        .filter_map(|k| m[start..].find(k).map(|i| start + i))
        .min()
        .unwrap_or(m.len());
    Some((start, end))
}

fn enclosing_subroutine_name(m: &str, off: usize) -> Option<&str> {
    let (start, _) = enclosing_subroutine(m, off)?;
    let hdr_end = m[start..].find(['(', ';']).map_or(m.len(), |i| start + i);
    let hdr = &m[start..hdr_end];
    let last = hdr
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .rfind(|w| !w.is_empty())?;
    Some(last)
}

fn subroutine_has_timing(m: &str, off: usize) -> bool {
    let Some((start, end)) = enclosing_subroutine(m, off) else {
        return false;
    };
    let body = &m[start..end];
    body.contains('#')
        || body.contains('@')
        || crate::compile::word_positions(body, "wait")
            .next()
            .is_some()
}

/// IEEE 1800-2023 28.3 gate and switch primitive keywords.
pub(crate) const GATE_PRIMITIVES: [&str; 26] = [
    "and", "nand", "or", "nor", "xor", "xnor", "buf", "not", "bufif0", "bufif1", "notif0",
    "notif1", "pullup", "pulldown", "nmos", "pmos", "rnmos", "rpmos", "cmos", "rcmos", "tran",
    "rtran", "tranif0", "tranif1", "rtranif0", "rtranif1",
];

/// "Duplicate declaration of KIND: 'name'" (V3LinkDot.cpp `reportDuplicate`).
fn duplicate_message(m: &str, off: usize, name: &str) -> String {
    let head = &m[..off.min(m.len())];
    if inside_enum_braces(head) {
        // Verilator prints the enum value without quotes.
        return format!("Duplicate declaration of enum value: {name}");
    }
    let stmt_start = head.rfind([';', '{', '}']).map_or(0, |i| i + 1);
    let stmt = &head[stmt_start..];
    let first_word = stmt.split_whitespace().next().unwrap_or("");
    if first_word == "covergroup" {
        return format!("Duplicate declaration of CLASS '{name}': '{name}'");
    }
    // `label : statement` (a labelled assertion) is a plain block (t_assert_dup_bad).
    let after = m[off.min(m.len())..][name.len().min(m.len() - off.min(m.len()))..].trim_start();
    if after.starts_with(':') && !after.starts_with("::") {
        return format!("Duplicate declaration of block: '{name}'");
    }
    if stmt.trim_end().ends_with(':') {
        let kind = if label_in_procedural_scope(head) {
            "block"
        } else {
            "generate block"
        };
        return format!("Duplicate declaration of {kind}: '{name}'");
    }
    let is_ftask = stmt
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|w| w == "task" || w == "function");
    let kind = if is_ftask { "task" } else { "signal" };
    format!("Duplicate declaration of {kind}: '{name}'")
}

/// The offset lies inside `enum [type] { ... }`.
fn inside_enum_braces(head: &str) -> bool {
    let b = head.as_bytes();
    let mut depth = 0i32;
    let mut i = b.len();
    while i > 0 {
        i -= 1;
        match b[i] {
            b'}' => depth += 1,
            b'{' if depth == 0 => {
                let before = head[..i].trim_end();
                let s = before.rfind([';', '}']).map_or(0, |k| k + 1);
                return crate::compile::word_positions(&before[s..], "enum")
                    .next()
                    .is_some();
            }
            b'{' => depth -= 1,
            _ => {}
        }
    }
    false
}

/// A `begin : label` (or labelled statement) sits inside a procedural block rather than a
/// generate construct: some unclosed `begin` has an `always`/`initial`/`final`/`task`/`function`
/// in its head, or the label itself belongs to a statement headed by one.
fn label_in_procedural_scope(head: &str) -> bool {
    const PROC: &[&str] = &[
        "always",
        "always_comb",
        "always_ff",
        "always_latch",
        "initial",
        "final",
        "task",
        "function",
    ];
    let words = tokens(head);
    // Unclosed `begin`s, innermost last; each remembers the index of its first head token.
    let mut stack: Vec<usize> = Vec::new();
    let mut last_boundary = 0usize;
    for (i, w) in words.iter().enumerate() {
        match *w {
            "begin" | "fork" | "case" | "casez" | "casex" | "generate" => stack.push(last_boundary),
            "end" | "join" | "join_any" | "join_none" | "endcase" | "endgenerate" => {
                stack.pop();
                last_boundary = i + 1;
            }
            ";" | "endfunction" | "endtask" | "endmodule" => last_boundary = i + 1,
            _ => {}
        }
    }
    let proc_in = |from: usize, to: usize| words[from..to].iter().any(|w| PROC.contains(w));
    // The statement that owns the label (since the last boundary) and every enclosing head.
    if proc_in(last_boundary, words.len()) {
        return true;
    }
    stack.iter().any(|&s| {
        let end = words[s..]
            .iter()
            .position(|w| matches!(*w, "begin" | "fork" | "case" | "casez" | "casex"))
            .map_or(words.len(), |p| s + p);
        proc_in(s, end)
    })
}

/// Identifiers/keywords and the `;` token, in order.
fn tokens(s: &str) -> Vec<&str> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if is_ident_byte(b[i]) {
            let st = i;
            while i < b.len() && is_ident_byte(b[i]) {
                i += 1;
            }
            out.push(&s[st..i]);
        } else {
            if b[i] == b';' {
                out.push(";");
            }
            i += 1;
        }
    }
    out
}

/// The declared type of the scalar being indexed at `off` (`logic` when it cannot be found).
fn scalar_type_name(m: &str, off: usize) -> String {
    let rest = &m[off.min(m.len())..];
    let Some((name, _)) = crate::src_text::take_ident(rest) else {
        return "logic".into();
    };
    for p in crate::compile::word_positions(m, name) {
        if p >= off {
            break;
        }
        let before = m[..p].trim_end();
        let w_start = before
            .bytes()
            .rposition(|c| !is_ident_byte(c))
            .map_or(0, |i| i + 1);
        let w = &before[w_start..];
        if matches!(w, "logic" | "bit" | "reg" | "wire" | "integer" | "byte") {
            return w.to_string();
        }
    }
    "logic".into()
}

/// Parse the literal `[size]'[s]base digits` that starts at or near `off`.
struct Literal<'a> {
    text: &'a str,
    width: u32,
    base: char,
    digits: &'a str,
}

fn literal_at(m: &str, off: usize) -> Option<Literal<'_>> {
    let b = m.as_bytes();
    // slang points somewhere inside the literal; back up to the start of its token.
    let mut s = off.min(b.len());
    while s > 0 && (b[s - 1].is_ascii_alphanumeric() || b[s - 1] == b'_' || b[s - 1] == b'\'') {
        s -= 1;
    }
    let mut p = s;
    while p < b.len() && (b[p].is_ascii_digit() || b[p] == b'_') {
        p += 1;
    }
    if b.get(p) != Some(&b'\'') {
        return None;
    }
    let width: u32 = m[s..p].replace('_', "").parse().ok()?;
    p += 1;
    if matches!(b.get(p), Some(b's' | b'S')) {
        p += 1;
    }
    let base = (*b.get(p)? as char).to_ascii_lowercase();
    if !matches!(base, 'b' | 'o' | 'd' | 'h') {
        return None;
    }
    p += 1;
    while b.get(p) == Some(&b' ') {
        p += 1;
    }
    let ds = p;
    while p < b.len() && (b[p].is_ascii_alphanumeric() || b[p] == b'_' || b[p] == b'?') {
        p += 1;
    }
    Some(Literal {
        text: &m[s..p],
        width,
        base,
        digits: &m[ds..p],
    })
}

/// WIDTHDIGITS / WIDTHTRUNC for a too-wide literal (`V3Number.cpp:254-262,296-300,2582-2594`).
fn literal_overflow(m: &str, off: usize) -> Option<Routed> {
    let lit = literal_at(m, off)?;
    // `None` means Verilator emits nothing for this literal.
    let digits: String = lit.digits.chars().filter(|&c| c != '_').collect();
    let too_many = || Routed {
        severity: Severity::Warning,
        code: Some(Code::WIDTHDIGITS),
        message: format!(
            "Too many digits for {} bit number: '{}'",
            lit.width, lit.text
        ),
    };
    let trunc = |value: u128| Routed {
        severity: Severity::Warning,
        code: Some(Code::WIDTHTRUNC),
        message: format!("Value too large for {} bit number: {value}", lit.width),
    };
    let width = lit.width;
    if lit.base == 'd' {
        // Each step multiplies by ten; an overflow of the product past the width is "too many
        // digits", an overflow only of the final sum is a plain truncation.
        let mut acc: u128 = 0;
        for c in digits.chars() {
            let d = c.to_digit(10)?;
            let Some(prod) = acc.checked_mul(10) else {
                return Some(too_many());
            };
            if width < 128 && prod >> width != 0 {
                return Some(too_many());
            }
            acc = prod.checked_add(u128::from(d))?;
        }
        // `4'sd8` fits the four bits as a pattern: no warning (t_math_signed).
        return (width < 128 && acc >> width != 0).then(|| trunc(acc));
    }
    let bits_per_digit = match lit.base {
        'b' => 1,
        'o' => 3,
        _ => 4,
    };
    let n = digits.len();
    // A non-zero digit that starts at or above the width is "too many digits".
    for (k, c) in digits.chars().rev().enumerate() {
        if c != '0' && (k as u32) * bits_per_digit >= width {
            return Some(too_many());
        }
    }
    // A digit that merely straddles the width is silently clipped: setBit ignores the bits past
    // the width and opCleanThis then finds nothing to warn about (21'h91040C, t_math_countbits).
    let _ = (n, trunc);
    None
}

/// Bit width of a slang type name such as `logic[5:0]`, `int` or `bit signed[3:0]`.
fn type_name_width(t: &str) -> Option<u64> {
    let (base, dims) = t.split_once('[').map_or((t, ""), |(b, d)| (b, d));
    let base = base
        .trim()
        .trim_end_matches("unsigned")
        .trim_end_matches("signed")
        .trim();
    let mut w: u64 = match base {
        "logic" | "bit" | "reg" => 1,
        "byte" => 8,
        "shortint" => 16,
        "int" | "integer" => 32,
        "longint" | "time" => 64,
        _ => return None,
    };
    let mut rest = dims;
    while !rest.is_empty() {
        let (inner, tail) = rest.split_once(']')?;
        let (a, b) = inner.split_once(':')?;
        let (a, b): (i64, i64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
        w = w.checked_mul(a.abs_diff(b) + 1)?;
        rest = tail.trim_start_matches('[');
    }
    Some(w)
}

/// A constant whose value changes in an implicit conversion between different widths.
/// Verilator's WIDTH check (`V3Width.cpp` `widthCheckSized`) reports the width change; slang
/// only reports it (as `ConstantConversion`) when the value is altered. Equal widths (a pure
/// signedness change) are never a WIDTH warning in Verilator.
fn constant_conversion(d: &Diagnostic) -> Option<Routed> {
    let rest = d.message.strip_prefix("implicit conversion from '")?;
    let (from, rest) = rest.split_once("' to '")?;
    let (to, _) = rest.split_once('\'')?;
    let (fw, tw) = (type_name_width(from)?, type_name_width(to)?);
    // A macro-expanded location (column 0) may sit under a `lint_off WIDTH` written inside the
    // macro body, which the pragma scan cannot see.
    if d.column == 0 {
        return None;
    }
    // Verilator checks these widths per assignment, not in assignment patterns, parameter
    // overrides or bin ranges, and an all-ones `-1`/`~0` is not a width error either.
    if let Some(src) = d.source.as_deref() {
        let off = d.byte_offset.min(src.len());
        let ls = src[..off].rfind('\n').map_or(0, |i| i + 1);
        let le = src[off..].find('\n').map_or(src.len(), |i| off + i);
        let line = &src[ls..le];
        if line.contains("'{") || line.contains("#(") || line.contains("bins") {
            return None;
        }
    }
    let changed_from = rest
        .split_once("changes value from ")
        .and_then(|(_, r)| r.split_whitespace().next());
    if changed_from.is_some_and(|v| v.starts_with('-')) {
        return None;
    }
    // Verilator does not warn on an unsized 32-bit literal whose value fits the target
    // (V3Width.cpp widthCheckSized: "!underp->isSized() && value fits").
    if fw == 32
        && tw < 32
        && let Some(v) = rest
            .split_once("changes value from ")
            .and_then(|(_, r)| r.split_whitespace().next())
            .and_then(|v| v.parse::<u64>().ok())
        && v >> tw == 0
    {
        return None;
    }
    let (code, what) = match fw.cmp(&tw) {
        std::cmp::Ordering::Greater => (Code::WIDTHTRUNC, "generates"),
        std::cmp::Ordering::Less => (Code::WIDTHEXPAND, "generates"),
        std::cmp::Ordering::Equal => return None,
    };
    Some(Routed {
        severity: Severity::Warning,
        code: Some(code),
        message: format!(
            "Operator ASSIGN expects {tw} bits on the Assign RHS, but Assign RHS's CONST {what} {fw} bits."
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_kinds() {
        let m = "module t;\n  int vardup;\n  int vardup;\nendmodule\n";
        let off = m.rfind("vardup").unwrap();
        assert_eq!(
            duplicate_message(m, off, "vardup"),
            "Duplicate declaration of signal: 'vardup'"
        );
        let m = "module t;\n  typedef enum {A = 1,\n    A = 3} e;\nendmodule\n";
        let off = m.rfind("A = 3").unwrap();
        assert_eq!(
            duplicate_message(m, off, "A"),
            "Duplicate declaration of enum value: A"
        );
        let m = "module t;\n  task a; endtask\n  function void f;\n  endfunction\n  function void f;\n  endfunction\nendmodule\n";
        let off = m.rfind("f;").unwrap();
        assert_eq!(
            duplicate_message(m, off, "f"),
            "Duplicate declaration of task: 'f'"
        );
    }

    #[test]
    fn block_vs_generate_block() {
        let proc_ =
            "module t;\n always_comb begin\n  for (;;) begin : C\n  end\n  for (;;) begin : C";
        assert_eq!(
            duplicate_message(proc_, proc_.rfind("C").unwrap(), "C"),
            "Duplicate declaration of block: 'C'"
        );
        let generate = "module t;\n  begin : b\n  end\n  begin : b";
        assert_eq!(
            duplicate_message(generate, generate.rfind("b").unwrap(), "b"),
            "Duplicate declaration of generate block: 'b'"
        );
        let cover = "module t;\n  l :\n  cover property (x);\n  l :\n  cover property (x);";
        assert_eq!(
            duplicate_message(cover, cover.rfind("l :").unwrap(), "l"),
            "Duplicate declaration of block: 'l'"
        );
    }

    #[test]
    fn literal_overflow_codes() {
        assert!(literal_overflow("x = 4'sd8;", 4).is_none());
        assert!(literal_overflow("x = 21'h91040C;", 4).is_none());
        let r = literal_overflow("x = 8'd256;", 4).unwrap();
        assert_eq!(r.code, Some(Code::WIDTHTRUNC));
        assert_eq!(r.message, "Value too large for 8 bit number: 256");
        let r = literal_overflow("x = 8'habc;", 4).unwrap();
        assert_eq!(r.code, Some(Code::WIDTHDIGITS));
        assert_eq!(r.message, "Too many digits for 8 bit number: '8'habc'");
        let r = literal_overflow("x = 94'd123456789012345678901234567890;", 4).unwrap();
        assert_eq!(r.code, Some(Code::WIDTHDIGITS));
        let r = literal_overflow("x = 3'b1111;", 4).unwrap();
        assert_eq!(r.code, Some(Code::WIDTHDIGITS));
    }
}
