// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Bit-range granularity for the plane/fast decision of the hot cluster twins (lane v10-fine, `docs/spikes/v10-fine.md`).
//!
//! The hot/cold split of `tiers.rs` is per VARIABLE: a unit that reads any bit of a variable of the X region is a *plane* unit
//! (its four-state body, about 80 instructions per run). Most such units read only a few BITS of the variable (`v.sel(7)` of a
//! 64-bit bus), and those bits are often known at run time. This module
//!
//! * finds, in the text of a plane unit, which bits of each variable the unit DATA-reads (the `Qn::raw(qv, qx)` /
//!   `from_planes` locals are followed to their `.sel::<U, W>(<const>)` uses, `qsel_pl` windows with a constant offset are
//!   taken as they are; the unknown-plane read-back of the unit's own store (`let nz = s.qx != 0;`, the X-present bit
//!   maintenance) and the preserving read of a partial store (`raw(..).set_slice(..)`) are not data reads);
//! * builds the run-time guard `(qx & MASK) != 0 || ..` of those bits. The unit runs its two-state body (`_f`, inlined) when
//!   the guard is false and its plane body otherwise. The guard reads the real unknown planes immediately before the unit runs,
//!   so it is exact whatever the training run said or the program does (no deopt, no tier change, no invariant): a two-state
//!   body computes the four-state result when every bit it depends on is known, and its stores of known outputs are what the
//!   fast units of the same cluster already do.
//!
//! The recording of the training run (the per-bit OR of the unknown plane over the second half) is only a PREDICTOR here: the
//! census (`CARC_FINE_CENSUS`) prints which ranges lie outside the recorded mask.
//!
//! Knobs (all off by default): `CARC_FINE=1` guard by ranges and drop the read-back reads from the classification;
//! `CARC_FINE_CENSUS=1` count the runs of every plane unit (total, whole-variable guard passes, range guard passes) and print
//! them at exit with `CARC_TIER_STATS=1`; `CARC_FINE_LOG=<file>` appends one line per plane unit at generation.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::ceil;

thread_local! {
    /// variable id -> (width, name), of the plan being generated
    static VARS: RefCell<HashMap<u32, (u32, String)>> = RefCell::new(HashMap::new());
    /// next census id
    static NEXT_ID: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The variables of the plan (called by `tiers::prepare`).
pub(crate) fn note_vars(it: impl Iterator<Item = (u32, u32, String)>) {
    if !(enabled()
        || census()
        || log_path().is_some()
        || std::env::var_os("CARC_UNIT_GUARD").is_some()
        || crate::tiers::tiers_auto_mode().is_some())
    {
        return;
    }
    VARS.with(|v| {
        let mut v = v.borrow_mut();
        v.clear();
        for (id, w, n) in it {
            v.insert(id, (w, n));
        }
    });
    NEXT_ID.with(|c| c.set(0));
}

fn on(k: &str) -> bool {
    std::env::var(k).is_ok_and(|v| v == "1")
}

/// The mode: 0 off; `CARC_FINE=1` range guards on every plane unit with a two-state body, `2` only on units whose ranges the
/// recording leaves clear (a well predicted guard), `3` no guards (only the read-back is dropped from the classification),
/// `4` the read-back fix and range guards on the units `CARC_UNIT_GUARD` selects only.
pub(crate) fn mode() -> u8 {
    match std::env::var("CARC_FINE").as_deref() {
        Ok("1") => 1,
        Ok("2") => 2,
        Ok("3") => 3,
        Ok("4") => 4,
        Ok(_) => 0,
        // the self-profile flow (`CARC_TIERS=auto`): the read-back fix and the guards of `CARC_UNIT_GUARD`
        Err(_) if crate::tiers::tiers_auto_mode().is_some() => 4,
        Err(_) => 0,
    }
}

pub(crate) fn enabled() -> bool {
    mode() != 0
}

/// `CARC_FINE_CENSUS=1`.
pub(crate) fn census() -> bool {
    on("CARC_FINE_CENSUS")
}

fn log_path() -> Option<String> {
    std::env::var("CARC_FINE_LOG")
        .ok()
        .filter(|v| !v.is_empty())
}

/// The runtime text of the census (counters and the dump the tier report calls), when it is on.
pub(crate) fn census_runtime() -> (String, &'static str) {
    if !census() {
        return (String::new(), "");
    }
    (
        "static FC: [std::sync::atomic::AtomicU64; 1 << 18] = [const { std::sync::atomic::AtomicU64::new(0) }; 1 << 18];\n\
         #[inline(always)]\nfn fc_hit(i: usize) {\n    FC[i].fetch_add(1, std::sync::atomic::Ordering::Relaxed);\n}\n\
         #[inline(never)]\nfn fc_dump() {\n    for i in 0..(1usize << 16) {\n        let r = FC[4 * i].load(std::sync::atomic::Ordering::Relaxed);\n        if r != 0 {\n            eprintln!(\"FC {} {} {} {}\", i, r, FC[4 * i + 1].load(std::sync::atomic::Ordering::Relaxed), FC[4 * i + 2].load(std::sync::atomic::Ordering::Relaxed));\n        }\n    }\n}\n"
            .to_string(),
        "    fc_dump();\n",
    )
}

/// What a plane unit reads of one variable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VarRead {
    pub(crate) id: u32,
    /// the unknown plane as written in the text (`s.g10.qx24556`)
    pub(crate) path: String,
    /// the storage type of a narrow variable's planes (`u8` .. `u128`), when the read names it
    pub(crate) ty: Option<String>,
    /// the bits read, `(lsb, width)` pairs; `None` = all of them
    pub(crate) ranges: Option<Vec<(u32, u32)>>,
}

