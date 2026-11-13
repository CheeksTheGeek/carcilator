// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Slang errors that are context-dependent: Verilator accepts the construct in some places and
//! rejects it in others, so a whole-code entry in `ACCEPTED_ERRORS` would loosen a real check.
//!
//! [`accepted`] looks at the source around the diagnostic and returns the reason the reference
//! accepts it, or `None` to keep the error. Every rule names the Verilator source or the
//! `test_regress` test (a `lint_accept` test whose reference run exits 0) that proves it.
//! The regress `--frontend-only` pass-to-fail diff is the guard against over-matching.

use crate::src_text::mask_comments;
use sv_lang::Diagnostic;

/// Is `d` an error that only Verilator accepts, where the LRM rejects the code? Such rules are
/// kept only under `--verilator-compat` (`docs/divergences.md`).
pub fn verilator_only(d: &Diagnostic) -> bool {
    matches!(
        d.code.name(),
        "BadBinaryExpression" | "BadAssignment" | "NoImplicitConversion" | "BadSystemSubroutineArg"
    ) && (d.message.contains("'chandle'") || d.message.contains("(aka 'chandle')"))
}

/// A `MixedVarAssigns`/`MultipleContAssigns` error at an actual of a checker instantiation: a
/// checker's output formal is assigned by its assertion action blocks (LRM 17.3: "the output is
/// assigned in the Reactive region"), and slang models the connection as a continuous driver
/// of the actual. The statement holding the diagnostic is `<checker> [#(..)] <inst>(...)` with
/// `<checker>` declared in the same buffer.
pub fn checker_output_connection(d: &Diagnostic) -> bool {
    let Some(src) = d.source.as_deref() else {
        return false;
    };
    let m = mask_comments(src);
    let off = d.byte_offset.min(m.len());
    let stmt_start = m[..off].rfind([';', '\n']).map_or(0, |i| i + 1);
    let first: String = m[stmt_start..]
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '$')
        .collect();
    if first.is_empty() {
        return false;
    }
    let mut rest = m.as_str();
    while let Some(i) = rest.find("checker") {
        let after = &rest[i + "checker".len()..];
        let before_ok = rest[..i]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        let name: String = after
            .trim_start()
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        if before_ok && after.starts_with(char::is_whitespace) && name == first {
            return true;
        }
        rest = after;
    }
    false
}

/// Why Verilator accepts the construct slang rejected with `d`, if it does.
pub fn accepted(d: &Diagnostic) -> Option<&'static str> {
    // A diagnostic inside a macro expansion carries no buffer text; the rules that read the
    // surrounding source then see none, and only the message-based ones can match.
    let src = d.source.as_deref().unwrap_or("");
    let m = mask_comments(src);
    let off = d.byte_offset.min(m.len());
    if let Some(why) = in_ignored_region(&m, off, d) {
        return Some(why);
    }
    let name = d.code.name();
    let stmt_start = m[..off].rfind([';', '\n']).map_or(0, |i| i + 1);
    let before = &m[stmt_start..off];
    match name {
        // A port declared with a direction and no net keyword takes any struct, union or array
        // as its data type, whatever its member types (t_tri_struct, t_tri_struct_packed:
        // `inout struct {bit x;}`); `wire T x` is still the error of t_net_dtype_bad.
        "InvalidNetType" if is_bare_port_decl(&m, off) => {
            Some("Verilator accepts struct, union and array types on a port without a net keyword")
        }
        // V3LinkParse/V3Width never constant-fold the index of a continuous-assignment target
        // (t_cover_line:345 `assign tab[clk ? 1 : 0] = 1`, t_tri_select `assign W[A1] = ...`).
        "ConstEvalNonConstVariable"
            if starts_with_word(before, "assign")
                && !before.contains('=')
                && !select_followed_by_dot(&m, off) =>
        {
            Some("Verilator accepts a variable index in a continuous-assignment target")
        }
        // verilog.y `portDecl` takes `= expr` on any port direction (t_lint_input_eq_good,
        // t_math_pow6); the default may name other ports.
        "ConstEvalNonConstVariable" | "DisallowedPortDefault"
            if is_port_default_line(&before[before.rfind([',', '(']).map_or(0, |i| i + 1)..]) =>
        {
            Some("Verilator accepts a port declaration initializer")
        }
        // `enum [2:0] {..}`: an enum with a range and no base type (t_enum, t_cast).
        "ExpectedEnumBase" | "ImplicitNotAllowed" | "EnumValueOutOfRange"
            if enum_has_range_base(&m, off) =>
        {
            Some("Verilator accepts `enum [msb:lsb]` without a base type")
        }
        // V3Task.cpp:1501-1510: a DPI return of a 2-state vector is only rejected above 32 bits.
        "InvalidDPIReturnType" if dpi_bit_vector_fits(&d.message) => {
            Some("Verilator accepts a 2-state DPI return of at most 32 bits (V3Task.cpp:1503)")
        }
        // chandle is an opaque 64-bit integer for Verilator (t_dpi_arg_*_type).
        "BadBinaryExpression"
        | "BadAssignment"
        | "NoImplicitConversion"
        | "BadSystemSubroutineArg"
            if d.message.contains("'chandle'") || d.message.contains("(aka 'chandle')") =>
        {
            Some("Verilator treats chandle as an integer")
        }
        // A null statement after `final` / `foreach (..)` (t_final, t_foreach).
        // `default_nettype and friends may appear in a module; `resetall may not
        // (t_pp_resetall_bad).
        "DirectiveInsideDesignElement" if !m[off..].trim_start().starts_with("`resetall") => {
            Some("Verilator accepts a compiler directive inside a module")
        }
        "ExpectedStatement" if m[off..].trim_start().starts_with(';') => {
            Some("Verilator accepts an empty statement body")
        }
        _ => None,
    }
}

