// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Hot clocked-arm twins of tier S (lane v10-cover, `CARC_TIERS=1 CARC_TIER_HOT=twin`; `docs/spikes/v10-cover.md`).
//!
//! A clocked arm (`cra<w>_<b>`, or a match arm of `crun<w>`) that names a unit with a hot input keeps tier G's dual text in
//! tier S: per unit `if xl(cx[K]) { snapshot; uN_s(s); compare } else { snapshot; inline two-state body; compare }`, the
//! plane body out of line (`uN_s`, with its `xbp` of every output and its unknown-plane reads of every input), often under
//! a group guard `if xl(cx[G]) { unit blocks } else { two-state blocks }`.
//!
//! The twin uses the per-unit static decision of the hot cluster twins (`tiers_hot.rs`):
//!
//! * the units of the arm are classified once (`classify`: *plane* when the unit has no two-state body, reads a hot variable
//!   or array, or reads a cold variable some plane unit of the arm stores (`WC`); every other unit is *fast*);
//! * a **plane** unit's block becomes `{ snapshot; uN_p<k>(s); compare }`: no guard (the plane body is exact for known inputs
//!   too), the body inlined with the reads of cold variables outside `WC` folded to a known value, the store of a cold
//!   variable's unknown plane checked (`if ux != 0 || s.tdeopt { store; xbp(true) }`: the deopt), the `xbp` of hot outputs
//!   dropped (the hot bits of `xb` are always set while tier S runs);
//! * a **fast** unit's block is not touched (it keeps its runtime test of `cx[K]`, which is exact);
//! * a group guard `if xl(cx[G]) { .. } else { .. }` whose counter `G` holds a hot bit is true throughout tier S (entry sets
//!   the hot bits, `xflip` ignores their clears), so the group is its first branch only.
//!
//! An arm with a unit call this pass does not know (any `uN_M(s)` or `uN_M_<sfx>(s)` other than `_s` / `_f`, a `bail`, a
//! direct `xbp`) is left alone.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::ceil;
use crate::tiers::{Plan, close_of, is_ident, rename_head};
use crate::tiers_hot::{
    Ctx, HotStats, Unit, VarClass, checked_stores, classify, is_unit_fn, strip_xbp, subst_ctx,
    unit_info, var_class,
};

static ARMS: AtomicUsize = AtomicUsize::new(0);
static PLANE: AtomicUsize = AtomicUsize::new(0);
static GROUPS: AtomicUsize = AtomicUsize::new(0);
static GAVE_UP: AtomicUsize = AtomicUsize::new(0);
static TAG: AtomicUsize = AtomicUsize::new(100_000);

/// The counters as one line (`CARC_NATIVE_LOG`).
pub(crate) fn describe() -> String {
    format!(
        "hot arm twins {} ({} gave up): {} plane unit blocks, {} group guards folded",
        ARMS.load(Ordering::Relaxed),
        GAVE_UP.load(Ordering::Relaxed),
        PLANE.load(Ordering::Relaxed),
        GROUPS.load(Ordering::Relaxed)
    )
}

const IF_XL: &str = "if carcilator_rt::native::quad::xl(";

