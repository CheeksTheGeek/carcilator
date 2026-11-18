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
    let Some(path) = std::env::var_os("CARC_CEIL").filter(|p| !p.is_empty()) else {
        return region_knob().then(HashSet::new);
    };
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
    /// v10-light: hot variables (written by a hot unit body), cold units run as `_f` in hot clusters, flattened guard groups,
    /// dropped unknown-plane snapshot/compares, and unknown-plane loads folded to zero.
    pub(crate) hot_vars: usize,
    pub(crate) demixed_units: usize,
    pub(crate) flattened_groups: usize,
    pub(crate) dropped_compares: usize,
    pub(crate) folded_reads: usize,
    /// v10-light2: hot variables made cold because the recording never saw them unknown (`CARC_CEIL_HOTX`).
    pub(crate) hotx_dropped: usize,
    /// v10-light2: stores of the unknown plane of a cold variable dropped (`CARC_CEIL_STORE`).
    pub(crate) folded_stores: usize,
    /// v10-light2: hot-list units that touch no hot variable and run as cold units (`CARC_CEIL_DEMOTE`).
    pub(crate) demoted_hot: usize,
}

/// The v10-light knobs (generation time, both off by default; they refine the ceiling build, they do not make it exact).
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Light {
    /// `CARC_CEIL_DEMIX=1`: inside a hot cluster, a cold unit whose outputs no hot unit writes runs its two-state `_f` body
    /// and the cluster does not snapshot or compare the unknown plane of those outputs.
    pub(crate) demix: bool,
    /// `CARC_CEIL_FOLD=1`: in the bodies of hot units, a read of the unknown plane of a variable no hot unit writes is the
    /// constant zero (tier S invariant: a cold variable is X-free), so the operators fold to their value forms.
    pub(crate) fold: bool,
    /// `CARC_CEIL_STORE=1` (lane v10-light2): in the same bodies, the store of the unknown plane of a variable no hot unit writes
    /// is dropped (value-only stores: `to_planes_v`, `qput_v`).
    pub(crate) store: bool,
}

impl Light {
    pub(crate) fn from_env() -> Light {
        let on = |k: &str| std::env::var_os(k).is_some_and(|v| !v.is_empty() && v != "0");
        Light {
            demix: on("CARC_CEIL_DEMIX"),
            fold: on("CARC_CEIL_FOLD"),
            store: on("CARC_CEIL_STORE"),
        }
    }
    fn any(self) -> bool {
        self.demix || self.fold || self.store
    }
}

