// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! A wide four-state variable filled piece by piece is accumulated in a local (lane v8-xbody).
//!
//! The four-state body of a unit that builds a wide variable from several parts (`wb_dout_way_pre[i][70:0] |= ..;
//! wb_dout_way_pre[i][141:71] |= ..` of the I-cache read mux, 284 bits) stores each part into the two planes of the variable
//! in place and brings the X-present bit up to date after every one (`qput_pl`, the `plane_nz` scan, `xbp`): 8 stores, 8 scans
//! and 9 bitmap updates in 730 instructions per run. When nothing else can see the variable inside the body, the planes are
//! kept in a local `Qn` (`qa<N>`), the parts are `set_slice`/`sel` on it, and the planes and the bit are written once before
//! the body returns. The state outside the body is the same at every exit, and nothing inside observes it: that is what
//! [`accumulate`] checks, on the text of the body, before it changes a variable; any use it does not recognise keeps the body as
//! it was (`CARC_NO_QACC=1` keeps every body).
//!
//! What the text must satisfy, for the variable with planes `P` (`s.gA.qvN`) and `X` (`s.gB.qxN`) and X-present bit `B`:
//! * every mention of `P` and `X` is a select with a constant offset (`qsel_pl`), a part store with a constant offset
//!   (the statement `qput_pl` + bit update), a whole store (`to_planes` + bit update) or a whole read (`from_planes`);
//! * no mention of the bit `B` is left (`xbp(s, B, ..)`, a test of its bit of `s.xb`), and no other spelling of the variable's number;
//! * the body calls nothing with the state but the bitmap helpers (`xbp`, `xbc`, `xaa`, `xat`, `xau`), has no closure, and
//!   every `return` is a statement of its own on a line: the flush goes in front of each of them (and at the end of the body).

use crate::fast::quad::{qpath, qty, targs};

/// `text` with the four-state body of unit `name` (`fn <name>_s(s: ..) {..}`) accumulating its wide variables in locals
/// where the conditions above hold; `text` itself when none does.
pub(crate) fn accumulate(text: &str, name: &str) -> String {
    if std::env::var_os("CARC_NO_QACC").is_some() {
        return text.to_string();
    }
    let sig = format!("fn {name}_s(");
    let Some(start) = text.find(&sig) else {
        return text.to_string();
    };
    let Some(open) = text[start..].find(") {\n").map(|i| start + i + 2) else {
        return text.to_string();
    };
    let Some(close) = matching_close(text, open) else {
        return text.to_string();
    };
    let body = &text[open + 2..close];
    match rewrite(body) {
        Some(nb) => format!("{}{}{}", &text[..open + 2], nb, &text[close..]),
        None => text.to_string(),
    }
}

/// The index of the `}` that closes the `{` at `open`, or `None` when the text holds a string or a char literal (the scan does not
/// parse them; a label `'l3:` is not one).
fn matching_close(text: &str, open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut it = text[open..].char_indices().peekable();
    while let Some((i, c)) = it.next() {
        match c {
            '"' => return None,
            '\'' => {
                let mut n = 0;
                while it
                    .peek()
                    .is_some_and(|(_, c)| c.is_ascii_alphanumeric() || *c == '_')
                {
                    it.next();
                    n += 1;
                }
                if n == 0 || it.peek().is_some_and(|(_, c)| *c == '\'') {
                    return None;
                }
            }
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + i);
                }
            }
            _ => {}
        }
    }
    None
}

/// One wide variable of the body: its planes, X-present bit, width and the number of stores to it.
struct Var {
    p: String,
    x: String,
    n: String,
    b: usize,
    qw: u32,
    stores: usize,
}

fn rewrite(body: &str) -> Option<String> {
    if body.contains("k.nba(") || body.contains("move |") {
        return None;
    }
    if !state_calls_ok(body) || !returns_ok(body) {
        return None;
    }
    let mut vars = candidates(body);
    vars.retain(|v| v.stores >= 2);
    let mut out = body.to_string();
    let mut changed = false;
    for v in &vars {
        if let Some(t) = rewrite_var(&out, v) {
            out = t;
            changed = true;
        }
    }
    changed.then_some(out)
}

