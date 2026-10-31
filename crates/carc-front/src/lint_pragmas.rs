// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `/* verilator lint_off CODE */` comment pragmas.
//!
//! Verilator reads `lint_off`, `lint_on`, `lint_save` and `lint_restore` from comments
//! (verilog.l `{ws}*verilator{ws}+lint_off` family, V3PreLex.l / V3ParseImp) and turns the
//! named warning off from that line to the next `lint_on` (V3Error `FileLine::warnOn`).
//! slang knows nothing of them, so the router filters its routed diagnostics here.
//!
//! Supported: bare `lint_off` / `lint_on` (all warnings), `-rule CODE` (and the old positional
//! `CODE`), `lint_save`, `lint_restore`. Pragmas carrying `-file`, `-lines` or `-match` are
//! scoped in ways this scan does not model, so they are ignored (the warning stays on).

use carc_util::Code;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    /// `lint_off`; `None` is every warning.
    Off(Option<Code>),
    On(Option<Code>),
    Save,
    Restore,
}

/// The pragma events of one source file, in line order.
#[derive(Debug, Default)]
pub struct LintPragmas {
    events: Vec<(usize, Action)>,
}

impl LintPragmas {
    /// Scan `src` for lint pragmas.
    pub fn scan(src: &str) -> Self {
        let mut events = Vec::new();
        // Pragmas written inside a `define body take effect where the macro is expanded, not
        // where it is defined (t_lib_prot: a DRIVE macro wraps its assignment in
        // lint_off/lint_on WIDTH). name -> the actions of its body, in order.
        let mut macros: Vec<(String, Vec<Action>)> = Vec::new();
        let mut in_define: Option<usize> = None;
        for (i, line) in src.lines().enumerate() {
            let mut acts = Self::line_actions(line);
            let continued = line.trim_end().ends_with('\\');
            if in_define.is_none()
                && let Some(name) = define_name(line)
            {
                macros.push((name.to_string(), Vec::new()));
                in_define = Some(macros.len() - 1);
            }
            if let Some(m) = in_define {
                macros[m].1.append(&mut acts);
                if !continued {
                    in_define = None;
                }
                continue;
            }
            for a in acts {
                events.push((i + 1, a));
            }
            for (name, body) in &macros {
                if body.is_empty() || !uses_macro(line, name) {
                    continue;
                }
                for (k, a) in body.iter().enumerate() {
                    // An `off` closed by a later `on` of the same rule inside the body covers
                    // just this expansion: the region ends on the following line.
                    let closes = |off: &Action, on: &Action| matches!((off, on), (Action::Off(x), Action::On(y)) if x == y);
                    let is_closing_on = body[..k].iter().any(|o| closes(o, a));
                    let line_no = if is_closing_on { i + 2 } else { i + 1 };
                    events.push((line_no, *a));
                }
            }
        }
        events.sort_by_key(|e| e.0);
        LintPragmas { events }
    }

    fn line_actions(line: &str) -> Vec<Action> {
        let mut out = Vec::new();
        let Some(cpos) = line.find("//").into_iter().chain(line.find("/*")).min() else {
            return out;
        };
        let mut rest = &line[cpos + 2..];
        while let Some(p) = rest.find("verilator") {
            let after = &rest[p + "verilator".len()..];
            let body = after.split("*/").next().unwrap_or(after);
            out.extend(Self::parse(body));
            rest = after;
        }
        out
    }

    fn parse(body: &str) -> Vec<Action> {
        let body = body.replace(',', " , ");
        // `lint_off A,B,C` names several rules (t_altera_lpm.v:52).
        let mut parts = body.split_whitespace().filter(|t| *t != ",");
        let Some(dir) = parts.next() else {
            return Vec::new();
        };
        let rest: Vec<&str> = parts.collect();
        let multi = rest.len() > 1 && rest.iter().all(|t| !t.starts_with('-'));
        if multi && matches!(dir, "lint_off" | "lint_on") {
            return rest
                .iter()
                .filter_map(|r| Self::parse_one(&format!("{dir} {r}")))
                .collect();
        }
        Self::parse_one(&format!("{dir} {}", rest.join(" ")))
            .into_iter()
            .collect()
    }