/// `assign foos[bar].a = ..`: Verilator rejects a non-constant index into an interface array
/// (t_interface_array_bad, "Expecting expression to be constant"), so only a plain target is
/// accepted. True when the innermost `[..]` around `off` is followed by `.`.
fn select_followed_by_dot(m: &str, off: usize) -> bool {
    let b = m.as_bytes();
    let mut depth = 0i32;
    let mut i = off;
    while i > 0 {
        i -= 1;
        match b[i] {
            b']' => depth += 1,
            b'[' if depth == 0 => {
                return crate::src_text::matching_close(m, i)
                    .is_some_and(|e| m[e..].trim_start().starts_with('.'));
            }
            b'[' => depth -= 1,
            b'\n' | b';' => return false,
            _ => {}
        }
    }
    false
}

/// Is the declaration holding byte `off` of `m` a port declaration (`inout T x`) with no net
/// keyword before the data type?
fn is_bare_port_decl(m: &str, off: usize) -> bool {
    let head = &m[..off.min(m.len())];
    let start = head.rfind([';', '(', ',']).map_or(0, |i| i + 1);
    let decl = &head[start..];
    let mut words = decl
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty());
    let dir = words.next();
    matches!(dir, Some("inout" | "input" | "output"))
        && !words.any(|w| {
            matches!(
                w,
                "wire"
                    | "tri"
                    | "wand"
                    | "wor"
                    | "triand"
                    | "trior"
                    | "tri0"
                    | "tri1"
                    | "trireg"
                    | "supply0"
                    | "supply1"
                    | "uwire"
            )
        })
}

fn starts_with_word(s: &str, w: &str) -> bool {
    let t = s.trim_start();
    t.starts_with(w) && !t[w.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
}

fn is_port_default_line(line: &str) -> bool {
    let t = line.trim_start();
    ["input", "output", "inout"]
        .iter()
        .any(|w| starts_with_word(t, w))
        && t.contains('=')
}

fn enum_has_range_base(m: &str, off: usize) -> bool {
    let line_start = m[..off].rfind('\n').map_or(0, |i| i + 1);
    let line = &m[line_start..];
    line.find("enum")
        .is_some_and(|i| line[i + 4..].trim_start().starts_with('['))
}

/// `'bit[h:l]'` of at most 32 bits.
fn dpi_bit_vector_fits(msg: &str) -> bool {
    let Some(rest) = msg.strip_prefix("'bit[") else {
        return false;
    };
    let Some((range, _)) = rest.split_once("]'") else {
        return false;
    };
    let Some((h, l)) = range.split_once(':') else {
        return false;
    };
    match (h.trim().parse::<i64>(), l.trim().parse::<i64>()) {
        (Ok(h), Ok(l)) => (h - l).abs() < 32,
        _ => false,
    }
}

/// `off` lies in text Verilator never parses as Verilog (`systemc_*` blocks, inline
/// `verilator_config`).
pub(crate) fn in_non_verilog_region(m: &str, off: usize) -> bool {
    region_contains(
        m,
        off,
        &["`systemc_", "`verilator_config"],
        &["`verilog"],
        false,
    )
}

/// Source regions Verilator never feeds to its parser (`` `systemc_* `` blocks up to `` `verilog ``,
/// verilog.l `<SYSCHDR>`/`<SYSCINT>` states; an inline `` `verilator_config `` block, read as
/// `.vlt` text) or parses and ignores (covergroups are COVERIGN, VAMS keyword versions are
/// mapped to a language it already accepts). Slang is stricter in all of them.
fn in_ignored_region(m: &str, off: usize, d: &Diagnostic) -> Option<&'static str> {
    if !d.is_error() {
        return None;
    }
    if region_contains(
        m,
        off,
        &["`systemc_", "`verilator_config"],
        &["`verilog"],
        false,
    ) {
        return Some("text between `systemc_*/`verilator_config and `verilog is not Verilog");
    }
    if region_contains(
        m,
        off,
        &["`begin_keywords \"VAMS"],
        &["`end_keywords"],
        true,
    ) {
        return Some("Verilator accepts `begin_keywords \"VAMS-*\"");
    }
    if covergroup_contains(m, off) && covergroup_leniency(d) {
        return Some("Verilator parses covergroups loosely (COVERIGN)");
    }
    None
}