enum Rd {
    /// not a data read (read-back of the unit's own store, the preserving read of a partial store, an unused local)
    Skip,
    Whole,
    Ranges(Vec<(u32, u32)>),
}

fn is_ident_byte(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The text before a `.qx<N>` read ends a `let nz = ` / `let nz = ..plane_nz(&`: the unit's own X-present bit maintenance.
fn is_readback(before: &str) -> bool {
    let b = before
        .strip_suffix("carcilator_rt::native::quad::plane_nz(&")
        .unwrap_or(before);
    b.ends_with("let nz = ") || b.ends_with("let _nz = ")
}

/// `(type, width)` of the `Qn::<T, W>::` that ends `b` (just before `raw(` / `from_planes(`).
fn qn_type(b: &str) -> Option<(String, u32)> {
    let i = b.rfind("Qn::<")?;
    let inner = b[i + 5..].strip_suffix(">::")?;
    let (t, w) = inner.rsplit_once(", ")?;
    Some((t.to_string(), w.parse().ok()?))
}

/// Strip the chain `s.g<d>.qv<id>` (and a leading `&`) that ends `b`; the rest.
fn strip_qv(b: &str, id: u32, amp: bool) -> Option<&str> {
    let b = b.strip_suffix(&format!(".qv{id}"))?;
    let k = b
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
        .map_or(0, |i| i + 1);
    let b = &b[..k];
    if amp { b.strip_suffix('&') } else { Some(b) }
}

/// The uses of the local `name` in `text` (not its `let`): the ranges they select, or `Whole`.
fn local_uses(text: &str, name: &str) -> Rd {
    let b = text.as_bytes();
    let mut ranges: Vec<(u32, u32)> = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        if at > 0 && is_ident_byte(b[at - 1]) {
            continue;
        }
        if from < b.len() && is_ident_byte(b[from]) {
            continue;
        }
        // its `let`
        if text[..at].ends_with("let ") && text[from..].starts_with(':') {
            continue;
        }
        let rest = &text[from..];
        let Some(r) = rest.strip_prefix(".sel::<") else {
            return Rd::Whole;
        };
        // `.sel::<U, W>(<n>i64)`
        let Some(close) = r.find(">(") else {
            return Rd::Whole;
        };
        let Some((_, w)) = r[..close].rsplit_once(", ") else {
            return Rd::Whole;
        };
        let Ok(w) = w.parse::<u32>() else {
            return Rd::Whole;
        };
        let arg = &r[close + 2..];
        let Some(end) = arg.find("i64)") else {
            return Rd::Whole;
        };
        let Ok(off) = arg[..end].parse::<u32>() else {
            return Rd::Whole;
        };
        ranges.push((off, w));
    }
    if ranges.is_empty() {
        Rd::Skip
    } else {
        Rd::Ranges(ranges)
    }
}

