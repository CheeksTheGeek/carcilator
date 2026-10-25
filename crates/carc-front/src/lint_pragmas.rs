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
        for (i, line) in src.lines().enumerate() {
            let Some(cpos) = line.find("//").into_iter().chain(line.find("/*")).min() else {
                continue;
            };
            let mut rest = &line[cpos + 2..];
            while let Some(p) = rest.find("verilator") {
                let after = &rest[p + "verilator".len()..];
                let body = after.split("*/").next().unwrap_or(after);
                for a in Self::parse(body) {
                    events.push((i + 1, a));
                }
                rest = after;
            }
        }
        LintPragmas { events }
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

#[cfg(test)]
mod tests {
    use super::*;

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
