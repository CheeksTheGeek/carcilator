// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Hot cluster twins of tier S (lane v10-tiers2, `CARC_TIERS=1`; `docs/spikes/v10-tiers2.md`).
//!
//! A *hot* cluster reads or writes a variable of the X region, or contains a unit that can create X. Tier G runs it as a dual
//! path (`if guard { slow sequence } else { fast body }`) and maintains the X-present bitmap `xb`. In tier S the twin of such a
//! cluster is ONE straight sequence, decided statically per unit (the lighter plane bodies of the v10-ceil / v10-light
//! recipe, made exact):
//!
//! * the **hot bits** of `xb` are always set while tier S runs (entry sets them, exit rebuilds them): nothing maintains them, so
//!   `xbp` of a hot bit is not run and `xbc` of one is `true`;
//! * a unit is **plane** (its four-state body `_s`, inlined) when it has no two-state body, can leave it for the four-state one,
//!   touches a hot array, or reads the unknown plane of a hot variable or of a cold variable some plane unit of the cluster
//!   stores (`WC`, a fixpoint); every other unit is **fast** (`_f`, inlined): its inputs are X-free (the tier invariant: a cold
//!   variable no plane unit of this cluster stores cannot hold X while this cluster runs);
//! * the store of the unknown plane of a cold variable by a plane body is the design's checked hot -> cold store: nothing is
//!   stored while the new unknown plane is zero and tier S is not leaving (`s.tdeopt`); otherwise it stores both planes and
//!   `xbp(true)` (which raises the deopt flag). The variables in `WC` keep the real bitmap tests, so a unit that runs after
//!   that point in the same cluster sees the exact bit and takes its plane body;
//! * the unknown-plane snapshot/compare of the cluster covers hot outputs (and wide `WC` ones); a narrow cold output in `WC`
//!   compares `qx != 0` (it was zero at entry); every other cold output cannot change;
//! * everything this pass does not recognise keeps tier G's text for that site, which stays exact.
//!
//! A cluster whose text has a form this pass does not know (`_qc` units, inline slow sequences, ..) is not twinned here: it
//! runs tier G's code in tier S.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use crate::ceil;
use crate::tiers::{Item, Plan, close_of, is_ident, rename_head};

// ---- lane v10-mixform: the per-cluster choice of the mixed form -------------------------------------------------------

/// The distinct units (`u<def>_<unit>`, any suffix dropped) a text calls or names, in order of appearance.
pub(crate) fn text_units(t: &str) -> Vec<String> {
    let b = t.as_bytes();
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut i = 0;
    while i < b.len() {
        if !(b[i] == b'u' && (i == 0 || !is_ident(b[i - 1]))) {
            i += 1;
            continue;
        }
        let st = i;
        while i < b.len() && is_ident(b[i]) {
            i += 1;
        }
        let id = &t[st..i];
        if is_unit_fn(id) {
            // `u<d>_<n>` + optional `_<suffix>`
            let r = &id[1..];
            let d = r.bytes().take_while(u8::is_ascii_digit).count();
            let n = r[d + 1..].bytes().take_while(u8::is_ascii_digit).count();
            let base = &id[..1 + d + 1 + n];
            if seen.insert(base) {
                out.push(base.to_string());
            }
        }
    }
    out
}

/// The units of cluster `c` (its plain text and its slow sequence).
pub(crate) fn cluster_units(cx: &Ctx, c: usize) -> Vec<String> {
    let mut t = String::new();
    if let Some(x) = cx.text(&format!("dc{c}")) {
        t.push_str(x);
    }
    if let Some(x) = cx.text(&format!("dc{c}_x")) {
        t.push_str(x);
    }
    text_units(&t)
}

/// `CARC_TIER_MIX_PCT=<pct>` (default 50): a hot cluster is a straight twin when at least this share (percent) of the recorded runs of its
/// units took the slow body; below it the cluster keeps the dual path. `CARC_TIER_MIX_NOREC=dual` makes a cluster none of whose units has a
/// record dual (default: twin, the X-region variables it reads are X before the training run saw it).
fn mix_pct() -> u64 {
    std::env::var("CARC_TIER_MIX_PCT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(50)
}

/// The recorded (X-free, slow) runs summed over the units of cluster `c`; `None` when no unit has a record.
pub(crate) fn cluster_runs(cx: &Ctx, c: usize) -> Option<(u64, u64)> {
    let mut any = false;
    let (mut f, mut s) = (0u64, 0u64);
    for u in cluster_units(cx, c) {
        if let Some((a, b)) = crate::xres::unit_counts(&u) {
            any = true;
            f += a;
            s += b;
        }
    }
    any.then_some((f, s))
}

/// Is cluster `c` a straight twin in the mixed form?
pub(crate) fn mix_twin(cx: &Ctx, c: usize) -> bool {
    // test knob: `CARC_TIER_MIX_DUAL=odd|even|all|none|<n,n,..>|rand:<seed>` forces the dual path on these clusters
    if let Ok(k) = std::env::var("CARC_TIER_MIX_DUAL") {
        return match k.as_str() {
            "odd" => c.is_multiple_of(2),
            "even" => c % 2 == 1,
            "all" => false,
            "none" => true,
            _ => match k.strip_prefix("rand:").and_then(|x| x.parse::<u64>().ok()) {
                Some(seed) => {
                    let h = (c as u64 ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15))
                        .wrapping_mul(0xbf58_476d_1ce4_e5b9);
                    (h >> 33) & 1 == 0
                }
                None => !k.split(',').any(|x| x.trim().parse::<usize>() == Ok(c)),
            },
        };
    }
    match cluster_runs(cx, c) {
        Some((f, s)) if f + s > 0 => {
            u128::from(s) * 100 >= u128::from(mix_pct()) * u128::from(f + s)
        }
        _ => !std::env::var("CARC_TIER_MIX_NOREC").is_ok_and(|v| v == "dual"),
    }
}

/// The hot bits read by the units of the clusters `dual` (they keep tier G's dual path, whose guards read `xb`): exact in tier S.
pub(crate) fn exact_of(cx: &Ctx, dual: &[usize]) -> HashSet<usize> {
    let p = cx.plan;
    let mut bits = HashSet::new();
    for &c in dual {
        for u in cluster_units(cx, c) {
            let Some(info) = unit_info(cx, &u) else {
                continue;
            };
            for v in info.reads.iter().chain(info.arrs.iter()) {
                if let VarClass::Hot(b) = var_class(p, *v) {
                    bits.insert(b);
                }
            }
        }
    }
    bits
}

/// What the pass counted.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HotStats {
    pub(crate) twins: usize,
    pub(crate) gave_up: usize,
    pub(crate) plane_units: usize,
    pub(crate) fast_units: usize,
    pub(crate) wc_vars: usize,
    pub(crate) checked_stores: usize,
    pub(crate) dropped_xbp: usize,
    pub(crate) folded_reads: usize,
    /// plane units by reason: no fast body, reads hot, reads WC (only), arrays
    pub(crate) why_nofast: usize,
    pub(crate) why_hot: usize,
    pub(crate) why_wc: usize,
    /// plane units given the range guard by `CARC_UNIT_GUARD`
    pub(crate) unit_guards: usize,
    /// gated units left plain: [no guard terms, empty guard, no two-state body]
    pub(crate) unit_guard_fail: [usize; 3],
    /// guard-eligible plane units by recorded X-free share: [no record, 0-9 %, 10-19 %, .., 90-99 %, 100 %]
    pub(crate) unit_hist: [usize; 12],
    pub(crate) why_arr: usize,
    pub(crate) plane_writes_hot: usize,
    pub(crate) direct_twins: usize,
    pub(crate) word_twins: usize,
}

thread_local! {
    static WHY: std::cell::RefCell<HashMap<&'static str, usize>> = std::cell::RefCell::new(HashMap::new());
}

/// Record why a cluster was not twinned (`CARC_TIER_LOG`).
fn no<T>(why: &'static str) -> Option<T> {
    WHY.with(|w| *w.borrow_mut().entry(why).or_default() += 1);
    None
}

/// The reasons counted so far, as one line.
pub(crate) fn why_line() -> String {
    WHY.with(|w| {
        let mut v: Vec<_> = w.borrow().iter().map(|(k, c)| (*c, *k)).collect();
        v.sort_unstable_by(|a, b| b.cmp(a));
        v.iter()
            .map(|(c, k)| format!("{k}: {c}"))
            .collect::<Vec<_>>()
            .join(", ")
    })
}

/// The source being rewritten.
pub(crate) struct Ctx<'a> {
    pub(crate) plan: &'a Plan,
    pub(crate) src: &'a str,
    pub(crate) by_name: &'a HashMap<&'a str, &'a Item>,
}

impl Ctx<'_> {
    pub(crate) fn text(&self, name: &str) -> Option<&str> {
        self.by_name.get(name).map(|i| &self.src[i.start..i.end])
    }
    fn has(&self, name: &str) -> bool {
        self.by_name.contains_key(name)
    }
}

