// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! NOTIMING errors: constructs that need `--timing` when the user chose `--no-timing` (or, for
//! a few, did not choose `--timing`). A token-level text scan; each rule fires only on a shape
//! that cannot be anything else.
//!
//! Verilator sources, by message:
//! * `Fork statements require --timing`: `V3Width.cpp:940-965` (`visit(AstFork*)`). A fork whose
//!   only statement is not `join_none` becomes a begin and is exempt; a warned fork is deleted,
//!   so its body is not visited.
//! * `Support for 'disable fork'/'wait fork' statement requires --timing`: `V3Width.cpp:966-977`.
//! * `Event control statement in this location requires --timing`: `V3Width.cpp:2570-2590`.
//!   An event control that opens an `always` is part of the sensitivity list, not a statement.
//! * `Wait statements require --timing`: `V3Width.cpp:8470-8490`.
//! * `<class>::<method>() requires --timing` (mailbox put/get/peek, semaphore get, any
//!   process method): `V3Width.cpp:5274-5282`, `:5420-5432`, `:8024-8028`.
//! * `s_eventually requires --timing`: `V3Width.cpp:1995-1997` (unless `--timing`).
//! * `Support for disable by name of task or block requires --timing`: `V3LinkJump.cpp:240-247`
//!   (unless `--timing`). LinkJump runs before Width and Verilator stops after a failing stage, so
//!   when it fires nothing from Width is reported.
//! * `Clocking output skew greater than #0 requires --timing`: `V3Width.cpp` clocking item
//!   lowering.
//!
//! `/*verilator timing_off*/` .. `timing_on` regions are exempt (`fileline()->timingOn()`).
//! Departures: `NEEDTIMINGOPT` (neither flag given) is not produced for the Width constructs, and
//! `always begin @(x) ...` (event control hoisted into the sensitivity list) is not recognised.

use crate::own_lints::Finding;
use crate::src_text::{is_ident_byte, mask_comments};
use carc_util::Code;
use std::collections::HashSet;

struct Tok<'a> {
    s: &'a str,
    at: usize,
}

fn tokenize(m: &str) -> Vec<Tok<'_>> {
    let b = m.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_whitespace() {
            i += 1;
        } else if is_ident_byte(c) || c == b'\'' && i + 1 < b.len() && is_ident_byte(b[i + 1]) {
            let st = i;
            i += 1;
            while i < b.len() && (is_ident_byte(b[i]) || b[i] == b'\'') {
                i += 1;
            }
            out.push(Tok {
                s: &m[st..i],
                at: st,
            });
        } else if c == b':' && b.get(i + 1) == Some(&b':') {
            out.push(Tok { s: "::", at: i });
            i += 2;
        } else {
            let n = m[i..].chars().next().map_or(1, char::len_utf8);
            out.push(Tok {
                s: &m[i..i + n],
                at: i,
            });
            i += n;
        }
    }
    out
}

/// Byte ranges between `verilator timing_off` and the next `timing_on`.
pub(crate) fn timing_off_ranges(src: &str) -> Vec<(usize, usize)> {
    let mut v = Vec::new();
    let mut off: Option<usize> = None;
    let mut pos = 0;
    while let Some(p) = src[pos..].find("verilator") {
        let a = pos + p;
        pos = a + 9;
        let rest = src[pos..].trim_start();
        if rest.starts_with("timing_off") {
            off.get_or_insert(a);
        } else if rest.starts_with("timing_on")
            && let Some(o) = off.take()
        {
            v.push((o, a));
        }
    }
    if let Some(o) = off {
        v.push((o, usize::MAX));
    }
    v
}

/// Index of the token after the `join*` that closes the fork at `t[i]`, the number of
/// statements it holds (declarations excluded) and whether it is `join_none`.
fn fork_extent(t: &[Tok<'_>], i: usize) -> (usize, usize, bool) {
    let mut depth = 0usize;
    let mut stmts = 0usize;
    let mut j = i + 1;
    if t.get(j).is_some_and(|x| x.s == ":") {
        j += 2;
    }
    let mut stmt_start = true;
    while j < t.len() {
        let s = t[j].s;
        if depth == 0 && stmt_start && !matches!(s, ";" | "join" | "join_any" | "join_none") {
            let decl = matches!(
                s,
                "int" | "bit" | "logic" | "reg" | "integer" | "string" | "time" | "byte" | "event"
            );
            if !decl {
                stmts += 1;
            }
            stmt_start = false;
        }
        match s {
            "begin" | "case" | "casex" | "casez" | "randcase" | "fork" => depth += 1,
            "end" | "endcase" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    stmt_start = true;
                    if t.get(j + 1).is_some_and(|x| x.s == ":") {
                        j += 2;
                    }
                }
            }
            "join" | "join_any" | "join_none" => {
                if depth == 0 {
                    return (j + 1, stmts, s == "join_none");
                }
                depth -= 1;
                if depth == 0 {
                    stmt_start = true;
                }
            }
            ";" if depth == 0 => stmt_start = true,
            _ => {}
        }
        j += 1;
    }
    (t.len(), stmts, false)
}