/// The ref `.qx<id>` at `ps..end` (the path starts at `ps`): its type and what it reads.
fn classify_ref(text: &str, ps: usize, end: usize, id: u32) -> (Option<String>, Rd) {
    let before = &text[..ps];
    // `Qn::<T, W>::raw(s.g.qv<id>, s.g.qx<id>)` / `Qn::<T, W>::from_planes(&s.g.qv<id>, &s.g.qx<id>)`
    let local_of = |head: &str| -> Option<String> {
        let ls = text[..ps].rfind('\n').map_or(0, |i| i + 1);
        let line = &text[ls..ps];
        let r = line.strip_prefix("let ")?;
        let r = r.strip_prefix("mut ").unwrap_or(r);
        let n = r.bytes().take_while(|c| is_ident_byte(*c)).count();
        // exactly one `let` on the line, and the ref is in its initialiser
        (n > 0 && line.matches("let ").count() == 1 && !head.is_empty()).then(|| r[..n].to_string())
    };
    if let Some(b) = before.strip_suffix(", ")
        && let Some(b) = strip_qv(b, id, false)
        && let Some(b) = b.strip_suffix("raw(")
    {
        let ty = qn_type(b);
        let Some(name) = local_of(b) else {
            // inline: the preserving read of `raw(..).set_slice(..)` is not a data read
            return if text[end..].starts_with(").set_slice(") {
                (ty.map(|t| t.0), Rd::Skip)
            } else {
                (ty.map(|t| t.0), Rd::Whole)
            };
        };
        return (ty.map(|t| t.0), local_uses(text, &name));
    }
    if let Some(b) = before.strip_suffix(", &")
        && let Some(b) = strip_qv(b, id, true)
        && let Some(b) = b.strip_suffix("from_planes(")
    {
        let Some(name) = local_of(b) else {
            return (None, Rd::Whole);
        };
        return (None, local_uses(text, &name));
    }
    // `qsel_pl::<U, W2>(&s.g.qv<id>, &s.g.qx<id>, <qw>, <lsb>i64)`
    if let Some(b) = before.strip_suffix(", &")
        && let Some(b) = strip_qv(b, id, true)
        && let Some(b) = b.strip_suffix(">(")
        && let Some(i) = b.rfind("qsel_pl::<")
    {
        let args = &b[i + "qsel_pl::<".len()..];
        let w2 = args
            .rsplit_once(", ")
            .and_then(|(_, w)| w.parse::<u32>().ok());
        let rest = text[end..].strip_prefix(", ");
        let lsb = rest.and_then(|r| {
            let (_, a) = r.split_once(", ")?;
            let e = a.find("i64)")?;
            a[..e].parse::<u32>().ok()
        });
        if let (Some(w2), Some(lsb)) = (w2, lsb) {
            return (None, Rd::Ranges(vec![(lsb, w2)]));
        }
    }
    (None, Rd::Whole)
}

/// The data reads of a plane unit's text: per variable, the bits read (a store of the variable in the same unit turns its
/// read-back into a non-read).
pub(crate) fn data_reads(text: &str) -> Vec<VarRead> {
    let refs = ceil::plane_refs(text, "qx");
    let written: std::collections::HashSet<u32> =
        refs.iter().filter(|r| r.3).map(|r| r.0).collect();
    let mut out: Vec<VarRead> = Vec::new();
    for (id, pos, end, wr) in refs {
        if wr {
            continue;
        }
        let ps = ceil::expr_start(text, pos);
        if written.contains(&id) && is_readback(&text[..ps]) {
            continue;
        }
        let (ty, rd) = classify_ref(text, ps, end, id);
        let rng: Option<Vec<(u32, u32)>> = match rd {
            Rd::Skip => continue,
            Rd::Whole => None,
            Rd::Ranges(r) => Some(r),
        };
        match out.iter_mut().find(|v| v.id == id) {
            Some(v) => {
                v.ranges = match (v.ranges.take(), rng) {
                    (Some(mut a), Some(b)) => {
                        a.extend(b);
                        Some(a)
                    }
                    _ => None,
                };
                if v.ty.is_none() {
                    v.ty = ty;
                }
            }
            None => out.push(VarRead {
                id,
                path: text[ps..end].to_string(),
                ty,
                ranges: rng,
            }),
        }
    }
    out
}

/// The set bits of the ranges as a mask over `limbs` 64-bit limbs; `None` when a range leaves `bits`.
fn mask_limbs(ranges: &[(u32, u32)], bits: u32) -> Option<Vec<u64>> {
    let mut m = vec![0u64; (bits as usize).div_ceil(64).max(1)];
    for &(l, w) in ranges {
        if w == 0 {
            continue;
        }
        if u64::from(l) + u64::from(w) > u64::from(bits) {
            return None;
        }
        for b in l..l + w {
            m[(b / 64) as usize] |= 1u64 << (b % 64);
        }
    }
    Some(m)
}

