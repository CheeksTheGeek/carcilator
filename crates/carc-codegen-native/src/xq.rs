// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Plane-closed units in the guarded slow sequence (lane v9-bp4s).
//!
//! A cluster whose guard fires runs its slow sequence: every unit of the cluster through its entry `u<d>_<u>` (test the unknown
//! planes of what the unit reads, call the four-state body `_s` or run the fast body `_f`). In BlackParrot at the LRM default 32 % of
//! the 280 M cluster runs of a cmark iteration are slow, and the units that run in them are almost all *plane-closed*: selects,
//! concatenations, replications and bitwise operators over variables at known positions (the bit plumbing of `bsg_encode_one_hot`,
//! `bsg_mux_one_hot`, struct field copies). For those the four-state body is a straight line of a few operations over the two planes
//! of each operand, valid for every input (LRM 11.4: the operator tables; a select or concatenation copies the unknown and the
//! high-impedance bits it covers, 11.4.12; no operation of the class creates an unknown bit from known ones), so the entry test (one
//! masked load and a branch per unit, mispredicted whenever the guard of its neighbour differs), the call and its frame
//! (`_s` is out of line) buy nothing: the slow sequence runs the unit's body unconditionally and inline (`u<d>_<u>_q`), where the
//! compiler also merges the plane loads of units that read the same variable. On known inputs the body gives the known result with a
//! zero unknown plane, which is what the fast body stores (the contract of a dual unit), so the choice of the test was only ever a cost
//! decision.
//!
//! The rule is static (the form of the four-state body, no profile). `CARC_NO_XQ=1` (generation time) leaves it out;
//! `CARC_XQ_UNSAFE=1` (generation time, UNSOUND, for the reducer that proves it sees the defect) runs the fast body instead in the
//! slow sequence of an eligible unit, `CARC_XQ_UNSAFE=notail` leaves out the bitmap maintenance at the end of a run; `CARC_NO_XQ_RUNS=1`
//! keeps the maintenance in each unit (no separate tail).

/// Is the rule on?
pub(crate) fn enabled() -> bool {
    std::env::var_os("CARC_NO_XQ").is_none()
}

/// The unsound variants (the reducer's proof that it sees the defect): `1` runs the fast body in the slow sequence, `notail` leaves
/// out the bitmap maintenance at the end of a run.
pub(crate) fn unsafe_variant() -> bool {
    std::env::var("CARC_XQ_UNSAFE").is_ok_and(|v| v != "notail")
}

fn no_tail() -> bool {
    std::env::var("CARC_XQ_UNSAFE").is_ok_and(|v| v == "notail")
}

/// Most characters of a four-state body that is inlined once more into every slow sequence that holds the unit.
const MAX_BODY: usize = 1200;

/// Methods of `Qn` that compute both planes of the result from the planes of the operands bit by bit (or select, place, replicate).
const METHODS: &[&str] = &[
    "sel",
    "set_slice",
    "put",
    "and",
    "or",
    "not",
    "xor",
    "xnor",
    "rep",
    "red_or",
    "red_and",
    "red_xor",
    "ext",
];

/// Paths (`Qn::<..>::raw`, `qp::qsel_pl`) and plain calls that read or write a plane of a variable.
const PATHS: &[&str] = &["raw", "zero", "qsel_pl", "qput_pl", "plane_nz", "xbp"];

