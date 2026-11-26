// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Four-state bodies specialised to the inputs that carry X (lane v11-xsub, `docs/spikes/v11-analysis.md` section 27).
//!
//! A unit's four-state body `u<d>_<n>_s` runs when any of its inputs holds an unknown bit, and then computes the unknown plane of
//! everything it writes from the planes of all its inputs. Where the X comes from a few inputs that hold it for good (BlackParrot's
//! dispatch packer: 3 uninitialised FP register reads of 33 inputs, every one of 4 M entries four-state, ~1600 instructions against
//! ~400 for the two-state body), most of that plane work is on planes that are zero.
//!
//! The pass gives such a body a copy in which the plane of every input outside the recorded X region reads as the
//! constant zero, so the compiler folds the plane logic that only they feed, and runs it at the top of `_s` when the X-present
//! bits of those inputs are clear:
//!
//! ```text
//! pub fn u0_7_s(s: &mut D0) { if (<X-present bits of the inputs outside the region>) == 0 { ...the copy...; return; } ...the body... }
//! ```
//!
//! Exactness: a clear X-present bit means a zero unknown plane, so on that branch the substituted planes hold the values they
//! read as. Only inputs are substituted: a variable the body writes (by assignment, compound assignment, `&mut`, or index store)
//! keeps its plane reads, and so does every variable without its own X-present bit or with a plane wider than [`MAX_LIMBS`]
//! words (a zero array literal would be copied). A body that calls anything but the bitmap update `xbp` and runtime functions
//! (a task or function body may read or write state the pass cannot see) is left as it is. `CARC_NO_XSUB=1` (generation time)
//! turns the pass off.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// The widest plane (in 64-bit words) the pass replaces by a literal zero.
const MAX_LIMBS: u32 = 16;

/// What [`specialise`] did.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stats {
    /// Four-state bodies seen.
    pub(crate) bodies: usize,
    /// Bodies given a specialised copy.
    pub(crate) specialised: usize,
    /// Input planes read as zero in the copies.
    pub(crate) planes: usize,
    /// Bodies left alone: a call out, no input outside the region, no region input.
    pub(crate) calls: usize,
    pub(crate) no_sub: usize,
    pub(crate) no_x: usize,
    /// Region input planes read as the constant the recording saw (`K` records), behind an equality test.
    pub(crate) konst: usize,
}

/// Is the pass on (a region is known, `CARC_NO_XSUB` unset)?
pub(crate) fn enabled() -> bool {
    std::env::var_os("CARC_NO_XSUB").is_none() && (rand_seed().is_some() || crate::xres::has_map())
}

/// A random region for the exactness tests: `CARC_XSUB_REGION=rand:<seed>`, or the tier fuzzer's `CARC_TIER_REGION=rand:<seed>`.
/// Any region is exact (the guard tests what the copy assumes), so a random one exercises both branches of every guard.
fn rand_seed() -> Option<u64> {
    ["CARC_XSUB_REGION", "CARC_TIER_REGION"]
        .iter()
        .find_map(|k| {
            std::env::var(k)
                .ok()?
                .strip_prefix("rand:")
                .map(|s| s.parse().unwrap_or(1))
        })
}

/// One plane access `s.[g<k>.]q<x|v><v>` at byte `at` of a body: the variable, whether it is the unknown plane, its text.
struct Access {
    at: usize,
    len: usize,
    var: usize,
    x: bool,
}

/// The plane accesses of a body.
fn accesses(body: &str) -> Vec<Access> {
    let b = body.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = body[i..].find("s.") {
        let at = i + off;
        i = at + 2;
        // the receiver must be the state `s` itself, not the tail of another identifier
        if at > 0 && (b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_' || b[at - 1] == b'.') {
            continue;
        }
        let mut j = at + 2;
        // an optional group field `g<k>.`
        if b.get(j) == Some(&b'g') {
            let mut k = j + 1;
            while k < b.len() && b[k].is_ascii_digit() {
                k += 1;
            }
            if k > j + 1 && b.get(k) == Some(&b'.') {
                j = k + 1;
            }
        }
        if b.get(j) != Some(&b'q') {
            continue;
        }
        let x = match b.get(j + 1) {
            Some(b'x') => true,
            Some(b'v') => false,
            _ => continue,
        };
        let mut k = j + 2;
        while k < b.len() && b[k].is_ascii_digit() {
            k += 1;
        }
        if k == j + 2
            || b.get(k)
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
        {
            continue;
        }
        let Ok(var) = body[j + 2..k].parse() else {
            continue;
        };
        out.push(Access {
            at,
            len: k - at,
            var,
            x,
        });
    }
    out
}

