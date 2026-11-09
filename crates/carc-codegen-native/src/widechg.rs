// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Write-time change detection for wide state variables of a fused cluster.
//!
//! A comb cluster that writes a wide variable (more than 128 bit, a `[u64; N]`) used to copy the value at
//! entry and compare the copy with the result after its last writer (`let o = s.v; ...; f |= s.v != o`):
//! a copy, a second pass over the bytes and (above 16 bytes) a call of libc `bcmp` for every output
//! of every run. The writers of such a variable are almost only `w_put`/`w_ins` inserts of a constant
//! bit range and whole assignments (`s.v = x;`), so the cluster can learn "changed" where it writes:
//! `w_put_c` / `w_ins_c` return whether a limb they stored differs from the one it replaced, and a
//! whole assignment compares before it stores. The flags are the ones the snapshot compare set, so the
//! marks, the scheduler and the convergence rule are unchanged; the only difference is that a value
//! changed and restored inside one cluster run now counts as changed (an extra wake, never a missed one).
//!
//! The rewrite is a scan of the text of the fused unit bodies. Every occurrence of the variable must be
//! recognised, either as a read or as one of the two write forms; anything else (a `&mut` that is not the
//! first argument of `w_put`/`w_ins`, an indexed store, a method call) makes the variable untracked in
//! that cluster, which keeps the snapshot compare. Opt-in (`CARC_WRITE_CHG=1`): a `w_put_c` costs about as much as the
//! compare it replaces once a variable has more than two stores in the cluster.

use std::collections::HashMap;

/// Off by default (measured: a loss on BlackParrot, see `docs/spikes/v8-widechg.md`); `CARC_WRITE_CHG=1`
/// (generation time) turns it on.
pub(crate) fn enabled() -> bool {
    std::env::var_os("CARC_WRITE_CHG").is_some()
}

/// How one occurrence of `s.v<N>` is used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Read only.
    Read,
    /// `w_put(&mut s.vN, ARGS);` or `w_ins(&mut s.vN, ARGS);` spanning `start..end` (the `;` included);
    /// `args` is the text after `&mut s.vN,` up to the closing parenthesis.
    Call {
        start: usize,
        end: usize,
        ins: bool,
        args: (usize, usize),
    },
    /// `s.vN = RHS;` spanning `start..end`; `rhs` is the text between ` = ` and the `;`.
    Assign {
        start: usize,
        end: usize,
        rhs: (usize, usize),
    },
    /// Anything else that may write.
    Bad,
}