/// The variables stored to by part stores and whole stores in the body, in order of first store.
fn candidates(body: &str) -> Vec<Var> {
    let mut vars: Vec<Var> = Vec::new();
    let mut add = |p: &str, x: &str, b: usize, qw: u32| {
        let Some(n) = p.rsplit_once("qv").map(|(_, n)| n.to_string()) else {
            return;
        };
        match vars.iter_mut().find(|v| v.p == p && v.x == x) {
            Some(v) => v.stores += 1,
            None => vars.push(Var {
                p: p.to_string(),
                x: x.to_string(),
                n,
                b,
                qw,
                stores: 1,
            }),
        }
    };
    const PUT: &str = "carcilator_rt::native::qp::qput_pl(&mut ";
    let mut at = 0;
    while let Some(i) = body[at..].find(PUT).map(|i| at + i) {
        at = i + PUT.len();
        let rest = &body[at..];
        let Some((p, rest)) = rest.split_once(", &mut ") else {
            continue;
        };
        let Some((x, rest)) = rest.split_once(", ") else {
            continue;
        };
        let Some((qw, rest)) = rest.split_once(", ") else {
            continue;
        };
        // the bit: `if unk { xbp(s, B, true); }`
        let Some(j) = rest.find("if unk { xbp(s, ") else {
            continue;
        };
        let Some((b, _)) = rest[j + "if unk { xbp(s, ".len()..].split_once(", ") else {
            continue;
        };
        if let (Ok(qw), Ok(b)) = (qw.parse::<u32>(), b.parse::<usize>()) {
            add(p, x, b, qw);
        }
    }
    const WHOLE: &str = ".to_planes(&mut ";
    let mut at = 0;
    while let Some(i) = body[at..].find(WHOLE).map(|i| at + i) {
        at = i + WHOLE.len();
        let rest = &body[at..];
        let Some((p, rest)) = rest.split_once(", &mut ") else {
            continue;
        };
        let Some((x, rest)) = rest.split_once("); xbp(s, ") else {
            continue;
        };
        let Some((b, _)) = rest.split_once(", nz); }") else {
            continue;
        };
        // the width: from the `let` of the expression's value is not in this text; the part stores of the variable give it
        let _ = x;
        if let Ok(b) = b.parse::<usize>() {
            add(p, x, b, 0);
        }
    }
    // a whole store has no width of its own: take it from a part store or a whole read of the same planes
    for v in &mut vars {
        if v.qw == 0 {
            v.qw = width_of(body, &v.p, &v.x).unwrap_or(0);
        }
    }
    vars.retain(|v| v.qw > 0);
    vars
}

/// The width of the variable with planes `p`, `x` from a `qput_pl`, `qsel_pl` or a `Qn::<.., W>::from_planes` of them.
fn width_of(body: &str, p: &str, x: &str) -> Option<u32> {
    let pat = format!("&{p}, &{x}, ");
    let i = body.find(&pat)?;
    let rest = &body[i + pat.len()..];
    let (w, _) = rest.split_once(", ")?;
    w.parse().ok()
}

/// Every call that passes the state `s` goes to a bitmap helper.
fn state_calls_ok(body: &str) -> bool {
    if body.contains(", s)") || body.contains(", s,") {
        return false;
    }
    for pat in ["(s,", "(s)", "(&mut s,", "(&mut s)", "(&s,", "(&s)"] {
        let mut at = 0;
        while let Some(i) = body[at..].find(pat).map(|i| at + i) {
            at = i + pat.len();
            let name: String = body[..i]
                .chars()
                .rev()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            let ok = ["xbp", "xbc", "xaa", "xat", "xau"]
                .iter()
                .any(|h| name.starts_with(h));
            if !ok {
                return false;
            }
        }
    }
    true
}

/// Every `return` of the body is a statement on a line of its own.
fn returns_ok(body: &str) -> bool {
    body.matches("return").count() == body.matches("\nreturn;\n").count()
}