/// One-line summary for the log.
pub(crate) fn describe(st: &Stats) -> String {
    let mut s = String::new();
    let _ = write!(
        s,
        "{} of {} clusters hot, {} hot clocked arms, {} hot unit names seen in the source, {} four-state bodies inlined, {} cold units inside hot clusters; light: {} hot vars, {} cold units demixed, {} guard groups flattened, {} unknown-plane compares dropped, {} unknown-plane reads folded, {} hot vars dropped (HOTX), {} unknown-plane stores dropped, {} hot units demoted",
        st.hot_clusters,
        st.clusters,
        st.hot_arms,
        st.hot_unit_names_found,
        st.bodies_inlined,
        st.mixed_cold_units,
        st.hot_vars,
        st.demixed_units,
        st.flattened_groups,
        st.dropped_compares,
        st.folded_reads,
        st.hotx_dropped,
        st.folded_stores,
        st.demoted_hot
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
        b'[' => (b'[', b']'),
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

/// The position of the delimiter opening the `}` at `close`.
fn open_of(b: &[u8], close: usize) -> Option<usize> {
    if b.get(close) != Some(&b'}') {
        return None;
    }
    let mut depth = 0usize;
    for k in (0..=close).rev() {
        if b[k] == b'}' {
            depth += 1;
        } else if b[k] == b'{' {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

/// `s.g<d>.` / `s.` chain ending just before byte `pos` (the `.` of `.qx<N>`): the start of the expression `s.g<d>.qx<N>`.
pub(crate) fn expr_start(text: &str, pos: usize) -> usize {
    let strip = |s: &str| {
        s.len()
            - s.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_')
                .len()
    };
    let mut e = pos;
    e -= strip(&text[..e]);
    if text[..e].ends_with('.') {
        e -= 1;
        e -= strip(&text[..e]);
    }
    e
}

/// Is the reference `.qx<N>` / `.nx<N>` at `pos..end` of `text` a store (`= `, `[..] = `, or `&mut` argument)?
fn is_write_ref(text: &str, pos: usize, end: usize) -> bool {
    let b = text.as_bytes();
    let mut k = end;
    while k < b.len() && b[k] == b' ' {
        k += 1;
    }
    if k < b.len()
        && b[k] == b'['
        && let Some(c) = close_of(b, k)
    {
        k = c;
        while k < b.len() && b[k] == b' ' {
            k += 1;
        }
    }
    if k < b.len() && b[k] == b'=' && b.get(k + 1) != Some(&b'=') {
        return true;
    }
    text[..expr_start(text, pos)].ends_with("&mut ")
}

/// Every `.<tag><digits>` of `text` (`tag` is `qx` or `nx`): `(id, position of the dot, end, is a store)`.
pub(crate) fn plane_refs(text: &str, tag: &str) -> Vec<(u32, usize, usize, bool)> {
    let pat = format!(".{tag}");
    let b = text.as_bytes();
    let mut v = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find(&pat) {
        let pos = from + i;
        let d0 = pos + pat.len();
        let mut e = d0;
        while e < b.len() && b[e].is_ascii_digit() {
            e += 1;
        }
        from = e.max(d0);
        if e == d0 || (e < b.len() && is_ident(b[e])) {
            continue;
        }
        if let Ok(id) = text[d0..e].parse::<u32>() {
            v.push((id, pos, e, is_write_ref(text, pos, e)));
        }
    }
    v
}

/// The variables a function body stores the unknown plane (or the NBA shadow of it) of.
pub(crate) fn written_vars(body: &str) -> HashSet<u32> {
    let mut w = HashSet::new();
    for tag in ["qx", "nx"] {
        for (id, _, _, wr) in plane_refs(body, tag) {
            if wr {
                w.insert(id);
            }
        }
    }
    w
}

/// `u<d>_<n>_<suffix>(s)` calls of a `;`-separated block and nothing else: `(unit, suffix)` pairs.
fn unit_calls(block: &str) -> Option<Vec<(&str, &str)>> {
    let mut v = Vec::new();
    for piece in block.split(';') {
        let p = piece.trim();
        if p.is_empty() {
            continue;
        }
        let r = p.strip_suffix("(s)")?;
        let u = *unit_tokens(r).first()?;
        if !r.starts_with(u) {
            return None;
        }
        let suf = r[u.len()..].strip_prefix('_')?;
        if suf.is_empty() || !suf.bytes().all(|c| c.is_ascii_lowercase()) {
            return None;
        }
        v.push((u, suf));
    }
    Some(v)
}

/// A cold unit of a hot cluster that no hot unit shares an output variable with: it can run its two-state body.
type ColdOk<'a> = &'a dyn Fn(&str) -> bool;

/// `if <const> { a_qn(s); a_qx(s); b_qn(s); } else { a_f(s); b_f(s); }` of a hot cluster (the guards are constants there):
/// the straight sequence, with `x_f(s);` for each unit `cold_ok` allows.
fn flatten_groups(text: &str, cold_ok: ColdOk, st: &mut Stats) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    let mut search = 0usize;
    while let Some(i) = text[search..].find("else {") {
        let else_pos = search + i;
        search = else_pos + 6;
        let pre = text[..else_pos].trim_end();
        if !pre.ends_with('}') {
            continue;
        }
        let a1 = pre.len();
        let Some(a0) = open_of(b, a1 - 1) else {
            continue;
        };
        let bopen = else_pos + 5;
        let Some(b1) = close_of(b, bopen) else {
            continue;
        };
        let (Some(ta), Some(tb)) = (
            unit_calls(&text[a0 + 1..a1 - 1]),
            unit_calls(&text[bopen + 1..b1 - 1]),
        ) else {
            continue;
        };
        let Some(ifp) = text[..a0].rfind("if ") else {
            continue;
        };
        let cond = &text[ifp + 3..a0];
        if ifp < last
            || ["s.", "{", ";", "cb", "xb", "cx"]
                .iter()
                .any(|p| cond.contains(p))
            || (ifp > 0 && !matches!(b[ifp - 1], b' ' | b';' | b'{' | b'}'))
            || ta.is_empty()
        {
            continue;
        }
        out.push_str(&text[last..ifp]);
        let mut done: HashSet<&str> = HashSet::new();
        for (u, suf) in &ta {
            if cold_ok(u) && tb.contains(&(*u, "f")) {
                if done.insert(u) {
                    let _ = write!(out, "{u}_f(s); ");
                    st.demixed_units += 1;
                }
            } else {
                let _ = write!(out, "{u}_{suf}(s); ");
            }
        }
        last = b1;
        st.flattened_groups += 1;
        search = b1;
    }
    out.push_str(&text[last..]);
    out
}

/// `uD_U_s(s);` of a unit `cold_ok` allows becomes its two-state body `uD_U_f(s);`.
fn calls_to_f(seq: &str, cold_ok: ColdOk, st: &mut Stats) -> String {
    let mut out = String::with_capacity(seq.len());
    let mut last = 0;
    let b = seq.as_bytes();
    for u in unit_tokens(seq) {
        let start = u.as_ptr() as usize - seq.as_ptr() as usize;
        let end = start + u.len();
        if start >= last
            && seq[end..].starts_with("_s(s);")
            && (start == 0 || !is_ident(b[start - 1]))
            && cold_ok(u)
        {
            out.push_str(&seq[last..end]);
            out.push_str("_f(s);");
            last = end + "_s(s);".len();
            st.demixed_units += 1;
        }
    }
    out.push_str(&seq[last..]);
    out
}

/// Remove the statements `ox<i> = ..xld(&s.<g>.qx<N>);` and `f<k> |= ..xne(&s.<g>.qx<N>, &ox<i>);` of the variables
/// outside `hot_vars` (their unknown plane never changes).
fn drop_unknown_compares(text: &str, hot_vars: &HashSet<u32>, st: &mut Stats) -> String {
    let mut cuts: Vec<(usize, usize)> = Vec::new();
    for pat in ["quad::xld(&s.", "quad::xne(&s."] {
        let mut from = 0;
        while let Some(i) = text[from..].find(pat) {
            let pos = from + i;
            from = pos + pat.len();
            let Some(q) = text[from..].find(".qx").map(|q| from + q + 3) else {
                continue;
            };
            let d = text[q..].bytes().take_while(u8::is_ascii_digit).count();
            // `&s.<g>.qx<N>` directly: the text between is the group and a dot only
            if d == 0
                || text[from..q - 3]
                    .bytes()
                    .any(|c| !(c.is_ascii_alphanumeric() || c == b'.'))
            {
                continue;
            }
            let Ok(id) = text[q..q + d].parse::<u32>() else {
                continue;
            };
            if hot_vars.contains(&id) {
                continue;
            }
            let s0 = text[..pos].rfind([';', '{', '}']).map_or(0, |k| k + 1);
            let Some(e) = text[pos..].find(';').map(|k| pos + k + 1) else {
                continue;
            };
            // `{ let xc = xne(..); f2 |= xc; xf |= xc; }`: the whole block
            if text[s0..pos].trim_start().starts_with("let xc")
                && s0 > 0
                && text.as_bytes()[s0 - 1] == b'{'
                && let Some(be) = close_of(text.as_bytes(), s0 - 1)
            {
                cuts.push((s0 - 1, be));
                continue;
            }
            cuts.push((s0, e));
        }
    }
    cuts.sort_unstable();
    cuts.dedup();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (s0, e) in cuts {
        if s0 < last {
            continue;
        }
        out.push_str(&text[last..s0]);
        out.push(' ');
        last = e;
        st.dropped_compares += 1;
    }
    out.push_str(&text[last..]);
    out
}

/// In a hot unit body: the unknown plane of a variable outside `hot_vars` is zero (`raw(s.qv<N>, s.qx<N>)` -> `raw(.., 0)`,
/// `&s.qx<N>` as a plane argument -> `&ZEROS`).
pub(crate) fn fold_reads(body: &str, hot_vars: &HashSet<u32>, st: &mut Stats) -> String {
    let mut cuts: Vec<(usize, usize, String)> = Vec::new();
    for (id, pos, end, wr) in plane_refs(body, "qx") {
        if wr || hot_vars.contains(&id) {
            continue;
        }
        let s0 = expr_start(body, pos);
        let before = &body[..s0];
        // a plane argument of `from_planes` (any length) or of a `qsel*` call (its length is the variable's, the next argument)
        let head = before[..before.len().saturating_sub(1)].trim_end();
        let callee = head
            .strip_suffix(',')
            .and_then(|h| h.rfind('(').map(|o| &h[..o]));
        let zeros = match callee {
            Some(c) if c.ends_with("from_planes") => {
                Some("&carcilator_rt::native::qp::ZEROS".to_string())
            }
            Some(c) if c.contains("qsel") => {
                let r = body[end..].strip_prefix(", ");
                r.and_then(|r| {
                    let n = r.bytes().take_while(u8::is_ascii_digit).count();
                    (n > 0 && r[n..].starts_with(',')).then(|| {
                        format!(
                            "&carcilator_rt::native::qp::ZEROS[..{}usize.div_ceil(64)]",
                            &r[..n]
                        )
                    })
                })
            }
            _ => None,
        };
        if before.ends_with('&') && !before.ends_with("&&") {
            if let Some(z) = zeros {
                cuts.push((s0 - 1, end, z));
            }
        } else if before.ends_with(", ")
            && body[end..].starts_with(')')
            && body[..before.len() - 2].ends_with(&format!(".qv{id}"))
        {
            cuts.push((s0, end, "0".to_string()));
        }
    }
    cuts.sort_unstable();
    let mut out = String::with_capacity(body.len());
    let mut last = 0;
    for (a, e, with) in cuts {
        if a < last {
            continue;
        }
        out.push_str(&body[last..a]);
        out.push_str(&with);
        last = e;
        st.folded_reads += 1;
    }
    out.push_str(&body[last..]);
    out
}

/// The end (exclusive, past the `;`) of the statement that starts at `from`, when it ends at nesting depth 0 of `()[]{}`.
pub(crate) fn stmt_end(text: &str, from: usize) -> Option<usize> {
    let b = text.as_bytes();
    let mut depth = 0i32;
    let mut k = from;
    while k < b.len() {
        match b[k] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            b';' if depth == 0 => return Some(k + 1),
            _ => {}
        }
        k += 1;
    }
    None
}

/// In a plane body: the store of the unknown plane of a variable outside `hot_vars` is dropped (v10-light2, `CARC_CEIL_STORE`;
/// the plane of a cold variable is zero and stays zero, the tier S invariant): `s.g.qx<N> = q.u;` goes away, `to_planes(&mut qv, &mut qx)`
/// becomes `to_planes_v(&mut qv)` and `qput_pl(&mut qv, &mut qx, ..)` becomes `qput_v(&mut qv, ..)`.
fn fold_stores(body: &str, hot_vars: &HashSet<u32>, st: &mut Stats) -> String {
    let mut cuts: Vec<(usize, usize, String)> = Vec::new();
    for (id, pos, end, wr) in plane_refs(body, "qx") {
        if !wr || hot_vars.contains(&id) {
            continue;
        }
        let s0 = expr_start(body, pos);
        let before = &body[..s0];
        if body[end..].starts_with(" = ")
            && (before.trim_end().ends_with(';') || before.trim_end().ends_with('{'))
        {
            if let Some(e) = stmt_end(body, end) {
                cuts.push((s0, e, String::new()));
            }
        } else if before.ends_with("&mut ")
            && body[end..].starts_with(',') | body[end..].starts_with(')')
        {
            let head = before[..before.len() - 5].strip_suffix(", ");
            let Some(head) = head else { continue };
            if !head.ends_with(&format!(".qv{id}")) {
                continue;
            }
            let Some(p) = head.rfind("&mut ") else {
                continue;
            };
            let (callee, with, ret) = if head[..p].ends_with("to_planes(") {
                ("to_planes(", "to_planes_v(", true)
            } else if head[..p].ends_with("qput_pl(") {
                ("qput_pl(", "qput_v(", true)
            } else {
                continue;
            };
            let _ = ret;
            // the call's name, then the `, &mut qx<N>` argument
            cuts.push((p - callee.len(), p, with.to_string()));
            cuts.push((head.len(), end, String::new()));
        }
    }
    cuts.sort_unstable();
    let mut out = String::with_capacity(body.len());
    let mut last = 0;
    for (a, e, with) in cuts {
        if a < last {
            continue;
        }
        out.push_str(&body[last..a]);
        out.push_str(&with);
        last = e;
        st.folded_stores += 1;
    }
    out.push_str(&body[last..]);
    out
}

/// The tier-S ceiling form of the finished source `src` for the units of `hot` (see the module doc).
pub(crate) fn rewrite(src: &str, hot: &HashSet<String>) -> (String, Stats) {
    rewrite_with(
        src,
        hot,
        Light::from_env(),
        crate::xres::region_ids_if(region_knob()).as_ref(),
    )
}

/// The hot-list units that stay hot: those without a two-state body, and those that write or read the unknown plane of a hot variable,
/// the hot variables being what the remaining hot units and the clocked arms store, within the recorded X region `region`.
fn demote_fixpoint(
    hot: &HashSet<String>,
    unit_w: &std::collections::HashMap<&str, HashSet<u32>>,
    unit_r: &std::collections::HashMap<&str, HashSet<u32>>,
    has_f: &HashSet<&str>,
    crun_w: &HashSet<u32>,
    region: &HashSet<u32>,
) -> HashSet<String> {
    let mut cur: HashSet<String> = hot.clone();
    loop {
        let mut hv: HashSet<u32> = crun_w.clone();
        for u in &cur {
            if let Some(w) = unit_w.get(u.as_str()) {
                hv.extend(w.iter().copied());
            }
        }
        hv.retain(|v| region.contains(v));
        let next: HashSet<String> = cur
            .iter()
            .filter(|u| {
                !has_f.contains(u.as_str())
                    || unit_w.get(u.as_str()).is_some_and(|w| !w.is_disjoint(&hv))
                    || unit_r.get(u.as_str()).is_some_and(|w| !w.is_disjoint(&hv))
            })
            .cloned()
            .collect();
        if next.len() == cur.len() {
            return cur;
        }
        cur = next;
    }
}

/// `CARC_CEIL_DEMOTE=1`: hot-list units that touch no hot variable run as cold units.
fn demote_knob() -> bool {
    std::env::var_os("CARC_CEIL_DEMOTE").is_some_and(|v| !v.is_empty() && v != "0")
}

/// `CARC_CEIL_HOTX=1` (with `CARC_XRES_IN`): the hot variables of a unit-list build are limited to the recorded X region.
fn hotx_knob() -> bool {
    std::env::var_os("CARC_CEIL_HOTX").is_some_and(|v| !v.is_empty() && v != "0")
}

/// `CARC_CEIL_REGION=1`: the hot units are those reading a variable of the recorded X region (`CARC_XRES_IN`, lane v10-xres), and
/// the hot variables are the region's, instead of the unit list of `CARC_CEIL`.
fn region_knob() -> bool {
    std::env::var_os("CARC_CEIL_REGION").is_some_and(|v| !v.is_empty() && v != "0")
}

/// [`rewrite`] with explicit v10-light knobs and, for the region mode, the plan's X-region variable indices.
pub(crate) fn rewrite_with(
    src: &str,
    hot: &HashSet<String>,
    light: Light,
    region: Option<&HashSet<u32>>,
) -> (String, Stats) {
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

    // region mode: a unit is hot when one of its four-state bodies reads the unknown plane of a region variable
    let region_hot: HashSet<String>;
    let hot = if let Some(r) = region {
        let mut h: HashSet<String> = hot.clone();
        for k in 0..n_items {
            let nm = name_of(k);
            let Some(u) = unit_of_fn(nm) else { continue };
            if !matches!(&nm[u.len()..], "_s" | "_qn" | "_q" | "_qc") || h.contains(u) {
                continue;
            }
            let body = lines[head_of[k]..item_end(k)].join("\n");
            if plane_refs(&body, "qx")
                .iter()
                .any(|(id, _, _, wr)| !wr && r.contains(id))
            {
                h.insert(u.to_string());
            }
        }
        region_hot = h;
        &region_hot
    } else {
        hot
    };

    // `CARC_CEIL_DEMOTE=1` (lane v10-light2, with `CARC_CEIL_HOTX`): a unit of the hot list whose four-state bodies neither read the
    // unknown plane of nor write a hot variable computes on known inputs only (tier S): it runs as a cold unit
    let demoted_hot: HashSet<String>;
    let hot = if demote_knob()
        && light.any()
        && region.is_none()
        && let Some(r) = crate::xres::region_ids_if(true)
    {
        let mut unit_w: std::collections::HashMap<&str, HashSet<u32>> = Default::default();
        let mut unit_r: std::collections::HashMap<&str, HashSet<u32>> = Default::default();
        let mut crun_w: HashSet<u32> = HashSet::new();
        let mut has_f_here: HashSet<&str> = HashSet::new();
        for k in 0..n_items {
            let nm = name_of(k);
            if nm.starts_with("crun") {
                crun_w.extend(written_vars(&lines[head_of[k]..item_end(k)].join("\n")));
                continue;
            }
            let Some(u) = unit_of_fn(nm) else { continue };
            match &nm[u.len()..] {
                "_f" => {
                    has_f_here.insert(u);
                }
                "_s" | "_qn" | "_q" | "_qc" | "_qx" => {
                    let body = lines[head_of[k]..item_end(k)].join("\n");
                    unit_w.entry(u).or_default().extend(written_vars(&body));
                    unit_r.entry(u).or_default().extend(
                        plane_refs(&body, "qx")
                            .into_iter()
                            .filter(|x| !x.3)
                            .map(|x| x.0),
                    );
                }
                _ => {}
            }
        }
        let cur = demote_fixpoint(hot, &unit_w, &unit_r, &has_f_here, &crun_w, &r);
        st.demoted_hot = hot.len() - cur.len();
        demoted_hot = cur;
        &demoted_hot
    } else {
        hot
    };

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
        } else if nm.starts_with("cra") && std::env::var_os("CARC_CEIL_NOARMS").is_none() {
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

    // v10-light: the variables a hot unit body writes (the tier's X region, as far as the unit list tells), and which cold
    // units can run their two-state body inside a hot cluster
    let mut hot_vars: HashSet<u32> = HashSet::new();
    let mut unit_writes: std::collections::HashMap<&str, HashSet<u32>> = Default::default();
    let mut has_f: HashSet<&str> = HashSet::new();
    if light.any() {
        for k in 0..n_items {
            let nm = name_of(k);
            if nm.starts_with("crun") {
                hot_vars.extend(written_vars(&lines[head_of[k]..item_end(k)].join("\n")));
                continue;
            }
            let Some(u) = unit_of_fn(nm) else { continue };
            match &nm[u.len()..] {
                "_f" => {
                    has_f.insert(u);
                }
                "_s" | "_qn" | "_q" | "_qc" => {
                    let w = written_vars(&lines[head_of[k]..item_end(k)].join("\n"));
                    if hot.contains(u) {
                        hot_vars.extend(w.iter().copied());
                    }
                    unit_writes.entry(u).or_default().extend(w);
                }
                _ => {}
            }
        }
        if let Some(r) = region {
            hot_vars.extend(r.iter().copied());
        } else if hotx_knob()
            && let Some(r) = crate::xres::region_ids_if(true)
        {
            // `CARC_CEIL_HOTX=1` (lane v10-light2): a variable the training run never saw unknown stays cold even when a hot unit
            // writes it (tier S: the store into a cold variable is the checked hot -> cold store of the design)
            let before = hot_vars.len();
            hot_vars.retain(|v| r.contains(v));
            st.hotx_dropped = before - hot_vars.len();
        }
        st.hot_vars = hot_vars.len();
    }
    let cold_ok = |u: &str| {
        light.demix
            && !hot.contains(u)
            && has_f.contains(u)
            && unit_writes.get(u).is_some_and(|w| w.is_disjoint(&hot_vars))
    };
    // the hot-cluster text of v10-light on top of the ceiling transforms
    let cluster_light = |text: String, st: &mut Stats| -> String {
        if !light.demix {
            return text;
        }
        let t = flatten_groups(&text, &cold_ok, st);
        let t = calls_to_f(&t, &cold_ok, st);
        drop_unknown_compares(&t, &hot_vars, st)
    };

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
                let hb = subst(&wrappers_to_four_state(&body, &has_s), HOT);
                out.push_str(&cluster_light(hb, &mut st));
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
            if hot_c && light.demix {
                for a in attrs {
                    out.push_str(a);
                    out.push('\n');
                }
                out.push_str(&cluster_light(subst(&nb, HOT), &mut st));
                out.push('\n');
            } else {
                plain(&mut out, if hot_c { HOT } else { COLD }, &nb);
            }
        } else if let Some(u) = unit_of_fn(nm) {
            let suffix = &nm[u.len()..];
            let in_cluster = inline_units.contains(u);
            let plane_body = (in_cluster || hot.contains(u))
                && matches!(suffix, "_s" | "_qn" | "_q" | "_qc" | "_qx")
                && light.fold;
            let body = if plane_body {
                fold_reads(&body, &hot_vars, &mut st)
            } else {
                body
            };
            let body = if plane_body && light.store {
                fold_stores(&body, &hot_vars, &mut st)
            } else {
                body
            };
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

    // ---- v10-light ----------------------------------------------------------------------------------------------

    const LSRC: &str = "\
#[inline(never)]
pub(crate) fn dc5(s: &mut D0, k: &mut Kernel<World>) { if carcilator_rt::native::quad::xl(((s.cx[1] as u64)) != 0) { let fx = dc5_x(s, k); } else { fast5(s); } }
#[inline(never)]
pub(crate) fn dc5_x(s: &mut D0, k: &mut Kernel<World>) -> u64 { let mut f0 = false; let mut f1 = false; let mut ox0: u8 = 0; let mut ox1: u8 = 0; if xl(xo1) { ox0 = carcilator_rt::native::quad::xld(&s.g7.qx100); ox1 = carcilator_rt::native::quad::xld(&s.g7.qx200); } u0_1(s); u0_2(s); { let xc = carcilator_rt::native::quad::xne(&s.g7.qx200, &ox1); f1 |= xc; xf |= xc; } if (((s.xb[3] & 0x1) as u64)) != 0 { u0_3_qn(s); u0_3_qx(s); u0_4_qn(s); u0_4_qx(s); } else { u0_3_f(s); u0_4_f(s); } if xl(xo1) { f0 |= carcilator_rt::native::quad::xne(&s.g7.qx100, &ox0); f1 |= carcilator_rt::native::quad::xne(&s.g7.qx200, &ox1); } 0 }
#[inline(always)]
pub fn u0_1_s(s: &mut D0) { let a = Qn::<u8, 1>::raw(s.g0.qv100, s.g7.qx100); s.g0.qv100 = a.v; s.g7.qx100 = a.u; }
#[inline(always)]
pub(crate) fn u0_1_f(s: &mut D0) { }
pub(crate) fn u0_1(s: &mut D0) { if xl(0u64 != 0) { u0_1_s(s) } else { u0_1_f(s) } }
#[inline(always)]
pub fn u0_2_s(s: &mut D0) { let a = Qn::<u8, 1>::raw(s.g0.qv100, s.g7.qx100); s.g0.qv200 = a.v; s.g7.qx200 = a.u; }
#[inline(always)]
pub(crate) fn u0_2_f(s: &mut D0) { }
pub(crate) fn u0_2(s: &mut D0) { if xl(0u64 != 0) { u0_2_s(s) } else { u0_2_f(s) } }
pub(crate) fn u0_3_qn(s: &mut D0) { let a = Qn::<u8, 1>::raw(s.g0.qv300, s.g7.qx300); let w = Qn::<u8, 4>::from_planes(&s.g0.qv50, &s.g7.qx50); let z = carcilator_rt::native::qp::qsel_pl::<u8, 2>(&s.g0.qv60, &s.g7.qx60, 204, 3i64); s.g0.qv400 = a.v; s.g7.qx400 = a.u; }
pub(crate) fn u0_3_qx(s: &mut D0) { }
pub(crate) fn u0_3_f(s: &mut D0) { }
pub(crate) fn u0_4_qn(s: &mut D0) { let a = Qn::<u8, 1>::raw(s.g0.qv400, s.g7.qx400); s.g0.qv100 = a.v; s.g7.qx100 = a.u; }
pub(crate) fn u0_4_qx(s: &mut D0) { }
pub(crate) fn u0_4_f(s: &mut D0) { }
";

    fn light(demix: bool, fold: bool) -> Light {
        Light {
            demix,
            fold,
            store: false,
        }
    }

    #[test]
    fn light_off_is_the_ceiling_build() {
        let (a, sa) = rewrite_with(LSRC, &hot(&["u0_1"]), light(false, false), None);
        assert_eq!(
            sa.demixed_units + sa.dropped_compares + sa.folded_reads + sa.hot_vars,
            0
        );
        assert!(a.contains("u0_3_qn(s); u0_3_qx(s)"), "{a}");
        assert!(a.contains("xne(&s.g7.qx200"), "{a}");
    }

    #[test]
    fn cold_units_of_a_hot_cluster_run_two_state_unless_they_share_an_output_with_a_hot_unit() {
        // u0_1 is hot: it writes variable 100 (and reads it); u0_4 writes 100 too (shared with the hot unit): stays plane;
        // u0_2 writes 200 and u0_3 writes 400: nobody hot writes those: two-state (u0_2 through its wrapper, u0_3 in the guard group)
        let (t, st) = rewrite_with(LSRC, &hot(&["u0_1"]), light(true, false), None);
        let dc = t.lines().find(|l| l.contains("fn dc5_x(")).unwrap();
        assert!(dc.contains("u0_1_s(s);"), "{dc}");
        assert!(dc.contains("u0_2_f(s);"), "{dc}");
        assert!(dc.contains("u0_3_f(s);") && !dc.contains("u0_3_qn"), "{dc}");
        assert!(dc.contains("u0_4_qn(s);"), "{dc}");
        assert!(!dc.contains("else"), "the guard group is flat: {dc}");
        assert_eq!((st.demixed_units, st.flattened_groups), (2, 1), "{st:?}");
    }

    #[test]
    fn unknown_plane_snapshots_of_cold_outputs_are_dropped() {
        let (t, st) = rewrite_with(LSRC, &hot(&["u0_1"]), light(true, false), None);
        let dc = t.lines().find(|l| l.contains("fn dc5_x(")).unwrap();
        // 100 is hot (u0_1 writes it), 200 is not
        assert!(
            dc.contains("xld(&s.g7.qx100)") && dc.contains("xne(&s.g7.qx100, &ox0)"),
            "{dc}"
        );
        assert!(!dc.contains("qx200") && !dc.contains("xc"), "{dc}");
        assert_eq!(st.dropped_compares, 3);
    }

    #[test]
    fn unknown_plane_reads_of_cold_variables_fold_to_zero() {
        let (t, st) = rewrite_with(LSRC, &hot(&["u0_1", "u0_3"]), light(false, true), None);
        // u0_3 is hot here: it writes 400 and reads 300 (cold) and a plane argument `qx50` (cold)
        assert!(t.contains("Qn::<u8, 1>::raw(s.g0.qv300, 0)"), "{t}");
        assert!(
            t.contains("from_planes(&s.g0.qv50, &carcilator_rt::native::qp::ZEROS)"),
            "{t}"
        );
        // 100 is written by a hot unit: both planes stay
        assert!(
            t.contains("Qn::<u8, 1>::raw(s.g0.qv100, s.g7.qx100)"),
            "{t}"
        );
        assert!(t.contains("qsel_pl::<u8, 2>(&s.g0.qv60, &carcilator_rt::native::qp::ZEROS[..204usize.div_ceil(64)], 204"), "{t}");
        assert_eq!(st.folded_reads, 3, "{st:?}");
    }

    #[test]
    fn region_mode_makes_the_readers_of_region_variables_hot() {
        let r: HashSet<u32> = [100u32].into_iter().collect();
        let (t, st) = rewrite_with(LSRC, &hot(&[]), light(true, true), Some(&r));
        // u0_1 and u0_2 read variable 100 (in the region): hot, plane form; u0_3/u0_4 read 300/50/400: u0_4 reads 400 and
        // writes 100 -- a writer of a region variable is not made hot by writing, but keeps its plane form
        let dc = t.lines().find(|l| l.contains("fn dc5_x(")).unwrap();
        assert!(
            dc.contains("u0_1_s(s);") && dc.contains("u0_2_s(s);"),
            "{dc}"
        );
        assert!(dc.contains("u0_3_f(s);"), "{dc}");
        assert!(dc.contains("u0_4_qn(s);"), "{dc}");
        assert_eq!(
            st.hot_vars, 2,
            "the region variable and what the hot units write"
        );
    }

    #[test]
    fn write_detection() {
        let w = written_vars(
            "s.g7.qx5 = q.u; let a = s.g7.qx6 == 0; f(&mut s.g7.qx7, 1); let b = f(&s.g7.qx8); s.g1.nx9 = 3; s.g1.qx10[i] = 2; let c = s.g1.qx11[i];",
        );
        let mut v: Vec<_> = w.into_iter().collect();
        v.sort_unstable();
        assert_eq!(v, vec![5, 7, 9, 10]);
    }

    #[test]
    fn stores_of_cold_unknown_planes_are_value_only() {
        // variable 5 is hot (its unknown plane is stored); 6, 7, 8 are cold
        let hot_vars: HashSet<u32> = [5u32].into_iter().collect();
        let body = "{ let q = v2; s.g4.qv5 = q.v; s.g9.qx5 = q.u; } { let q = v3; s.g4.qv6 = q.v; s.g9.qx6 = q.u; } \
            { let nz = v9.to_planes(&mut s.g4.qv7, &mut s.g9.qx7); xbp(s, 1, nz); } \
            { let nz = v8.to_planes(&mut s.g4.qv5, &mut s.g9.qx5); } \
            qput_pl(&mut s.g3.qv8, &mut s.g7.qx8, 204, lb, v40);";
        let mut st = Stats::default();
        let t = fold_stores(body, &hot_vars, &mut st);
        assert!(
            t.contains("s.g9.qx5 = q.u;"),
            "a hot variable keeps its plane store: {t}"
        );
        assert!(
            t.contains("v8.to_planes(&mut s.g4.qv5, &mut s.g9.qx5)"),
            "{t}"
        );
        assert!(
            !t.contains("qx6"),
            "the plane store of a cold variable goes: {t}"
        );
        assert!(t.contains("s.g4.qv6 = q.v;"), "{t}");
        assert!(
            t.contains("v9.to_planes_v(&mut s.g4.qv7)") && !t.contains("qx7"),
            "{t}"
        );
        assert!(
            t.contains("qput_v(&mut s.g3.qv8, 204, lb, v40)") && !t.contains("qx8"),
            "{t}"
        );
        assert_eq!(st.folded_stores, 5);
    }

    #[test]
    fn hot_units_that_touch_no_hot_variable_are_demoted() {
        let hot_set: HashSet<String> = ["a", "b", "c", "d"].iter().map(|x| x.to_string()).collect();
        let set = |v: &[u32]| v.iter().copied().collect::<HashSet<u32>>();
        let mut w: std::collections::HashMap<&str, HashSet<u32>> = Default::default();
        let mut r: std::collections::HashMap<&str, HashSet<u32>> = Default::default();
        // a writes 1 (in the region); b reads 1; c writes 2 (outside the region) and reads 3 (outside); d has no two-state body
        w.insert("a", set(&[1]));
        r.insert("b", set(&[1]));
        w.insert("c", set(&[2]));
        r.insert("c", set(&[3]));
        let f: HashSet<&str> = ["a", "b", "c"].into_iter().collect();
        let out = demote_fixpoint(&hot_set, &w, &r, &f, &HashSet::new(), &set(&[1]));
        let mut v: Vec<_> = out.into_iter().collect();
        v.sort();
        assert_eq!(
            v,
            ["a", "b", "d"],
            "c touches no hot variable; d cannot run two-state"
        );
        // the only writer of a variable is demoted: its reader loses the variable and follows
        let mut w2 = w.clone();
        w2.insert("a", set(&[9]));
        let out = demote_fixpoint(&hot_set, &w2, &r, &f, &HashSet::new(), &set(&[1]));
        let mut v: Vec<_> = out.into_iter().collect();
        v.sort();
        assert_eq!(v, ["d"]);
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