/// Is `slow` (the text of the four-state body function of a unit) a straight line of plane-closed operations?
pub(crate) fn eligible(slow: &str, name: &str) -> bool {
    if !enabled() || slow.len() > MAX_BODY + 400 {
        return false;
    }
    // one function, no loop, no branch but the unknown-plane tail of a store
    if slow.matches("fn ").count() != 1
        || [
            "for ", "while ", "loop ", "match ", "return ", "break", "unsafe",
        ]
        .iter()
        .any(|k| slow.replace("return;\n}", "").contains(k))
        || slow.matches("if ").count() > 3
        || slow.matches("else").count() > 1
    {
        return false;
    }
    let head = format!("pub fn {name}(");
    let Some(i) = slow.find(&head) else {
        return false;
    };
    let body = &slow[i..];
    if body.len() > MAX_BODY {
        return false;
    }
    // every call is on the list
    let bytes = body.as_bytes();
    let mut k = 0;
    let mut calls = 0usize;
    while k < bytes.len() {
        if bytes[k] == b'(' {
            // the identifier before the parenthesis (skipping a turbofish `::<..>`)
            let mut e = k;
            if e > 0 && bytes[e - 1] == b'>' {
                let mut depth = 0i32;
                while e > 0 {
                    e -= 1;
                    match bytes[e] {
                        b'>' => depth += 1,
                        b'<' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                // `::` before the `<`
                e = e.saturating_sub(2);
            }
            let mut b = e;
            while b > 0 && (bytes[b - 1].is_ascii_alphanumeric() || bytes[b - 1] == b'_') {
                b -= 1;
            }
            let id = &body[b..e];
            let after_dot = b > 0 && bytes[b - 1] == b'.';
            let ok = if id.is_empty() {
                true // a parenthesised expression
            } else if after_dot {
                METHODS.contains(&id)
            } else {
                PATHS.contains(&id) || id == name || id.starts_with("u")
            };
            if !ok && !id.is_empty() {
                // casts and tuple types `(u8, u8)`, `fn name(`
                if !matches!(id, "fn" | "Qn" | "L") && id != name {
                    return false;
                }
            }
            calls += 1;
        }
        k += 1;
    }
    calls > 0
}

/// The four-state body split at its unknown-bitmap maintenance: `(core, tail, id)` where `core` is the text of the function without the
/// final `xbp` statement(s), `tail` the statement `{ let nz = <plane test>; xbp(s, <id>, nz); }` and `id` the bitmap bit it maintains.
/// `None` when the body does not end in one of the two forms the emitter writes (a plain store, a store through `qput_pl`).
fn split_tail(slow: &str) -> Option<(String, String, usize)> {
    let n = slow.matches("xbp(s, ").count();
    // the form of a whole or small store: `{ let nz = EXPR; xbp(s, ID, nz); }` (one call), or of a part store through `qput_pl`:
    // `if unk { xbp(s, ID, true); } else if COND { let nz = EXPR; xbp(s, ID, nz); }` (two calls with the same id)
    let last = slow.rfind("xbp(s, ")?;
    let id_txt = &slow[last + 7..];
    let id: usize = id_txt[..id_txt.find(',')?].trim().parse().ok()?;
    let nz_at = slow[..last].rfind("let nz = ")?;
    let expr = &slow[nz_at + 9..slow[nz_at..].find("; xbp(")? + nz_at];
    let close = last + slow[last..].find("nz); }")? + "nz); }".len();
    let tail = format!("{{ let nz = {expr}; xbp(s, {id}, nz); }}");
    let (from, to) = match n {
        1 => (slow[..nz_at].rfind('{')?, close),
        2 => {
            let first = slow.find("xbp(s, ")?;
            if !slow[first..].starts_with(&format!("xbp(s, {id}, true);")) {
                return None;
            }
            (slow[..first].rfind("if unk {")?, close)
        }
        _ => return None,
    };
    // the removed text must be exactly the statement (no code of the body after it but the closing braces and the return)
    let rest = slow[to..].trim_start();
    if !rest.starts_with("}")
        || slow[from..to].matches("let unk").count() != 0
        || !rest.contains("return;")
    {
        return None;
    }
    let core = format!("{}{}", &slow[..from], &slow[to..]);
    Some((core, tail, id))
}

/// What the rewrite of a slow sequence needs to know of a unit with an inline body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Info {
    /// The bitmap bit its tail maintains (`None`: the body has no separate tail).
    pub tail: Option<usize>,
}

/// The inline copies of the four-state body of `name`: `<name>_q` (the whole body) and, when its bitmap maintenance can be split off,
/// `<name>_qn` (the planes only) and `<name>_qx` (the bitmap maintenance), so that a run of units of a slow sequence keeps the planes in
/// registers and maintains each bitmap bit once at the end of the run. The first line is a comment that [`info_of`] reads back.
pub(crate) fn inline_copy(slow: &str, name: &str) -> Option<String> {
    let head = format!("pub fn {name}(");
    let i = slow.find(&head)?;
    let body = &slow[i..];
    let split = if std::env::var_os("CARC_NO_XQ_RUNS").is_some() {
        None
    } else {
        split_tail(body)
    };
    let attrs = "#[allow(unused_variables, unused_assignments, unused_mut)]\n#[inline(always)]\n";
    match split {
        Some((core, tail, id)) => {
            let qn = core.replacen(&head, &format!("pub fn {name}_qn("), 1);
            Some(format!(
                "//XQ tail={id}\n{attrs}{qn}\n{attrs}pub fn {name}_qx(s: &mut D0) {{\n{tail}\n}}\n{attrs}pub fn {name}_q(s: &mut D0) {{\n{name}_qn(s);\n{name}_qx(s);\n}}\n"
            ))
        }
        None => Some(format!(
            "//XQ tail=-\n{attrs}{}",
            body.replacen(&head, &format!("pub fn {name}_q("), 1)
        )),
    }
}

/// The [`Info`] of unit `name` from the text its entry was emitted with (`None`: no inline body).
pub(crate) fn info_of(text: &str, name: &str) -> Option<Info> {
    if !text.contains(&format!("pub fn {name}_q(")) {
        return None;
    }
    // the comment line of the copy that holds `_q(`: the last `//XQ` before it
    let at = text.find(&format!("pub fn {name}_q("))?;
    let c = text[..at].rfind("//XQ ")?;
    let line = text[c..].lines().next()?;
    let tail = line
        .split("tail=")
        .nth(1)
        .and_then(|t| t.trim().parse::<usize>().ok());
    Some(Info { tail })
}

/// The slow sequence `seq` with the calls `u<tdef>_<n>(s);` of the units that `info` knows replaced by their inline bodies. A run of
/// consecutive such calls (blanks between) becomes one test of the unknown planes of everything the run's units read (`guard`, the
/// union of their entry tests) and two arms: with an unknown bit among the inputs, the planes-only bodies of the units back to back
/// (the planes stay in registers) and then one bitmap maintenance per bitmap bit the run touched (the last unit's tail of each; the
/// units read planes, not bits, and the maintenance comes before the next statement that could read a bit: the end of the run);
/// otherwise the fast bodies, as the unit entries would have run them one by one (the contract of a dual unit: on known inputs the
/// fast body and the four-state body give the same result).
pub(crate) fn rewrite_seq(
    seq: &str,
    tdef: usize,
    info: &dyn Fn(usize) -> Option<Info>,
    guard: &dyn Fn(&[usize]) -> String,
) -> String {
    let b = seq.as_bytes();
    let prefix = format!("u{tdef}_");
    let mut out = String::with_capacity(seq.len() + seq.len() / 8);
    let mut i = 0usize;
    // a call at `p`: its unit number and the end of the call (after `;`), when `seq[p..]` is `u<tdef>_<n>(s);`
    let call_at = |p: usize| -> Option<(usize, usize)> {
        if p > 0 && (b[p - 1].is_ascii_alphanumeric() || b[p - 1] == b'_') {
            return None;
        }
        let rest = seq.get(p..)?.strip_prefix(prefix.as_str())?;
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 || !rest[digits..].starts_with("(s);") {
            return None;
        }
        let n: usize = rest[..digits].parse().ok()?;
        Some((n, p + prefix.len() + digits + "(s);".len()))
    };
    let mut copied = 0usize;
    while i < b.len() {
        if b[i] != b'u' {
            i += 1;
            continue;
        }
        let Some((n, mut end)) = call_at(i) else {
            i += 1;
            continue;
        };
        let Some(first) = info(n) else {
            i += 1;
            continue;
        };
        let mut run: Vec<(usize, Info)> = vec![(n, first)];
        loop {
            let mut q = end;
            while q < b.len() && (b[q] == b' ' || b[q] == b'\n') {
                q += 1;
            }
            match call_at(q) {
                Some((m, e2)) if info(m).is_some() => {
                    run.push((m, info(m).unwrap_or(first)));
                    end = e2;
                }
                _ => break,
            }
        }
        out.push_str(&seq[copied..i]);
        let units: Vec<usize> = run.iter().map(|r| r.0).collect();
        let fast: String = units
            .iter()
            .map(|m| format!("{prefix}{m}_f(s); "))
            .collect();
        if unsafe_variant() {
            out.push_str(&fast);
        } else {
            let mut q = String::new();
            let mut tails: Vec<(usize, usize)> = Vec::new(); // (bitmap bit, unit) in order of first appearance, last unit wins
            for (m, inf) in &run {
                if let Some(id) = inf.tail {
                    let _ = std::fmt::Write::write_fmt(&mut q, format_args!("{prefix}{m}_qn(s); "));
                    match tails.iter_mut().find(|t| t.0 == id) {
                        Some(t) => t.1 = *m,
                        None => tails.push((id, *m)),
                    }
                } else {
                    // no separate tail: the whole body, which maintains its bit itself (any earlier deferred bit of the run is
                    // maintained first: the body may read it)
                    for (_, u) in tails.drain(..) {
                        let _ =
                            std::fmt::Write::write_fmt(&mut q, format_args!("{prefix}{u}_qx(s); "));
                    }
                    let _ = std::fmt::Write::write_fmt(&mut q, format_args!("{prefix}{m}_q(s); "));
                }
            }
            for (_, u) in tails {
                if !no_tail() {
                    let _ = std::fmt::Write::write_fmt(&mut q, format_args!("{prefix}{u}_qx(s); "));
                }
            }
            let g = guard(&units);
            if g.is_empty() {
                out.push_str(&q);
            } else {
                let _ = std::fmt::Write::write_fmt(
                    &mut out,
                    format_args!("if {g} {{ {q}}} else {{ {fast}}} "),
                );
            }
        }
        i = end;
        copied = end;
    }
    out.push_str(&seq[copied..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_select_and_a_store_are_plane_closed_and_arithmetic_is_not() {
        let sel = "pub fn u0_1(s: &mut D0) {\nuse carcilator_rt::native::qp::{L, Qn};\nlet v0: Qn<u32, 32> = Qn::<u32, 32>::raw(s.g7.qv18580, s.g20.qx18580);\nlet v3: Qn<u8, 2> = v0.sel::<u8, 2>(2i64);\n{ let q = v3; s.g7.qv18588 = q.v; s.g20.qx18588 = q.u; { let nz = s.g20.qx18588 != 0; xbp(s, 4262, nz); } }\nreturn;\n}\n";
        assert!(eligible(sel, "u0_1"), "a select is plane-closed");
        let add = sel.replace(".sel::<u8, 2>(2i64)", ".add(v0)");
        assert!(!eligible(&add, "u0_1"), "an addition is not");
        let lp = sel.replace("let v3", "for i in 0..4 {} let v3");
        assert!(!eligible(&lp, "u0_1"), "a loop is not");
    }

    #[test]
    fn the_bitmap_maintenance_is_split_off_and_a_run_maintains_each_bit_once() {
        let sel = "pub fn u0_1(s: &mut D0) {\nuse carcilator_rt::native::qp::{L, Qn};\nlet v0: Qn<u32, 32> = Qn::<u32, 32>::raw(s.g7.qv18580, s.g20.qx18580);\nlet v3: Qn<u8, 2> = v0.sel::<u8, 2>(2i64);\n{ let q = v3; s.g7.qv18588 = q.v; s.g20.qx18588 = q.u; { let nz = s.g20.qx18588 != 0; xbp(s, 4262, nz); } }\nreturn;\n}\n";
        let (core, tail, id) = split_tail(sel).expect("a plain store splits");
        assert_eq!(id, 4262);
        assert!(!core.contains("xbp(") && core.contains("return;"), "{core}");
        assert_eq!(tail, "{ let nz = s.g20.qx18588 != 0; xbp(s, 4262, nz); }");
        let put = "pub fn u0_2(s: &mut D0) {\nlet v9 = 1;\n{ let qq = v9; let unk = qput_pl(&mut s.g11.qv1, &mut s.g21.qx1, 1024, 544i64, qq); if unk { xbp(s, 6575, true); } else if ((s.xb[821] & 0x80) as u64) != 0 { let nz = plane_nz(&s.g21.qx1); xbp(s, 6575, nz); } }\nreturn;\n}\n";
        let (core, tail, id) = split_tail(put).expect("a part store splits");
        assert_eq!(id, 6575);
        assert!(!core.contains("xbp(") && core.contains("let unk"), "{core}");
        assert!(tail.contains("plane_nz(&s.g21.qx1)"));
        // two units of one variable: one maintenance
        let info = |n: usize| {
            (n == 5 || n == 6 || n == 7).then_some(Info {
                tail: Some(if n == 7 { 9 } else { 4 }),
            })
        };
        let g = |u: &[usize]| format!("T{}", u.len());
        let out = rewrite_seq(
            "a(s); u0_5(s); u0_6(s);  u0_7(s); u0_8(s); u0_9(s);",
            0,
            &info,
            &g,
        );
        assert_eq!(
            out,
            "a(s); if T3 { u0_5_qn(s); u0_6_qn(s); u0_7_qn(s); u0_6_qx(s); u0_7_qx(s); } else { u0_5_f(s); u0_6_f(s); u0_7_f(s); }  u0_8(s); u0_9(s);"
        );
        // a boundary: `xu0_5(s);` is not a call of unit 5
        assert_eq!(rewrite_seq("xu0_5(s);", 0, &info, &g), "xu0_5(s);");
    }
}
