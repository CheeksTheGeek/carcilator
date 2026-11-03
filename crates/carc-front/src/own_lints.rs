// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Carcilator-owned lint checks that slang has no equivalent for, run over the masked text of
//! each user source file.
//!
//! * STMTDLY (`V3Width.cpp:919`): with `--no-timing` every `#delay` is ignored with a warning.
//! * MINTYPMAXDLY (`verilog.y` `delayrange`/`minTypMax`): `#(min:typ:max)` keeps only `typ`.
//! * ASCRANGE (`V3LinkParse.cpp` `visit(AstRange*)`, style, off by default): a declared packed
//!   range `[L:R]` with literal `L < R`.
//!
//! All checks are text scans, so each is deliberately conservative: it fires only on shapes that
//! cannot be anything else. Findings go through [`LintPragmas`] so `lint_off` comments apply.
//! Departures from Verilator: the `... note: In instance` line is not printed (the scan does not
//! elaborate), and ranges or delays written through parameters or macros are not seen.

use crate::lint_pragmas::LintPragmas;
use crate::src_text::{is_ident_byte, mask_comments, matching_close};
use carc_options::options::Options;
use carc_util::{Code, Diag, FileLineId, Severity};

/// One lint finding: byte offset into the source plus code and message.
#[derive(Debug, PartialEq, Eq)]
pub struct Finding {
    pub offset: usize,
    pub code: Code,
    pub message: String,
}

/// Run every own lint on `src`. `no_timing` is `--no-timing`.
pub fn scan(src: &str, no_timing: bool) -> Vec<Finding> {
    let m = mask_comments(src);
    let mut out = Vec::new();
    scan_delays(&m, no_timing, &mut out);
    scan_ascending_ranges(&m, &mut out);
    // `/*verilator timing_off*/` regions are not timing-checked (`fileline()->timingOn()`).
    let off = crate::notiming::timing_off_ranges(src);
    out.retain(|f| {
        f.code != Code::STMTDLY || !off.iter().any(|&(a, b)| f.offset >= a && f.offset < b)
    });
    out.sort_by_key(|f| f.offset);
    out
}