/// Does the access at `a` write its field (`&mut`, `=`, a compound assignment, an index store, a method that takes `&mut self`)?
fn is_write(body: &str, a: &Access) -> bool {
    if body[..a.at].trim_end().ends_with("&mut") {
        return true;
    }
    let mut rest = &body[a.at + a.len..];
    // skip index expressions `[..]`
    loop {
        let t = rest.trim_start();
        if let Some(r) = t.strip_prefix('[') {
            let mut depth = 1;
            let mut end = None;
            for (p, c) in r.char_indices() {
                match c {
                    '[' => depth += 1,
                    ']' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(p);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            match end {
                Some(e) => rest = &r[e + 1..],
                None => return true,
            }
        } else {
            rest = t;
            break;
        }
    }
    if rest.starts_with("==") {
        return false;
    }
    if rest.starts_with('=') {
        return true;
    }
    for op in ["|=", "&=", "^=", "+=", "-=", "<<=", ">>=", "*="] {
        if rest.starts_with(op) {
            return true;
        }
    }
    // a method call on the field itself may mutate it
    rest.starts_with('.')
}

/// Does the body call anything that may touch state behind the pass's back?
fn calls_out(body: &str) -> bool {
    for pat in ["(s)", "(s,", "(s ,", "(&mut s)", "(&mut *s"] {
        let mut from = 0;
        while let Some(off) = body[from..].find(pat) {
            let at = from + off;
            from = at + pat.len();
            // the callee's name
            let head = &body[..at];
            let name_start = head
                .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':'))
                .map_or(0, |p| p + 1);
            let name = &head[name_start..];
            if name == "xbp" || name.starts_with("carcilator_rt::") || name.is_empty() {
                continue;
            }
            return true;
        }
    }
    false
}

