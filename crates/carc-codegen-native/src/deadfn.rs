// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Drop the unit functions nothing calls (lane v10-build2, `CARC_KEEP_DEAD_FNS=1` keeps them).
//!
//! A unit `u<d>_<n>` is emitted as a family of functions: the wrapper `u<d>_<n>` (test, then `_s` or `_f`), the fast copy `_f`, the
//! four-state body `_s`, and the plane-closed forms `_q`, `_qn`, `_qx`, `_qc`. Which of them a design calls depends on the pass that
//! rewrote the call sites (`xslow` calls `_s` directly, the cluster sequences call `_qn`/`_qx` and not `_q`, ...), so a family
//! keeps members nobody names: in VeeR-EH1 the wrappers (1.2 MB) and `_q` (0.9 MB) of 38 MB. rustc still parses, resolves, type- and
//! borrow-checks every one of them (an `#[inline(always)]` function nobody calls is never code-generated, so LLVM does not see them),
//! and that front end is a third of the CPU of both builds.
//!
//! A function is dead when its name occurs exactly once in the whole text (its own `fn` line). Removing one removes its callees'
//! references, so the pass runs to a fixed point. Only the generated unit family is touched; the text is the whole design
//! (before the crate cut), so a name that occurs nowhere else is not called from anywhere.

use std::collections::HashMap;

/// The length of a unit-family name (`u<d>_<n>` with an optional `_<letters>`) at the start of `b`, or 0.
fn family_len(b: &[u8]) -> usize {
    if b.first() != Some(&b'u') {
        return 0;
    }
    let mut i = 1;
    let d = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
    if d == 0 || b.get(i + d) != Some(&b'_') {
        return 0;
    }
    i += d + 1;
    let n = b[i..].iter().take_while(|c| c.is_ascii_digit()).count();
    if n == 0 {
        return 0;
    }
    i += n;
    if b.get(i) == Some(&b'_') {
        let l = b[i + 1..]
            .iter()
            .take_while(|c| c.is_ascii_lowercase())
            .count();
        if l > 0 {
            i += 1 + l;
        }
    }
    // `u0_1` followed by an identifier character is another name
    if b.get(i)
        .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
    {
        return 0;
    }
    i
}

/// Every unit-family token of `text` (not preceded by an identifier character or `.`).
fn tokens<'a>(text: &'a str, mut f: impl FnMut(&'a str)) {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'u' && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_')) {
            let n = family_len(&b[i..]);
            if n > 0 {
                f(&text[i..i + n]);
                i += n;
                continue;
            }
        }
        i += 1;
    }
}

