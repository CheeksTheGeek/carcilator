// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! slang diagnostics whose Verilator code depends on the surrounding source text.
//!
//! * `NoImplicitConversion` / `BadAssignment` / `RefTypeMismatch` into an enum type are
//!   ENUMVALUE (V3Width.cpp `Implicit conversion to enum`, IEEE 1800-2023 6.19.3).
//! * `ExpressionNotAssignable` on an output port connection (`.out(33'b0)`) is PORTSHORT
//!   (V3Inst.cpp / V3Width.cpp "Output port is connected to a constant pin, electrical short").
//! * `AssignToNet` on the module's own `input` port is ASSIGNIN (V3Width.cpp
//!   "Assigning to input/const variable"), not PROCASSWIRE.

use crate::diag_router::Routed;
use crate::src_text::{is_ident_byte, mask_comments};
use carc_util::{Code, Severity};
use sv_lang::Diagnostic;
use sv_lang::kinds::diag;

/// The re-routed form of `d`, or `None` when the table decides.
pub fn route(d: &Diagnostic) -> Option<Option<Routed>> {
    let src = d.source.as_deref()?;
    let coded = |severity, code, message: &str| {
        Some(Some(Routed {
            severity,
            code: Some(code),
            message: message.to_string(),
        }))
    };
    if d.code == diag::NoImplicitConversion
        || d.code == diag::BadAssignment
        || d.code == diag::RefTypeMismatch
    {
        let target = target_type_name(&d.message)?;
        let m = mask_comments(src);
        if typedef_is_enum(&m, target) {
            return coded(
                Severity::Error,
                Code::ENUMVALUE,
                &format!(
                    "Implicit conversion to enum '{target}' from '{}' (IEEE 1800-2023 6.19.3)",
                    source_type_name(&d.message).unwrap_or("?")
                ),
            );
        }
        return None;
    }
    if d.code == diag::GenericClassScopeResolution {
        let m = mask_comments(src);
        let off = d.byte_offset.min(m.len());
        let name = crate::src_text::take_ident(m.get(off..)?).map(|(n, _)| n);
        // `Cls::P` inside Cls itself names the class being defined and needs no `#()`.
        let before = &m[..off];
        let mut open: Vec<&str> = Vec::new();
        let mut events: Vec<(usize, bool)> = crate::compile::word_positions(before, "class")
            .filter(|&p| !before[..p].trim_end().ends_with("typedef"))
            .map(|p| (p, true))
            .chain(crate::compile::word_positions(before, "endclass").map(|p| (p, false)))
            .collect();
        events.sort_unstable();
        for (p, is_open) in events {
            if !is_open {
                open.pop();
            } else if let Some((n, _)) = crate::src_text::take_ident(&before[p + 5..]) {
                open.push(n);
            }
        }
        if name.is_some_and(|n| open.contains(&n)) {
            return Some(None);
        }
        return coded(
            Severity::Warning,
            Code::NONSTD,
            "Reference to parameterized class without #() (IEEE 1800-2023 8.25.1)",
        );
    }
    if d.code == diag::ExpressionNotAssignable {
        let m = mask_comments(src);
        let off = d.byte_offset.min(m.len());
        if preceded_by_named_port(&m[..off]) {
            return coded(
                Severity::Error,
                Code::E_PORTSHORT,
                "Output port is connected to a constant pin, electrical short",
            );
        }
        return None;
    }
    if d.code == diag::AssignToNet {
        let m = mask_comments(src);
        let off = d.byte_offset.min(m.len());
        let (name, after) = crate::src_text::take_ident(m.get(off..)?)?;
        if after.trim_start().starts_with('.') {
            return None;
        }
        if own_input_port(&m, off, name) {
            return coded(
                Severity::Error,
                Code::ASSIGNIN,
                &format!("Assigning to input/const variable: '{name}'"),
            );
        }
    }
    None
}