static REPLAY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Mark this process as a re-run of an already-compiled design (`--interp-run`): the build
/// step reported the text lints, and the launcher drops build-only options such as `--timing`
/// that some of them depend on, so they must not be evaluated again.
pub fn set_replay(on: bool) {
    REPLAY.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Emit the findings for the user files of `opts` into `diag`.
pub fn run(opts: &Options, files: &[String], diag: &mut Diag) {
    run_filtered(opts, files, diag, |_| true);
}

/// [`run`] for `-E`, which stops after preprocessing: only the preprocessor's own findings.
pub fn run_preprocessor(opts: &Options, files: &[String], diag: &mut Diag) {
    run_filtered(opts, files, diag, |c| c == Code::PREPROCZERO);
}

fn run_filtered(opts: &Options, files: &[String], diag: &mut Diag, keep: impl Fn(Code) -> bool) {
    if REPLAY.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let no_timing = opts.timing == Some(false);
    for path in files {
        let Ok(src) = std::fs::read_to_string(path) else {
            continue;
        };
        let stem = std::path::Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let mut findings = scan(&src, no_timing);
        findings.extend(crate::lint_text::scan(&src, stem));
        // The reference accepts the disable-by-name case under --lint-only (frontend harness),
        // so it is only reported for a real compile.
        findings.extend(
            crate::notiming::scan(&src, opts.timing)
                .into_iter()
                .filter(|f| {
                    !(opts.lint_only && f.message.starts_with("Support for disable by name"))
                }),
        );
        findings.retain(|f| keep(f.code));
        findings.sort_by_key(|f| f.offset);
        if findings.is_empty() {
            continue;
        }
        let pragmas = LintPragmas::scan(&src);
        let name = crate::compile::display_name(path.strip_prefix("./").unwrap_or(path));
        diag.files.set_source(&name, &src);
        for f in findings {
            let line = src[..f.offset].matches('\n').count() + 1;
            if pragmas.suppressed(line, f.code) {
                continue;
            }
            let col = f.offset - src[..f.offset].rfind('\n').map_or(0, |i| i + 1) + 1;
            let fl: FileLineId =
                diag.files
                    .intern(&name, line as u32, col as u32, line as u32, col as u32 + 1);
            let sev = if f.code == Code::E_NOTIMING {
                Severity::Error
            } else {
                Severity::Warning
            };
            diag.emit(sev, Some(f.code), fl, &f.message);
        }
    }
}

/// Keywords after which a `#` is a delay (not a parameter list).
const DELAY_AFTER: &[&str] = &[
    "always", "assign", "initial", "begin", "else", "fork", "wire", "tri", "wand", "wor", "tri0",
    "tri1", "supply0", "supply1", "uwire", "trireg", "reg", "logic", "signed", "unsigned", "do",
    "final",
];

fn scan_delays(m: &str, no_timing: bool, out: &mut Vec<Finding>) {
    let b = m.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'#' {
            i += 1;
            continue;
        }
        let hash = i;
        i += 1;
        if b.get(hash + 1) == Some(&b'#') {
            i += 1; // `##` cycle delay
            continue;
        }
        if hash > 0 && b[hash - 1] == b'#' {
            continue;
        }
        let after = m[hash + 1..].trim_start();
        let after_off = m.len() - after.len();
        if !is_delay_context(m, hash, after) {
            continue;
        }
        if after.starts_with('(')
            && let Some(typ) = mintypmax_typical(m, after_off)
        {
            {
                out.push(Finding {
                    offset: typ,
                    code: Code::MINTYPMAXDLY,
                    message: "Unsupported: minimum/typical/maximum delay expressions. Using the \
                              typical delay"
                        .into(),
                });
            }
        }
        if no_timing {
            // V3Width.cpp:919 STMTDLY for a statement delay and a net declaration without an
            // initializer; the delay on an assignment, `assign #d` or `wire #d x = e` is
            // dropped by the assignment itself with ASSIGNDLY (t_net_delay.out lines 15-31).
            // An intra-assignment delay (`a <= #1 b`) is dropped silently (t_func_rand).
            let before = m[..hash].trim_end();
            let intra = before.ends_with('=');
            let after_delay = delay_end(m, after_off);
            let assign_kw =
                before.ends_with("assign") && !before[..before.len() - 6].ends_with(is_ident_char);
            let net_init = !assign_kw
                && !intra
                && is_net_decl_delay(before)
                && decl_has_initializer(m, after_delay);
            if intra {
                // silent
            } else if assign_kw || net_init {
                out.push(Finding {
                    offset: hash,
                    code: Code::ASSIGNDLY,
                    message: "Ignoring timing control on this assignment/primitive due to \
                              --no-timing"
                        .into(),
                });
            } else {
                out.push(Finding {
                    offset: hash,
                    code: Code::STMTDLY,
                    message: "Ignoring delay on this statement due to --no-timing".into(),
                });
            }
        }
    }
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// End offset of the delay value that starts at `at` (`#` already consumed).
fn delay_end(m: &str, at: usize) -> usize {
    if m.as_bytes().get(at) == Some(&b'(') {
        return matching_close(m, at).unwrap_or(at + 1);
    }
    let mut e = at;
    while e < m.len()
        && (is_ident_byte(m.as_bytes()[e]) || m.as_bytes()[e] == b'.' || m.as_bytes()[e] == b'\'')
    {
        e += 1;
    }
    e
}

/// The text before the delay ends in a net-type keyword, optionally followed by a packed range.
fn is_net_decl_delay(before: &str) -> bool {
    let mut t = before;
    while t.ends_with(']') {
        let Some(open) = t.rfind('[') else {
            return false;
        };
        t = t[..open].trim_end();
    }
    let w = t
        .bytes()
        .rposition(|c| !is_ident_byte(c))
        .map_or(0, |i| i + 1);
    matches!(
        &t[w..],
        "wire"
            | "tri"
            | "wand"
            | "wor"
            | "tri0"
            | "tri1"
            | "supply0"
            | "supply1"
            | "uwire"
            | "trireg"
    )
}

/// The net declaration item after a delay (`wire #5 v = e`) carries an `= initializer` before
/// its `;` or `,`.
fn decl_has_initializer(m: &str, from: usize) -> bool {
    let stop = m[from..].find([';', ',']).map_or(m.len(), |i| from + i);
    let seg = &m[from..stop];
    seg.contains('=') && !seg.contains("<=")
}

/// `#` at `hash` begins a delay: the token before it cannot start a parameter list or
/// parameter-port list (`mod #(..) u`, `module m #(..)`, `class c #(..)`), and a value follows.
fn is_delay_context(m: &str, hash: usize, after: &str) -> bool {
    let Some(first) = after.bytes().next() else {
        return false;
    };
    if !(first.is_ascii_alphanumeric() || matches!(first, b'(' | b'_' | b'\'' | b'.' | b'$')) {
        return false;
    }
    let before = m[..hash].trim_end();
    let Some(last) = before.bytes().last() else {
        return false;
    };
    if is_ident_byte(last) {
        let w_start = before
            .bytes()
            .rposition(|c| !is_ident_byte(c))
            .map_or(0, |i| i + 1);
        return DELAY_AFTER.contains(&&before[w_start..]);
    }
    // `;`, `)`, `]`, `:`, `=`, `<=`, `{`, `}`; a `)`/`]` before `#` ends a header or a range.
    // `.name #(` never occurs, `#(` after `)` would be a parameter list of a port expression.
    matches!(last, b';' | b')' | b']' | b':' | b'=' | b'}' | b'{' | b'+')
}

/// Offset of the typical expression in `(min : typ : max)` starting at `open`, if it is one.
fn mintypmax_typical(m: &str, open: usize) -> Option<usize> {
    let close = matching_close(m, open)?;
    let inner = &m[open + 1..close - 1];
    let mut depth = 0i32;
    let mut colons = Vec::new();
    for (k, c) in inner.bytes().enumerate() {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'?' if depth == 0 => return None, // conditional operator
            b':' if depth == 0 => colons.push(k),
            _ => {}
        }
    }
    if colons.len() != 2 {
        return None;
    }
    let rest = &inner[colons[0] + 1..];
    let skip = rest.len() - rest.trim_start().len();
    Some(open + 1 + colons[0] + 1 + skip)
}