#[derive(Clone, Debug)]
pub(crate) struct Occ {
    pub var: usize,
    pub kind: Kind,
}

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The index just past the bracket matching the opener at `open` (`(`, `[` or `{`), or `None`.
fn matching(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The index of the `;` that ends the statement starting at `from` (brackets nest), or `None`.
fn stmt_end(b: &[u8], from: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = from;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            b';' if depth == 0 => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

/// Classify every occurrence of the variables for which `cand` is true.
pub(crate) fn scan(text: &str, cand: &dyn Fn(usize) -> bool) -> Vec<Occ> {
    let b = text.as_bytes();
    let mut out: Vec<Occ> = Vec::new();
    let mut i = 0;
    while i + 3 < b.len() {
        if !(b[i] == b's'
            && b[i + 1] == b'.'
            && b[i + 2] == b'v'
            && (i == 0 || !(is_ident(b[i - 1]) || b[i - 1] == b'.')))
        {
            i += 1;
            continue;
        }
        let d = b[i + 3..].iter().take_while(|c| c.is_ascii_digit()).count();
        let end = i + 3 + d;
        if d == 0 || (end < b.len() && is_ident(b[end])) {
            i += 1;
            continue;
        }
        let Some(var) = text[i + 3..end].parse::<usize>().ok() else {
            i = end;
            continue;
        };
        if !cand(var) {
            i = end;
            continue;
        }
        let kind = classify(text, i, end);
        out.push(Occ { var, kind });
        i = end;
    }
    // writes nested in another write's span cannot be rewritten independently
    let spans: Vec<(usize, usize)> = out
        .iter()
        .filter_map(|o| match &o.kind {
            Kind::Call { start, end, .. } | Kind::Assign { start, end, .. } => Some((*start, *end)),
            _ => None,
        })
        .collect();
    for o in &mut out {
        if let Kind::Call { start, end, .. } | Kind::Assign { start, end, .. } = &o.kind {
            let (s0, e0) = (*start, *end);
            if spans.iter().filter(|(s1, e1)| *s1 < e0 && s0 < *e1).count() > 1 {
                o.kind = Kind::Bad;
            }
        }
    }
    out
}

fn classify(text: &str, i: usize, end: usize) -> Kind {
    let b = text.as_bytes();
    let pre = &text[..i];
    if pre.ends_with("&mut ") {
        let before = &pre[..pre.len() - 5];
        let ins = before.ends_with("w_ins(");
        if !(ins || before.ends_with("w_put(")) || b.get(end) != Some(&b',') {
            return Kind::Bad;
        }
        let start = before.len() - 6;
        if start > 0 && (is_ident(b[start - 1]) || b[start - 1] == b'.') {
            return Kind::Bad;
        }
        let Some(close) = matching(b, start + 5) else {
            return Kind::Bad;
        };
        let mut e = close;
        while b.get(e) == Some(&b' ') {
            e += 1;
        }
        if b.get(e) != Some(&b';') {
            return Kind::Bad;
        }
        return Kind::Call {
            start,
            end: e + 1,
            ins,
            args: (end + 1, close - 1),
        };
    }
    let post = &text[end..];
    if post.starts_with('.') {
        // only a clone reads
        return if post.starts_with(".clone()") {
            Kind::Read
        } else {
            Kind::Bad
        };
    }
    if post.starts_with('[') {
        let Some(close) = matching(b, end) else {
            return Kind::Bad;
        };
        let rest = text[close..].trim_start();
        let r = rest.as_bytes();
        let assigns = (r.first() == Some(&b'=') && r.get(1) != Some(&b'='))
            || (matches!(r.first(), Some(b'|' | b'&' | b'^' | b'+' | b'-' | b'*'))
                && r.get(1) == Some(&b'='))
            || rest.starts_with("<<=")
            || rest.starts_with(">>=");
        return if assigns || rest.starts_with('.') {
            Kind::Bad
        } else {
            Kind::Read
        };
    }
    let rest = post.trim_start();
    let r = rest.as_bytes();
    let assigns = (r.first() == Some(&b'=') && r.get(1) != Some(&b'='))
        || (matches!(r.first(), Some(b'|' | b'&' | b'^' | b'+' | b'-' | b'*'))
            && r.get(1) == Some(&b'='))
        || rest.starts_with("<<=")
        || rest.starts_with(">>=");
    if !assigns {
        return Kind::Read;
    }
    // `s.vN = RHS;` at the start of a statement
    if !post.starts_with(" = ") {
        return Kind::Bad;
    }
    let before = pre.trim_end();
    let stmt_start =
        before.is_empty() || matches!(before.as_bytes()[before.len() - 1], b';' | b'{' | b'}');
    if !stmt_start {
        return Kind::Bad;
    }
    let rhs0 = end + 3;
    let Some(semi) = stmt_end(b, rhs0) else {
        return Kind::Bad;
    };
    Kind::Assign {
        start: i,
        end: semi + 1,
        rhs: (rhs0, semi),
    }
}

/// How the changes of one tracked variable reach the flags of the cluster.
#[derive(Clone, Debug)]
pub(crate) struct Track {
    /// `(first byte, one past the last byte, flag)` pieces; a write overlapping a piece sets its flag.
    pub pieces: Vec<(usize, usize, usize)>,
    /// The variable is one piece of the whole value (compare with `!=`).
    pub whole: bool,
}

fn split_args(s: &str) -> Vec<&str> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let (mut depth, mut from) = (0i32, 0);
    for (k, &c) in b.iter().enumerate() {
        match c {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => {
                out.push(&s[from..k]);
                from = k + 1;
            }
            _ => {}
        }
    }
    out.push(&s[from..]);
    out
}

/// The flags a write of bits `[off, off + w)` (or an unknown range) sets, sorted and distinct.
fn flags_of(t: &Track, bits: Option<(i64, i64)>) -> Vec<usize> {
    let mut fl: Vec<usize> = match bits {
        Some((o, w)) if o >= 0 && w > 0 => {
            let (lo, hi) = ((o / 8) as usize, ((o + w + 7) / 8) as usize);
            t.pieces
                .iter()
                .filter(|(b0, b1, _)| *b0 < hi && lo < *b1)
                .map(|p| p.2)
                .collect()
        }
        _ => Vec::new(),
    };
    if fl.is_empty() {
        fl = t.pieces.iter().map(|p| p.2).collect();
    }
    fl.sort_unstable();
    fl.dedup();
    fl
}

/// `text` with the writes of the tracked variables replaced by writes that set the flags.
pub(crate) fn rewrite(text: &str, occs: &[Occ], track: &HashMap<usize, Track>) -> String {
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for o in occs {
        let Some(t) = track.get(&o.var) else { continue };
        let v = o.var;
        match &o.kind {
            Kind::Call {
                start,
                end,
                ins,
                args,
            } => {
                let a = &text[args.0..args.1];
                let parts = split_args(a);
                let lit = |k: usize| parts.get(k).and_then(|p| p.trim().parse::<i64>().ok());
                let bits = lit(1).zip(lit(2));
                let fl = flags_of(t, bits);
                let call = format!(
                    "{}(&mut s.v{v},{a})",
                    if *ins { "w_ins_c" } else { "w_put_c" }
                );
                let new = if let [f] = fl.as_slice() {
                    format!("f{f} |= {call};")
                } else {
                    let mut s = format!("{{ let wcc = {call}; ");
                    for f in &fl {
                        s.push_str(&format!("f{f} |= wcc; "));
                    }
                    s.push('}');
                    s
                };
                edits.push((*start, *end, new));
            }
            Kind::Assign { start, end, rhs } => {
                let r = &text[rhs.0..rhs.1];
                let mut s = format!("{{ let wct = {r}; ");
                for (b0, b1, f) in &t.pieces {
                    if t.whole {
                        s.push_str(&format!(
                            "f{f} |= carcilator_rt::native::track::ne_all(&s.v{v}, &wct); "
                        ));
                    } else {
                        s.push_str(&format!(
                            "f{f} |= carcilator_rt::native::track::ne_range(&s.v{v}, &wct, {b0}, {b1}); "
                        ));
                    }
                }
                s.push_str(&format!("s.v{v} = wct; }}"));
                edits.push((*start, *end, s));
            }
            Kind::Read | Kind::Bad => {}
        }
    }
    edits.sort_by_key(|e| e.0);
    let mut out = String::with_capacity(text.len() + 64 * edits.len());
    let mut last = 0;
    for (s, e, n) in edits {
        debug_assert!(s >= last, "overlapping write rewrites");
        out.push_str(&text[last..s]);
        out.push_str(&n);
        last = e;
    }
    out.push_str(&text[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(_: usize) -> bool {
        true
    }

    #[test]
    fn classifies_the_write_forms_and_refuses_the_others() {
        let t = "let a = w_get(&s.v5, 260, 3, 8);\nw_put(&mut s.v5, 260, 130, 8, (a) as u128);\ns.v5 = a2;\n";
        let o = scan(t, &all);
        assert_eq!(o.len(), 3);
        assert_eq!(o[0].kind, Kind::Read);
        assert!(matches!(o[1].kind, Kind::Call { ins: false, .. }));
        assert!(matches!(o[2].kind, Kind::Assign { .. }));
        for bad in [
            "let r = &mut s.v5;\n",
            "s.v5[2] = 7;\n",
            "s.v5[2] |= 7;\n",
            "foo(&mut s.v5, 3);\n",
            "s.v5.iter_mut();\n",
            "let x = s.v5 = 3;\n",
            "w_put(&mut s.v5, 1, 2, 3, 4)\n",
        ] {
            assert_eq!(scan(bad, &all)[0].kind, Kind::Bad, "{bad}");
        }
        for ok in [
            "let x = s.v5[2] + 1;\n",
            "let x = s.v5.clone();\n",
            "if s.v5 == y {}\n",
        ] {
            assert_eq!(scan(ok, &all)[0].kind, Kind::Read, "{ok}");
        }
        // another variable is not scanned
        assert!(scan("s.v7 = 1;\n", &|v| v == 5).is_empty());
    }

    #[test]
    fn rewrites_a_put_to_the_flags_of_the_pieces_it_overlaps() {
        let t = "'u1: {\nw_put(&mut s.v5, 260, 130, 8, (a) as u128);\nw_ins(&mut s.v5, 260, 8, 130, &x);\nbreak 'u1;\n}\n";
        let o = scan(t, &all);
        let mut m = HashMap::new();
        m.insert(
            5,
            Track {
                pieces: vec![(0, 10, 1), (10, 20, 2), (20, 33, 3)],
                whole: false,
            },
        );
        let r = rewrite(t, &o, &m);
        // bits 130..138 are byte 16..18: piece 2 only
        assert!(
            r.contains("f2 |= w_put_c(&mut s.v5, 260, 130, 8, (a) as u128);"),
            "{r}"
        );
        // bits 8..138: bytes 1..18: pieces 1 and 2
        assert!(
            r.contains("{ let wcc = w_ins_c(&mut s.v5, 260, 8, 130, &x); f1 |= wcc; f2 |= wcc; }"),
            "{r}"
        );
    }

    #[test]
    fn rewrites_an_assignment_to_a_compare_before_the_store() {
        let t = "s.v5 = w_and(&s.v5, &s.v6);\n";
        let o = scan(t, &all);
        assert!(matches!(o[0].kind, Kind::Assign { .. }));
        let mut m = HashMap::new();
        m.insert(
            5,
            Track {
                pieces: vec![(0, 33, 4)],
                whole: true,
            },
        );
        let r = rewrite(t, &o, &m);
        assert_eq!(
            r,
            "{ let wct = w_and(&s.v5, &s.v6); f4 |= carcilator_rt::native::track::ne_all(&s.v5, &wct); s.v5 = wct; }\n"
        );
    }

    #[test]
    fn a_dynamic_offset_sets_every_flag() {
        let t = "if let Some(lb) = e { w_put(&mut s.v5, 260, lb, 8, (a) as u128); }\n";
        let o = scan(t, &all);
        let mut m = HashMap::new();
        m.insert(
            5,
            Track {
                pieces: vec![(0, 10, 1), (10, 33, 2)],
                whole: false,
            },
        );
        let r = rewrite(t, &o, &m);
        assert!(
            r.contains(
                "let wcc = w_put_c(&mut s.v5, 260, lb, 8, (a) as u128); f1 |= wcc; f2 |= wcc;"
            ),
            "{r}"
        );
    }
}