/// Names of the functions of a unit that the twins need.
pub(crate) fn is_unit_fn(name: &str) -> bool {
    let Some(r) = name.strip_prefix('u') else {
        return false;
    };
    let d = r.bytes().take_while(u8::is_ascii_digit).count();
    if d == 0 || !r[d..].starts_with('_') {
        return false;
    }
    let r2 = &r[d + 1..];
    let n = r2.bytes().take_while(u8::is_ascii_digit).count();
    n > 0
        && (r2.len() == n
            || (r2[n..].starts_with('_') && r2[n + 1..].bytes().all(|c| c.is_ascii_lowercase())))
}

thread_local! {
    /// Lane v10-mixform (`CARC_TIER_HOT=mix`): the hot bits that stay EXACT in tier S, because a cluster that keeps tier G's dual path reads them
    /// (its guard would fire on every run if the bit were pinned). The writers keep their `xbp` of those bits; every other hot bit is pinned.
    static EXACT: std::cell::RefCell<HashSet<usize>> = std::cell::RefCell::new(HashSet::new());
}

/// Set the exact hot bits of the design being generated (empty = every hot bit is pinned, the twin form).
pub(crate) fn set_exact(bits: HashSet<usize>) {
    EXACT.with(|e| *e.borrow_mut() = bits);
}

/// The exact hot bits.
pub(crate) fn exact_bits() -> HashSet<usize> {
    EXACT.with(|e| e.borrow().clone())
}

/// A hot bit that tier S keeps set without maintaining it (the twins do not run its `xbp`, `xbc` of it is true).
pub(crate) fn bit_pinned(p: &Plan, b: usize) -> bool {
    bit_hot(p, b) && p.bit_names.contains(&b) && !EXACT.with(|e| e.borrow().contains(&b))
}

/// Is bit `b` hot / is variable `v` hot (`Some`) or never unknown (`None`)?
pub(crate) fn bit_hot(p: &Plan, b: usize) -> bool {
    b < p.nbits && (p.cold[b >> 6] >> (b & 63)) & 1 == 0
}

