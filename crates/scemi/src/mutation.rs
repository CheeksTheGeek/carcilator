// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mutation hooks of the checkers, for `tools/scemi/mutate.sh` (feature `mutation`; without it every hook is a constant).
//!
//! `SCEMI_MUTATE` names ONE mutant:
//!
//! * `skip:<file>:<line>`: the violation reported by the call at that source line is not reported (the check is deleted). Every
//!   place a checker reports a violation goes through [`crate::rules::Violations::push`] or [`crate::rules::note`], both
//!   `#[track_caller]`, and through their wrappers (also `#[track_caller]`), so the line is the one of the check itself;
//! * `off:<name>:<delta>`: the numeric limit with that name (a call of [`off`] in a checker) is moved by `delta`.
//!
//! `SCEMI_MUTATE_MARK=<file>` is written when the mutant was actually applied (the hook was reached and changed something), so
//! the runner can tell a mutant no test reaches (`na`) from one the tests do not tell from the original (survived).

use std::panic::Location;

#[cfg(feature = "mutation")]
mod imp {
    use std::panic::Location;
    use std::sync::OnceLock;

    enum M {
        None,
        Skip { file: String, line: u32 },
        Off { name: String, delta: i64 },
    }

    fn mutant() -> &'static M {
        static M: OnceLock<M> = OnceLock::new();
        M.get_or_init(|| {
            let Ok(v) = std::env::var("SCEMI_MUTATE") else { return M::None };
            let f: Vec<&str> = v.split(':').collect();
            match f.as_slice() {
                ["skip", file, line] => M::Skip { file: (*file).to_string(), line: line.parse().expect("SCEMI_MUTATE line") },
                ["off", name, delta] => M::Off { name: (*name).to_string(), delta: delta.parse().expect("SCEMI_MUTATE delta") },
                _ => panic!("bad SCEMI_MUTATE `{v}`"),
            }
        })
    }

    fn mark() {
        if let Ok(p) = std::env::var("SCEMI_MUTATE_MARK") {
            let _ = std::fs::write(p, "applied\n");
        }
    }

    pub fn skip(loc: &Location<'_>) -> bool {
        if let M::Skip { file, line } = mutant()
            && loc.file().ends_with(file.as_str())
            && loc.line() == *line
        {
            mark();
            return true;
        }
        false
    }

    pub fn off(name: &str, v: i64) -> i64 {
        if let M::Off { name: n, delta } = mutant()
            && n == name
        {
            mark();
            return v + delta;
        }
        v
    }
}

#[cfg(not(feature = "mutation"))]
mod imp {
    use std::panic::Location;
    #[inline(always)]
    pub fn skip(_: &Location<'_>) -> bool {
        false
    }
    #[inline(always)]
    pub fn off(_: &str, v: i64) -> i64 {
        v
    }
}

/// Is the violation reported at `loc` deleted by the mutant?
#[inline(always)]
pub fn skip(loc: &Location<'_>) -> bool {
    imp::skip(loc)
}

/// The numeric limit `name` with value `v`, moved by the mutant if it names it.
#[inline(always)]
pub fn off(name: &str, v: i64) -> i64 {
    imp::off(name, v)
}

/// Every place a checker reports a violation: `skip:<file>:<line>` of the first line of each call of a reporting function
/// (`Violations::push`, `rules::note`, `World::report`, `Infra::viol`, `fail`, and the error constructors `err`, `bind_err`,
/// `index_err`), found by reading the sources under `src_dir` (relative paths are `rel_prefix` + the path below `src_dir`).
/// A call may span several lines. `tools/scemi/mutate.sh` mutates exactly these and `tests/gate.rs` requires the report to list
/// exactly these.
pub fn sites(src_dir: &std::path::Path, rel_prefix: &str) -> Vec<String> {
    const TOKENS: [&str; 10] = ["out.push(", ".viol.push(", "v.push(", "rules::note(", "World::report(", "self.viol(", "fail(", "self.err(", "self.bind_err(", ".index_err("];
    let mut files = Vec::new();
    let mut stack = vec![src_dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                if p.file_name().is_some_and(|n| n != "bin") {
                    stack.push(p);
                }
            } else if p.extension().is_some_and(|x| x == "rs") && p.file_name().is_some_and(|n| n != "rules.rs" && n != "mutation.rs") {
                files.push(p);
            }
        }
    }
    let mut out = Vec::new();
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        let rel = format!("{rel_prefix}{}", f.strip_prefix(src_dir).unwrap_or(&f).to_string_lossy());
        for (i, l) in lines.iter().enumerate() {
            let t = l.trim_start();
            if t.starts_with("//") || t.starts_with("fn ") || t.starts_with("pub fn ") || t.starts_with("pub(crate) fn ") || t.starts_with("#[") || l.contains("// wrapper") {
                continue;
            }
            let Some(tok) = TOKENS.iter().find(|tk| {
                l.match_indices(*tk).any(|(at, _)| **tk != "fail(" || !l[..at].ends_with(|c: char| c == '_' || c.is_ascii_alphanumeric()))
            }) else {
                continue;
            };
            // the statement: up to the closing parenthesis of the call
            let mut depth = 0i32;
            let mut in_str = false;
            let mut stmt = String::new();
            let mut started = false;
            'scan: for line in &lines[i..] {
                let mut chars = line.chars().peekable();
                while let Some(c) = chars.next() {
                    stmt.push(c);
                    if in_str {
                        if c == '\\' {
                            if let Some(n) = chars.next() {
                                stmt.push(n);
                            }
                        } else if c == '"' {
                            in_str = false;
                        }
                    } else if c == '"' {
                        in_str = true;
                    } else if c == '(' {
                        depth += 1;
                        started = true;
                    } else if c == ')' {
                        depth -= 1;
                        if started && depth <= 0 {
                            break 'scan;
                        }
                    }
                }
                stmt.push('\n');
            }
            let needs_rule = !matches!(*tok, "self.err(" | "self.bind_err(" | ".index_err(");
            let has_rule = stmt.contains("Rule::") || stmt.contains("rule,") || stmt.contains("(rule");
            if needs_rule && !has_rule {
                continue;
            }
            out.push(format!("skip:{rel}:{}", i + 1));
        }
    }
    out.sort();
    out.dedup();
    out
}
