// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The tier-S ceiling build (lane v10-ceil, `CARC_CEIL=<hot-unit file>`, generation time; `docs/spikes/v10-ceil.md`,
//! milestone M1 of `docs/design/fourstate-tiers.md`).
//!
//! A text pass over the finished source that approximates tier S of the tiered four-state design with INEXACT means, to
//! measure its cost ceiling. It is a measurement knob (off by default), not a shippable mode: the guards of the dual path
//! are made constants per function and nothing maintains the X-present bitmaps afterwards.
//!
//! * A cluster `dc<N>` is **hot** when its slow sequence `dc<N>_x` names a hot unit (a file of unit names `u<d>_<n>`).
//!   Its guarded `if xl(guard) { slow } else { fast }` becomes the slow branch alone, the guards inside (`s.xb[..]`,
//!   `xbw(&s.xb, ..)`, `s.cx[..]`) become "unknown bits present", the slow sequence is `#[inline(always)]` and calls the
//!   four-state bodies `u<d>_<n>_s` of its units directly, and those bodies are `#[inline(always)]` too (no call frame, no
//!   table indirection: run it with `CARC_NO_SSHARE=1`, which keeps every body a function of its own).
//! * Every other function takes "no unknown bits" constants. A cold cluster keeps only its fast branch.
//! * `xflip`, `xbp` do nothing and `xbc` is false: tier S does not maintain `xb`.
//!
//! Inexact: a fast body never clears the unknown plane of a variable that started as X, so a hot reader can see a stale
//! unknown bit (start the model with `--x-initial 0` to avoid it); an X reaching a cold variable is not detected.

use std::collections::HashSet;
use std::fmt::Write as _;

/// The hot units named by the file `CARC_CEIL` points to (`None` when the knob is off).
pub(crate) fn hot_units_from_env() -> Option<HashSet<String>> {
    let path = std::env::var_os("CARC_CEIL")?;
    if path.is_empty() {
        return None;
    }
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("CARC_CEIL {}: {e}", path.to_string_lossy()));
    Some(
        text.split_whitespace()
            .map(str::to_string)
            .collect::<HashSet<_>>(),
    )
}

/// What [`rewrite`] did.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stats {
    pub(crate) clusters: usize,
    pub(crate) hot_clusters: usize,
    pub(crate) hot_arms: usize,
    pub(crate) hot_unit_names_found: usize,
    pub(crate) bodies_inlined: usize,
    pub(crate) mixed_cold_units: usize,
}

/// One-line summary for the log.
pub(crate) fn describe(st: &Stats) -> String {
    let mut s = String::new();
    let _ = write!(
        s,
        "{} of {} clusters hot, {} hot clocked arms, {} hot unit names seen in the source, {} four-state bodies inlined, {} cold units inside hot clusters",
        st.hot_clusters,
        st.clusters,
        st.hot_arms,
        st.hot_unit_names_found,
        st.bodies_inlined,
        st.mixed_cold_units
    );
    s
}

/// `s.xb[<n>]` style constants for one kind of function.
#[derive(Clone, Copy)]
pub(crate) struct Consts {
    xb: &'static str,
    xbw: &'static str,
    cx: &'static str,
}
pub(crate) const HOT: Consts = Consts {
    xb: "0xffu8",
    xbw: "0xffff_ffff_ffff_ffffu64",
    cx: "1u8",
};
const COLD: Consts = Consts {
    xb: "0u8",
    xbw: "0u64",
    cx: "0u8",
};

