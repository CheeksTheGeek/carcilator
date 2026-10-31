// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Mapped slang warnings that fire on code Verilator's rule for the same warning accepts.
//!
//! Each filter narrows a routed diagnostic to Verilator's condition, using the buffer text that
//! travels with the diagnostic. A filter returns `true` when the diagnostic must be dropped.

use sv_lang::Diagnostic;
use sv_lang::kinds::diag;

/// True when slang's `d` has no counterpart in Verilator and must not be emitted.
pub fn is_false_positive(d: &Diagnostic) -> bool {
    // A diagnostic inside a macro expansion has no buffer text of its own (t_foreach: a
    // `checkh(..) use); the file it points at still has the lines the filters read.
    let owned;
    let src = match d.source.as_deref() {
        Some(s) => s,
        None if d.line > 0 && !d.file.is_empty() => match std::fs::read_to_string(&d.file) {
            Ok(t) => {
                owned = t;
                owned.as_str()
            }
            Err(_) => return false,
        },
        None => return false,
    };
    if d.code == diag::PortWidthExpand || d.code == diag::PortWidthTruncate {
        // Gate and switch primitive terminals are not width-checked (t_tri_select: a 2-bit net
        // on `pullup p1(PAD)`): V3Width's pin check only covers module instances.
        let head = &src[..d.byte_offset.min(src.len())];
        let stmt = &head[head.rfind([';', '{', '}']).map_or(0, |i| i + 1)..];
        stmt.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .find(|w| !w.is_empty())
            .is_some_and(|w| crate::slang_reword::GATE_PRIMITIVES.contains(&w))
    } else if d.code == diag::EnumValueOutOfRange {
        // V3Width.cpp:3777: ENUMITEMWIDTH needs the value to be a bare constant node
        // (`ONES = 4'hff`); `~0` or `-1` are expressions when the width pass looks, and only
        // get the ordinary truncation (t_enum).
        !src[d.byte_offset.min(src.len())..].starts_with(|c: char| c.is_ascii_digit() || c == '\'')
    } else if d.code == diag::MisleadingIndentation {
        !misindent_matches_verilator(src, d.line)
    } else if d.code == diag::UnusedResult {
        !ignored_return_is_user_function(&d.message, src)
    } else if d.code == diag::DynamicCastConst {
        cast_target_is_enum(&d.message, src)
    } else if d.code == diag::MissingReturn {
        body_references_return_var(d)
    } else if d.code == diag::MultipleContAssigns || d.code == diag::MixedVarAssigns {
        true
    } else if d.code == diag::MultipleAlwaysAssigns {
        !multidriven_matches_verilator(d, src)
    } else if d.code == diag::AssignToNet {
        crate::procasswire::accepted_by_verilator(d)
    } else {
        false
    }
}

/// V3Undriven.cpp:620-640: MULTIDRIVEN needs two whole-variable writes (`!m_inSelLhs`, and the
/// earlier one recorded by `drivenWhole`), never fires on a hierarchical reference
/// (`!VN_IS(nodep, VarXRef)`), and is gated on the lint state at the variable's declaration
/// (`nodep->varp()->fileline()->warnIsOff`). slang also names the select in its message
/// (`'aux[0]'`) and reports through the interface port (`c.v`).
fn multidriven_matches_verilator(d: &Diagnostic, src: &str) -> bool {
    let Some(name) = crate::compile::quoted_name(&d.message) else {
        return true;
    };
    let m = crate::src_text::mask_comments(src);
    let at = d.byte_offset.min(m.len());
    let stmt = m[at..].split(['=', '<', ';']).next().unwrap_or("");
    if stmt.contains('.') {
        return false;
    }
    let bare = name.split(['[', '.']).next().unwrap_or(name);
    // A select of a variable that an `initial` also writes: the select is skipped by
    // V3Undriven and `initial` is not a combinational driver for the DFG overlap check.
    if name.contains('[')
        && m.lines().any(|l| {
            crate::compile::word_positions(l, "initial")
                .next()
                .is_some()
                && crate::compile::word_positions(l, bare).next().is_some()
        })
    {
        return false;
    }
    // The declaration is the first mention of the name inside the enclosing module.
    let mod_start = crate::compile::word_positions(&m[..at], "module")
        .last()
        .unwrap_or(0);
    let Some(decl) = crate::compile::word_positions(&m[mod_start..], bare).next() else {
        return true;
    };
    let line = m[..mod_start + decl].matches('\n').count() + 1;
    !crate::lint_pragmas::LintPragmas::scan(src).suppressed(line, carc_util::Code::MULTIDRIVEN)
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

/// Verilator's NORETURN (`V3Width.cpp:7878-7883`) fires only when no statement of the function
/// references its return variable (`varrefp->varp() == nodep->fvarp()`), so an element or
/// member write such as `f[i] = x` or `f.field = x` satisfies it, while slang wants the whole
/// variable assigned. The diagnostic sits on the function name; calls (`name(`) are not
/// references to the return variable.
fn body_references_return_var(d: &Diagnostic) -> bool {
    let Some(src) = d.source.as_deref() else {
        return false;
    };
    let m = crate::src_text::mask_comments(src);
    let Some((name, rest)) = m.get(d.byte_offset..).and_then(crate::src_text::take_ident) else {
        return false;
    };
    let body_start = m.len() - rest.len();
    let body_end = m[body_start..]
        .find("endfunction")
        .map_or(m.len(), |e| body_start + e);
    crate::compile::word_positions(&m[body_start..body_end], name).any(|p| {
        let after = m[body_start + p + name.len()..body_end].trim_start();
        !after.starts_with('(')
    })
}