pub(crate) fn var_class(p: &Plan, v: u32) -> VarClass {
    match p.var_bit.get(&v) {
        Some(&b) => {
            if bit_hot(p, b) {
                VarClass::Hot(b)
            } else {
                VarClass::Cold(b)
            }
        }
        None => VarClass::NoBit,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum VarClass {
    Hot(usize),
    Cold(usize),
    NoBit,
}

// ---- small text helpers ----------------------------------------------------------------------------------------

/// Replace every `<prefix><digits><close>` of `src` (not a store target) by `f(digits)` when it returns `Some`.
fn subst_dyn(src: &str, prefix: &str, close: &str, f: &dyn Fn(usize) -> Option<String>) -> String {
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(i) = rest.find(prefix) {
        let after = &rest[i + prefix.len()..];
        let d = after.bytes().take_while(u8::is_ascii_digit).count();
        let boundary = i == 0 || !is_ident(rest.as_bytes()[i - 1]);
        if d > 0 && after[d..].starts_with(close) && boundary {
            let tail = &after[d + close.len()..];
            let t = tail.trim_start();
            let store = (t.starts_with('=') && !t.starts_with("=="))
                || t.starts_with("|=")
                || t.starts_with("&=")
                || t.starts_with("^=")
                || t.starts_with("+=")
                || t.starts_with("-=");
            if let (Ok(n), false) = (after[..d].parse::<usize>(), store)
                && let Some(w) = f(n)
            {
                out.push_str(&rest[..i]);
                out.push_str(&w);
                rest = tail;
                continue;
            }
        }
        out.push_str(&rest[..i + prefix.len()]);
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The bitmap tests of tier S in the context of one cluster: `real` = the bits of the cold variables that plane units of the
/// cluster store (their bits are maintained exactly). A byte / word with no real bit is the constant mask of its hot bits (hot
/// bits are always set); `xbc` of a hot bit is true, of a cold bit not in `real` false.
pub(crate) fn subst_ctx(t: &str, p: &Plan, real: &HashSet<usize>) -> String {
    let word_real = |w: usize, bits: usize| (0..bits).any(|i| real.contains(&(w * bits + i)));
    let mask = |w: usize, bits: usize| -> u64 {
        (0..bits).fold(0u64, |m, i| {
            if bit_hot(p, w * bits + i) && p.bit_names.contains(&(w * bits + i)) {
                m | (1u64 << i)
            } else {
                m
            }
        })
    };
    let t = subst_dyn(t, "s.xb[", "]", &|w| {
        (!word_real(w, 8)).then(|| format!("{:#x}u8", mask(w, 8)))
    });
    let t = subst_dyn(&t, "carcilator_rt::native::quad::xbw(&s.xb, ", ")", &|w| {
        (!word_real(w, 64)).then(|| format!("{:#x}u64", mask(w, 64)))
    });
    subst_dyn(&t, "xbc(s, ", ")", &|b| {
        if real.contains(&b) {
            None
        } else if bit_hot(p, b) && p.bit_names.contains(&b) {
            Some("true".to_string())
        } else {
            Some("false".to_string())
        }
    })
}

/// Remove the blocks `{ let nz = <expr>; xbp(s, B, nz); }` whose bit `keep(B)` says no (the expression has no side effect).
pub(crate) fn strip_xbp(text: &str, keep: &dyn Fn(usize) -> bool, n: &mut usize) -> String {
    let t = strip_xbp_nz(text, keep, n);
    if foot_off() {
        return t;
    }
    strip_unk_forms(&t, keep, n)
}

/// `CARC_TIER_FOOT=0` turns the lane v10-foot shrinks off (A/B measurements).
fn foot_off() -> bool {
    std::env::var("CARC_TIER_FOOT").is_ok_and(|v| v == "0")
}

/// The wide partial-store form `if unk { xbp(s, B, true); } else if <xb test> { let nz = plane_nz(..); xbp(s, B, nz); }` (after
/// `let unk = qput_pl(..);`, the unit's own store) for a bit `keep` says no (a hot bit in tier S: the bitmap is always set, a set is a
/// no-op, a clear is ignored): the whole tail goes, including the wide `plane_nz` scan the `else` ran every time.
fn strip_unk_forms(text: &str, keep: &dyn Fn(usize) -> bool, n: &mut usize) -> String {
    const HEAD: &str = "if unk { xbp(s, ";
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    let mut from = 0;
    while let Some(i) = text[from..].find(HEAD) {
        let at = from + i;
        from = at + HEAD.len();
        let d = text[from..].bytes().take_while(u8::is_ascii_digit).count();
        if d == 0 || !text[from + d..].starts_with(", true); }") {
            continue;
        }
        let Ok(bit) = text[from..from + d].parse::<usize>() else {
            continue;
        };
        if keep(bit) || at < last {
            continue;
        }
        let mut end = from + d + ", true); }".len();
        // an `else if <guard> { .. }` tail of the same bit
        let rest = text[end..].trim_start();
        if let Some(r) = rest.strip_prefix("else if ") {
            let r_at = text.len() - r.len();
            // the first `{` at paren depth 0 opens the block
            let mut depth = 0i32;
            let mut open = None;
            for (k, &c) in b.iter().enumerate().skip(r_at) {
                match c {
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    b'{' if depth == 0 => {
                        open = Some(k);
                        break;
                    }
                    _ => {}
                }
            }
            let Some(open) = open else { continue };
            let Some(close) = close_of(b, open) else {
                continue;
            };
            let blk = &text[open + 1..close - 1];
            // only the `nz` recompute of this bit: `let nz = ..plane_nz(..); xbp(s, B, nz);`
            let tag = format!("xbp(s, {bit}, nz);");
            // (or what the `nz` strip left of it: an empty block)
            let recompute =
                blk.contains("plane_nz(") && blk.contains(&tag) && !blk.contains("else");
            if !recompute && !blk.trim().is_empty() {
                continue;
            }
            if text[close..].trim_start().starts_with("else") {
                continue;
            }
            end = close;
        } else if rest.starts_with("else") {
            continue;
        }
        out.push_str(&text[last..at]);
        last = end;
        *n += 1;
    }
    out.push_str(&text[last..]);
    out
}

fn strip_xbp_nz(text: &str, keep: &dyn Fn(usize) -> bool, n: &mut usize) -> String {
    const LET: &str = "{ let nz = ";
    let mut cuts: Vec<(usize, usize, usize)> = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find("xbp(s, ") {
        let at = from + i;
        from = at + 7;
        let d = text[from..].bytes().take_while(u8::is_ascii_digit).count();
        if d == 0 || !text[from + d..].starts_with(", nz); }") {
            continue;
        }
        let Ok(b) = text[from..from + d].parse::<usize>() else {
            continue;
        };
        if keep(b) {
            continue;
        }
        let Some(bs) = text[..at].rfind(LET) else {
            continue;
        };
        let mid = &text[bs + LET.len()..at];
        // `<expr>; ` with no block or statement inside the expression
        if !mid.trim_end().ends_with(';')
            || mid
                .trim_end()
                .trim_end_matches(';')
                .contains([';', '{', '}'])
        {
            continue;
        }
        cuts.push((bs, from + d + ", nz); }".len(), at));
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (a, e, at) in cuts {
        if a < last {
            continue;
        }
        out.push_str(&text[last..a]);
        // the expression may STORE (`qa3.to_planes(&mut s.qv, &mut s.qx)` is the store of a wide variable): keep it, drop the `xbp`.
        // (An empty block otherwise: the removed one may be the body of an `if`.)
        let expr = &text[a + LET.len()..at];
        if expr.contains("&mut ") {
            let _ = write!(out, "{{ let _nz = {} }}", expr.trim_end());
        } else {
            out.push_str("{ }");
        }
        last = e;
        *n += 1;
    }
    out.push_str(&text[last..]);
    out
}

/// The checked store: `s.g.qx<N> = <expr>;` of a cold variable `N` (bit `B`) of a plane body becomes the checked form. Returns
/// the text and the set of bits whose store was rewritten.
pub(crate) fn checked_stores(
    body: &str,
    p: &Plan,
    wc: &HashSet<u32>,
    n: &mut usize,
) -> (String, HashSet<usize>) {
    let mut cuts: Vec<(usize, usize, String)> = Vec::new();
    let mut done: HashSet<usize> = HashSet::new();
    for (id, pos, end, wr) in ceil::plane_refs(body, "qx") {
        if !wr || !body[end..].starts_with(" = ") || p.arr_vars.contains(&id) {
            continue;
        }
        let VarClass::Cold(b) = var_class(p, id) else {
            continue;
        };
        if !wc.contains(&id) {
            continue;
        }
        let s0 = ceil::expr_start(body, pos);
        let before = body[..s0].trim_end();
        if !(before.ends_with(';') || before.ends_with('{') || before.ends_with('}')) {
            continue;
        }
        let Some(e) = ceil::stmt_end(body, end) else {
            continue;
        };
        let lhs = &body[s0..end];
        let rhs = &body[end + 3..e - 1];
        if rhs.contains(';') {
            continue;
        }
        cuts.push((
            s0,
            e,
            format!(
                "{{ let ux = {rhs}; if ux != 0 || s.tdc0 != 0 {{ {lhs} = ux; xbp(s, {b}, ux != 0); }} }}"
            ),
        ));
        done.insert(b);
        *n += 1;
    }
    cuts.sort_unstable_by_key(|c| c.0);
    let mut out = String::with_capacity(body.len());
    let mut last = 0;
    for (a, e, with) in cuts {
        if a < last {
            continue;
        }
        out.push_str(&body[last..a]);
        out.push_str(&with);
        last = e;
    }
    out.push_str(&body[last..]);
    (out, done)
}

// ---- units -----------------------------------------------------------------------------------------------------

pub(crate) struct Unit {
    pub(crate) name: String,
    /// The two-state body `<name>_f` exists and cannot leave for a four-state one.
    pub(crate) fast_ok: bool,
    /// The function whose text is the four-state body (`<name>_s`, or `<name>` for a unit with only a four-state body).
    pub(crate) plane_fn: String,
    pub(crate) mono: bool,
    /// The unit's call is a wrapper that does more than choose between `_s` and `_f` (the level memo of an `always @(m)` term,
    /// `if !s.lvi.. { .. } else if c != s.lp.. { u_b(s) }`): the twin must call the wrapper itself, or the memo (`lp`) keeps the
    /// inputs of the last run in tier G while tier S runs the body behind its back, and the next tier-G run skips a body whose
    /// outputs a tier-S run has changed (docs/spikes/v10-c906.md).
    pub(crate) memo: bool,
    pub(crate) reads: HashSet<u32>,
    pub(crate) writes: HashSet<u32>,
    pub(crate) arrs: HashSet<u32>,
}

fn arrays_in(text: &str, p: &Plan) -> HashSet<u32> {
    let mut out = HashSet::new();
    let b = text.as_bytes();
    let mut from = 0;
    while let Some(i) = text[from..].find(".v") {
        let at = from + i + 2;
        from = at;
        let d = b[at..].iter().take_while(|c| c.is_ascii_digit()).count();
        if d == 0 || b.get(at + d).is_some_and(|c| is_ident(*c)) {
            continue;
        }
        if let Ok(id) = text[at..at + d].parse::<u32>()
            && p.arr_vars.contains(&id)
        {
            out.insert(id);
        }
    }
    out
}

pub(crate) fn unit_info(cx: &Ctx, name: &str) -> Option<Unit> {
    let f = format!("{name}_f");
    let s = format!("{name}_s");
    let (plane_fn, mono) = if cx.has(&s) {
        (s, false)
    } else {
        // a unit with only a four-state body is the function itself (and not the `if guard { _s } else { _f }` wrapper)
        let t = cx.text(name)?;
        if t.contains(&format!("{name}_s(s)")) || t.contains(&format!("{name}_f(s)")) {
            return None;
        }
        (name.to_string(), true)
    };
    let ptext = cx.text(&plane_fn)?;
    let ftext = cx.text(&f);
    // a two-state body that calls a four-state one (a bail) is a plane unit
    let fast_ok = ftext.is_some_and(|t| {
        !t.contains("_s(s)")
            && !t.contains("_qn(s)")
            && !t.contains("_q(s)")
            && !t.contains("bail")
            && !t.contains("shs")
    }) && !mono;
    let mut reads = HashSet::new();
    let mut writes = HashSet::new();
    for (id, _, _, wr) in ceil::plane_refs(ptext, "qx") {
        if wr {
            writes.insert(id);
        } else {
            reads.insert(id);
        }
    }
    if crate::tiers_fine::enabled() {
        // lane v10-fine: the read-back of the unit's own store is not a read
        reads = crate::tiers_fine::data_reads(ptext)
            .into_iter()
            .map(|r| r.id)
            .collect();
    }
    let mut arrs = arrays_in(ptext, cx.plan);
    if let Some(t) = ftext {
        arrs.extend(arrays_in(t, cx.plan));
    }
    Some(Unit {
        name: name.to_string(),
        fast_ok,
        plane_fn,
        mono,
        memo: !mono
            && !std::env::var("CARC_TIER_MEMO").is_ok_and(|v| v == "0")
            && cx.text(name).is_some_and(|t| !is_dual_wrapper(t, name)),
        reads,
        writes,
        arrs,
    })
}

/// A plane unit with a two-state body tests its hot inputs at run time and runs the two-state body when they are known
/// (`CARC_TIER_DUAL=1`). Off by default: measured on Vortex saxpy +2.2 % instructions (the hot inputs are unknown most of the time).
/// Lane v10-formsel (`CARC_UNIT_GUARD=<pct>`): a plane unit whose recorded runs (the training run's per-unit counts) took the X-free
/// body in at least `<pct>` percent gets the range guard of `CARC_FINE=1` (its two-state body runs when the bits it reads are known),
/// the other plane units stay plain plane bodies. A unit the recording never ran is guarded only with `CARC_UNIT_GUARD_NOREC=1`.
fn unit_guarded(name: &str) -> bool {
    // default 90 in the self-profile flow; `CARC_UNIT_GUARD=off` turns it off there
    let pct = match std::env::var("CARC_UNIT_GUARD") {
        Ok(v) => v.parse::<u64>().ok(),
        Err(_) if crate::tiers::auto_twin() => Some(90),
        Err(_) => None,
    };
    let Some(pct) = pct else {
        return false;
    };
    match crate::xres::unit_clean_pct(name) {
        Some(c) => c >= pct,
        None => std::env::var("CARC_UNIT_GUARD_NOREC").is_ok_and(|v| v == "1"),
    }
}

fn dual_off() -> bool {
    !std::env::var("CARC_TIER_DUAL").is_ok_and(|v| v == "1")
}

/// The plane units and `WC` (cold variables and arrays that plane units of the cluster store) of a unit list.
pub(crate) fn classify(units: &[Unit], p: &Plan) -> (Vec<bool>, HashSet<u32>) {
    let mut wc: HashSet<u32> = HashSet::new();
    let mut plane = vec![false; units.len()];
    loop {
        let mut changed = false;
        for (k, u) in units.iter().enumerate() {
            let hit = |v: &u32| matches!(var_class(p, *v), VarClass::Hot(_)) || wc.contains(v);
            let pl = !u.fast_ok || u.memo || u.reads.iter().any(hit) || u.arrs.iter().any(hit);
            if pl && !plane[k] {
                plane[k] = true;
                changed = true;
            }
            if plane[k] {
                for w in u.writes.iter().chain(u.arrs.iter()) {
                    if matches!(var_class(p, *w), VarClass::Cold(_)) && wc.insert(*w) {
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            return (plane, wc);
        }
    }
}

// ---- the cluster body ------------------------------------------------------------------------------------------

/// The top-level statements of a block body (without the outer braces): a statement ends at a `;` or at the `}` of a block that
/// is not followed by `else`; the last one may be a tail expression.
fn split_stmts(body: &str) -> Vec<&str> {
    let b = body.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' => depth -= 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    let rest = body[i + 1..].trim_start();
                    if !rest.starts_with("else") {
                        // a block statement (`if .. { .. }`), unless it is part of an expression continuing on the line
                        if rest.starts_with('.') || rest.starts_with('?') || rest.starts_with(';') {
                            // handled by the `;`
                        } else {
                            out.push(body[start..=i].trim());
                            start = i + 1;
                        }
                    }
                }
            }
            b';' if depth == 0 => {
                out.push(body[start..=i].trim());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    let tail = body[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

/// `uD_U(s);` / `uD_U_<sfx>(s);` -> (`uD_U`, `sfx`).
fn unit_stmt(t: &str) -> Option<(&str, &str)> {
    let r = t.strip_suffix("(s);")?;
    if !is_unit_fn(r) {
        return None;
    }
    let b = r.as_bytes();
    // `u<d>_<n>` then an optional `_<sfx>`
    let mut j = 1;
    while b[j].is_ascii_digit() {
        j += 1;
    }
    j += 1;
    while j < b.len() && b[j].is_ascii_digit() {
        j += 1;
    }
    let name = &r[..j];
    let sfx = r[j..].strip_prefix('_').unwrap_or("");
    Some((name, sfx))
}

/// Does `t` call a unit function (`u<d>_<n>[_<sfx>](s)`)?
fn mentions_unit_call(t: &str) -> bool {
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'u' && (i == 0 || !is_ident(b[i - 1])) {
            let mut j = i;
            while j < b.len() && is_ident(b[j]) {
                j += 1;
            }
            if is_unit_fn(&t[i..j]) && t[j..].starts_with("(s)") {
                return true;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    false
}

/// Is `t` the text of `fn <u>(s)` made only of the run-time choice between its two bodies (`if <guard> { <u>_s(s) } else { <u>_f(s) }`)?
pub(crate) fn is_dual_wrapper(t: &str, u: &str) -> bool {
    let Some(o) = t.find(&format!("fn {u}(")) else {
        return false;
    };
    let Some(b0) = t[o..].find('{').map(|i| o + i) else {
        return false;
    };
    let Some(b1) = close_of(t.as_bytes(), b0) else {
        return false;
    };
    let body = t[b0 + 1..b1 - 1].trim();
    body.starts_with("if ")
        && body.contains(&format!("{u}_s(s)"))
        && body.contains(&format!("{u}_f(s)"))
        && body.matches("(s)").count() == 2
        && !body.contains("lvi")
        && !body.contains(';')
}

/// Does `t` call a unit's dual wrapper (`u<d>_<n>(s)`, no suffix)? After the cold twins are made, a cluster function that
/// still does is hot (its wrapper keeps the run-time guard of a counter with a hot bit).
pub(crate) fn has_plain_unit_call(t: &str) -> bool {
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'u' && (i == 0 || !is_ident(b[i - 1])) {
            let mut j = i;
            while j < b.len() && is_ident(b[j]) {
                j += 1;
            }
            let id = &t[i..j];
            if t[j..].starts_with("(s)")
                && is_unit_fn(id)
                && id[1..].bytes().all(|c| c.is_ascii_digit() || c == b'_')
            {
                return true;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    false
}

/// A block `if <guard> { <unit calls> } else { <unit calls> }` of unit calls only: the units of its first branch, in order.
fn group_units(t: &str) -> Option<Vec<&str>> {
    let t = t.trim();
    if !t.starts_with("if ") {
        return None;
    }
    let b = t.as_bytes();
    // the first `{` at paren depth 0 opens the first branch
    let mut depth = 0i32;
    let mut a0 = None;
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'{' if depth == 0 => {
                a0 = Some(i);
                break;
            }
            _ => {}
        }
    }
    let a0 = a0?;
    let a1 = close_of(b, a0)?;
    let tail = t[a1..].trim_start();
    let e = tail.strip_prefix("else")?.trim_start();
    if !e.starts_with('{') {
        return None;
    }
    let eo = t.len() - e.len();
    let b1 = close_of(b, eo)?;
    if !t[b1..].trim().is_empty() {
        return None;
    }
    let mut ua: Vec<&str> = Vec::new();
    for piece in split_stmts(&t[a0 + 1..a1 - 1]) {
        let (u, _) = unit_stmt(piece)?;
        if !ua.contains(&u) {
            ua.push(u);
        }
    }
    let mut ub: HashSet<&str> = HashSet::new();
    for piece in split_stmts(&t[eo + 1..b1 - 1]) {
        let (u, _) = unit_stmt(piece)?;
        ub.insert(u);
    }
    // every unit of the second branch is one of the first (so the sequence of the first covers the group)
    if ub.iter().any(|u| !ua.contains(u)) || ua.is_empty() {
        return None;
    }
    Some(ua)
}

/// Lane v10-bpt. The statement `t` is `if <guard> { THEN } else { ELSE }` where THEN commits pieces of wide variables through `_qc` units
/// (`cu<N> |= u<D>_<U>_qc(s);`, then `u<D>_<U>_qx(s);`). When the guard is a bitmap test that folds to true in tier S (it names a hot bit: hot bits are
/// always set) and every variable the `_qc` units store is hot, tier S runs THEN and the ELSE (the X-free fast arm with its own snapshots) is dead.
/// The units are tier G's own out-of-line functions (exact for any state), so nothing else changes.
fn qc_then(cx: &Ctx, t: &str) -> Option<String> {
    let p = cx.plan;
    let t = t.trim();
    let Some(rest) = t.strip_prefix("if ") else {
        return no("qc: not an if");
    };
    let b = t.as_bytes();
    let mut depth = 0i32;
    let mut a0 = None;
    for (i, &c) in b.iter().enumerate().skip(3) {
        match c {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'{' if depth == 0 => {
                a0 = Some(i);
                break;
            }
            _ => {}
        }
    }
    let a0 = a0?;
    let a1 = close_of(b, a0)?;
    let guard = rest[..a0 - 3].trim();
    // a guard that folds to true runs THEN only; one that stays a run-time test (the unknown planes of the group's inputs) keeps the whole group
    // as tier G's text (the units are G's own functions and the bitmap tests of hot bits are real and set, so it is exact)
    let folded = subst_ctx(guard, p, &HashSet::new());
    let then_only = match crate::tiers::const_guard(&folded) {
        Some(true) => true,
        Some(false) => return no("qc: guard false"),
        None => false,
    };
    let tail = t[a1..].trim_start();
    tail.strip_prefix("else")?;
    let inner = &t[a0 + 1..a1 - 1];
    let mut out = String::new();
    let mut commits = 0usize;
    for piece in split_stmts(inner) {
        let piece = piece.trim();
        if let Some(i) = piece.find("_qc(s);") {
            let head = &piece[..i];
            let u = head
                .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .next()?;
            let name = format!("{u}_qc");
            let Some(text) = cx.text(&name) else {
                return no("qc: no unit text");
            };
            // every commit stores a hot variable (a cold one needs the checked store)
            let Some(at) = text.find("qput_plc(&mut s.") else {
                return no("qc: not a qput_plc commit");
            };
            let r = &text[at..];
            let q = r.find(".qv")? + 3;
            let n = r[q..].bytes().take_while(u8::is_ascii_digit).count();
            let v: u32 = r[q..q + n].parse().ok()?;
            if !matches!(var_class(p, v), VarClass::Hot(_)) {
                return no("qc: stores a cold variable");
            }
            commits += 1;
        } else if !(piece.ends_with("_qx(s);")
            && piece[..piece.len() - "(s);".len()]
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_'))
        {
            return no("qc: other statement in the group");
        }
        out.push_str(piece);
        out.push(' ');
    }
    if commits == 0 {
        return None;
    }
    Some(if then_only {
        format!("{{ {out}}}")
    } else {
        t.to_string()
    })
}

enum Piece<'a> {
    Raw(&'a str),
    /// a statement rewritten by this pass (the taken branch of a `_qc` group)
    Owned(String),
    Unit(&'a str),
    Snap(&'a str),
    Cmp(&'a str),
}

/// `s.g<d>.qx<N>` of `&s.g10.qx25596` in a snapshot / compare statement.
fn qx_target(t: &str, at: usize) -> Option<(u32, &str)> {
    let r = &t[at..];
    let amp = r.find("&s.")?;
    let rest = &r[amp + 1..];
    let end = rest.find([',', ')'])?;
    let path = &rest[..end];
    let q = path.rfind(".qx")?;
    let id: u32 = path[q + 3..].parse().ok()?;
    Some((id, path))
}

/// The cluster's slow sequence `dc<c>_x` as tier S's straight sequence; the unit twins are pushed to `out`.
#[allow(clippy::too_many_lines)]
fn xseq(
    cx: &Ctx,
    c: usize,
    orig: &str,
    direct: bool,
    out: &mut Vec<String>,
    st: &mut HotStats,
) -> Option<String> {
    let p = cx.plan;
    // `direct`: the cluster `dc<c>` itself (a function of per-unit dual wrappers, no `dc<c>_x`): its twin is `dc<c>_t`
    let name = if direct {
        format!("dc{c}")
    } else {
        format!("dc{c}_x")
    };
    let head_at = if direct {
        orig.find(") {").map(|i| i + ") {".len())
    } else {
        orig.find("-> u64 {").map(|i| i + "-> u64 {".len())
    };
    let Some(hb) = head_at else {
        return no("head");
    };
    let body_open = hb - 1;
    let body_end = close_of(orig.as_bytes(), body_open)?;
    let inner = &orig[hb..body_end - 1];
    let stmts = split_stmts(inner);
    // 1. the pieces
    let mut pieces: Vec<Piece> = Vec::new();
    let mut unit_names: Vec<&str> = Vec::new();
    for t in &stmts {
        if t.contains("_qc(") {
            // lane v10-bpt: a group of units that commit pieces of one hot wide variable (`if <hot bit> { cu |= u_qc(s); ..; u_qx(s); } else { .. }`):
            // the hot bit is always set in tier S, so the twin runs the plane branch
            match qc_then(cx, t) {
                Some(then) => {
                    pieces.push(Piece::Owned(then));
                    continue;
                }
                None => return no("qc unit"),
            }
        }
        if t.contains("cb") && t.contains("xb[") && t.contains("let cb") {
            return no("qc unit");
        }
        if let Some((u, _)) = unit_stmt(t) {
            if !unit_names.contains(&u) {
                unit_names.push(u);
            }
            pieces.push(Piece::Unit(u));
        } else if let Some(us) = group_units(t) {
            for u in us {
                if !unit_names.contains(&u) {
                    unit_names.push(u);
                }
                pieces.push(Piece::Unit(u));
            }
        } else if t.starts_with("if carcilator_rt::native::quad::xl(xo")
            && t.contains("quad::xld(")
            && !t.contains("quad::xne(")
        {
            pieces.push(Piece::Snap(t));
        } else if t.starts_with("if carcilator_rt::native::quad::xl(xo")
            && t.contains("quad::xne(")
            && !t.contains("quad::xld(")
        {
            pieces.push(Piece::Cmp(t));
        } else if mentions_unit_call(t) {
            // a unit call in a form this pass does not know
            return no("unknown unit call form");
        } else {
            pieces.push(Piece::Raw(t));
        }
    }
    if unit_names.is_empty() {
        return no("no units");
    }
    // a direct cluster calls the units through their wrappers: each must be the plain dual `if guard { _s } else { _f }` (a level-memo
    // wrapper of an `always @(m)` term, `if !s.lvi.. { .. } else if .. { u_b(s) }`, does more than choose a body)
    if direct
        && unit_names
            .iter()
            .any(|u| !cx.text(u).is_some_and(|t| is_dual_wrapper(t, u)))
    {
        return no("unit wrapper form");
    }
    // 2. units, classes, WC
    let mut units: Vec<Unit> = Vec::new();
    for u in &unit_names {
        units.push(match unit_info(cx, u) {
            Some(x) => x,
            None => return no("unit info"),
        });
    }
    // A level-memo wrapper (`always @(m)`, and `always @*` since LRM 9.2.2.2.2) in a straight twin leaves the unknown plane of a
    // cold output stale (xspec_xchg: the upper half of `y` reads 0 for X); such a cluster keeps tier G's text.
    // `CARC_TIER_MEMO=1` (generation time) lifts this for an A/B run.
    if units.iter().any(|u| u.memo) && !std::env::var("CARC_TIER_MEMO").is_ok_and(|v| v == "1") {
        return no("level memo unit");
    }
    let (plane, wc) = classify(&units, p);
    st.wc_vars += wc.len();
    let real: HashSet<usize> = wc
        .iter()
        .filter_map(|v| p.var_bit.get(v).copied())
        .collect();
    // variables whose unknown-plane reads may not fold to zero: hot, WC, and the ones the plan cannot place
    let nofold: HashSet<u32> = p
        .var_bit
        .keys()
        .copied()
        .filter(|v| !matches!(var_class(p, *v), VarClass::Cold(_)) || wc.contains(v))
        .chain(p.nobit.iter().copied())
        .collect();
    // 3. the unit twins
    let mut calls: HashMap<&str, String> = HashMap::new(); // the statement that runs the unit
    let make_fast = |u_name: &str, out: &mut Vec<String>, st: &mut HotStats| -> Option<String> {
        let f = format!("{u_name}_f");
        let ftext = cx.text(&f)?;
        let tn = format!("{u_name}_f{c}");
        let mut t = strip_xbp(ftext, &|b| !bit_pinned(p, b), &mut st.dropped_xbp);
        t = subst_ctx(&t, p, &real);
        t = rename_head(&t, &f, &tn);
        out.push(t.replace("#[inline(never)]", "#[inline(always)]"));
        Some(tn)
    };
    for (k, u) in units.iter().enumerate() {
        let u_name = u.name.as_str();
        if u.memo {
            // the wrapper itself (tier G's text, exact in tier S: the hot bits are set, a cold bit turning on raises the deopt flag);
            // its stores are plane stores, so its outputs are in `WC` (`classify` made it a plane unit)
            st.plane_units += 1;
            calls.insert(u_name, format!("{u_name}(s);"));
            continue;
        }
        if plane[k] {
            st.plane_units += 1;
            let hit_hot = |v: &u32| matches!(var_class(p, *v), VarClass::Hot(_));
            if !u.fast_ok {
                st.why_nofast += 1;
            } else if u.reads.iter().any(hit_hot) {
                st.why_hot += 1;
            } else if u
                .arrs
                .iter()
                .any(|v| matches!(var_class(p, *v), VarClass::Hot(_)))
            {
                st.why_arr += 1;
            } else {
                st.why_wc += 1;
            }
            if u.writes.iter().any(hit_hot) {
                st.plane_writes_hot += 1;
            }
            let ptext = cx.text(&u.plane_fn)?;
            let tn = format!("{u_name}_p{c}");
            let mut t = ceil::fold_reads(ptext, &nofold, &mut ceil::Stats::default());
            let (t2, done) = checked_stores(&t, p, &wc, &mut st.checked_stores);
            t = t2;
            // the xbp of a hot bit is not run in tier S; the one of a checked store moved into it
            t = strip_xbp(
                &t,
                &|b| {
                    let hot = bit_pinned(p, b);
                    !hot && !done.contains(&b)
                },
                &mut st.dropped_xbp,
            );
            t = subst_ctx(&t, p, &real);
            t = rename_head(&t, &u.plane_fn, &tn);
            let t = if u.mono {
                t
            } else {
                t.replace("#[inline(never)]", "#[inline(always)]")
            };
            let t = t
                .lines()
                .filter(|l| !l.contains("link_section"))
                .collect::<Vec<_>>()
                .join("\n");
            out.push(t);
            // a unit with a two-state body whose unknown-plane inputs are scalars: test them at run time (exact: no bitmap),
            // and run the two-state body when they are all known
            let hot_or_wc =
                |v: &u32| matches!(var_class(p, *v), VarClass::Hot(_)) || wc.contains(v);
            let gated = unit_guarded(u_name);
            let fine = matches!(crate::tiers_fine::mode(), 1 | 2) || gated;
            let census = crate::tiers_fine::census();
            let arrs_hit = u
                .arrs
                .iter()
                .any(|v| matches!(var_class(p, *v), VarClass::Hot(_)) || wc.contains(v));
            if !u.mono && u.fast_ok && !arrs_hit && u.reads.iter().any(hot_or_wc) {
                let b = crate::xres::unit_clean_pct(u_name)
                    .map_or(0, |c| 1 + (c as usize / 10).min(10));
                st.unit_hist[b] += 1;
            }
            // lane v10-fine: the guard of a plane unit with a two-state body tests the bits it reads (and drops the read-back of
            // its own stores); `CARC_TIER_DUAL=1` (v10-tiers2) tests the whole variables
            let fine_reads = if fine || census {
                crate::tiers_fine::data_reads(ptext)
            } else {
                Vec::new()
            };
            let guard_of = |whole: bool| -> Option<Vec<String>> {
                let mut terms = Vec::new();
                for r in fine_reads.iter().filter(|r| hot_or_wc(&r.id)) {
                    let w = crate::tiers_fine::width_of(r.id);
                    let wide = p.wide.contains(&r.id);
                    // a read whose bit range cannot be tested on its own (storage type unknown, ..) tests the whole variable
                    terms.push(
                        crate::tiers_fine::term(r, wide, w, whole)
                            .or_else(|| crate::tiers_fine::term(r, wide, w, true))?,
                    );
                }
                Some(terms)
            };
            let dual = !u.mono
                && u.fast_ok
                && (fine || !dual_off())
                && !arrs_hit
                && u.reads.iter().any(hot_or_wc);
            let static_ok = crate::tiers_fine::mode() != 2
                || fine_reads.iter().filter(|r| hot_or_wc(&r.id)).all(|r| {
                    crate::tiers_fine::static_clear(
                        r.id,
                        &r.ranges,
                        crate::tiers_fine::width_of(r.id),
                    ) == Some(true)
                });
            let call = if dual && fine && crate::tiers_fine::mode() != 3 && static_ok {
                match (guard_of(false), make_fast(u_name, out, st)) {
                    (Some(terms), Some(fnm)) if !terms.is_empty() => {
                        st.unit_guards += usize::from(gated);
                        format!(
                            "if {} {{ {tn}(s); }} else {{ {fnm}(s); }}",
                            terms.join(" || ")
                        )
                    }
                    (g, f) => {
                        if gated {
                            // why a gated unit stays plain: [no guard terms, empty guard, no two-state body]
                            let k = if g.is_none() {
                                0
                            } else if f.is_none() {
                                2
                            } else {
                                1
                            };
                            st.unit_guard_fail[k] += 1;
                        }
                        format!("{tn}(s);")
                    }
                }
            } else if dual && !fine {
                let mut seen: HashSet<u32> = HashSet::new();
                let mut terms: Vec<String> = Vec::new();
                for (id, pos, end, wr) in ceil::plane_refs(ptext, "qx") {
                    if wr || !hot_or_wc(&id) || !seen.insert(id) {
                        continue;
                    }
                    let path = &ptext[ceil::expr_start(ptext, pos)..end];
                    terms.push(if p.wide.contains(&id) {
                        format!("carcilator_rt::native::quad::plane_nz(&{path})")
                    } else {
                        format!("({path} != 0)")
                    });
                }
                match (terms.is_empty(), make_fast(u_name, out, st)) {
                    (false, Some(fnm)) => format!(
                        "if {} {{ {tn}(s); }} else {{ {fnm}(s); }}",
                        terms.join(" || ")
                    ),
                    _ => format!("{tn}(s);"),
                }
            } else {
                format!("{tn}(s);")
            };
            let call = if census {
                let class = if !u.fast_ok {
                    "nofast".to_string()
                } else if u.mono {
                    "mono".to_string()
                } else if arrs_hit {
                    let (mut c, mut d) = (0, 0);
                    for v in u.arrs.iter().filter(|v| hot_or_wc(v)) {
                        let (x, y) = crate::tiers_fine::array_accesses(ptext, *v);
                        c += x;
                        d += y;
                    }
                    format!("arr_c{c}_d{d}")
                } else {
                    "scalar".to_string()
                };
                let rs: Vec<(crate::tiers_fine::VarRead, bool)> = fine_reads
                    .iter()
                    .filter(|r| hot_or_wc(&r.id))
                    .map(|r| (r.clone(), matches!(var_class(p, r.id), VarClass::Hot(_))))
                    .collect();
                let id = crate::tiers_fine::census_note(u_name, c, &class, &rs);
                let mut pre = format!("fc_hit({});", 4 * id);
                if !u.mono && u.fast_ok && !arrs_hit {
                    if let Some(t) = guard_of(true).filter(|t| !t.is_empty()) {
                        let _ = write!(
                            pre,
                            " if !({}) {{ fc_hit({}); }}",
                            t.join(" || "),
                            4 * id + 1
                        );
                    }
                    if let Some(t) = guard_of(false).filter(|t| !t.is_empty()) {
                        let _ = write!(
                            pre,
                            " if !({}) {{ fc_hit({}); }}",
                            t.join(" || "),
                            4 * id + 2
                        );
                    }
                }
                format!("{{ {pre} {call} }}")
            } else {
                call
            };
            calls.insert(u_name, call);
        } else {
            st.fast_units += 1;
            let tn = make_fast(u_name, out, st)?;
            let mut call = format!("{tn}(s);");
            if crate::tiers_fine::census() && u.fast_ok {
                // a unit that is fast only because the read-back of its own store is not a read (`CARC_FINE=1`): count its runs
                let hit = |v: &u32| matches!(var_class(p, *v), VarClass::Hot(_)) || wc.contains(v);
                let old = cx
                    .text(&u.plane_fn)
                    .map(|t| {
                        ceil::plane_refs(t, "qx")
                            .iter()
                            .any(|(id, _, _, wr)| !wr && hit(id))
                    })
                    .unwrap_or(false);
                if old {
                    let id = crate::tiers_fine::census_note(u_name, c, "rb_fast", &[]);
                    call = format!("{{ fc_hit({}); {call} }}", 4 * id);
                }
            }
            calls.insert(u_name, call);
        }
    }
    // 4. the output compare: classes of the unknown planes
    let wide: HashSet<String> = {
        // `let mut ox<K>: [u64; N]` declarations (a wide unknown plane snapshot)
        let mut w = HashSet::new();
        for t in &stmts {
            if let Some(r) = t.strip_prefix("let mut ox")
                && let Some(col) = r.find(": ")
                && r[col + 2..].starts_with('[')
            {
                w.insert(format!("ox{}", &r[..col]));
            }
        }
        w
    };
    let class_of = |id: u32| -> Out {
        match var_class(p, id) {
            VarClass::Hot(_) => Out::Keep,
            VarClass::Cold(_) if wc.contains(&id) => Out::Watch,
            _ => Out::Drop,
        }
    };
    // 5. assemble
    let mut body = String::with_capacity(inner.len());
    let mut emitted: HashSet<&str> = HashSet::new();
    for pc in &pieces {
        match pc {
            Piece::Raw(t) => {
                body.push_str(t);
                body.push(' ');
            }
            Piece::Owned(t) => {
                body.push_str(t);
                body.push(' ');
            }
            Piece::Unit(u) => {
                if emitted.insert(u) {
                    let _ = write!(body, "{} ", calls[u]);
                }
            }
            Piece::Snap(t) => {
                // `if xl(xo1) { ox0 = xld(&s.g.qxN); .. }` -> the kept entries, unconditional
                let o = t.find('{')?;
                let c1 = close_of(t.as_bytes(), o)?;
                let mut kept = String::new();
                for e in split_stmts(&t[o + 1..c1 - 1]) {
                    let Some(at) = e.find("quad::xld(") else {
                        return no("snap form");
                    };
                    let Some((id, _)) = qx_target(e, at) else {
                        return no("snap target");
                    };
                    let lhs = e.split(" = ").next()?.trim();
                    let is_wide = wide.contains(lhs);
                    match class_of(id) {
                        Out::Keep => {
                            kept.push_str(e);
                            kept.push(' ');
                        }
                        Out::Watch if is_wide => {
                            kept.push_str(e);
                            kept.push(' ');
                        }
                        _ => {}
                    }
                }
                let _ = write!(body, "{{ {kept}}} ");
            }
            Piece::Cmp(t) => {
                let o = t.find('{')?;
                let c1 = close_of(t.as_bytes(), o)?;
                let mut kept = String::new();
                for e in split_stmts(&t[o + 1..c1 - 1]) {
                    let Some(at) = e.find("quad::xne(") else {
                        return no("cmp form");
                    };
                    let Some((id, path)) = qx_target(e, at) else {
                        return no("cmp target");
                    };
                    // the direct form: `{ let xc = xne(&s.g.qxN, &ox0); f1 |= xc; xf |= xc; }`
                    let xc_form = e.starts_with("{ let xc = ");
                    // `f1 |= xne(&s.g.qxN, &ox0);`
                    let ox = e[at..].split("&ox").nth(1).and_then(|r| {
                        let d = r.bytes().take_while(u8::is_ascii_digit).count();
                        (d > 0).then(|| format!("ox{}", &r[..d]))
                    })?;
                    let is_wide = wide.contains(&ox);
                    match class_of(id) {
                        Out::Keep => {
                            kept.push_str(e);
                            kept.push(' ');
                        }
                        Out::Watch if is_wide => {
                            kept.push_str(e);
                            kept.push(' ');
                        }
                        Out::Watch if xc_form => {
                            // `{ let xc = <xne>; f1 |= xc; xf |= xc; }`: the expression becomes the test of the plane
                            let a = e.find("let xc = ")? + "let xc = ".len();
                            let z = a + e[a..].find(';')?;
                            let _ = write!(
                                kept,
                                "{}s.{} != 0{} ",
                                &e[..a],
                                path.trim_start_matches("s."),
                                &e[z..]
                            );
                        }
                        Out::Watch => {
                            let lhs = e.split(" |= ").next()?.trim();
                            let _ =
                                write!(kept, "{lhs} |= s.{} != 0; ", path.trim_start_matches("s."));
                        }
                        Out::Drop => {}
                    }
                }
                let _ = write!(body, "{{ {kept}}} ");
            }
        }
    }
    // the head of the original with the new name and the new body
    let head = &orig[..hb];
    let new_name = if direct {
        format!("{name}_t")
    } else {
        format!("{name}t")
    };
    let attrs_head =
        rename_head(head, &name, &new_name).replace("#[inline(never)]", "#[inline(always)]");
    let attrs_head = attrs_head
        .lines()
        .filter(|l| !l.contains("link_section"))
        .collect::<Vec<_>>()
        .join("\n");
    Some(format!(
        "{}{{ {} }}",
        attrs_head.trim_end().trim_end_matches('{'),
        body.trim_end()
    ))
}

#[derive(Clone, Copy)]
enum Out {
    Keep,
    Watch,
    Drop,
}

/// The statements `s.lvi<N> = false;` of `t`, once each.
fn lvi_invalidations(t: &str) -> String {
    let mut seen: Vec<&str> = Vec::new();
    let mut from = 0;
    while let Some(i) = t[from..].find("s.lvi") {
        let at = from + i;
        let r = &t[at + 5..];
        let d = r.bytes().take_while(u8::is_ascii_digit).count();
        from = at + 5;
        if d > 0
            && r[d..].starts_with(" = false;")
            && (at == 0 || !crate::tiers::is_ident(t.as_bytes()[at - 1]))
        {
            let stmt = &t[at..at + 5 + d + " = false;".len()];
            if !seen.contains(&stmt) {
                seen.push(stmt);
            }
        }
    }
    seen.join(" ")
}

/// The twin of a hot cluster that is one function of per-unit dual wrappers (no `dc<c>_x`; lane v10-comb): the same straight
/// sequence as [`xseq`], but the function is the whole cluster (its own marks), named `dc<c>_t`.
fn wordslow_off() -> bool {
    std::env::var("CARC_TIER_WORDSLOW").is_ok_and(|v| v == "0")
}

/// `CARC_TIER_BIS_D` / `CARC_TIER_BIS_W` `=lo:hi[,lo:hi..]` (debug): the direct / word-guard twins are made only for clusters whose
/// index is in a range (unset: all of them). `CARC_TIER_BIS_C` limits every hot cluster twin the same way.
fn bis_off(c: usize, var: &str) -> bool {
    let Ok(v) = std::env::var(var) else {
        return false;
    };
    !v.split(',').any(|r| {
        r.split_once(':').is_some_and(|(a, b)| {
            a.parse::<usize>().is_ok_and(|a| a <= c) && b.parse::<usize>().is_ok_and(|b| c < b)
        })
    })
}

fn direct_twin(cx: &Ctx, c: usize, orig: &str, st: &mut HotStats) -> Option<Vec<String>> {
    // The direct twins are off in the self-profile flow (`CARC_TIERS=auto*`) unless `CARC_TIER_DIRECT=1`: with them XuanTie-C906 cmark
    // computed a wrong CoreMark CRC (docs/spikes/v10-m4.md; `CARC_TIER_DIRECT=0` is right, the cause is not found).
    let auto_off = crate::tiers::tiers_auto_mode().is_some()
        && !std::env::var("CARC_TIER_DIRECT").is_ok_and(|v| v == "1");
    if auto_off
        || bis_off(c, "CARC_TIER_BIS_D")
        || std::env::var("CARC_TIER_DIRECT").is_ok_and(|v| v == "0")
    {
        st.gave_up += 1;
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    let Some(seq) = xseq(cx, c, orig, true, &mut out, st) else {
        st.gave_up += 1;
        return None;
    };
    out.push(seq);
    st.twins += 1;
    st.direct_twins += 1;
    Some(out)
}

/// The twin of hot cluster `dc<c>` (guarded dual path with a slow sequence function `dc<c>_x`): the slow branch only, calling the
/// straight sequence `dc<c>_xt`. Returns the texts of the new functions (the cluster twin is named `dc<c>_t`).
pub(crate) fn cluster_twin(cx: &Ctx, c: usize, st: &mut HotStats) -> Option<Vec<String>> {
    if bis_off(c, "CARC_TIER_BIS_C") {
        st.gave_up += 1;
        return None;
    }
    let nm = format!("dc{c}");
    let xn = format!("dc{c}_x");
    let orig = cx.text(&nm)?;
    let Some(xtext) = cx.text(&xn) else {
        return direct_twin(cx, c, orig, st);
    };
    let mut out: Vec<String> = Vec::new();
    let Some(seq) = xseq(cx, c, xtext, false, &mut out, st) else {
        st.gave_up += 1;
        return None;
    };
    // the cluster: `if xl(guard) { SLOW } else { FAST }` -> `{ SLOW }`, the slow sequence replaced
    let mut n = 0usize;
    let slow = crate::tiers::slow_only_forced(orig, &mut n);
    if n == 0 || !slow.contains(&format!("{xn}(s, k)")) {
        // a guard that is not a counter (the X-present word of one array element: `if xl(word >> 58 != 0) { dc_x } else { fast }`): the
        // dual path stays, its slow branch is the straight sequence (run-time guard, so the cheap fast branch of an X-free run is kept;
        // tier S runs tier G's fast text unchanged, as before). `CARC_TIER_WORDSLOW=0` leaves these clusters alone.
        let call = format!("{xn}(s, k)");
        if wordslow_off() || bis_off(c, "CARC_TIER_BIS_W") || orig.matches(&call).count() != 1 {
            st.gave_up += 1;
            return no("cluster form");
        }
        let cl = orig.replace(&call, &format!("{xn}t(s, k)"));
        out.push(rename_head(&cl, &nm, &format!("{nm}_t")));
        out.push(seq);
        st.twins += 1;
        st.word_twins += 1;
        return Some(out);
    }
    let mut cl = slow.replace(&format!("{xn}(s, k)"), &format!("{xn}t(s, k)"));
    // the fast branch invalidates the level memos of its `always @(m)` terms (`s.lvi<N> = false;`); the straight sequence replaces
    // the fast branch, so it must do the same (a forced re-run of the four-state path is always safe)
    let inval = lvi_invalidations(orig);
    if !inval.is_empty()
        && let Some(close) = cl.rfind('}')
    {
        cl.insert_str(close, &format!(" {inval}"));
    }
    out.push(rename_head(&cl, &nm, &format!("{nm}_t")));
    out.push(seq);
    st.twins += 1;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan() -> Plan {
        // bits 0..8: 0,1 hot; 2,3 cold; vars 10 -> bit 0 (hot), 11 -> 1 (hot), 12 -> 2, 13 -> 3 (cold)
        let mut vb = HashMap::new();
        for (v, b) in [(10u32, 0usize), (11, 1), (12, 2), (13, 3)] {
            vb.insert(v, b);
        }
        Plan {
            nbits: 64,
            cold: vec![!0b11u64],
            cx_cold: vec![],
            cx_sets: Vec::new(),
            var_bit: vb,
            arr_vars: HashSet::new(),
            nobit: HashSet::new(),
            bit_names: (0..4).collect(),
            wide: HashSet::new(),
        }
    }

    #[test]
    fn split_and_units() {
        let v = split_stmts(
            "let a = 1; u0_1_s(s); if c { u0_2_qn(s); } else { u0_2_f(s); } u0_3(s); tail",
        );
        assert_eq!(
            v,
            vec![
                "let a = 1;",
                "u0_1_s(s);",
                "if c { u0_2_qn(s); } else { u0_2_f(s); }",
                "u0_3(s);",
                "tail"
            ]
        );
        assert_eq!(unit_stmt("u0_1_s(s);"), Some(("u0_1", "s")));
        assert_eq!(unit_stmt("u12_345(s);"), Some(("u12_345", "")));
        assert_eq!(unit_stmt("u0_1_qx(s);"), Some(("u0_1", "qx")));
        assert_eq!(
            group_units(
                "if ((s.cx[3] as u64)) != 0 { u0_1_qn(s); u0_2_qn(s); u0_1_qx(s); } else { u0_1_f(s); u0_2_f(s); }"
            ),
            Some(vec!["u0_1", "u0_2"])
        );
        // a second-branch unit that the first does not name
        assert_eq!(
            group_units("if g { u0_1_qn(s); } else { u0_9_f(s); }"),
            None
        );
    }

    #[test]
    fn bitmap_tests_become_constants() {
        let p = plan();
        let real: HashSet<usize> = [2usize].into_iter().collect();
        // byte 0 holds the real bit 2: kept; xbc of hot bit 0 true, of cold 3 false, of real 2 kept
        let t = subst_ctx(
            "a s.xb[0] b xbc(s, 0) c xbc(s, 3) d xbc(s, 2)",
            &p,
            &HashSet::new(),
        );
        assert!(t.contains("a 0x3u8 b true c false d false"), "{t}");
        let t = subst_ctx("a s.xb[0] b xbc(s, 2) c xbc(s, 0)", &p, &real);
        assert!(t.contains("a s.xb[0] b xbc(s, 2) c true"), "{t}");
        let t = subst_ctx("s.xb[1] ^= 4; x s.xb[1]", &p, &HashSet::new());
        assert!(t.contains("s.xb[1] ^= 4; x 0x0u8"), "{t}");
    }

    #[test]
    fn xbp_of_hot_bits_is_dropped_and_cold_stores_are_checked() {
        let p = plan();
        let mut n = 0;
        let body = "{ let q = v1; s.g0.qv12 = q.v; s.g10.qx12 = q.u; { let nz = s.g10.qx12 != 0; xbp(s, 2, nz); } }\n{ let q = v2; s.g0.qv10 = q.v; s.g10.qx10 = q.u; { let nz = s.g10.qx10 != 0; xbp(s, 0, nz); } }";
        let wc: HashSet<u32> = [12u32].into_iter().collect();
        let (t, done) = checked_stores(body, &p, &wc, &mut n);
        assert_eq!(n, 1);
        assert!(done.contains(&2));
        assert!(
            t.contains(
                "{ let ux = q.u; if ux != 0 || s.tdc0 != 0 { s.g10.qx12 = ux; xbp(s, 2, ux != 0); } }"
            ),
            "{t}"
        );
        let mut d = 0;
        let r = strip_xbp(
            &t,
            &|b| {
                let hot = bit_hot(&p, b);
                !hot && !done.contains(&b)
            },
            &mut d,
        );
        assert_eq!(d, 2, "{r}");
        assert!(!r.contains("xbp(s, 0, nz)"), "{r}");
        // the cold bit's xbp of the checked store (inside the new text) stays: it is not a `nz` block
        assert!(r.contains("xbp(s, 2, ux != 0)"), "{r}");
    }

    #[test]
    fn the_wide_partial_store_tail_of_a_hot_bit_is_dropped() {
        let hot = |b: usize| b == 7;
        let body = "{ let unk = qput_pl(&mut s.g4.qv1, &mut s.g9.qx1, 520, 8i64, qq); if unk { xbp(s, 7, true); } else if ((s.xb[820] & 0x8) as u64) != 0 { let nz = carcilator_rt::native::quad::plane_nz(&s.g9.qx1); xbp(s, 7, nz); } }\n{ let unk = qput_pl(&mut s.g4.qv2, &mut s.g9.qx2, 520, 8i64, qq); if unk { xbp(s, 9, true); } else if ((s.xb[820] & 0x8) as u64) != 0 { let nz = carcilator_rt::native::quad::plane_nz(&s.g9.qx2); xbp(s, 9, nz); } }\n{ let unk = qput_pl(&mut s.g4.qv3, &mut s.g9.qx3, 5, 8i64, qq); if unk { xbp(s, 7, true); } }";
        let mut n = 0;
        let r = strip_unk_forms(body, &|b| !hot(b), &mut n);
        assert_eq!(n, 2, "{r}");
        let emptied = "{ let unk = q(); if unk { xbp(s, 7, true); } else if ((s.xb[820] & 0x8) as u64) != 0 { } }";
        let r2 = strip_unk_forms(emptied, &|b| !hot(b), &mut n);
        assert!(!r2.contains("xbp") && !r2.contains("else"), "{r2}");
        assert!(!r.contains("xbp(s, 7"), "{r}");
        assert!(
            r.contains("xbp(s, 9, true)") && r.contains("xbp(s, 9, nz)"),
            "{r}"
        );
        assert_eq!(r.matches("let unk").count(), 3, "{r}");
    }

    #[test]
    fn classify_fixpoint() {
        let p = plan();
        let u = |n: &str, reads: &[u32], writes: &[u32], fast_ok: bool| Unit {
            name: n.into(),
            fast_ok,
            plane_fn: format!("{n}_s"),
            mono: false,
            memo: false,
            reads: reads.iter().copied().collect(),
            writes: writes.iter().copied().collect(),
            arrs: HashSet::new(),
        };
        // u1 reads hot 10 and writes cold 12 (WC); u2 reads 12 -> plane; u3 reads cold 13 only -> fast
        let units = vec![
            u("u0_1", &[10], &[12], true),
            u("u0_2", &[12], &[13], true),
            u("u0_3", &[13], &[], true),
        ];
        let (pl, wc) = classify(&units, &p);
        assert_eq!(pl, vec![true, true, true]); // u3 reads 13, which u2 (plane) stores
        assert!(wc.contains(&12) && wc.contains(&13));
        let units = vec![u("u0_1", &[10], &[12], true), u("u0_3", &[13], &[], true)];
        let (pl, _) = classify(&units, &p);
        assert_eq!(pl, vec![true, false]);
    }

    /// A cluster that is one function of per-unit dual wrappers (no `dc<c>_x`): `dc<c>_t` is the straight sequence of the whole
    /// function (lane v10-comb), its compare entries in the `{ let xc = xne(..); f |= xc; xf |= xc; }` form.
    #[test]
    fn a_cluster_of_unit_wrappers_gets_a_straight_twin() {
        let src = "\
fn u0_1_f(s: &mut D0) { s.g0.qv12 = s.g0.qv11; }
fn u0_1_s(s: &mut D0) { let v0 = Qn::<u8, 8>::raw(s.g0.qv10, s.g10.qx10); s.g0.qv12 = v0.v; s.g10.qx12 = v0.u; { let nz = s.g10.qx12 != 0; xbp(s, 2, nz); } }
fn u0_1(s: &mut D0) { if carcilator_rt::native::quad::xl(((s.cx[3] as u64)) != 0) { u0_1_s(s) } else { u0_1_f(s) } }
pub(crate) fn dc5(s: &mut D0, _k: &mut Kernel<World>) { let mut f0 = false; let mut xf = false; let xo0 = ((s.cx[3] as u64)) != 0; let mut ox0: u8 = 0; if carcilator_rt::native::quad::xl(xo0) { ox0 = carcilator_rt::native::quad::xld(&s.g10.qx12); } u0_1(s); if carcilator_rt::native::quad::xl(xo0 | (((s.cx[3] as u64)) != 0)) { { let xc = carcilator_rt::native::quad::xne(&s.g10.qx12, &ox0); f0 |= xc; xf |= xc; } } s.dm[0] |= (f0 as u64) << 3; }
";
        let mut items: Vec<Item> = Vec::new();
        for name in ["u0_1_f", "u0_1_s", "u0_1", "dc5"] {
            let at = src.find(&format!("fn {name}(")).unwrap();
            let start = src[..at].rfind('\n').map_or(0, |i| i + 1);
            let end = start + src[start..].find(";\n").map_or(src.len() - start, |_| 0);
            let end = if end == start {
                start + src[start..].find('\n').unwrap()
            } else {
                end
            };
            items.push(Item {
                start,
                end,
                name: name.to_string(),
            });
        }
        let by_name: HashMap<&str, &Item> = items.iter().map(|i| (i.name.as_str(), i)).collect();
        let p = plan();
        let cx = Ctx {
            plan: &p,
            src,
            by_name: &by_name,
        };
        assert!(has_plain_unit_call(cx.text("dc5").unwrap()));
        assert!(!has_plain_unit_call("u0_1_s(s); u0_2_f(s);"));
        let mut st = HotStats::default();
        let out = cluster_twin(&cx, 5, &mut st).expect("a twin");
        let all = out.join("\n");
        assert_eq!(st.direct_twins, 1);
        // the unit is a plane unit (it reads the hot wire 10): its inlined body is called, no wrapper
        assert!(all.contains("fn u0_1_p5("), "{all}");
        let twin = out.iter().find(|t| t.contains("fn dc5_t(")).expect("dc5_t");
        assert!(
            twin.contains("u0_1_p5(s);") && !twin.contains("u0_1(s);"),
            "{twin}"
        );
        // cold wire 12 is stored by the plane unit: a narrow `Watch` output, compared as `qx != 0`; the snapshot is dropped
        assert!(
            twin.contains("let xc = s.g10.qx12 != 0; f0 |= xc; xf |= xc;"),
            "{twin}"
        );
        assert!(!twin.contains("xld("), "{twin}");
        // the marks of the cluster itself stay
        assert!(twin.contains("s.dm[0] |= (f0 as u64) << 3;"), "{twin}");
    }

    #[test]
    fn only_the_plain_dual_wrapper_is_replaced() {
        let dual = "fn u0_9(s: &mut D0) { if carcilator_rt::native::quad::xl(((s.cx[195] as u64)) != 0) { u0_9_s(s) } else { u0_9_f(s) } }\n";
        assert!(is_dual_wrapper(dual, "u0_9"));
        // the level-memo wrapper of an `always @(m)` term
        let lvi = "fn u0_2(s: &mut D0) {\n    let c0 = (s.qv0 as u8) | ((s.qx0 as u8) << 1);\n    if !s.lvi2 {\n        s.lvi2 = true; s.lp2_0 = c0;\n    } else if c0 != s.lp2_0 {\n         s.lp2_0 = c0;\n        u0_2_b(s);\n    }\n}\n";
        assert!(!is_dual_wrapper(lvi, "u0_2"));
    }
}