pub(crate) fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Replace every `<prefix><digits>]` of `src` by `with`.
fn subst_index(src: &str, prefix: &str, with: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(i) = rest.find(prefix) {
        let after = &rest[i + prefix.len()..];
        let d = after.bytes().take_while(u8::is_ascii_digit).count();
        let boundary = i == 0 || !is_ident(rest.as_bytes()[i - 1]);
        if d > 0 && after.as_bytes().get(d) == Some(&b']') && boundary {
            out.push_str(&rest[..i]);
            out.push_str(with);
            rest = &after[d + 1..];
        } else {
            out.push_str(&rest[..i + prefix.len()]);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Replace `carcilator_rt::native::quad::xbw(&s.xb, <digits>)` by `with`.
fn subst_xbw(src: &str, with: &str) -> String {
    const P: &str = "carcilator_rt::native::quad::xbw(&s.xb, ";
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(i) = rest.find(P) {
        let after = &rest[i + P.len()..];
        let d = after.bytes().take_while(u8::is_ascii_digit).count();
        if d > 0 && after.as_bytes().get(d) == Some(&b')') {
            out.push_str(&rest[..i]);
            out.push_str(with);
            rest = &after[d + 1..];
        } else {
            out.push_str(&rest[..i + P.len()]);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// The guards of `t` as the constants `c`.
pub(crate) fn subst(t: &str, c: Consts) -> String {
    let t = subst_xbw(t, c.xbw);
    let t = subst_index(&t, "s.xb[", c.xb);
    subst_index(&t, "s.cx[", c.cx)
}

/// The position just after the delimiter closing the one at `open` (`(` or `{`); strings and chars of generated code
/// hold no unbalanced delimiter, so a plain depth count is enough.
pub(crate) fn close_of(b: &[u8], open: usize) -> Option<usize> {
    let (o, c) = match b[open] {
        b'(' => (b'(', b')'),
        b'{' => (b'{', b'}'),
        _ => return None,
    };
    let mut depth = 0usize;
    for (k, &x) in b.iter().enumerate().skip(open) {
        if x == o {
            depth += 1;
        } else if x == c {
            depth -= 1;
            if depth == 0 {
                return Some(k + 1);
            }
        }
    }
    None
}

/// `if carcilator_rt::native::quad::x[lh](<guard>) { A } else { B }` of a cluster function: the first one, as
/// `(start, end, A, B)` byte ranges' contents.
fn cluster_if(line: &str) -> Option<(usize, usize, &str, &str)> {
    let b = line.as_bytes();
    let (i, plen) = [
        "if carcilator_rt::native::quad::xl(",
        "if carcilator_rt::native::quad::xh(",
    ]
    .iter()
    .filter_map(|p| line.find(p).map(|i| (i, p.len())))
    .min()?;
    let gopen = i + plen - 1;
    let gend = close_of(b, gopen)?;
    let rest = &line[gend..];
    // ` != 0` was inside the call's parenthesis? the guard is `xl((..) != 0)`: the call closes right after
    let a0 = gend + rest.find('{')?;
    if !line[gend..a0].trim().is_empty() {
        return None;
    }
    let a1 = close_of(b, a0)?;
    let tail = &line[a1..];
    let e = tail.trim_start();
    if !e.starts_with("else") {
        return None;
    }
    let b0 = a1 + (tail.len() - e.len()) + e.find('{')?;
    let b1 = close_of(b, b0)?;
    Some((i, b1, &line[a0 + 1..a1 - 1], &line[b0 + 1..b1 - 1]))
}

/// The function name of a head line `[pub(crate)|pub] fn name(`.
pub(crate) fn fn_name(line: &str) -> Option<&str> {
    let l = line
        .strip_prefix("pub(crate) ")
        .or_else(|| line.strip_prefix("pub "))
        .unwrap_or(line);
    let r = l.strip_prefix("fn ")?;
    let e = r.bytes().take_while(|&c| is_ident(c)).count();
    (e > 0 && r[e..].starts_with('(')).then_some(&r[..e])
}

/// `u<d>_<n>` units named in `text` (a unit name is not followed by another identifier character but `_`+suffix is allowed).
pub(crate) fn unit_tokens(text: &str) -> Vec<&str> {
    let b = text.as_bytes();
    let mut v = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'u' && (i == 0 || !is_ident(b[i - 1])) {
            let mut j = i + 1;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 1 && j < b.len() && b[j] == b'_' {
                let k0 = j + 1;
                let mut k = k0;
                while k < b.len() && b[k].is_ascii_digit() {
                    k += 1;
                }
                if k > k0 {
                    v.push(&text[i..k]);
                    i = k;
                    continue;
                }
            }
        }
        i += 1;
    }
    v
}

/// `<digits>` after `prefix` when the whole of `name` is `prefix<digits>suffix`.
fn num_between(name: &str, prefix: &str, suffix: &str) -> Option<usize> {
    let r = name.strip_prefix(prefix)?.strip_suffix(suffix)?;
    (!r.is_empty() && r.bytes().all(|c| c.is_ascii_digit())).then(|| r.parse().ok())?
}

/// The unit of a unit function name `u<d>_<n>` + optional `_<suffix>`.
fn unit_of_fn(name: &str) -> Option<&str> {
    unit_tokens(name)
        .first()
        .copied()
        .filter(|u| name.starts_with(u))
}

/// `uD_U(s);` -> `uD_U_s(s);` in `seq` for the units of `has_s`.
fn wrappers_to_four_state(seq: &str, has_s: &HashSet<&str>) -> String {
    let mut out = String::with_capacity(seq.len() + 64);
    let mut last = 0;
    let b = seq.as_bytes();
    for u in unit_tokens(seq) {
        let start = u.as_ptr() as usize - seq.as_ptr() as usize;
        let end = start + u.len();
        if start >= last
            && has_s.contains(u)
            && seq[end..].starts_with("(s);")
            && (start == 0 || !is_ident(b[start - 1]))
        {
            out.push_str(&seq[last..end]);
            out.push_str("_s");
            last = end;
        }
    }
    out.push_str(&seq[last..]);
    out
}

/// Turn an `#[inline(never)]` attribute line (and a cold link section) into `#[inline(always)]`.
fn inline_always(attrs: &[&str]) -> String {
    let mut out = String::from("#[inline(always)]\n");
    for a in attrs {
        if !a.contains("inline(never)")
            && !a.contains("link_section")
            && !a.contains("inline(always)")
        {
            out.push_str(a);
            out.push('\n');
        }
    }
    out
}

/// The tier-S ceiling form of the finished source `src` for the units of `hot` (see the module doc).
pub(crate) fn rewrite(src: &str, hot: &HashSet<String>) -> (String, Stats) {
    let mut st = Stats::default();
    let lines: Vec<&str> = src.split('\n').collect();
    // items: [attribute lines] + head line + body, up to the next item start
    let mut starts: Vec<usize> = Vec::new(); // index of the first attribute/head line of each function item
    let mut head_of: Vec<usize> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let mut j = i;
        while j < lines.len() && lines[j].starts_with("#[") {
            j += 1;
        }
        if j < lines.len() && fn_name(lines[j]).is_some() {
            starts.push(i);
            head_of.push(j);
            i = j + 1;
        } else {
            i = j.max(i + 1);
        }
    }
    let n_items = starts.len();
    let item_end = |k: usize| {
        if k + 1 < n_items {
            starts[k + 1]
        } else {
            lines.len()
        }
    };
    let name_of = |k: usize| fn_name(lines[head_of[k]]).unwrap_or("");

    // the four-state bodies that exist, and the hot clusters
    let mut has_s: HashSet<&str> = HashSet::new();
    for k in 0..n_items {
        let nm = name_of(k);
        if let Some(u) = nm.strip_suffix("_s").and_then(unit_of_fn)
            && u.len() + 2 == nm.len()
        {
            has_s.insert(u);
        }
    }
    let with_x: HashSet<usize> = (0..n_items)
        .filter_map(|k| num_between(name_of(k), "dc", "_x"))
        .collect();
    let mut hot_cl: HashSet<usize> = HashSet::new();
    let mut inline_units: HashSet<String> = HashSet::new();
    let mut seen_hot: HashSet<String> = HashSet::new();
    let mut arm_hot: HashSet<usize> = HashSet::new();
    for k in 0..n_items {
        let nm = name_of(k);
        if let Some(c) = num_between(nm, "dc", "_x") {
            st.clusters += 1;
            let text = lines[head_of[k]..item_end(k)].join("\n");
            let us = unit_tokens(&text);
            let mut any = false;
            for u in &us {
                if hot.contains(*u) {
                    any = true;
                    seen_hot.insert((*u).to_string());
                }
            }
            if any {
                hot_cl.insert(c);
                st.hot_clusters += 1;
                for u in us {
                    inline_units.insert(u.to_string());
                    if !hot.contains(u) {
                        st.mixed_cold_units += 1;
                    }
                }
            }
        } else if let Some(c) = num_between(nm, "dc", "").filter(|c| !with_x.contains(c)) {
            // the slow sequence is inline in the guarded branch
            st.clusters += 1;
            let text = lines[head_of[k]..item_end(k)].join("\n");
            // (a cluster without a guard is one body: all its units count)
            let us = match cluster_if(&text) {
                Some((_, _, a, _)) => unit_tokens(a),
                None => unit_tokens(&text),
            };
            if us.iter().any(|u| hot.contains(*u)) {
                hot_cl.insert(c);
                st.hot_clusters += 1;
                for u in us {
                    if hot.contains(u) {
                        seen_hot.insert(u.to_string());
                    } else {
                        st.mixed_cold_units += 1;
                    }
                    inline_units.insert(u.to_string());
                }
            }
        } else if nm.starts_with("cra") {
            let text = lines[head_of[k]..item_end(k)].join("\n");
            let us = unit_tokens(&text);
            if us.iter().any(|u| hot.contains(*u)) {
                arm_hot.insert(k);
                st.hot_arms += 1;
                for u in us {
                    if hot.contains(u) {
                        seen_hot.insert(u.to_string());
                    }
                    inline_units.insert(u.to_string());
                }
            }
        }
    }
    st.hot_unit_names_found = seen_hot.len();

    let mut out = String::with_capacity(src.len());
    let mut cursor = 0usize; // next line not yet written
    for k in 0..n_items {
        // lines between items are kept verbatim
        for l in &lines[cursor..starts[k]] {
            out.push_str(l);
            out.push('\n');
        }
        let (a0, h, e) = (starts[k], head_of[k], item_end(k));
        cursor = e;
        let nm = name_of(k);
        let body = lines[h..e].join("\n");
        let attrs = &lines[a0..h];
        let plain = |out: &mut String, c: Consts, body: &str| {
            for a in attrs {
                out.push_str(a);
                out.push('\n');
            }
            out.push_str(&subst(body, c));
            out.push('\n');
        };
        if nm == "xflip" || nm == "xbp" {
            replace_body(&mut out, attrs, &lines[h..e], "{}");
        } else if nm == "xbc" {
            replace_body(&mut out, attrs, &lines[h..e], "{ false }");
        } else if let Some(c) = num_between(nm, "dc", "_x") {
            if hot_cl.contains(&c) {
                out.push_str(&inline_always(attrs));
                out.push_str(&subst(&wrappers_to_four_state(&body, &has_s), HOT));
                out.push('\n');
            } else {
                plain(&mut out, COLD, &body);
            }
        } else if let Some(c) = num_between(nm, "dc", "") {
            let hot_c = hot_cl.contains(&c);
            let nb = match cluster_if(&body) {
                Some((i0, i1, a, b)) => {
                    let keep = if hot_c {
                        wrappers_to_four_state(a, &has_s)
                    } else {
                        b.to_string()
                    };
                    format!("{}{{ {} }}{}", &body[..i0], keep, &body[i1..])
                }
                None if hot_c => wrappers_to_four_state(&body, &has_s),
                None => body.clone(),
            };
            plain(&mut out, if hot_c { HOT } else { COLD }, &nb);
        } else if let Some(u) = unit_of_fn(nm) {
            let suffix = &nm[u.len()..];
            let in_cluster = inline_units.contains(u);
            if suffix == "_s" && in_cluster {
                st.bodies_inlined += 1;
                out.push_str(&inline_always(attrs));
                out.push_str(&subst(&body, HOT));
                out.push('\n');
            } else {
                plain(
                    &mut out,
                    if in_cluster || hot.contains(u) {
                        HOT
                    } else {
                        COLD
                    },
                    &body,
                );
            }
        } else if nm.starts_with("cra") {
            plain(
                &mut out,
                if arm_hot.contains(&k) { HOT } else { COLD },
                &body,
            );
        } else {
            plain(&mut out, COLD, &body);
        }
    }
    for l in lines.get(cursor..).unwrap_or_default() {
        out.push_str(l);
        out.push('\n');
    }
    (zero_x_init(&out), st)
}

/// The initial value of every unknown plane field (`qx<N>: 0xffff..u64,` in the state constructor) made zero: the start of
/// tier S, where every variable the tier treats as cold is known (`CARC_CEIL_KEEP_XINIT=1` keeps the X start).
fn zero_x_init(src: &str) -> String {
    if std::env::var_os("CARC_CEIL_KEEP_XINIT").is_some() {
        return src.to_string();
    }
    let mut out = String::with_capacity(src.len());
    for l in src.split_inclusive('\n') {
        let t = l.trim_start();
        let is_init = t.starts_with("qx")
            && t[2..].bytes().take_while(u8::is_ascii_digit).count() > 0
            && t[2..]
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .starts_with(": ")
            && t.trim_end().ends_with(',');
        if !is_init {
            out.push_str(l);
            continue;
        }
        let mut rest = l;
        while let Some(i) = rest.find("0x") {
            out.push_str(&rest[..i + 2]);
            rest = &rest[i + 2..];
            let d = rest
                .bytes()
                .take_while(|c| c.is_ascii_hexdigit() || *c == b'_')
                .count();
            out.push('0');
            rest = &rest[d..];
        }
        out.push_str(rest);
    }
    out
}

/// Write the item with its body (between the first `{` of the head and its matching `}`) replaced by `new`.
fn replace_body(out: &mut String, attrs: &[&str], item: &[&str], new: &str) {
    for a in attrs {
        out.push_str(a);
        out.push('\n');
    }
    let text = item.join("\n");
    let b = text.as_bytes();
    // the head's `{`: the first one after the parameter list's closing parenthesis
    let Some(p) = text.find('(') else {
        out.push_str(&text);
        out.push('\n');
        return;
    };
    let Some(pe) = close_of(b, p) else {
        out.push_str(&text);
        out.push('\n');
        return;
    };
    let Some(open) = text[pe..].find('{').map(|o| pe + o) else {
        out.push_str(&text);
        out.push('\n');
        return;
    };
    let end = close_of(b, open).unwrap_or(text.len());
    out.push_str(&text[..open]);
    out.push_str(new);
    out.push_str(&text[end..]);
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hot(u: &[&str]) -> HashSet<String> {
        u.iter().map(|s| s.to_string()).collect()
    }

    const SRC: &str = "\
#[inline(never)]
pub(crate) fn dc1(s: &mut D0, k: &mut Kernel<World>) { let mut f0 = false; if carcilator_rt::native::quad::xl(((s.cx[7] as u64)) != 0) { let fx = dc1_x(s, k); f0 |= fx != 0; } else { if s.xb[3] & 1 != 0 { bail } fast1(s); } tail(s); }
#[inline(never)]
pub(crate) fn dc1_x(s: &mut D0, k: &mut Kernel<World>) -> u64 { u0_5(s); if ((s.cx[8] as u64)) != 0 { u0_6_qn(s); } else { u0_6_f(s); } 0 }
#[inline(never)]
pub(crate) fn dc2(s: &mut D0, k: &mut Kernel<World>) { if carcilator_rt::native::quad::xl(((s.cx[9] as u64)) != 0) { let fx = dc2_x(s, k); } else { fast2(s); } }
#[inline(never)]
pub(crate) fn dc2_x(s: &mut D0, k: &mut Kernel<World>) -> u64 { u0_9(s); 0 }
#[inline(never)]
#[unsafe(link_section = \".carc_cold\")]
pub fn u0_5_s(s: &mut D0) { xbp(s, 1, true); }
#[inline(never)]
#[unsafe(link_section = \".carc_cold\")]
pub fn u0_9_s(s: &mut D0) { }
#[inline(always)]
pub(crate) fn u0_9(s: &mut D0) {
if xl(carcilator_rt::native::quad::xbw(&s.xb, 4) & 0x8 != 0) { u0_9_s(s) } else { u0_9_f(s) }
}
pub fn xbp(s: &mut D0, b: usize, on: bool) {
    if (s.xb[b >> 3] != 0) != on { xflip(s, b, on); }
}
fn after() {}
";

    #[test]
    fn hot_cluster_is_slow_only_and_inline() {
        let (t, st) = rewrite(SRC, &hot(&["u0_5"]));
        assert_eq!((st.clusters, st.hot_clusters), (2, 1));
        let dc1 = t.lines().find(|l| l.contains("fn dc1(")).unwrap();
        assert!(
            dc1.contains("{  let fx = dc1_x(s, k); f0 |= fx != 0;  } tail(s);"),
            "{dc1}"
        );
        assert!(!dc1.contains("fast1"), "no fast copy: {dc1}");
        let dc1x = t.lines().find(|l| l.contains("fn dc1_x(")).unwrap();
        assert!(
            dc1x.contains("u0_5_s(s);"),
            "direct four-state call: {dc1x}"
        );
        assert!(
            dc1x.contains("if ((1u8 as u64)) != 0 { u0_6_qn"),
            "planes always: {dc1x}"
        );
        assert!(t.contains("#[inline(always)]\npub(crate) fn dc1_x"));
        assert!(t.contains("#[inline(always)]\npub fn u0_5_s"));
        assert!(!t.contains("link_section = \".carc_cold\")]\npub fn u0_5_s"));
    }

    #[test]
    fn cold_cluster_is_fast_only_without_guards() {
        let (t, _) = rewrite(SRC, &hot(&["u0_5"]));
        let dc2 = t.lines().find(|l| l.contains("fn dc2(")).unwrap();
        assert!(dc2.contains("{  fast2(s);  }"), "{dc2}");
        assert!(!dc2.contains("dc2_x") && !dc2.contains("xl("), "{dc2}");
        // a cold unit wrapper takes "no X"
        assert!(t.contains("xl(0u64 & 0x8 != 0)"), "{t}");
        // the cold body of u0_9 stays a plain function
        assert!(
            t.contains("#[inline(never)]\n#[unsafe(link_section = \".carc_cold\")]\npub fn u0_9_s")
        );
    }

    #[test]
    fn maintenance_is_neutered_and_xb_guards_of_hot_cluster_inline_fast_part_dropped() {
        let (t, _) = rewrite(SRC, &hot(&["u0_5"]));
        assert!(
            t.contains("pub fn xbp(s: &mut D0, b: usize, on: bool) {}"),
            "{t}"
        );
        assert!(t.contains("fn after() {}"));
        assert!(
            !t.contains("s.xb[3]"),
            "the dropped fast branch took its guard with it"
        );
    }

    #[test]
    fn x_planes_start_known() {
        let l = "                qx24479: [0xffffffffffffffffu64, 0xffu64],\n                qv1: 0xffu8,\n                qx7: 0x3fu8,\n";
        let t = zero_x_init(l);
        assert_eq!(
            t,
            "                qx24479: [0x0u64, 0x0u64],\n                qv1: 0xffu8,\n                qx7: 0x0u8,\n"
        );
    }

    #[test]
    fn if_else_shape_is_parsed() {
        let l = "x; if carcilator_rt::native::quad::xh((a) != 0) { A1 { n } } else { B1 } y;";
        let (i0, i1, a, b) = cluster_if(l).unwrap();
        assert_eq!(
            (&l[..i0], a.trim(), b.trim(), &l[i1..]),
            ("x; ", "A1 { n }", "B1", " y;")
        );
    }
}