/// `off` lies in `[start-marker, end-marker]` for some marker pair; an unterminated region runs to
/// the end of the file. `include_end_line` keeps the end marker's own line inside the region.
fn region_contains(
    m: &str,
    off: usize,
    starts: &[&str],
    ends: &[&str],
    include_end_line: bool,
) -> bool {
    let mut at = 0;
    while let Some((s, _)) = starts
        .iter()
        .filter_map(|p| m[at..].find(p).map(|i| (at + i, p)))
        .min_by_key(|(i, _)| *i)
    {
        let after = s + 1;
        let end = ends
            .iter()
            .filter_map(|p| m[after..].find(p).map(|i| after + i))
            .min()
            .map_or(m.len(), |e| {
                if include_end_line {
                    m[e..].find('\n').map_or(m.len(), |n| e + n)
                } else {
                    e
                }
            });
        if off >= s && off < end {
            return true;
        }
        if s >= off {
            return false;
        }
        at = end.max(after);
    }
    false
}

/// The slang errors inside a covergroup that the false-reject triage showed Verilator ignoring
/// (t_covergroup_cross, _cross_auto_max, _cross_with, _with, _embedded, _iff, _option,
/// _auto_bins, _default_bins, _max_bins, _ignore_bins). The `_bad` tests keep their errors
/// because their codes are not in this list (t_covergroup_option_bad: a misspelled option).
fn covergroup_leniency(d: &Diagnostic) -> bool {
    const LRM_OPTIONS: &[&str] = &[
        "per_instance",
        "cross_auto_bin_max",
        "cross_num_print_missing",
        "get_inst_coverage",
        "detect_overlap",
        "auto_bin_max",
    ];
    match d.code.name() {
        // `type_option.auto_bin_max` is still an error: only `option.` accepts these names
        // (t_covergroup_option_bad.out line 25, "use 'option.auto_bin_max' instead").
        "UnknownMember" => {
            let before = d
                .source
                .as_deref()
                .map_or("", |s| &s[..d.byte_offset.min(s.len())]);
            !before.trim_end().ends_with("type_option.")
                && LRM_OPTIONS
                    .iter()
                    .any(|o| d.message.starts_with(&format!("no member named '{o}'")))
        }
        "NonStaticClassProperty"
        | "NotAValue"
        | "InvalidThisHandle"
        | "InvalidMemberAccess"
        | "CoverageBinDefaultIgnore"
        | "CoverOptionImmutable"
        | "TypeRefDeclVar" => true,
        "ExpectedToken" => d.message == "expected '='",
        _ => false,
    }
}

pub(crate) fn covergroup_contains(m: &str, off: usize) -> bool {
    for s in crate::compile::word_positions(m, "covergroup") {
        if s > off {
            break;
        }
        if let Some(e) = m[s..].find("endgroup")
            && off < s + e + "endgroup".len()
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpi_widths() {
        assert!(dpi_bit_vector_fits("'bit[0:0]' is not a valid return type"));
        assert!(dpi_bit_vector_fits("'bit[31:0]' is not"));
        assert!(!dpi_bit_vector_fits("'bit[32:0]' is not"));
        assert!(!dpi_bit_vector_fits("'logic[7:0]' is not"));
    }

    #[test]
    fn regions() {
        let m = "a\n`systemc_header\nBAD\n`verilog\nok\n";
        let bad = m.find("BAD").unwrap();
        let ok = m.find("ok").unwrap();
        let starts = ["`systemc_"];
        let ends = ["`verilog"];
        assert!(region_contains(m, bad, &starts, &ends, false));
        assert!(!region_contains(m, ok, &starts, &ends, false));
        assert!(!region_contains(m, 0, &starts, &ends, false));
    }
}