/// The guard term of one read (true when a bit it depends on is unknown), `None` when the text names no type for a narrow
/// variable. `whole` forces the whole variable (the guard of lane v10-tiers2's `CARC_TIER_DUAL`).
pub(crate) fn term(r: &VarRead, wide: bool, width: u32, whole: bool) -> Option<String> {
    let full = whole || r.ranges.is_none();
    if wide {
        if full {
            return Some(format!(
                "carcilator_rt::native::quad::plane_nz(&{})",
                r.path
            ));
        }
        let m = mask_limbs(r.ranges.as_ref()?, width);
        let Some(m) = m else {
            return Some(format!(
                "carcilator_rt::native::quad::plane_nz(&{})",
                r.path
            ));
        };
        let mut t: Vec<String> = Vec::new();
        for (l, x) in m.iter().enumerate() {
            if *x == 0 {
                continue;
            }
            t.push(if *x == !0u64 {
                format!("({}[{l}] != 0)", r.path)
            } else {
                format!("(({}[{l}] & {x:#x}u64) != 0)", r.path)
            });
        }
        return Some(format!("({})", t.join(" || ")));
    }
    if full {
        return Some(format!("({} != 0)", r.path));
    }
    let ty = r.ty.as_ref()?;
    let tb: u32 = ty.strip_prefix('u')?.parse().ok()?;
    if tb > 128 || width > tb {
        return None;
    }
    let m = mask_limbs(r.ranges.as_ref()?, width);
    let Some(m) = m else {
        return Some(format!("({} != 0)", r.path));
    };
    let v: u128 = u128::from(m[0]) | m.get(1).map_or(0, |x| u128::from(*x) << 64);
    let all: u128 = if width >= 128 {
        !0
    } else {
        (1u128 << width) - 1
    };
    if v == all {
        return Some(format!("({} != 0)", r.path));
    }
    Some(format!("(({} & {v:#x}{ty}) != 0)", r.path))
}

/// Does the recording leave every bit of the ranges outside the unknown mask (the static, region form of the decision)?
/// `None` = no recording / not a scalar.
pub(crate) fn static_clear(id: u32, ranges: &Option<Vec<(u32, u32)>>, width: u32) -> Option<bool> {
    let (_, e) = crate::xres::var_entry(id as usize)?;
    if e.len != 0 {
        return None;
    }
    if e.flags & 1 == 0 {
        return Some(true);
    }
    let m: Vec<u64> = if e.mask.is_empty() {
        // `*`: only the flag is known (all bits)
        vec![!0u64; (width as usize).div_ceil(64).max(1)]
    } else {
        e.mask.clone()
    };
    let rm = match ranges {
        None => vec![!0u64; (width as usize).div_ceil(64).max(1)],
        Some(r) => mask_limbs(r, width)?,
    };
    Some(m.iter().zip(rm.iter()).all(|(a, b)| a & b == 0))
}

/// The per-unit census record: (id of the counters, the static class) and the log line. Returns the id.
pub(crate) fn census_note(
    unit: &str,
    cluster: usize,
    class: &str,
    reads: &[(VarRead, bool)],
) -> usize {
    let id = NEXT_ID.with(|c| {
        let v = c.get();
        c.set(v + 1);
        v
    });
    if let Some(path) = log_path() {
        use std::io::Write as _;
        let mut line = format!("FINE {id} {unit} c{cluster} {class}");
        let mut all_clear = !reads.is_empty();
        VARS.with(|vs| {
            let vs = vs.borrow();
            for (r, hot) in reads {
                let (w, n) = vs.get(&r.id).cloned().unwrap_or((0, String::new()));
                let sc = static_clear(r.id, &r.ranges, w);
                if *hot && sc != Some(true) {
                    all_clear = false;
                }
                let rng = match &r.ranges {
                    None => "*".to_string(),
                    Some(v) => v
                        .iter()
                        .map(|(l, w)| format!("{l}+{w}"))
                        .collect::<Vec<_>>()
                        .join(","),
                };
                line.push_str(&format!(
                    " [{n} w{w} {rng} {} {}]",
                    if *hot { "H" } else { "W" },
                    match sc {
                        Some(true) => "clear",
                        Some(false) => "xbits",
                        None => "?",
                    }
                ));
            }
        });
        line.push_str(if all_clear { " STATIC_COLD" } else { "" });
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(f, "{line}");
        }
    }
    id
}