/// The target type of a conversion message, preferring the `aka` (resolved) name.
fn target_type_name(msg: &str) -> Option<&str> {
    let quoted: Vec<&str> = msg.split('\'').skip(1).step_by(2).collect();
    if let Some(i) = msg.find("(aka '") {
        let r = &msg[i + 6..];
        return r.split('\'').next();
    }
    if msg.starts_with("no implicit conversion") {
        return quoted.get(1).copied();
    }
    // "value of type 'X' cannot be assigned to type 'Y'"
    quoted.get(1).copied()
}

fn source_type_name(msg: &str) -> Option<&str> {
    msg.split('\'').nth(1)
}

/// `typedef enum ... { .. } NAME ;` (or `typedef enum NAME`-less forms) in the buffer.
fn typedef_is_enum(m: &str, name: &str) -> bool {
    if name.is_empty() || !name.bytes().all(is_ident_byte) {
        return false;
    }
    for p in crate::compile::word_positions(m, "typedef") {
        let Some(end) = m[p..].find(';') else {
            continue;
        };
        let stmt = &m[p..p + end];
        let Some(rest) = stmt.strip_prefix("typedef") else {
            continue;
        };
        if !rest.trim_start().starts_with("enum") {
            continue;
        }
        // The declared name is the last identifier of the statement (before any dims).
        let head = stmt[..stmt.rfind('[').filter(|&i| i > stmt.rfind('}').unwrap_or(0)).unwrap_or(stmt.len())]
            .trim_end();
        if head.ends_with(name)
            && head[..head.len() - name.len()]
                .bytes()
                .last()
                .is_none_or(|c| !is_ident_byte(c))
        {
            return true;
        }
    }
    false
}

/// `before` ends with `.name(` (an instance named-port connection), whitespace allowed.
fn preceded_by_named_port(before: &str) -> bool {
    // Step out of enclosing `{..}` concatenations to the connection's own `(`.
    let b = before.as_bytes();
    let mut depth = 0i32;
    let mut end = before.len();
    for i in (0..b.len()).rev() {
        match b[i] {
            b')' | b'}' | b']' => depth += 1,
            b'{' | b'[' if depth == 0 => {}
            b'{' | b'[' => depth -= 1,
            b'(' if depth == 0 => {
                end = i + 1;
                break;
            }
            b'(' => depth -= 1,
            b';' => break,
            _ => {}
        }
    }
    let t = before[..end].trim_end();
    let Some(t) = t.strip_suffix('(') else {
        return false;
    };
    let t = t.trim_end();
    let n = t.bytes().rev().take_while(|&c| is_ident_byte(c)).count();
    n > 0 && t[..t.len() - n].trim_end().ends_with('.')
}

/// `name` is declared `input` in the module enclosing `off`.
fn own_input_port(m: &str, off: usize, name: &str) -> bool {
    let start = crate::compile::word_positions(&m[..off], "module")
        .last()
        .unwrap_or(0);
    let region = &m[start..off];
    for p in crate::compile::word_positions(region, "input") {
        let seg = &region[p..];
        let end = seg.find([',', ';', ')']).unwrap_or(seg.len());
        let seg = &seg[..end];
        let decl = seg.split('=').next().unwrap_or(seg);
        if crate::compile::word_positions(decl, name).next().is_some() {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enum_typedef() {
        let m = "typedef enum logic [1:0] {A, B} e_t;\ntypedef int i_t;";
        assert!(typedef_is_enum(m, "e_t"));
        assert!(!typedef_is_enum(m, "i_t"));
    }

    #[test]
    fn named_port() {
        assert!(preceded_by_named_port("sub s (.out("));
        assert!(!preceded_by_named_port("f("));
    }

    #[test]
    fn target_names() {
        assert_eq!(
            target_type_name("no implicit conversion from 'int' to 'T' (aka 'enum_t'); x"),
            Some("enum_t")
        );
        assert_eq!(
            target_type_name("no implicit conversion from 'int' to 'e_t'; x"),
            Some("e_t")
        );
    }
}