/// Declaration keywords that may precede a packed range.
const RANGE_AFTER: &[&str] = &[
    "reg", "wire", "logic", "bit", "tri", "wand", "wor", "input", "output", "inout", "signed",
    "unsigned", "var", "uwire", "supply0", "supply1", "tri0", "tri1",
];

fn scan_ascending_ranges(m: &str, out: &mut Vec<Finding>) {
    for (open, _) in m.match_indices('[') {
        let Some(close) = matching_close(m, open) else {
            continue;
        };
        let inner = &m[open + 1..close - 1];
        let Some((l, r)) = inner.split_once(':') else {
            continue;
        };
        let (Some(l), Some(r)) = (literal(l), literal(r)) else {
            continue;
        };
        if l >= r {
            continue;
        }
        let before = m[..open].trim_end();
        let w_start = before
            .bytes()
            .rposition(|c| !is_ident_byte(c))
            .map_or(0, |i| i + 1);
        if !RANGE_AFTER.contains(&&before[w_start..]) {
            continue;
        }
        // A range is only a declaration's packed dimension, not a select, when the declared
        // name follows it.
        if !m[close..]
            .trim_start()
            .bytes()
            .next()
            .is_some_and(|c| is_ident_byte(c) || c == b'#')
        {
            continue;
        }
        out.push(Finding {
            offset: open,
            code: Code::ASCRANGE,
            message: format!("Ascending bit range vector: left < right of bit range: [{l}:{r}]"),
        });
    }
}

fn literal(s: &str) -> Option<i64> {
    let t = s.trim();
    (!t.is_empty() && t.bytes().all(|c| c.is_ascii_digit())).then(|| t.parse().ok())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(src: &str, no_timing: bool) -> Vec<Code> {
        scan(src, no_timing).into_iter().map(|f| f.code).collect()
    }

    #[test]
    fn stmtdly_only_with_no_timing() {
        let s = "module t; initial begin #100 $finish; end endmodule";
        assert_eq!(codes(s, true), vec![Code::STMTDLY]);
        assert!(codes(s, false).is_empty());
    }

    #[test]
    fn delay_shapes() {
        let always = "module t; reg clk; always #2 clk = ~clk; endmodule";
        assert_eq!(codes(always, true), vec![Code::STMTDLY]);
        let net = "module t; wire [3:0] #3 v; endmodule";
        assert_eq!(codes(net, true), vec![Code::STMTDLY]);
        // t_net_delay.out: initializer and `assign #` are ASSIGNDLY; intra-assignment is silent.
        let init = "module t; wire [3:0] #5 v = 1, w = 2; assign #3 v = 1; endmodule";
        assert_eq!(codes(init, true), vec![Code::ASSIGNDLY, Code::ASSIGNDLY]);
        let intra = "module t; reg a; initial a <= #1 1; endmodule";
        assert!(codes(intra, true).is_empty());
        let stmt = "module t; reg a; initial begin #1 a = 1; end endmodule";
        assert_eq!(codes(stmt, true), vec![Code::STMTDLY]);
    }

    #[test]
    fn parameter_lists_are_not_delays() {
        let s = "module t #(parameter P = 1) (input a); sub #(.W(1)) u (a); class c #(type T); endclass endmodule";
        assert!(codes(s, true).is_empty());
        let sva = "module t; a1: assert property (@(posedge clk) a ##1 b); endmodule";
        assert!(codes(sva, true).is_empty());
        assert!(
            codes(
                "module t; initial $display(\"#1 x\"); // #1\nendmodule",
                true
            )
            .is_empty()
        );
    }

    #[test]
    fn mintypmax_points_at_typical() {
        let s = "module t; reg clk; initial #(8.0: 5: 3) clk = 1; endmodule";
        let f = scan(s, false);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].code, Code::MINTYPMAXDLY);
        assert!(s[f[0].offset..].starts_with("5:"));
        assert!(
            scan(
                "module t; reg c; initial #(a ? 1 : 2) c = 1; endmodule",
                false
            )
            .is_empty()
        );
    }

    #[test]
    fn ascending_declared_ranges() {
        let f = scan(
            "module t; reg [0:1] a; reg [3:0] b; wire x = y[0:1]; endmodule",
            false,
        );
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].code, Code::ASCRANGE);
        assert_eq!(
            f[0].message,
            "Ascending bit range vector: left < right of bit range: [0:1]"
        );
    }
}