/// The accesses of array `id` in `text` (`.v<id>[<index>]`): (constant index, other).
pub(crate) fn array_accesses(text: &str, id: u32) -> (usize, usize) {
    let pat = format!(".v{id}[");
    let (mut c, mut d) = (0, 0);
    let mut from = 0;
    while let Some(i) = text[from..].find(&pat) {
        let at = from + i + pat.len();
        from = at;
        let Some(e) = text[at..].find(']') else { break };
        let ix = text[at..at + e].trim();
        let digits = ix.strip_suffix("usize").unwrap_or(ix);
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            c += 1;
        } else {
            d += 1;
        }
    }
    (c, d)
}

/// The width of variable `id`.
pub(crate) fn width_of(id: u32) -> u32 {
    VARS.with(|v| v.borrow().get(&id).map_or(0, |x| x.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rd(t: &str) -> Vec<VarRead> {
        data_reads(t)
    }

    #[test]
    fn a_narrow_read_is_followed_to_its_selects() {
        let t = "let v0: Qn<u32, 32> = Qn::<u32, 32>::raw(s.g7.qv18580, s.g20.qx18580);\nlet v3: Qn<u8, 2> = v0.sel::<u8, 2>(2i64);\nlet v4: Qn<u8, 1> = v0.sel::<u8, 1>(9i64);\n{ let q = v3; s.g7.qv18588 = q.v; }\n";
        let r = rd(t);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].ranges, Some(vec![(2, 2), (9, 1)]));
        assert_eq!(r[0].ty.as_deref(), Some("u32"));
        assert_eq!(
            term(&r[0], false, 32, false).unwrap(),
            "((s.g20.qx18580 & 0x20cu32) != 0)"
        );
    }

    #[test]
    fn any_other_use_of_the_local_is_the_whole_variable() {
        let t = "let v0: Qn<u8, 4> = Qn::<u8, 4>::raw(s.g5.qv24556, s.g10.qx24556);\nlet v1: Qn<u8, 1> = v0.red_or();\nlet v2: Qn<u8, 1> = v0.sel::<u8, 1>(1i64);\n";
        let r = rd(t);
        assert_eq!(r[0].ranges, None);
        assert_eq!(
            term(&r[0], false, 4, false).unwrap(),
            "(s.g10.qx24556 != 0)"
        );
    }

    #[test]
    fn the_readback_of_a_store_and_a_preserving_partial_store_are_not_reads() {
        let t = "let v1: Qn<u64, 64> = Qn::<u64, 64>::raw(s.g0.qv18188, s.g9.qx18188);\nlet v3: Qn<u8, 1> = v1.sel::<u8, 1>(7i64);\n{ let q = v3; let o = Qn::<u64, 64>::raw(s.g0.qv18188, s.g9.qx18188).set_slice(3i64, q); s.g0.qv18188 = o.v; s.g9.qx18188 = o.u; { let nz = s.g9.qx18188 != 0; xbp(s, 7639, nz); } }\n";
        let r = rd(t);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].ranges, Some(vec![(7, 1)]));
        let t2 = "let v0: Qn<u8, 4> = Qn::<u8, 4>::raw(s.g3.qv1, 0);\n{ let q = v0; s.g5.qv2 = q.v; s.g10.qx2 = q.u; { let nz = s.g10.qx2 != 0; xbp(s, 1, nz); } }\n";
        assert!(rd(t2).is_empty());
    }

    #[test]
    fn a_wide_window_with_a_constant_offset_is_a_range() {
        let t = "let z: Qn<u8, 2> = carcilator_rt::native::qp::qsel_pl::<u8, 2>(&s.g0.qv60, &s.g7.qx60, 204, 70i64);\n";
        let r = rd(t);
        assert_eq!(r[0].ranges, Some(vec![(70, 2)]));
        assert_eq!(
            term(&r[0], true, 204, false).unwrap(),
            "(((s.g7.qx60[1] & 0xc0u64) != 0))"
        );
        let t = "let z = carcilator_rt::native::qp::qsel_pl::<u8, 2>(&s.g0.qv60, &s.g7.qx60, 204, k);\n";
        assert_eq!(rd(t)[0].ranges, None);
    }

    #[test]
    fn a_wide_whole_read_tests_every_limb() {
        let t = "let v1: Qn<L<4>, 216> = Qn::<L<4>, 216>::from_planes(&s.g3.qv25994, &s.g6.qx25994);\nlet v2 = v1.and(v1);\n";
        let r = rd(t);
        assert_eq!(r[0].ranges, None);
        assert_eq!(
            term(&r[0], true, 216, false).unwrap(),
            "carcilator_rt::native::quad::plane_nz(&s.g6.qx25994)"
        );
    }
}