fn is_word_at(s: &str, i: usize, len: usize) -> bool {
    let before = s[..i].chars().next_back();
    let after = s[i + len..].chars().next();
    let w = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    !w(before) && !w(after)
}

fn mentions(body: &str, name: &str) -> bool {
    let mut at = 0;
    while let Some(i) = body[at..].find(name).map(|i| at + i) {
        if is_word_at(body, i, name.len()) {
            return true;
        }
        at = i + name.len();
    }
    false
}

/// The bit window `[lo, hi)` of a wide variable that every access of the body stays inside, when the body only selects and stores
/// parts at constant offsets and the window is at most half the variable (`CARC_NO_QACC_WIN=1` keeps the whole variable in the
/// local): the I-cache read mux accumulates 284-bit parts of one 2272-bit variable, and a 36-limb local with its by-value copies
/// was 4 200 instructions of spills per unit run. The parts are `sel`/`set_slice` on a local of the window's width, loaded and
/// stored once at the window's offset.
fn window(body: &str, v: &Var) -> Option<(u32, u32)> {
    if std::env::var_os("CARC_NO_QACC_WIN").is_some() || v.qw <= 256 {
        return None;
    }
    let (p, x) = (&v.p, &v.x);
    if body.contains(&format!("from_planes(&{p}, &{x})"))
        || body.contains(&format!(".to_planes(&mut {p}, &mut {x})"))
    {
        return None;
    }
    let (mut lo, mut hi) = (u32::MAX, 0u32);
    let mut note = |off: &str, w: u32| -> Option<()> {
        let off: u32 = off.parse().ok()?;
        lo = lo.min(off);
        hi = hi.max(off.checked_add(w)?);
        Some(())
    };
    // reads: `qsel_pl::<T, W>(&P, &X, QW, OFFi64)`
    let pre = "carcilator_rt::native::qp::qsel_pl::<";
    let head = format!("&{p}, &{x}, {}, ", v.qw);
    let mut at = 0;
    while let Some(i) = body[at..].find(pre).map(|i| at + i) {
        let a = i + pre.len();
        at = a;
        let Some((tw, rest)) = body[a..].split_once(">(") else {
            return None;
        };
        if let Some(r) = rest.strip_prefix(&head) {
            let (off, _) = r.split_once("i64)")?;
            let w: u32 = tw.rsplit_once(", ")?.1.parse().ok()?;
            note(off, w)?;
        }
    }
    // part stores: `{ let qq = IDENT; let unk = ..qput_pl(&mut P, &mut X, QW, OFFi64, qq); ..`
    let mid = format!(
        "; let unk = carcilator_rt::native::qp::qput_pl(&mut {p}, &mut {x}, {}, ",
        v.qw
    );
    let mut at = 0;
    while let Some(m) = body[at..].find(&mid).map(|i| at + i) {
        at = m + mid.len();
        let line_start = body[..m].rfind('\n').map_or(0, |i| i + 1);
        let q = body[line_start..m]
            .rfind("{ let qq = ")
            .map(|i| line_start + i)?;
        let ident = &body[q + "{ let qq = ".len()..m];
        if ident.is_empty()
            || !ident
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            return None;
        }
        // (declared `let vN: Qn<..> =` or, in a body with loops, `let mut vN: Qn<..> =`)
        let (decl, decl_mut) = (format!("let {ident}: Qn<"), format!("let mut {ident}: Qn<"));
        let d = body[..m]
            .rfind(&decl)
            .map(|i| i + decl.len())
            .or_else(|| body[..m].rfind(&decl_mut).map(|i| i + decl_mut.len()))?;
        let (ty, _) = body[d..].split_once("> =")?;
        let w: u32 = ty.rsplit_once(", ")?.1.parse().ok()?;
        let (off, _) = body[at..].split_once("i64, ")?;
        note(off, w)?;
    }
    (lo < hi && hi <= v.qw && 2 * (hi - lo) <= v.qw).then_some((lo, hi))
}