/// The unit calls `u<d>_<n>_s(s);` of `t`: (base name, start of the call, end of the call including `;`).
fn plane_calls(t: &str) -> Vec<(&str, usize, usize)> {
    let b = t.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'u' && (i == 0 || !is_ident(b[i - 1])) {
            let mut j = i;
            while j < b.len() && is_ident(b[j]) {
                j += 1;
            }
            let nm = &t[i..j];
            if let Some(base) = nm.strip_suffix("_s")
                && is_unit_fn(nm)
                && t[j..].starts_with("(s);")
            {
                out.push((base, i, j + 4));
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// The statements `u<d>_<n>(s);` of `t` (a unit with only a four-state body, or the dispatching wrapper of a dual one).
fn bare_calls(t: &str) -> Vec<(&str, usize, usize)> {
    let b = t.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'u' && (i == 0 || !is_ident(b[i - 1])) {
            let mut j = i;
            while j < b.len() && is_ident(b[j]) {
                j += 1;
            }
            let nm = &t[i..j];
            if is_unit_fn(nm) && is_bare(nm) && t[j..].starts_with("(s);") {
                out.push((nm, i, j + 4));
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// `u<d>_<n>`: no suffix.
fn is_bare(nm: &str) -> bool {
    nm.strip_prefix('u')
        .and_then(|r| r.split_once('_'))
        .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
}

/// Does `t` call a unit function in a form other than `_s(s)` / `_f(s)`, or contain something that makes X by itself?
fn unknown_forms(t: &str) -> bool {
    if t.contains("bail") || t.contains("xbp(") || t.contains("xflip(") {
        return true;
    }
    let b = t.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'u' && (i == 0 || !is_ident(b[i - 1])) {
            let mut j = i;
            while j < b.len() && is_ident(b[j]) {
                j += 1;
            }
            let nm = &t[i..j];
            if is_unit_fn(nm)
                && t[j..].starts_with('(')
                && !(is_bare(nm) || nm.ends_with("_s") || nm.ends_with("_f"))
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

/// `if xl(G) { A } else { B }` at `i`: (guard, A without braces, B without braces, end of the whole statement).
fn parse_block(t: &str, i: usize) -> Option<(&str, &str, &str, usize)> {
    let b = t.as_bytes();
    let gopen = i + IF_XL.len() - 1;
    let gend = close_of(b, gopen)?;
    let g = &t[gopen + 1..gend - 1];
    let a0 = gend + t[gend..].find('{')?;
    if !t[gend..a0].trim().is_empty() {
        return None;
    }
    let a1 = close_of(b, a0)?;
    let tail = &t[a1..];
    let tt = tail.trim_start();
    let e = tt.strip_prefix("else")?;
    let off = a1 + (tail.len() - tt.len()) + 4;
    let b0 = off + t[off..].find('{')?;
    if !e.trim_start().starts_with('{') || !t[off..b0].trim().is_empty() {
        return None;
    }
    let b1 = close_of(b, b0)?;
    Some((g, &t[a0 + 1..a1 - 1], &t[b0 + 1..b1 - 1], b1))
}

/// The counter of a guard `((s.cx[K] as u64)) != 0`.
fn cx_guard(g: &str) -> Option<usize> {
    let r = g.trim().strip_prefix("((s.cx[")?;
    let d = r.bytes().take_while(u8::is_ascii_digit).count();
    if d == 0 || r[d..].trim() != "] as u64)) != 0" {
        return None;
    }
    r[..d].parse().ok()
}

struct Env<'a> {
    plan: &'a Plan,
    /// base name -> the twin function of its plane body
    plane: HashMap<String, String>,
    classes: HashMap<String, bool>,
}

fn rewrite_text(t: &str, e: &Env, st: &mut (usize, usize)) -> String {
    let mut out = String::with_capacity(t.len());
    let mut pos = 0usize;
    let b = t.as_bytes();
    while let Some(rel) = t[pos..].find(IF_XL) {
        let i = pos + rel;
        let boundary = i == 0 || !is_ident(b[i - 1]);
        let parsed = if boundary { parse_block(t, i) } else { None };
        let Some((g, a, bb, end)) = parsed else {
            out.push_str(&t[pos..i + 2]);
            pos = i + 2;
            continue;
        };
        let calls = plane_calls(a);
        // a unit block: one plane call, no nested guard, and no plane call in the else branch
        if calls.len() == 1
            && !a.contains(IF_XL)
            && plane_calls(bb).is_empty()
            && e.classes.get(calls[0].0) == Some(&true)
            && let Some(tn) = e.plane.get(calls[0].0)
        {
            let (_, cs, ce) = calls[0];
            out.push_str(&t[pos..i]);
            let _ = write!(out, "{{ {}{tn}(s);{} }}", &a[..cs], &a[ce..]);
            st.0 += 1;
            pos = end;
            continue;
        }
        // a group guard with a hot counter
        if !calls.is_empty()
            && a.contains(IF_XL)
            && plane_calls(bb).is_empty()
            && let Some(k) = cx_guard(g)
            && e.plan.cx_cold.get(k) == Some(&false)
        {
            out.push_str(&t[pos..i]);
            let _ = write!(out, "{{ {} }}", rewrite_text(a, e, st));
            st.1 += 1;
            pos = end;
            continue;
        }
        out.push_str(&t[pos..i + 2]);
        pos = i + 2;
    }
    out.push_str(&t[pos..]);
    out
}

/// The hot twin of one arm text (a `cra` function, or the block of a match arm): its new text and the unit twins.
pub(crate) fn twin(cx: &Ctx, arm: &str) -> Option<(String, Vec<String>)> {
    let p = cx.plan;
    if unknown_forms(arm) {
        GAVE_UP.fetch_add(1, Ordering::Relaxed);
        return None;
    }
    let calls = plane_calls(arm);
    let bare = bare_calls(arm);
    if calls.is_empty() {
        return None;
    }
    let mut names: Vec<&str> = Vec::new();
    for (n, _, _) in calls.iter().chain(bare.iter()) {
        if !names.contains(n) {
            names.push(n);
        }
    }
    let mut units: Vec<Unit> = Vec::new();
    for n in &names {
        match unit_info(cx, n) {
            Some(u) => units.push(u),
            None => {
                GAVE_UP.fetch_add(1, Ordering::Relaxed);
                return None;
            }
        }
    }
    let (plane, wc) = classify(&units, p);
    let real: HashSet<usize> = wc
        .iter()
        .filter_map(|v| p.var_bit.get(v).copied())
        .collect();
    let nofold: HashSet<u32> = p
        .var_bit
        .keys()
        .copied()
        .filter(|v| !matches!(var_class(p, *v), VarClass::Cold(_)) || wc.contains(v))
        .chain(p.nobit.iter().copied())
        .collect();
    let tag = TAG.fetch_add(1, Ordering::Relaxed);
    let mut texts: Vec<String> = Vec::new();
    let mut env = Env {
        plan: p,
        plane: HashMap::new(),
        classes: HashMap::new(),
    };
    let mut hs = HotStats::default();
    for (k, u) in units.iter().enumerate() {
        env.classes.insert(u.name.clone(), plane[k]);
        if !plane[k] {
            continue;
        }
        let ptext = cx.text(&u.plane_fn)?;
        let tn = format!("{}_p{tag}", u.name);
        let mut t = ceil::fold_reads(ptext, &nofold, &mut ceil::Stats::default());
        let (t2, done) = checked_stores(&t, p, &wc, &mut hs.checked_stores);
        t = t2;
        t = strip_xbp(
            &t,
            &|b| {
                let hot = crate::tiers_hot::bit_hot(p, b) && p.bit_names.contains(&b);
                !hot && !done.contains(&b)
            },
            &mut hs.dropped_xbp,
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
        texts.push(t);
        env.plane.insert(u.name.clone(), tn);
    }
    let mut st = (0usize, 0usize);
    let mut new = rewrite_text(arm, &env, &mut st);
    // the units with only a four-state body: the inlined plane twin at the statement
    for (n, _, _) in bare.iter().rev() {
        if let Some(tn) = env.plane.get(*n) {
            new = new.replace(&format!("{n}(s);"), &format!("{tn}(s);"));
            st.0 += 1;
        }
    }
    if new == arm {
        return None;
    }
    ARMS.fetch_add(1, Ordering::Relaxed);
    PLANE.fetch_add(st.0, Ordering::Relaxed);
    GROUPS.fetch_add(st.1, Ordering::Relaxed);
    Some((new, texts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guards_and_blocks_parse() {
        assert_eq!(cx_guard("((s.cx[5401] as u64)) != 0"), Some(5401));
        assert_eq!(cx_guard("((s.cx[5401] as u64) | 3) != 0"), None);
        let t = "{ if carcilator_rt::native::quad::xl(((s.cx[7] as u64)) != 0) { let b = 1; u0_628_s(s); { ch } } else { fast } }";
        let i = t.find(IF_XL).unwrap();
        let (g, a, b, end) = parse_block(t, i).unwrap();
        assert_eq!(g, "((s.cx[7] as u64)) != 0");
        assert!(a.contains("u0_628_s(s);"));
        assert_eq!(b.trim(), "fast");
        assert_eq!(&t[end..], " }");
        let c = plane_calls(a);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].0, "u0_628");
        assert!(unknown_forms("u0_1_qc(s);"));
        assert!(!unknown_forms("u0_1_s(s); u0_2_f(s);"));
        assert!(unknown_forms("a { xbp(s, 1, nz); }"));
    }
}
