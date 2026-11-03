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
    // `str1 + str2` / `str += x`: slang's pedantic NonstandardStringConcat, a plain error to
    // Verilator (V3Width.cpp "Operator ADD is not legal on string data types").
    if d.code == diag::NonstandardStringConcat {
        return Some(Some(Routed {
            severity: Severity::Error,
            code: None,
            message: "Operator ADD is not legal on string data types (IEEE 1800-2023 6.16)".into(),
        }));
    }
    let src = d.source.as_deref()?;
    if d.code == diag::EnumValueSizeMismatch {
        return Some(enum_item_width(d, src));
    }
    let coded = |severity, code, message: &str| {
        Some(Some(Routed {
            severity,
            code: Some(code),
            message: message.to_string(),
        }))
    };
    if is_conversion_error(d) {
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
    if d.code == diag::InputPortAssign
        && let Some(name) = crate::compile::quoted_name(&d.message)
        && through_virtual_interface(&mask_comments(src), d.byte_offset, name)
    {
        return Some(None);
    }
    if d.code == diag::AssignmentToConstVar {
        // V3Width.cpp: a write to an `input` argument is ASSIGNIN, to a `const` variable
        // CONSTWRITTEN; any other read-only target (embedded covergroup handles) is a plain error.
        let name = crate::compile::quoted_name(&d.message)?;
        let m = mask_comments(src);
        if declared_with(&m, "const", name) {
            return None;
        }
        if through_virtual_interface(&mask_comments(src), d.byte_offset, name) {
            return Some(None);
        }
        if declared_with(&m, "input", name) {
            return coded(
                Severity::Error,
                Code::ASSIGNIN,
                &format!("Assigning to input/const variable: '{name}'"),
            );
        }
        return Some(Some(Routed {
            severity: Severity::Error,
            code: None,
            message: d.message.clone(),
        }));
    }
    if d.code == diag::TimingInFuncNotAllowed {
        let m = mask_comments(src);
        let off = d.byte_offset.min(m.len());
        let before = &m[..off];
        const SCOPES: [&str; 7] = [
            "function",
            "task",
            "always_comb",
            "always_latch",
            "endfunction",
            "endtask",
            "always_ff",
        ];
        let (pos, kw) = SCOPES
            .iter()
            .filter_map(|k| {
                crate::compile::word_positions(before, k)
                    .last()
                    .map(|p| (p, *k))
            })
            .max_by_key(|&(p, _)| p)?;
        return match kw {
            // V3Width.cpp:2568,7051,8461: controls inside a value-returning function.
            "function" => {
                let mut rest = &before[pos + 8..];
                while let Some((w, r)) = crate::src_text::take_ident(rest) {
                    if w == "automatic" || w == "static" {
                        rest = r;
                    } else {
                        break;
                    }
                }
                let void = crate::src_text::take_ident(rest).is_some_and(|(w, _)| w == "void");
                if !void {
                    Some(Some(Routed {
                        severity: Severity::Error,
                        code: None,
                        message: "Timing controls are not legal in functions. Suggest use a task \
                                  (IEEE 1800-2023 13.4.4)"
                            .into(),
                    }))
                } else if m[off..].trim_start().starts_with("fork") {
                    Some(None)
                } else {
                    // V3WidthCommit.cpp:78-87: a void function is a task with `verilogFunction`.
                    coded(
                        Severity::Error,
                        Code::FUNCTIMECTL,
                        "Functions cannot contain time-controlling statements (IEEE 1800-2023 13.4)",
                    )
                }
            }
            "always_comb" | "always_latch" => Some(Some(Routed {
                severity: Severity::Error,
                code: None,
                message: "Event control statements not legal under always_comb".into(),
            })),
            // V3Width.cpp:903: delays in a final block.
            _ => Some(Some(Routed {
                severity: Severity::Error,
                code: None,
                message: "Delays are not legal in final blocks (IEEE 1800-2023 9.2.3)".into(),
            })),
        };
    }
    if d.code == diag::UnknownModule {
        // V3LinkDot.cpp:645,4772: a missing module whose cell is used as an interface (a dotted
        // reference or a connection `.p(cell)`) is reported at link-dot as a plain error; only a
        // cell never referenced reaches V3Width's MODMISSING (V3Width.cpp:7756).
        let name = crate::compile::quoted_name(&d.message)?;
        let m = mask_comments(src);
        if cell_used_as_interface(&m, name) {
            return Some(Some(Routed {
                severity: Severity::Error,
                code: None,
                message: format!("Cannot find file containing interface: '{name}'"),
            }));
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
        let head = stmt[..stmt
            .rfind('[')
            .filter(|&i| i > stmt.rfind('}').unwrap_or(0))
            .unwrap_or(stmt.len())]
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

/// An instance of module `name` is referenced as `inst.` or as a bare connection `(inst)`.
fn cell_used_as_interface(m: &str, name: &str) -> bool {
    for p in crate::compile::word_positions(m, name) {
        let Some((inst, after)) = crate::src_text::take_ident(&m[p + name.len()..]) else {
            continue;
        };
        let decl_end = m.len() - after.len();
        if !matches!(
            after.trim_start().bytes().next(),
            Some(b'(' | b'[' | b';' | b'#')
        ) {
            continue;
        }
        for q in crate::compile::word_positions(m, inst) {
            if q + inst.len() == decl_end {
                continue;
            }
            let next = m[q + inst.len()..].trim_start().bytes().next();
            let prev = m[..q].trim_end().bytes().next_back();
            let arg = matches!(prev, Some(b'(' | b',')) && matches!(next, Some(b')' | b','));
            if next == Some(b'.') && prev != Some(b'.') || arg {
                return true;
            }
        }
    }
    false
}

/// `before` ends with `.name(` (an instance named-port connection), whitespace allowed.
/// A slang type-conversion error that Verilator reports as ENUMVALUE when the target is an enum.
pub fn is_conversion_error(d: &Diagnostic) -> bool {
    d.code == diag::NoImplicitConversion
        || d.code == diag::BadAssignment
        || d.code == diag::RefTypeMismatch
}

/// `d` is located at the expression of a named port connection `.p(expr)` of an instance whose
/// name is in `instances` (not a named argument of a call `t(.a(expr))`).
pub fn at_named_port(d: &Diagnostic, instances: &std::collections::HashSet<String>) -> bool {
    let Some(src) = d.source.as_deref() else {
        return false;
    };
    let m = mask_comments(src);
    let off = d.byte_offset.min(m.len());
    let Some(before) = m.get(..off) else {
        return false;
    };
    named_port_dot(before)
        .and_then(|dot| instance_of_list(&before[..dot]))
        .is_some_and(|name| instances.contains(name))
}

/// For text ending just before the `.` of a named connection: the instance name of the list,
/// when the text has the shape `type [#(..)] name [dims] ( ...,` of an instantiation.
fn instance_of_list(before_dot: &str) -> Option<&str> {
    let b = before_dot.as_bytes();
    let mut depth = 0i32;
    let mut open = None;
    for i in (0..b.len()).rev() {
        match b[i] {
            b')' | b'}' | b']' => depth += 1,
            b'(' | b'{' | b'[' if depth > 0 => depth -= 1,
            b'(' => {
                open = Some(i);
                break;
            }
            b';' => return None,
            _ => {}
        }
    }
    let mut t = before_dot[..open?].trim_end();
    while let Some(r) = t.strip_suffix(']') {
        t = r[..r.rfind('[')?].trim_end();
    }
    let n = t.bytes().rev().take_while(|&c| is_ident_byte(c)).count();
    let name = &t[t.len() - n..];
    let t = t[..t.len() - n].trim_end();
    if name.is_empty() {
        return None;
    }
    if let Some(r) = t.strip_suffix(')') {
        // `type #( .. ) name`: the `(` matching this `)` follows `#`.
        let rb = r.as_bytes();
        let mut depth = 0i32;
        for i in (0..rb.len()).rev() {
            match rb[i] {
                b')' => depth += 1,
                b'(' if depth > 0 => depth -= 1,
                b'(' => return r[..i].trim_end().ends_with('#').then_some(name),
                _ => {}
            }
        }
        return None;
    }
    let k = t.bytes().rev().take_while(|&c| is_ident_byte(c)).count();
    let ty = &t[t.len() - k..];
    const NOT_TYPES: [&str; 12] = [
        "begin", "else", "do", "fork", "initial", "final", "always", "return", "assign", "end",
        "join", "default",
    ];
    (k > 0 && !NOT_TYPES.contains(&ty)).then_some(name)
}

fn preceded_by_named_port(before: &str) -> bool {
    named_port_dot(before).is_some()
}

/// Byte offset of the `.` of the named port connection `.p(` whose expression `before` ends
/// inside, if any.
fn named_port_dot(before: &str) -> Option<usize> {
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
    let t = t.strip_suffix('(')?.trim_end();
    let n = t.bytes().rev().take_while(|&c| is_ident_byte(c)).count();
    let d = t[..t.len() - n].trim_end();
    (n > 0 && d.ends_with('.')).then(|| d.len() - 1)
}

/// A declaration starting at keyword `kw` (up to `,` `;` `)`) mentions `name` before any `=`.
fn declared_with(m: &str, kw: &str, name: &str) -> bool {
    crate::compile::word_positions(m, kw).any(|p| {
        let seg = &m[p..];
        let end = seg.find([',', ';', ')']).unwrap_or(seg.len());
        let decl = seg[..end].split('=').next().unwrap_or("");
        crate::compile::word_positions(decl, name).next().is_some()
    })
}

/// A modport port reached through a `virtual interface` handle is not direction-checked by
/// Verilator (t_interface_virtual: `pb.addr = ..` with `modport phy(input addr)`). The
/// diagnostic starts at the assigned expression: `base . name <op> ..`.
fn through_virtual_interface(m: &str, off: usize, name: &str) -> bool {
    let Some((base, rest)) = m
        .get(off.min(m.len())..)
        .and_then(crate::src_text::take_ident)
    else {
        return false;
    };
    rest.trim_start()
        .strip_prefix('.')
        .is_some_and(|r| r.trim_start().starts_with(name))
        && declared_virtual(m, base)
}

/// `name` is declared in a `virtual interface` declaration (one statement, commas included).
fn declared_virtual(m: &str, name: &str) -> bool {
    crate::compile::word_positions(m, "virtual").any(|p| {
        let seg = &m[p..];
        let end = seg.find([';', ')']).unwrap_or(seg.len());
        let decl = seg[..end].split('=').next().unwrap_or("");
        crate::compile::word_positions(decl, name).next().is_some()
    })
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

#[cfg(test)]
mod virtual_tests {
    use super::*;

    #[test]
    fn modport_port_through_virtual_interface_handle() {
        let m = "virtual PBus.phy pa, pb;\n initial begin\n  pb.addr = 8'hb0;\n end";
        let off = m.find("pb.addr").unwrap();
        assert!(through_virtual_interface(m, off, "addr"));
        assert!(!through_virtual_interface(m, off, "other"));
        let plain = "PBus pb;\n initial begin\n  pb.addr = 8'hb0;\n end";
        assert!(!through_virtual_interface(
            plain,
            plain.find("= 8").unwrap(),
            "addr"
        ));
    }
}

/// A sized literal enum value of the wrong width (6.19): Verilator's WIDTHTRUNC / WIDTHEXPAND on
/// the item (V3Width.cpp `Operator ENUMITEM`), `None` (dropped, as before) for any other
/// expression, whose text Verilator prints as a node dump.
fn enum_item_width(d: &Diagnostic, src: &str) -> Option<Routed> {
    let nums: Vec<u32> = d
        .message
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|w| w.parse().ok())
        .collect();
    let (got, want) = (*nums.first()?, *nums.get(1)?);
    let text = src.get(d.byte_offset..d.byte_offset + d.byte_len)?.trim();
    // `W'h2`, `4'b0011`, `'sd5`: the digits and base after the quote.
    let (size, rest) = text.split_once('\'')?;
    let size: u32 = size.trim().parse().ok()?;
    if size != got {
        return None;
    }
    let rest = rest.trim_start_matches(['s', 'S']);
    let (base, digits) = rest.split_at(1);
    let radix = match base.to_ascii_lowercase().as_str() {
        "b" => 2,
        "o" => 8,
        "d" => 10,
        "h" => 16,
        _ => return None,
    };
    let value = u128::from_str_radix(&digits.replace('_', ""), radix).ok()?;
    // The item name: the identifier before the `=` that precedes the value.
    let before = src.get(..d.byte_offset)?.trim_end();
    let before = before.strip_suffix('=')?.trim_end();
    let end = before.len();
    let start = before
        .bytes()
        .rposition(|b| !is_ident_byte(b))
        .map_or(0, |i| i + 1);
    let name = &before[start..end];
    if name.is_empty() {
        return None;
    }
    let (code,) = (if got > want {
        Code::WIDTHTRUNC
    } else {
        Code::WIDTHEXPAND
    },);
    Some(Routed {
        severity: Severity::Warning,
        code: Some(code),
        message: format!(
            "Operator ENUMITEM '{name}' expects {want} bits on the Enum value, but Enum value's CONST '{got}'h{value:x}' generates {got} bits."
        ),
    })
}