/// `body` with the variable `v` held in a local, or `None` when some use of it is not one of the recognised forms.
fn rewrite_var(body: &str, v: &Var) -> Option<String> {
    let acc = format!("qa{}", v.n);
    let (p, x, b) = (&v.p, &v.x, v.b);
    let win = window(body, v);
    let base = win.map_or(0, |w| w.0);
    // an offset of the variable as an offset of the local
    let rebase =
        |off: &str| -> Option<String> { Some(format!("{}", off.parse::<u32>().ok()? - base)) };
    let mut cond = String::new();
    let mut t = body.to_string();
    // reads of a part: `qsel_pl::<T, W>(&P, &X, QW, OFFi64)`
    let pre = "carcilator_rt::native::qp::qsel_pl::<";
    let mut at = 0;
    while let Some(i) = t[at..].find(pre).map(|i| at + i) {
        let a = i + pre.len();
        let Some((tw, rest)) = t[a..].split_once(">(") else {
            break;
        };
        let head = format!("&{p}, &{x}, {}, ", v.qw);
        if let Some(r) = rest.strip_prefix(&head)
            && let Some((off, _)) = r.split_once("i64)")
            && off.bytes().all(|c| c.is_ascii_digit())
        {
            let end = a + tw.len() + 2 + head.len() + off.len() + "i64)".len();
            let Some(off) = rebase(off) else {
                at = a;
                continue;
            };
            let new = format!("{acc}.sel::<{tw}>({off}i64)");
            t.replace_range(i..end, &new);
            at = i + new.len();
        } else {
            at = a;
        }
    }
    // a whole read
    let whole = format!("{}::from_planes(&{p}, &{x})", qpath(v.qw));
    if win.is_none() {
        t = t.replace(&whole, &acc);
    }
    // part stores: `{ let qq = E; let unk = ..qput_pl(&mut P, &mut X, QW, OFFi64, qq); if unk { xbp(s, B, true); } else if C { let nz =
    // ..plane_nz(&X); xbp(s, B, nz); } }`
    let mid = format!(
        "; let unk = carcilator_rt::native::qp::qput_pl(&mut {p}, &mut {x}, {}, ",
        v.qw
    );
    let tail = format!("qq); if unk {{ xbp(s, {b}, true); }} else if ");
    let end_pat =
        format!(" {{ let nz = carcilator_rt::native::quad::plane_nz(&{x}); xbp(s, {b}, nz); }} }}");
    let mut at = 0;
    while let Some(m) = t[at..].find(&mid).map(|i| at + i) {
        let line_start = t[..m].rfind('\n').map_or(0, |i| i + 1);
        let Some(q) = t[line_start..m]
            .rfind("{ let qq = ")
            .map(|i| line_start + i)
        else {
            at = m + mid.len();
            continue;
        };
        let expr = &t[q + "{ let qq = ".len()..m];
        let rest = &t[m + mid.len()..];
        let Some((off, rest2)) = rest.split_once("i64, ") else {
            at = m + mid.len();
            continue;
        };
        let Some(rest3) = rest2.strip_prefix(&tail) else {
            at = m + mid.len();
            continue;
        };
        let Some(e) = rest3.find(&end_pat) else {
            at = m + mid.len();
            continue;
        };
        if !off.bytes().all(|c| c.is_ascii_digit()) || rest3[..e].contains('\n') {
            at = m + mid.len();
            continue;
        }
        let stmt_end = m + mid.len() + off.len() + "i64, ".len() + tail.len() + e + end_pat.len();
        if cond.is_empty() {
            cond = rest3[..e].to_string();
        }
        let Some(roff) = rebase(off) else {
            at = m + mid.len();
            continue;
        };
        let new = format!("{{ let qq = {expr}; {acc} = {acc}.set_slice({roff}i64, qq); }}");
        t.replace_range(q..stmt_end, &new);
        at = q + new.len();
    }
    // whole stores: `{ let nz = E.to_planes(&mut P, &mut X); xbp(s, B, nz); }`
    let tp = format!(".to_planes(&mut {p}, &mut {x}); xbp(s, {b}, nz); }}");
    let mut at = 0;
    while let Some(m) = t[at..].find(&tp).map(|i| at + i) {
        let line_start = t[..m].rfind('\n').map_or(0, |i| i + 1);
        let Some(q) = t[line_start..m]
            .rfind("{ let nz = ")
            .map(|i| line_start + i)
        else {
            at = m + tp.len();
            continue;
        };
        let expr = &t[q + "{ let nz = ".len()..m];
        if expr.contains(';') {
            at = m + tp.len();
            continue;
        }
        let new = format!("{{ {acc} = {expr}; }}");
        let end = m + tp.len();
        t.replace_range(q..end, &new);
        at = q + new.len();
    }
    // nothing else may name the planes, the bit or the variable's number
    let (byte, mask) = (b >> 3, 1u32 << (b & 7));
    let leaks = mentions(&t, p)
        || mentions(&t, x)
        || t.contains(&format!("xbp(s, {b},"))
        || t.contains(&format!("xbc(s, {b})"))
        || t.contains(&format!("s.xb[{byte}] & 0x{mask:x})"))
        || t.contains(&format!("qv{}", v.n))
        || t.contains(&format!("qx{}", v.n))
        || t.contains(&format!(".v{}", v.n));
    if leaks {
        return None;
    }
    // the local: loaded at the start, stored (planes and bit) in front of every return and at the end
    let (flush, decl) = match win {
        // the window alone: loaded with a select, stored with a part store and the bit update of a part store
        Some((lo, hi)) => (
            format!(
                "{{ let unk = carcilator_rt::native::qp::qput_pl(&mut {p}, &mut {x}, {qw}, {lo}i64, {acc}); if unk {{ xbp(s, {b}, true); }} else if {cond} {{ let nz = carcilator_rt::native::quad::plane_nz(&{x}); xbp(s, {b}, nz); }} }}\n",
                qw = v.qw
            ),
            format!(
                "let mut {acc}: {} = carcilator_rt::native::qp::qsel_pl{}(&{p}, &{x}, {}, {lo}i64);\n",
                qty(hi - lo),
                targs(hi - lo),
                v.qw
            ),
        ),
        None => (
            format!("{{ let nz = {acc}.to_planes(&mut {p}, &mut {x}); xbp(s, {b}, nz); }}\n"),
            format!(
                "let mut {acc}: {} = {}::from_planes(&{p}, &{x});\n",
                qty(v.qw),
                qpath(v.qw)
            ),
        ),
    };
    if win.is_some() && cond.is_empty() {
        return None;
    }
    let first = t.find('\n').map_or(0, |i| i + 1);
    t.insert_str(first, &decl);
    t = t.replace("\nreturn;\n", &format!("\n{flush}return;\n"));
    if !t.trim_end().ends_with("return;") {
        if !t.ends_with('\n') {
            t.push('\n');
        }
        t.push_str(&flush);
    }
    Some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body shaped like the generated four-state body of the I-cache read mux (284 bits, two parts, a whole store first).
    fn sample() -> String {
        let q = |off: u32, v: u32| {
            format!(
                "let v{v}: Qn<u128, 71> = carcilator_rt::native::qp::qsel_pl::<u128, 71>(&s.g7.qv31272, &s.g18.qx31272, 284, {off}i64);\n\
                 let w{v}: Qn<u128, 71> = v{v}.or(v{v});\n\
                 {{ let qq = w{v}; let unk = carcilator_rt::native::qp::qput_pl(&mut s.g7.qv31272, &mut s.g18.qx31272, 284, {off}i64, qq); if unk {{ xbp(s, 14975, true); }} else if ((s.xb[1871] & 0x80) as u64) != 0 {{ let nz = carcilator_rt::native::quad::plane_nz(&s.g18.qx31272); xbp(s, 14975, nz); }} }}\n"
            )
        };
        format!(
            "#[inline(never)]\nfn u0_5_s(s: &mut D0) {{\nuse carcilator_rt::native::qp::{{L, Qn}};\n\
             let v1: Qn<L<5>, 284> = Qn::<L<5>, 284>::raw(L([0x0u64; 5]), L([0x0u64; 5]));\n\
             {{ let nz = v1.to_planes(&mut s.g7.qv31272, &mut s.g18.qx31272); xbp(s, 14975, nz); }}\n{}{}\
             let l0: u32 = 2;\nreturn;\n}}\n",
            q(0, 4),
            q(71, 9)
        )
    }

    #[test]
    fn parts_and_a_whole_store_are_kept_in_a_local_and_stored_once() {
        let t = sample();
        let r = accumulate(&t, "u0_5");
        assert_ne!(r, t);
        assert!(r.contains("let mut qa31272: Qn<L<5>, 284> = Qn::<L<5>, 284>::from_planes(&s.g7.qv31272, &s.g18.qx31272);"));
        assert!(r.contains("qa31272 = v1;"));
        assert!(r.contains("qa31272 = qa31272.set_slice(71i64, qq);"));
        assert!(r.contains("qa31272.sel::<u128, 71>(0i64)"));
        // one store of the planes, in front of the return, and one bit update
        assert_eq!(r.matches("to_planes(&mut s.g7.qv31272").count(), 1);
        assert_eq!(r.matches("xbp(s, 14975").count(), 1);
        assert_eq!(
            r.matches("qput_pl").count() + r.matches("plane_nz").count(),
            0
        );
        let flush = r.find("qa31272.to_planes").unwrap();
        assert!(flush < r.find("return;").unwrap());
    }

    /// The same two-part body on a 2272-bit variable whose parts all lie in 284 bits: the local is the 284-bit window.
    #[test]
    fn a_narrow_window_of_a_wide_variable_is_the_local() {
        let t = sample()
            .replace("284, ", "2272, ")
            .replace("Qn<L<5>, 284>", "Qn<L<5>, 284>");
        // the whole store of the sample (`to_planes`) is a part store here
        let t = t.replace(
            "{ let nz = v1.to_planes(&mut s.g7.qv31272, &mut s.g18.qx31272); xbp(s, 14975, nz); }",
            "{ let qq = v1; let unk = carcilator_rt::native::qp::qput_pl(&mut s.g7.qv31272, &mut s.g18.qx31272, 2272, 568i64, qq); if unk { xbp(s, 14975, true); } else if ((s.xb[1871] & 0x80) as u64) != 0 { let nz = carcilator_rt::native::quad::plane_nz(&s.g18.qx31272); xbp(s, 14975, nz); } }",
        );
        let t = t.replace("0i64", "568i64").replace("71i64", "639i64");
        let r = accumulate(&t, "u0_5");
        assert_ne!(r, t);
        assert!(r.contains("let mut qa31272: Qn<L<5>, 284> = "), "{r}");
        assert!(
            r.contains("qsel_pl::<L<5>, 284>(&s.g7.qv31272, &s.g18.qx31272, 2272, 568i64)"),
            "{r}"
        );
        assert!(r.contains("qa31272.set_slice(71i64, qq)"), "{r}");
        assert!(r.contains("qa31272.sel::<u128, 71>(0i64)"), "{r}");
        assert_eq!(r.matches("qput_pl").count(), 1);
        assert_eq!(r.matches("xbp(s, 14975").count(), 2);
        let off = r.find("let mut qa31272").unwrap();
        assert!(r.find("qput_pl").unwrap() > off);
    }

    #[test]
    fn a_use_the_rewrite_does_not_know_keeps_the_body() {
        let t = sample();
        // a read by a dynamic offset, a call with the state, a closure, a second spelling of the variable
        let bad = [
            t.replace("284, 0i64);", "284, 0i64 + n);"),
            t.replace("let l0: u32 = 2;", "f0_3(s, 1);"),
            t.replace("let l0: u32 = 2;", "k.nba(Box::new(move |w| {}));"),
            t.replace("let l0: u32 = 2;", "let z = s.g7.v31272;"),
        ];
        for b in bad {
            assert_eq!(accumulate(&b, "u0_5"), b);
        }
    }
}
