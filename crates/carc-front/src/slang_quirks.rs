// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Mapped slang warnings that fire on code Verilator's rule for the same warning accepts.
//!
//! Each filter narrows a routed diagnostic to Verilator's condition, using the buffer text that
//! travels with the diagnostic. A filter returns `true` when the diagnostic must be dropped.

use sv_lang::Diagnostic;
use sv_lang::kinds::diag;

/// True when slang's `d` has no counterpart in Verilator and must not be emitted.
pub fn is_false_positive(d: &Diagnostic) -> bool {
    let Some(src) = d.source.as_deref() else {
        return false;
    };
    if d.code == diag::MisleadingIndentation {
        !misindent_matches_verilator(src, d.line)
    } else if d.code == diag::UnusedResult {
        !ignored_return_is_user_function(&d.message, src)
    } else if d.code == diag::DynamicCastConst {
        cast_target_is_enum(&d.message, src)
    } else {
        false
    }
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Verilator `V3LinkParse.cpp:140-190` (`checkIndent`) warns only when the child statement is
/// indented deeper than its header, and the next statement is indented at least as deep as the
/// child. slang also fires when the child sits at the header's own indent (`for (...)` newline
/// `stmt;` at the same column), which Verilator accepts (t_altera_lpm.v:3231).
/// `line` is the 1-based line of the next statement, which slang reports.
fn misindent_matches_verilator(src: &str, line: usize) -> bool {
    let lines: Vec<&str> = src.lines().collect();
    let Some(next) = line.checked_sub(1).and_then(|i| lines.get(i)) else {
        return true;
    };
    let mut prev = lines[..line - 1]
        .iter()
        .rev()
        .filter(|l| !l.trim().is_empty());
    let (Some(child), Some(header)) = (prev.next(), prev.next()) else {
        return true;
    };
    indent(header) < indent(child) && indent(next) >= indent(child)
}

/// Verilator warns IGNOREDRETURN only for a call of a user task/function (`V3Task.cpp:1952`),
/// not for built-in methods (`pop_front`, `first`) or system functions (`$fscanf`).
fn ignored_return_is_user_function(msg: &str, src: &str) -> bool {
    let Some(name) = crate::compile::quoted_name(msg) else {
        return true;
    };
    if name.starts_with('$') {
        return false;
    }
    src.lines().any(|l| {
        crate::compile::word_positions(l, "function")
            .next()
            .is_some()
            && crate::compile::word_positions(l, name).next().is_some()
    })
}

/// `$cast(enum_var, int_expr)` is not constant in Verilator (the value is range-checked at run
/// time); only same-type or incompatible-class casts warn (V3Width.cpp:3173/3185,
/// t_castdyn_castconst_bad).
fn cast_target_is_enum(msg: &str, src: &str) -> bool {
    let Some(to) = msg
        .split("' to '")
        .nth(1)
        .and_then(|r| r.split('\'').next())
    else {
        return false;
    };
    crate::compile::word_positions(src, to).any(|p| {
        src[..p].trim_end().ends_with('}') && src[p + to.len()..].trim_start().starts_with(';')
    })
}