    fn parse_one(body: &str) -> Option<Action> {
        let mut toks = body.split_whitespace();
        let dir = toks.next()?;
        let on = match dir {
            "lint_off" => false,
            "lint_on" => true,
            "lint_save" => return Some(Action::Save),
            "lint_restore" => return Some(Action::Restore),
            _ => return None,
        };
        let mut code = None;
        while let Some(t) = toks.next() {
            match t {
                "-rule" | "-msg" => {
                    code = Some(Code::from_name(toks.next()?));
                }
                "-file" | "-lines" | "-match" => return None,
                t if !t.starts_with('-') => code = Some(Code::from_name(t)),
                _ => return None,
            }
        }
        if code == Some(Code::EC_ERROR) {
            return None;
        }
        Some(if on {
            Action::On(code)
        } else {
            Action::Off(code)
        })
    }

    /// True when `code` is switched off at `line` (1-based).
    pub fn suppressed(&self, line: usize, code: Code) -> bool {
        let mut all_off = false;
        let mut off: Vec<Code> = Vec::new();
        let mut saved: Vec<(bool, Vec<Code>)> = Vec::new();
        for &(l, a) in &self.events {
            if l > line {
                break;
            }
            match a {
                Action::Off(None) => all_off = true,
                Action::Off(Some(c)) => off.push(c),
                Action::On(None) => {
                    all_off = false;
                    off.clear();
                }
                Action::On(Some(c)) => off.retain(|&o| o != c),
                Action::Save => saved.push((all_off, off.clone())),
                Action::Restore => {
                    if let Some((a, o)) = saved.pop() {
                        all_off = a;
                        off = o;
                    }
                }
            }
        }
        all_off || off.iter().any(|&o| code.is_under(o))
    }
}

/// The macro name when `line` starts a `` `define``.
fn define_name(line: &str) -> Option<&str> {
    let rest = line.trim_start().strip_prefix("`define")?;
    let rest = rest.strip_prefix(|c: char| c.is_whitespace())?.trim_start();
    let end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    (end > 0).then(|| &rest[..end])
}

/// Whether `line` expands `` `name``.
fn uses_macro(line: &str, name: &str) -> bool {
    let pat = format!("`{name}");
    line.match_indices(&pat).any(|(i, _)| {
        !line[i + pat.len()..]
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pragma_inside_a_macro_applies_where_it_expands() {
        let src = "`define DRIVE(s) \\\n/* verilator lint_off WIDTH */ \\\ns <= 1; \\\n/* verilator lint_on WIDTH */\nmodule m;\n`DRIVE(a)\nb <= 2;\nendmodule\n";
        let p = LintPragmas::scan(src);
        // Defined on lines 1-4: no effect there. Expanded on line 6: off for that line only.
        assert!(!p.suppressed(2, Code::WIDTHTRUNC));
        assert!(p.suppressed(6, Code::WIDTHTRUNC));
        assert!(!p.suppressed(7, Code::WIDTHTRUNC));
    }

    #[test]
    fn region_and_group() {
        let p = LintPragmas::scan(
            "a\n/* verilator lint_off WIDTH */\nb\n// verilator lint_on WIDTH\nc\n",
        );
        assert!(!p.suppressed(1, Code::WIDTHTRUNC));
        assert!(p.suppressed(3, Code::WIDTHTRUNC));
        assert!(p.suppressed(3, Code::WIDTH));
        assert!(!p.suppressed(3, Code::UNUSEDSIGNAL));
        assert!(!p.suppressed(5, Code::WIDTHTRUNC));
    }

    #[test]
    fn bare_save_restore_and_scoped_ignored() {
        let p = LintPragmas::scan(
            "// verilator lint_save\n// verilator lint_off\nx\n// verilator lint_restore\ny\n\
             // verilator lint_off WIDTH -file \"*\"\nz\n",
        );
        assert!(p.suppressed(3, Code::LATCH));
        assert!(!p.suppressed(5, Code::LATCH));
        assert!(!p.suppressed(7, Code::WIDTH));
    }

    #[test]
    fn comma_list() {
        let p = LintPragmas::scan("// verilator lint_off COMBDLY,LATCH,WIDTH\nx\n");
        assert!(p.suppressed(2, Code::LATCH));
        assert!(p.suppressed(2, Code::WIDTHEXPAND));
        assert!(!p.suppressed(2, Code::UNUSEDSIGNAL));
    }

    #[test]
    fn rule_form_and_same_line() {
        let p = LintPragmas::scan("w = v; /* verilator lint_off -rule WIDTHEXPAND */\n");
        assert!(p.suppressed(1, Code::WIDTHEXPAND));
        assert!(!p.suppressed(1, Code::WIDTHTRUNC));
    }
}