/// The offset in `body` (the text after a function head's `{`) of the `}` that closes that `{`: brackets counted, string literals,
/// char literals and comments skipped, a label or lifetime (`'l1: {`, `break 'l1`) taken as an identifier.
fn closing_brace(body: &str) -> Option<usize> {
    let b = body.as_bytes();
    let mut depth = 1usize;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'\'' => {
                // a char literal `'x'` / `'\n'`, else a label or lifetime
                if b.get(i + 1) == Some(&b'\\') {
                    i += 2;
                    while i < b.len() && b[i] != b'\'' {
                        i += 1;
                    }
                } else if b.get(i + 2) == Some(&b'\'') {
                    i += 2;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i += 1;
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The name `u<d>_<n>_s` and def `d` of a four-state body head line `pub fn u<d>_<n>_s(s: &mut D<d>) {`.
fn head(line: &str) -> Option<(&str, &str)> {
    let l = line
        .strip_prefix("pub(crate) ")
        .or_else(|| line.strip_prefix("pub "))
        .unwrap_or(line);
    let rest = l.strip_prefix("fn ")?;
    let end = rest.find("(s: &mut D")?;
    let full = &rest[..end];
    // the four-state body `_s` only. The plane-closed forms (`_q`, `_qn`, `_qx`, `_qc`) run inside the slow sequences, where an input
    // written earlier in the sequence does not have its X-present bit current yet: there a clear bit does not prove a zero plane (five
    // xspec tests lost an X under a random region; docs/spikes/v11-analysis.md section 28)
    let n = full.strip_suffix("_s")?;
    let digits = n.strip_prefix('u')?;
    let mut parts = digits.split('_');
    let d = parts.next()?;
    let u = parts.next()?;
    if parts.next().is_some()
        || d.is_empty()
        || u.is_empty()
        || !d.bytes().all(|b| b.is_ascii_digit())
        || !u.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    rest[end..].ends_with(") {").then_some((full, d))
}

/// The specialisation of one body (text between the head line and its closing `}` line): `(guard, specialised body, planes)`.
fn plan(
    body: &str,
    region: &dyn Fn(usize) -> bool,
    bit: &dyn Fn(usize) -> Option<(usize, u8)>,
    zero: &dyn Fn(usize) -> Option<String>,
    kconst: &dyn Fn(usize) -> Option<String>,
    st: &mut Stats,
) -> Option<(String, String, usize)> {
    if calls_out(body) {
        st.calls += 1;
        return None;
    }
    let acc = accesses(body);
    let written: BTreeSet<usize> = acc
        .iter()
        .filter(|a| is_write(body, a))
        .map(|a| a.var)
        .collect();
    // the input planes outside the region that can be read as zero, and the region inputs the recording saw with one constant plane
    let mut sub: BTreeMap<usize, String> = BTreeMap::new();
    let mut konst: BTreeMap<usize, (String, String)> = BTreeMap::new();
    let mut keeps_x = false;
    for a in acc.iter().filter(|a| a.x) {
        if written.contains(&a.var) {
            continue;
        }
        if region(a.var) {
            match kconst(a.var) {
                Some(k) => {
                    konst.insert(a.var, (body[a.at..a.at + a.len].to_string(), k));
                }
                None => keeps_x = true,
            }
            continue;
        }
        if bit(a.var).is_none() {
            keeps_x = true;
            continue;
        }
        match zero(a.var) {
            Some(z) => {
                sub.insert(a.var, z);
            }
            None => keeps_x = true,
        }
    }
    // nothing to fold, or (without constant planes) no X left for the copy to handle: the two-state body is that fast branch already
    if sub.is_empty() && konst.is_empty() {
        st.no_sub += 1;
        return None;
    }
    if !keeps_x && konst.is_empty() {
        st.no_x += 1;
        return None;
    }
    let mut bits: BTreeMap<usize, u8> = BTreeMap::new();
    for v in sub.keys() {
        let (byte, mask) = bit(*v)?;
        *bits.entry(byte).or_default() |= mask;
    }
    let mut cond: Vec<String> = Vec::new();
    if !bits.is_empty() {
        cond.push(format!("({}) == 0", crate::fast::bm_any("s", "xb", &bits)));
    }
    for (path, k) in konst.values() {
        cond.push(format!("{path} == {k}"));
    }
    st.konst += konst.len();
    let mut out = String::with_capacity(body.len());
    let mut last = 0;
    for a in acc.iter().filter(|a| a.x) {
        let lit = match (sub.get(&a.var), konst.get(&a.var)) {
            (Some(z), _) => z,
            (None, Some((_, k))) => k,
            _ => continue,
        };
        out.push_str(&body[last..a.at]);
        let _ = write!(out, "({lit})");
        last = a.at + a.len;
    }
    out.push_str(&body[last..]);
    Some((cond.join(" && "), out, sub.len()))
}

/// The literal of a plane type `t` (an unsigned integer or `[u64; k]`) holding the big-endian hex `hex`; `None` when it does not fit.
fn lit_of(t: &str, hex: &str) -> Option<String> {
    if hex.is_empty() || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let bits = |t: &str| -> Option<usize> {
        Some(match t {
            "u8" => 8,
            "u16" => 16,
            "u32" => 32,
            "u64" => 64,
            "u128" => 128,
            _ => return None,
        })
    };
    let h = hex.trim_start_matches('0');
    if let Some(b) = bits(t) {
        return (h.len() * 4 <= b).then(|| format!("0x{}{t}", if h.is_empty() { "0" } else { h }));
    }
    let k: usize = t.strip_prefix("[u64; ")?.strip_suffix(']')?.parse().ok()?;
    if k > MAX_LIMBS as usize || h.len() > 16 * k {
        return None;
    }
    let mut limbs = vec!["0x0u64".to_string(); k];
    let mut end = h.len();
    let mut i = 0;
    while end > 0 {
        let start = end.saturating_sub(16);
        limbs[i] = format!("0x{}u64", &h[start..end]);
        end = start;
        i += 1;
    }
    Some(format!("[{}]", limbs.join(", ")))
}

/// Give the four-state bodies of `text` their specialised copies.
pub(crate) fn specialise(text: &str) -> (String, Stats) {
    // the plane types from the state struct's field declarations (`    pub qx<v>: <type>,`)
    let mut ty: std::collections::HashMap<usize, String> = std::collections::HashMap::new();
    for l in text.lines() {
        let Some(r) = l.trim_start().strip_prefix("pub qx") else {
            continue;
        };
        let Some((v, rest)) = r.split_once(": ") else {
            continue;
        };
        if let (Ok(v), Some(t)) = (v.parse::<usize>(), rest.strip_suffix(',')) {
            ty.insert(v, t.trim().to_string());
        }
    }
    let zero = |v: usize| -> Option<String> { zero_of(ty.get(&v)?) };
    // `CARC_XSUB_K=1` (opt-in): region inputs read as their recorded constant plane. Measured slower on BlackParrot dhry (128.5 G vs
    // 126.1 G): most recorded constants are zero planes behind a set bit and the equality tests fail inside the evaluation
    // (docs/spikes/v11-analysis.md section 29). Not with a random region: the tests' region has no recording behind it.
    let kconst = |v: usize| -> Option<String> {
        if rand_seed().is_some() || std::env::var_os("CARC_XSUB_K").is_none() {
            return None;
        }
        lit_of(ty.get(&v)?, &crate::xres::kplane_of(v)?)
    };
    let seed = rand_seed();
    let region = move |v: usize| match seed {
        Some(s) => crate::tiers::rand_hot(s, v),
        None => crate::xres::is_x_region(v),
    };
    let bit = crate::fast::xb_byte_mask;
    specialise_with(text, &region, &bit, &zero, &kconst)
}

/// The zero literal of a plane type: an unsigned integer, or `[u64; k]` up to [`MAX_LIMBS`] words.
fn zero_of(t: &str) -> Option<String> {
    if matches!(t, "u8" | "u16" | "u32" | "u64" | "u128") {
        return Some(format!("0{t}"));
    }
    let k: u32 = t.strip_prefix("[u64; ")?.strip_suffix(']')?.parse().ok()?;
    (k <= MAX_LIMBS).then(|| format!("[0u64; {k}]"))
}

fn specialise_with(
    text: &str,
    region: &dyn Fn(usize) -> bool,
    bit: &dyn Fn(usize) -> Option<(usize, u8)>,
    zero: &dyn Fn(usize) -> Option<String>,
    kconst: &dyn Fn(usize) -> Option<String>,
) -> (String, Stats) {
    let mut st = Stats::default();
    let mut out = String::with_capacity(text.len() + text.len() / 16);
    let mut rest = text;
    while !rest.is_empty() {
        let line_end = rest.find('\n').map_or(rest.len(), |p| p + 1);
        let line = &rest[..line_end];
        let Some((name, _)) = head(line.trim_end_matches('\n')) else {
            out.push_str(line);
            rest = &rest[line_end..];
            continue;
        };
        // the body runs to the `}` that closes the head's `{` (a labelled block of the body closes on a line of its own too)
        let after = &rest[line_end..];
        let Some(close) = closing_brace(after).filter(|&c| after[c..].starts_with("}\n")) else {
            out.push_str(line);
            rest = after;
            continue;
        };
        let body = &after[..close];
        st.bodies += 1;
        // `CARC_XSUB_DEBUG=u<d>_<n>`: what the pass sees of one body's inputs
        if std::env::var("CARC_XSUB_DEBUG").is_ok_and(|v| v == name) {
            for a in accesses(body).iter().filter(|a| a.x) {
                eprintln!(
                    "carc-xsub: {name} v{} write={} region={} bit={:?} zero={:?}",
                    a.var,
                    is_write(body, a),
                    region(a.var),
                    bit(a.var),
                    zero(a.var)
                );
            }
        }
        out.push_str(line);
        if let Some((guard, spec, n)) = plan(body, region, bit, zero, kconst, &mut st) {
            st.specialised += 1;
            st.planes += n;
            // the copy is a block of the body itself (a function of its own is a name the crate split does not know)
            // (no line of its own for the closing brace: the text passes take a lone `}` line for the end of the function)
            let _ = write!(out, "if {guard} {{\n{spec}return; }}\n");
        }
        out.push_str(body);
        out.push_str("}\n");
        rest = &after[close + 2..];
    }
    (out, st)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> (String, Stats) {
        // variables 1 and 5 are in the region, 2 and 3 are not; 4 has no bitmap bit
        let region = |v: usize| v == 1 || v == 5;
        let bit = |v: usize| (v != 4).then_some((v / 8, 1u8 << (v % 8)));
        let zero = |_: usize| Some("0".to_string());
        // variable 5 is in the region with the constant plane 0x3
        let kconst = |v: usize| (v == 5).then(|| "0x3u8".to_string());
        specialise_with(src, &region, &bit, &zero, &kconst)
    }

    #[test]
    fn inputs_outside_the_region_read_as_zero_behind_their_bits() {
        let src = "pub fn u0_7_s(s: &mut D0) {\nlet a = Qn::<u8, 1>::raw(s.g1.qv1, s.g2.qx1);\nlet b = Qn::<u8, 1>::raw(s.g1.qv2, s.g2.qx2);\n{ let nz = a.or(b).to_planes(&mut s.g1.qv3, &mut s.g2.qx3); xbp(s, 3, nz); }\n}\n";
        let (t, st) = run(src);
        assert_eq!(st.specialised, 1, "{t}");
        assert_eq!(st.planes, 1, "{t}");
        // the guard tests variable 2's bit and enters the copy
        assert!(t.contains("if (((s.xb[0] & 0x4) as u64)) == 0 {\n"), "{t}");
        let (copy, orig) = t.split_at(t.find("return; }\n").unwrap());
        // the region input keeps its plane, the other input reads zero, the output plane is still written
        assert!(copy.contains("raw(s.g1.qv1, s.g2.qx1)"), "{copy}");
        assert!(copy.contains("raw(s.g1.qv2, (0))"), "{copy}");
        assert!(copy.contains("&mut s.g2.qx3"), "{copy}");
        // no lone `}` line before the body's own end
        assert_eq!(t.matches("\n}\n").count(), 1, "{t}");
        // the original body is still there after the guard
        assert!(orig.contains("raw(s.g1.qv2, s.g2.qx2)"), "{orig}");
    }

    #[test]
    fn written_variables_calls_and_unguardable_inputs_are_left_alone() {
        // the output read back before it is written keeps its plane
        let rmw = "pub fn u0_8_s(s: &mut D0) {\nlet q = Qn::<u8, 1>::from_planes(&s.g1.qv3, &s.g2.qx3);\nlet b = Qn::<u8, 1>::raw(s.g1.qv1, s.g2.qx1);\nlet c = Qn::<u8, 1>::raw(s.g1.qv2, s.g2.qx2);\n{ let nz = q.or(b).or(c).to_planes(&mut s.g1.qv3, &mut s.g2.qx3); xbp(s, 3, nz); }\n}\n";
        let (t, _) = run(rmw);
        let copy = &t[..t.find("return; }\n").unwrap()];
        assert!(copy.contains("from_planes(&s.g1.qv3, &s.g2.qx3)"), "{copy}");
        assert!(copy.contains("raw(s.g1.qv2, (0))"), "{copy}");
        // a call to a function body: no copy
        let call = "pub fn u0_9_s(s: &mut D0) {\nlet b = Qn::<u8, 1>::raw(s.g1.qv1, s.g2.qx1);\nlet c = Qn::<u8, 1>::raw(s.g1.qv2, s.g2.qx2);\nf12(s, b, c);\n}\n";
        assert_eq!(run(call).1.specialised, 0);
        // only inputs outside the region: the two-state body already is the fast branch
        let none = "pub fn u0_10_s(s: &mut D0) {\nlet c = Qn::<u8, 1>::raw(s.g1.qv2, s.g2.qx2);\n{ let nz = c.to_planes(&mut s.g1.qv3, &mut s.g2.qx3); xbp(s, 3, nz); }\n}\n";
        assert_eq!(run(none).1.specialised, 0);
        // an input without a bitmap bit cannot be guarded: it keeps its plane (and counts as X for the copy)
        let nobit = "pub fn u0_11_s(s: &mut D0) {\nlet a = Qn::<u8, 1>::raw(s.g1.qv4, s.g2.qx4);\nlet c = Qn::<u8, 1>::raw(s.g1.qv2, s.g2.qx2);\n{ let nz = a.or(c).to_planes(&mut s.g1.qv3, &mut s.g2.qx3); xbp(s, 3, nz); }\n}\n";
        let (t, st) = run(nobit);
        assert_eq!(st.specialised, 1);
        let copy = &t[..t.find("return; }\n").unwrap()];
        assert!(
            copy.contains("raw(s.g1.qv4, s.g2.qx4)") && copy.contains("raw(s.g1.qv2, (0))"),
            "{copy}"
        );
    }

    #[test]
    fn a_labelled_block_closing_on_its_own_line_is_not_the_end_of_the_body() {
        let src = "pub fn u0_13_s(s: &mut D0) {\nlet a = Qn::<u8, 1>::raw(s.g1.qv1, s.g2.qx1);\n'l1: {\nlet c = Qn::<u8, 1>::raw(s.g1.qv2, s.g2.qx2);\nif c.v == 0 { break 'l1 }\n{ let nz = a.or(c).to_planes(&mut s.g1.qv3, &mut s.g2.qx3); xbp(s, 3, nz); }\n}\nlet d = '}';\n}\npub fn after() {}\n";
        let (t, st) = run(src);
        assert_eq!(st.specialised, 1, "{t}");
        // the copy holds the whole body, the labelled block included, and the function still ends where it did
        let (copy, rest) = t.split_at(t.find("return; }\n").unwrap());
        assert!(
            copy.contains("raw(s.g1.qv2, (0))") && copy.contains("let d = '}';"),
            "{copy}"
        );
        assert!(
            rest.contains("raw(s.g1.qv2, s.g2.qx2)")
                && rest.ends_with("let d = '}';\n}\npub fn after() {}\n"),
            "{rest}"
        );
        assert_eq!(t.matches('{').count(), t.matches('}').count() - 2, "{t}");
    }

    #[test]
    fn a_region_input_with_a_constant_plane_reads_the_constant_behind_an_equality_test() {
        // only region inputs: one with a constant plane (5), none outside the region
        let src = "pub fn u0_15_s(s: &mut D0) {\nlet a = Qn::<u8, 2>::raw(s.g1.qv5, s.g2.qx5);\n{ let nz = a.not().to_planes(&mut s.g1.qv3, &mut s.g2.qx3); xbp(s, 3, nz); }\n}\n";
        let (t, st) = run(src);
        assert_eq!((st.specialised, st.konst), (1, 1), "{t}");
        assert!(t.contains("if s.g2.qx5 == 0x3u8 {\n"), "{t}");
        assert!(
            t.contains("raw(s.g1.qv5, (0x3u8))") && t.contains("raw(s.g1.qv5, s.g2.qx5)"),
            "{t}"
        );
        // with an input outside the region as well: both tests
        let src2 = "pub fn u0_16_s(s: &mut D0) {\nlet a = Qn::<u8, 2>::raw(s.g1.qv5, s.g2.qx5);\nlet c = Qn::<u8, 2>::raw(s.g1.qv2, s.g2.qx2);\n{ let nz = a.or(c).to_planes(&mut s.g1.qv3, &mut s.g2.qx3); xbp(s, 3, nz); }\n}\n";
        let (t2, _) = run(src2);
        assert!(
            t2.contains("if (((s.xb[0] & 0x4) as u64)) == 0 && s.g2.qx5 == 0x3u8 {\n"),
            "{t2}"
        );
    }

    #[test]
    fn plane_literals() {
        assert_eq!(lit_of("u8", "ff").as_deref(), Some("0xffu8"));
        assert_eq!(lit_of("u8", "1ff"), None);
        assert_eq!(lit_of("u64", "0").as_deref(), Some("0x0u64"));
        assert_eq!(
            lit_of("[u64; 2]", "3ffffffffffffffff").as_deref(),
            Some("[0xffffffffffffffffu64, 0x3u64]")
        );
        assert_eq!(
            lit_of("[u64; 2]", "1000000000000000000000000000000000"),
            None
        );
    }

    #[test]
    fn plane_zero_literals() {
        assert_eq!(zero_of("u8").as_deref(), Some("0u8"));
        assert_eq!(zero_of("[u64; 6]").as_deref(), Some("[0u64; 6]"));
        assert_eq!(zero_of("[u64; 4096]"), None);
        assert_eq!(zero_of("[[u64; 2]; 64]"), None);
    }

    #[test]
    fn index_stores_and_compound_assignments_are_writes() {
        let src = "pub fn u0_12_s(s: &mut D0) {\nlet a = Qn::<u8, 1>::raw(s.g1.qv1, s.g2.qx1);\nlet c = Qn::<u8, 1>::raw(s.g1.qv2, s.g2.qx2);\ns.g2.qx2[3] = 0;\ns.g2.qx5 |= a.u;\nlet d = s.g2.qx5 == 0;\n}\n";
        let (t, st) = run(src);
        // 2 is written by an index store and 5 by `|=`: nothing to fold
        assert_eq!(st.specialised, 0, "{t}");
    }
}