fn finding(offset: usize, message: String) -> Finding {
    Finding {
        offset,
        code: Code::E_NOTIMING,
        message,
    }
}

/// NOTIMING findings for `src`. `timing` is `--timing` (`Some(true)`), `--no-timing`
/// (`Some(false)`) or unset.
pub fn scan(src: &str, timing: Option<bool>) -> Vec<Finding> {
    if timing == Some(true) {
        return Vec::new();
    }
    let no_timing = timing == Some(false);
    let m = mask_comments(src);
    let t = tokenize(&m);
    let off = timing_off_ranges(src);
    let off_at = |p: usize| off.iter().any(|&(a, b)| p >= a && p < b);

    // Declared names.
    let mut tasks: HashSet<&str> = HashSet::new();
    let mut procs: HashSet<&str> = HashSet::new();
    let mut mailboxes: HashSet<&str> = HashSet::new();
    let mut semas: HashSet<&str> = HashSet::new();
    // Variables of a built-in type; `disable foo` of one is a link error, not a task disable.
    let mut vars: HashSet<&str> = HashSet::new();
    for (i, k) in t.iter().enumerate() {
        let next = t.get(i + 1).map(|x| x.s);
        let after = |n: usize| t.get(i + n).map(|x| x.s);
        match k.s {
            "int" | "integer" | "logic" | "bit" | "byte" | "reg" | "string" | "shortint"
            | "longint" | "time" | "real"
                if after(2).is_some_and(|x| matches!(x, ";" | "=" | "," | "[")) =>
            {
                vars.insert(t[i + 1].s);
            }
            "task" => {
                let mut j = i + 1;
                while t
                    .get(j)
                    .is_some_and(|x| matches!(x.s, "automatic" | "static"))
                {
                    j += 1;
                }
                if let Some(n) = t.get(j) {
                    tasks.insert(n.s);
                }
            }
            "process" if next.is_some_and(|n| n != "::") => {
                procs.insert(t[i + 1].s);
            }
            "semaphore" => {
                if let Some(n) = next {
                    semas.insert(n);
                }
            }
            "mailbox" => {
                let mut j = i + 1;
                if after(1) == Some("#") && after(2) == Some("(") {
                    let mut d = 0;
                    while j < t.len() {
                        match t[j].s {
                            "(" => d += 1,
                            ")" => {
                                d -= 1;
                                if d == 0 {
                                    j += 1;
                                    break;
                                }
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                }
                if let Some(n) = t.get(j) {
                    mailboxes.insert(n.s);
                }
            }
            _ => {}
        }
    }

    // Labels of begin blocks that sit inside a real fork.
    let mut fork_blocks: HashSet<&str> = HashSet::new();
    let mut width: Vec<Finding> = Vec::new();
    let mut link: Vec<Finding> = Vec::new();
    let mut other: Vec<Finding> = Vec::new();
    let mut in_property = 0usize;
    let mut in_clocking = false;
    let mut skip_until = 0usize;
    let mut i = 0;
    while i < t.len() {
        let k = &t[i];
        let prev = if i > 0 { t[i - 1].s } else { "" };
        let at = k.at;
        let timing_on = !off_at(at);
        match k.s {
            "property"
                if !matches!(prev, "assert" | "assume" | "cover" | "restrict" | "expect") =>
            {
                in_property += 1
            }
            "sequence" | "covergroup" | "checker" => in_property += 1,
            "endproperty" | "endsequence" | "endgroup" | "endchecker" => {
                in_property = in_property.saturating_sub(1)
            }
            "clocking" => in_clocking = true,
            "endclocking" => in_clocking = false,
            _ => {}
        }
        if i < skip_until {
            i += 1;
            continue;
        }
        match k.s {
            "fork" if prev != "disable" && prev != "wait" => {
                let (end, stmts, join_none) = fork_extent(&t, i);
                let exempt = stmts == 0 || (stmts == 1 && !join_none);
                if !exempt {
                    // Labels of blocks directly in this fork.
                    for j in i..end.saturating_sub(2) {
                        if t[j].s == "begin" && t[j + 1].s == ":" {
                            fork_blocks.insert(t[j + 2].s);
                        }
                    }
                    if no_timing && timing_on {
                        width.push(finding(at, "Fork statements require --timing".into()));
                        skip_until = end;
                    }
                }
            }
            "disable" if timing_on => {
                if t.get(i + 1).is_some_and(|n| n.s == "fork") {
                    if no_timing {
                        width.push(finding(
                            at,
                            "Support for 'disable fork' statement requires --timing".into(),
                        ));
                    }
                } else if let Some(n) = t.get(i + 1)
                    && !vars.contains(n.s)
                    && (tasks.contains(n.s) || fork_blocks.contains(n.s))
                {
                    link.push(finding(
                        at,
                        "Support for disable by name of task or block requires --timing".into(),
                    ));
                }
            }
            "wait" if no_timing && timing_on => match t.get(i + 1).map(|n| n.s) {
                Some("fork") => width.push(finding(
                    at,
                    "Support for 'wait fork' statement requires --timing".into(),
                )),
                Some("(") => width.push(finding(at, "Wait statements require --timing".into())),
                _ => {}
            },
            "@" if no_timing && timing_on && in_property == 0 && !in_clocking => {
                let stmt_pos = match prev {
                    ";" | "begin" | "else" | "initial" | "forever" | "join" | "join_any"
                    | "join_none" => true,
                    p if p.as_bytes().first().is_some_and(u8::is_ascii_digit) => {
                        i >= 2 && t[i - 2].s == "#"
                    }
                    _ => false,
                };
                // `always @`/`always_ff @` have the keyword as `prev`; `begin` right after an
                // `always` header is left alone because its event control is the sensitivity.
                let after_always = prev == "begin"
                    && i >= 2
                    && matches!(
                        t[i - 2].s,
                        "always" | "always_comb" | "always_ff" | "always_latch"
                    );
                if stmt_pos && !after_always {
                    width.push(finding(
                        at,
                        "Event control statement in this location requires --timing\n\
                         ... With --no-timing, suggest have one event control statement per \
                         procedure, at the top of the procedure"
                            .into(),
                    ));
                }
            }
            "output" if no_timing && in_clocking && timing_on => {
                if t.get(i + 1).is_some_and(|n| n.s == "#")
                    && let Some(n) = t.get(i + 2)
                    && n.s.as_bytes().first().is_some_and(u8::is_ascii_digit)
                    && !n.s.trim_start_matches('0').is_empty()
                {
                    other.push(finding(
                        at,
                        "Clocking output skew greater than #0 requires --timing".into(),
                    ));
                }
            }
            // Only a bare strong until directly under assert/cover property is lowered with
            // timing (V3Assert.cpp / V3Width.cpp:6710-6725); `s_until` inside a larger
            // property is left to the NFA lowering.
            "s_until" | "s_until_with" if timing_on => {
                let mut j = i;
                while j > 0 && t[j - 1].s != ";" {
                    j -= 1;
                }
                let head = t.get(j..j + 2).map(|h| (h[0].s, h[1].s));
                let simple = t[j..i].iter().filter(|x| x.s == "(").count() <= 2
                    && !t[j..i].iter().any(|x| x.s == "|");
                if matches!(head, Some(("assert" | "cover" | "assume", "property"))) && simple {
                    width.push(finding(at, format!("{} requires --timing", k.s)));
                }
            }
            "s_eventually" if timing_on => {
                width.push(finding(at, "s_eventually requires --timing".into()))
            }
            "process"
                if no_timing
                    && timing_on
                    && t.get(i + 1).is_some_and(|n| n.s == "::")
                    && t.get(i + 2).is_some_and(|n| n.s == "self") =>
            {
                width.push(finding(
                    t[i + 2].at,
                    "process::self() requires --timing".into(),
                ));
            }
            _ if no_timing
                && timing_on
                && t.get(i + 1).is_some_and(|n| n.s == ".")
                && t.get(i + 3).is_some_and(|n| n.s == "(") =>
            {
                let meth = t[i + 2].s;
                let class = if procs.contains(k.s) {
                    Some("process")
                } else if mailboxes.contains(k.s) && matches!(meth, "put" | "get" | "peek") {
                    Some("mailbox")
                } else if semas.contains(k.s) && meth == "get" {
                    Some("semaphore")
                } else {
                    None
                };
                if let Some(c) = class {
                    width.push(finding(
                        t[i + 2].at,
                        format!("{c}::{meth}() requires --timing"),
                    ));
                }
            }
            _ => {}
        }
        i += 1;
    }
    // LinkJump stops the run before Width is reached.
    if !link.is_empty() {
        return link;
    }
    width.extend(other);
    width.sort_by_key(|f| f.offset);
    width
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msgs(src: &str, timing: Option<bool>) -> Vec<String> {
        scan(src, timing).into_iter().map(|f| f.message).collect()
    }

    #[test]
    fn fork_and_wait() {
        let s = "module t; initial begin fork @e; @e; join wait(x==1); end endmodule";
        let m = msgs(s, Some(false));
        assert_eq!(m[0], "Fork statements require --timing");
        assert_eq!(m[1], "Wait statements require --timing");
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn single_statement_fork_is_exempt() {
        assert!(msgs("module t; initial fork #1; join endmodule", Some(false)).is_empty());
    }

    #[test]
    fn timing_on_reports_nothing() {
        assert!(msgs("module t; initial fork #1; #2; join endmodule", Some(true)).is_empty());
    }

    #[test]
    fn disable_by_name_beats_width() {
        let s = "module t; task tsk; disable tsk; endtask initial begin wait(1); end endmodule";
        let m = msgs(s, Some(false));
        assert_eq!(
            m,
            ["Support for disable by name of task or block requires --timing"]
        );
    }
}