/// The index just past the `}` that closes the first `{` at or after `from` (strings and char literals skipped).
fn body_end(b: &[u8], from: usize) -> Option<usize> {
    let mut i = from;
    while i < b.len() && b[i] != b'{' {
        i += 1;
    }
    let mut depth = 0usize;
    while i < b.len() {
        match b[i] {
            b'{' => depth += 1,
            b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'\'' => {
                // a char literal (`'{'`, `'\n'`) is skipped; a label or lifetime (`'u104`) is not
                if b.get(i + 2) == Some(&b'\'') {
                    i += 2;
                } else if b.get(i + 1) == Some(&b'\\') {
                    i += 2;
                    while i < b.len() && b[i] != b'\'' {
                        i += 1;
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// One definition: the byte range of its attribute lines, signature and body.
struct Def {
    name: String,
    start: usize,
    end: usize,
}

fn definitions(src: &str) -> Vec<Def> {
    let b = src.as_bytes();
    let mut defs = Vec::new();
    let mut line_starts: Vec<usize> = Vec::new();
    let mut pos = 0;
    // the end of the last function taken: no definition starts inside another
    let mut resume = 0;
    for l in src.split_inclusive('\n') {
        line_starts.push(pos);
        let here = pos;
        pos += l.len();
        if here < resume {
            continue;
        }
        let head = l
            .strip_prefix("pub(crate) fn ")
            .or_else(|| l.strip_prefix("pub fn "))
            .or_else(|| l.strip_prefix("fn "));
        let Some(h) = head else { continue };
        let n = family_len(h.as_bytes());
        if n == 0 || h.as_bytes().get(n) != Some(&b'(') && h.as_bytes().get(n) != Some(&b'<') {
            continue;
        }
        let Some(end) = body_end(b, here) else {
            continue;
        };
        // the attribute lines directly above
        let mut start = here;
        let mut k = line_starts.len() - 1;
        while k > 0 {
            let prev = line_starts[k - 1];
            if src[prev..line_starts[k]].starts_with("#[") {
                start = prev;
                k -= 1;
            } else {
                break;
            }
        }
        defs.push(Def {
            name: h[..n].to_string(),
            start,
            end,
        });
        resume = end;
    }
    defs
}

/// `src` without the unit functions nobody names, and how many were dropped.
pub(crate) fn drop_dead_fns(src: &str) -> (String, usize) {
    if std::env::var_os("CARC_KEEP_DEAD_FNS").is_some() {
        return (src.to_string(), 0);
    }
    let defs = definitions(src);
    let mut count: HashMap<&str, u32> = HashMap::new();
    tokens(src, |t| *count.entry(t).or_insert(0) += 1);
    let by_name: HashMap<&str, usize> = defs
        .iter()
        .enumerate()
        .map(|(i, d)| (d.name.as_str(), i))
        .collect();
    // a name defined twice (two definitions of one design) is left alone
    let mut seen: HashMap<&str, u32> = HashMap::new();
    for d in &defs {
        *seen.entry(d.name.as_str()).or_insert(0) += 1;
    }
    let mut work: Vec<usize> = defs
        .iter()
        .enumerate()
        .filter(|(_, d)| count.get(d.name.as_str()) == Some(&1) && seen[d.name.as_str()] == 1)
        .map(|(i, _)| i)
        .collect();
    let mut dead = vec![false; defs.len()];
    while let Some(i) = work.pop() {
        if dead[i] {
            continue;
        }
        dead[i] = true;
        let d = &defs[i];
        let mut callees: Vec<&str> = Vec::new();
        tokens(&src[d.start..d.end], |t| {
            if t != d.name {
                callees.push(t);
            }
        });
        for t in callees {
            if let Some(c) = count.get_mut(t) {
                *c -= 1;
                if *c == 1
                    && let Some(&j) = by_name.get(t)
                    && seen[t] == 1
                {
                    work.push(j);
                }
            }
        }
    }
    let n = dead.iter().filter(|d| **d).count();
    if n == 0 {
        return (src.to_string(), 0);
    }
    let mut out = String::with_capacity(src.len());
    let mut at = 0;
    for (i, d) in defs.iter().enumerate() {
        if dead[i] {
            out.push_str(&src[at..d.start]);
            // the newline that ended the function
            at = if src.as_bytes().get(d.end) == Some(&b'\n') {
                d.end + 1
            } else {
                d.end
            };
        }
    }
    out.push_str(&src[at..]);
    (out, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "\
#[inline(always)]
pub(crate) fn u0_1(s: &mut D0) {
if xl(1) { u0_1_s(s) } else { u0_1_f(s) }
}

#[allow(unused)]
#[inline(always)]
pub(crate) fn u0_1_f(s: &mut D0) {
'u1: { let c = '}'; let t = \"}\"; break 'u1; }
}

pub(crate) fn u0_1_s(s: &mut D0) {
s.x = 1;
}

pub(crate) fn u0_2_s(s: &mut D0) {
s.x = 2;
}

pub(crate) fn u0_2_q(s: &mut D0) {
u0_2_s(s);
}

pub(crate) fn dc0(s: &mut D0) { u0_2_s(s); }
";

    #[test]
    fn an_uncalled_wrapper_takes_its_exclusive_callees_with_it() {
        let (t, n) = drop_dead_fns(SRC);
        // u0_1 is never called: it goes, and u0_1_f and u0_1_s with it (their only reference was the wrapper); u0_2_q is never
        // called either; u0_2_s stays (dc0 calls it)
        assert_eq!(n, 4, "{t}");
        assert!(!t.contains("fn u0_1"), "{t}");
        assert!(!t.contains("u0_2_q"), "{t}");
        assert!(t.contains("fn u0_2_s"), "{t}");
        assert!(t.contains("fn dc0"), "{t}");
        assert!(!t.contains("#[inline(always)]"), "{t}");
    }

    #[test]
    fn a_called_function_stays() {
        let src =
            "pub(crate) fn u0_1_f(s: &mut D0) {\n}\npub(crate) fn dc0(s: &mut D0) { u0_1_f(s); }\n";
        let (t, n) = drop_dead_fns(src);
        assert_eq!(n, 0);
        assert_eq!(t, src);
    }

    #[test]
    fn names_that_only_start_alike_are_different_names() {
        let src = "pub(crate) fn u0_1(s: &mut D0) {\n}\npub(crate) fn dc0(s: &mut D0) { u0_12(s); u0_1_f(s); }\n";
        let (_, n) = drop_dead_fns(src);
        assert_eq!(n, 1);
    }
}
