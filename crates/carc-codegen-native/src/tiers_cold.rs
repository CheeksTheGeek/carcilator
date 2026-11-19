// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Cold clocked arms of tier S in the shape of the two-state arm (lane v10-arm2s, `CARC_TIERS=1`, `CARC_TIER_ARM2S=0` turns it off;
//! `docs/spikes/v10-arm2s.md`).
//!
//! The generator (`stat.rs`) emits, next to every outlined clocked arm `cra<w>_<b>` whose units ALL have an X-free branch (the
//! `xarm` form: a snapshot of the stored value planes, the unit's fast body, a compare, the marks of a change), a second function
//! `cra<w>_<b>_c` holding the arm's units without their per-unit marks and ONE merged mark block at the end:
//!
//! ```text
//! { copy-in; snapshots; 'ux1: { fast body 1 } }  { .. 'ux2: { .. } }  ..
//! if (s.qv1 != bq1) | (s.qv2 != bq2) | .. { s.dm[20] |= 0x2; s.cm[12] |= 0x1; }
//! ```
//!
//! The tier pass (`tiers.rs`) takes the text of a COLD twin from it (the arm after the constants of the cold bits folded has no
//! four-state call left: it is the X-free branch) and drops the `_c` functions from the source.
//!
//! Exactness. (1) The marks are ORs of fixed constants into the dirty/clocked/output words; nothing between the units of an arm reads
//! them (`hoist_wide_snaps` relies on the same fact), so setting them once at the end sets exactly the bits that setting them after
//! each unit would. (2) Each output is compared with the snapshot its own unit took, at the end instead of right after the unit: when
//! the unit changed it and no later unit of the arm put the old value back, the compare fires as before; when a later unit restored the
//! old value the variable ends the arm unchanged and no reader needs waking (the readers of an arm run after it). A later unit that
//! changes the variable again is seen by its own compare. So every variable whose value differs at the end of the arm from its value
//! at the start of the first unit that stores it fires its marks. (3) The unit bodies are untouched.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::tiers::close_of;

type MarkParts = BTreeMap<(&'static str, usize), u64>;

/// `CARC_TIER_ARM2S=0`: the cold arms keep the folded per-unit text of tier G.
pub(crate) fn on() -> bool {
    !std::env::var("CARC_TIER_ARM2S").is_ok_and(|v| v == "0")
}

/// The merged mark block of the arm: one test of "some output changed", then the marks of every group of outputs whose marks are the
/// same, each set once.
pub(crate) fn merged_marks(outs: &[(String, MarkParts)]) -> String {
    let mut groups: BTreeMap<&MarkParts, Vec<&str>> = BTreeMap::new();
    for (ne, parts) in outs {
        groups.entry(parts).or_default().push(ne);
    }
    let mut o = String::new();
    if groups.is_empty() {
        return o;
    }
    let flag = |tests: &[&str]| -> String {
        tests
            .iter()
            .map(|t| format!("({t})"))
            .collect::<Vec<_>>()
            .join(" | ")
    };
    if groups.len() == 1 {
        let (parts, tests) = groups.iter().next().expect("one group");
        let _ = write!(o, "if {} {{", flag(tests));
        for kind in ["dm", "um", "lm", "cm", "om", "tg"] {
            for ((k, w), m) in parts.iter().filter(|((k, _), _)| *k == kind) {
                let _ = write!(o, " s.{k}[{w}] |= {m:#x}u64;");
            }
        }
        o.push_str(" }");
        return o;
    }
    let mut terms: BTreeMap<(&str, usize), Vec<String>> = BTreeMap::new();
    let mut any: Vec<String> = Vec::new();
    for (gi, (parts, tests)) in groups.iter().enumerate() {
        let _ = write!(o, "let uf{gi} = {}; ", flag(tests));
        any.push(format!("uf{gi}"));
        for ((k, w), m) in parts.iter() {
            terms
                .entry((*k, *w))
                .or_default()
                .push(format!("(uc{gi} & {m:#x}u64)"));
        }
    }
    let _ = write!(o, "if {} {{ ", any.join(" | "));
    for gi in 0..groups.len() {
        let _ = write!(o, "let uc{gi} = (uf{gi} as u64).wrapping_neg(); ");
    }
    for kind in ["dm", "um", "lm", "cm", "om", "tg"] {
        for ((k, w), t) in terms.iter().filter(|((k, _), _)| *k == kind) {
            let _ = write!(o, "s.{k}[{w}] |= {}; ", t.join(" | "));
        }
    }
    o.push('}');
    o
}

/// The function `cra<w>_<b>_c` of an arm: `units` are the texts of its units in order, `outs` the (variable, changed test, marks of a
/// change) of every output. The bit of the arm itself is left out of the marks of an output the arm only re-reads as a hold
/// (`hold_only`, `CARC_TIER_NOSELF2=0` keeps it).
pub(crate) fn arm_fn(
    w: usize,
    b: usize,
    tdi: &str,
    units: &[String],
    outs: &[(usize, String, MarkParts)],
) -> String {
    let keep = std::env::var("CARC_TIER_NOSELF2").is_ok_and(|v| v == "0");
    // (the generator parenthesises every value: `v11 = (if .. );`; the later `tidy` pass strips them, the analysis reads the stripped text)
    let norm: Vec<String> = units.iter().map(|u| crate::tidy::tidy_parens(u)).collect();
    let mut merged: Vec<(String, MarkParts)> = Vec::new();
    for (v, ne, parts) in outs {
        let mut parts = parts.clone();
        if !keep
            && let Some(m) = parts.get_mut(&("cm", w))
            && *m & (1u64 << b) != 0
            && hold_only(&norm, *v)
        {
            *m &= !(1u64 << b);
            if *m == 0 {
                parts.remove(&("cm", w));
            }
            SELF_DROPPED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        if !parts.is_empty() {
            merged.push((ne.clone(), parts));
        }
    }
    let text = if !std::env::var("CARC_TIER_SELU").is_ok_and(|v| v == "0") {
        norm.iter()
            .map(|u| unpredictable_selects(u))
            .collect::<String>()
    } else {
        units.concat()
    };
    format!(
        "#[allow(unused_variables)]\n#[inline(never)]\nfn cra{w}_{b}_c(s: &mut D{tdi}, _k: &mut Kernel<World>) {{\n{text}\n{}\n}}\n\n",
        merged_marks(&merged)
    )
}

/// `vR = if vC != 0 { vA } else { vB };` between locals becomes `select_unpredictable` (a conditional move: the enable of a flop is data,
/// not a pattern, and the hold select was compiled to a branch around a load; `CARC_TIER_SELU=0` keeps the `if`). Same value either way.
fn unpredictable_selects(u: &str) -> String {
    let mut out = String::with_capacity(u.len() + 64);
    for line in u.split_inclusive('\n') {
        let t = line.trim_end_matches('\n');
        let rep = (|| {
            let (lhs, rhs) = t.split_once(" = if ")?;
            let rest = rhs.strip_suffix(" };")?;
            let (c, arms) = rest.split_once(" != 0 { ")?;
            let (a, b) = arms.split_once(" } else { ")?;
            let local = |x: &str| x.starts_with('v') && x[1..].bytes().all(|c| c.is_ascii_digit());
            (local(lhs) && local(c) && local(a) && local(b))
                .then(|| format!("{lhs} = std::hint::select_unpredictable({c} != 0, {a}, {b});"))
        })();
        match rep {
            Some(r) => {
                out.push_str(&r);
                if line.ends_with('\n') {
                    out.push('\n');
                }
            }
            None => out.push_str(line),
        }
    }
    out
}

/// Self-wakes left out (`CARC_NATIVE_LOG`).
pub(crate) static SELF_DROPPED: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

fn ident_at(t: &str, i: usize) -> bool {
    t.as_bytes()
        .get(i)
        .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

/// Occurrences of the identifier `name` in `t` (not part of a longer identifier or a field path): start offsets.
fn occurrences(t: &str, name: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = t[from..].find(name) {
        let at = from + i;
        let before = at > 0 && (ident_at(t, at - 1) || t.as_bytes()[at - 1] == b'.');
        if !before && !ident_at(t, at + name.len()) {
            out.push(at);
        }
        from = at + name.len();
    }
    out
}

/// Is every read the units of an arm make of the value plane `s.qv<v>` a HOLD: the unit loads it once into a local that is only the
/// "else" (or "then") value of one select, whose result only goes back into `s.qv<v>`? Then the unit is idempotent in `s.qv<v>`: with
/// the inputs of the select unchanged its second run stores what it holds or what the same inputs give, so the arm need not wake itself
/// when the value changed (the writers of its inputs still do). False when anything else reads it (a snapshot compared by the marks
/// is not a read of the unit: it is outside the unit).
pub(crate) fn hold_only(units: &[String], v: usize) -> bool {
    let name = format!("qv{v}");
    let mut holds = 0usize;
    for u in units {
        let snap_pre = format!("let bq{v} = ");
        let mut reads: Vec<&str> = Vec::new();
        let mut from = 0usize;
        while let Some(i) = u[from..].find(&name) {
            let at = from + i;
            from = at + name.len();
            // the field `s.<path>qv<v>` (not `qv<v>5`, not a local)
            if ident_at(u, from) || at == 0 || u.as_bytes()[at - 1] != b'.' {
                continue;
            }
            let mut ts = at;
            while ts > 0 && (ident_at(u, ts - 1) || u.as_bytes()[ts - 1] == b'.') {
                ts -= 1;
            }
            let tok = &u[ts..from];
            let rest = &u[from..];
            if rest.starts_with(" = ") || rest.starts_with(" =\n") {
                continue; // a store
            }
            if u[..ts].ends_with(&snap_pre) {
                continue; // the snapshot
            }
            // `vK = s.<path>qv<v> as uT;` on a line of its own
            let ls = u[..ts].rfind('\n').map_or(0, |p| p + 1);
            let le = ts + u[ts..].find('\n').unwrap_or(u.len() - ts);
            let line = &u[ls..le];
            let Some((lhs, rhs)) = line.split_once(" = ") else {
                return false;
            };
            let (lhs, rhs) = (lhs.trim(), rhs.trim());
            if !(lhs.starts_with('v')
                && lhs[1..].bytes().all(|c| c.is_ascii_digit())
                && rhs.starts_with(tok)
                && rhs[tok.len()..].starts_with(" as ")
                && rhs.ends_with(';')
                && rhs.matches(';').count() == 1)
            {
                return false;
            }
            reads.push(lhs);
        }
        for vk in reads {
            let mut sel: Vec<&str> = Vec::new();
            for at in occurrences(u, vk) {
                let ls = u[..at].rfind('\n').map_or(0, |p| p + 1);
                let le = at + u[at..].find('\n').unwrap_or(u.len() - at);
                let line = u[ls..le].trim();
                if line.starts_with(&format!("let mut {vk}:"))
                    || line.starts_with(&format!("{vk} = s."))
                {
                    continue;
                }
                sel.push(line);
            }
            if sel.len() != 1 {
                return false;
            }
            // `vR = if vC != 0 { vA } else { vB };` with vK as vA or vB
            let line = sel[0];
            let Some((vr, rhs)) = line.split_once(" = if ") else {
                return false;
            };
            let vr = vr.trim();
            let Some(rest) = rhs.strip_suffix(" };") else {
                return false;
            };
            let Some((cond, arms)) = rest.split_once(" != 0 { ") else {
                return false;
            };
            let Some((a, b)) = arms.split_once(" } else { ") else {
                return false;
            };
            let (other, mine) = if b == vk { (a, b) } else { (b, a) };
            if mine != vk || other == vk || cond == vk {
                return false;
            }
            // `vR` is only stored back: its other uses are its declaration and the store
            let mut stores = 0usize;
            for at in occurrences(u, vr) {
                let ls = u[..at].rfind('\n').map_or(0, |p| p + 1);
                let le = at + u[at..].find('\n').unwrap_or(u.len() - at);
                let l = u[ls..le].trim();
                if l.starts_with(&format!("let mut {vr}:")) || l.starts_with(&format!("{vr} = if "))
                {
                    continue;
                }
                if l.starts_with("s.")
                    && l.contains(&format!(".{name} = "))
                    && l.contains(&format!("({vr}) as "))
                {
                    stores += 1;
                    continue;
                }
                return false;
            }
            if stores != 1 {
                return false;
            }
            holds += 1;
        }
    }
    holds > 0
}

/// `cra<w>_<b>_c`.
pub(crate) fn is_cold_name(name: &str) -> bool {
    name.strip_suffix("_c")
        .and_then(|r| r.strip_prefix("cra"))
        .and_then(|r| r.split_once('_'))
        .is_some_and(|(a, b)| {
            !a.is_empty()
                && !b.is_empty()
                && a.bytes().all(|c| c.is_ascii_digit())
                && b.bytes().all(|c| c.is_ascii_digit())
        })
}

/// `src` without the `cra<w>_<b>_c` functions, and their texts by name (None: there are none).
pub(crate) fn split(src: &str) -> Option<(String, std::collections::HashMap<String, String>)> {
    if !src.contains("_c(s: &mut D") {
        return None;
    }
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut map = std::collections::HashMap::new();
    let mut last = 0usize;
    let mut off = 0usize;
    let mut attr_start: Option<usize> = None;
    for line in src.split_inclusive('\n') {
        let l = line.trim_end_matches('\n');
        if l.starts_with("#[") {
            attr_start.get_or_insert(off);
        } else {
            let l2 = l
                .strip_prefix("pub(crate) ")
                .or_else(|| l.strip_prefix("pub "))
                .unwrap_or(l);
            if let Some(r) = l2.strip_prefix("fn cra")
                && let Some(e) = r.find('(')
                && is_cold_name(&format!("cra{}", &r[..e]))
            {
                let nm = format!("cra{}", &r[..e]);
                let p = off + l.find('(').unwrap_or(0);
                if let Some(pe) = close_of(b, p)
                    && let Some(o) = src[pe..].find('{')
                    && let Some(end) = close_of(b, pe + o)
                {
                    let start = attr_start.unwrap_or(off);
                    out.push_str(&src[last..start]);
                    map.insert(nm, src[start..end].to_string());
                    last = end;
                }
            }
            attr_start = None;
        }
        off += line.len();
    }
    out.push_str(&src[last..]);
    Some((out, map))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(v: &[(&'static str, usize, u64)]) -> MarkParts {
        v.iter().map(|(k, w, m)| ((*k, *w), *m)).collect()
    }

    #[test]
    fn outputs_with_the_same_marks_share_one_test_and_one_set_of_marks() {
        let p = parts(&[("dm", 20, 2), ("cm", 12, 1)]);
        let o = merged_marks(&[
            ("s.qv1 != bq1".into(), p.clone()),
            ("s.qv2 != bq2".into(), p),
        ]);
        assert_eq!(
            o,
            "if (s.qv1 != bq1) | (s.qv2 != bq2) { s.dm[20] |= 0x2u64; s.cm[12] |= 0x1u64; }"
        );
    }

    #[test]
    fn outputs_with_different_marks_set_each_word_once() {
        let a = parts(&[("dm", 3, 1), ("cm", 0, 4)]);
        let b = parts(&[("dm", 3, 2)]);
        let o = merged_marks(&[("x".into(), a), ("y".into(), b)]);
        assert!(
            o.contains("s.dm[3] |= (uc0 & 0x1u64) | (uc1 & 0x2u64);"),
            "{o}"
        );
        assert!(o.contains("s.cm[0] |= (uc0 & 0x4u64);"), "{o}");
        assert!(
            o.starts_with("let uf0 = (x); let uf1 = (y); if uf0 | uf1 {"),
            "{o}"
        );
    }

    fn unit(extra: &str) -> String {
        format!(
            "let bq7 = s.qv7; 'ux0_1: {{\nlet mut v0: u8 = 0;\nlet mut v1: u8 = 0;\nlet mut v2: u8 = 0;\nlet mut v3: u8 = 0;\nv0 = s.qv1 as u8;\nif v0 != 0 {{ break 'l1 }} else {{ break 'l2 }};\nv3 = s.qv7 as u8;\nv2 = if v0 != 0 {{ v1 }} else {{ v3 }};\ns.qv7 = (v2) as u8; \n{extra}break 'ux0_1;\n}} "
        )
    }

    #[test]
    fn an_enable_hold_is_idempotent_and_any_other_read_of_the_register_is_not() {
        assert!(hold_only(&[unit("")], 7));
        // the hold value is also used by an add: a counter
        assert!(!hold_only(&[unit("v1 = v3 + 1;\n")], 7));
        // another unit of the arm reads it
        let other = "let bq8 = s.qv8; 'ux0_2: {\nlet mut v0: u8 = 0;\nv0 = s.qv7 as u8;\ns.qv8 = (v0) as u8; \nbreak 'ux0_2;\n} ".to_string();
        assert!(!hold_only(&[unit(""), other], 7));
        // `s.qv71` is another register
        let o71 = "let mut v0: u8 = 0;\nv0 = s.qv71 as u8;\ns.qv71 = (v0) as u8;\n".to_string();
        assert!(hold_only(&[unit(""), o71], 7));
    }

    #[test]
    fn a_select_between_locals_is_a_conditional_move_hint() {
        let t = "v11 = if v13 != 0 { v9 } else { v10 };\ns.qv1 = (v11) as u8;\nv2 = if s.x != 0 { v9 } else { v10 };\n";
        let o = unpredictable_selects(t);
        assert!(
            o.starts_with("v11 = std::hint::select_unpredictable(v13 != 0, v9, v10);\n"),
            "{o}"
        );
        assert!(o.contains("v2 = if s.x != 0 { v9 } else { v10 };"), "{o}");
    }

    #[test]
    fn the_eh2_enable_flop_is_a_hold() {
        let u = "let bq16449 = s.g12.qv16449; 'ux0_11482: {\nlet mut v9: u8 = 0;\nlet mut v10: u8 = 0;\nlet mut v11: u8 = 0;\nlet mut v13: u8 = 0;\n'l3: {\n'l2: {\n'l1: {\nv0 = s.g10.qv335 as u8;\nif v3 != 0 { break 'l1 } else { break 'l2 };\n}\nv5 = 0x0u8;\ns.g12.qv16449 = (v5) as u8; \nbreak 'l3;\n}\nv9 = s.g3.qv16445 as u8;\nv10 = s.g12.qv16449 as u8;\nv11 = if v13 != 0 { v9 } else { v10 };\ns.g12.qv16449 = (v11) as u8; \nbreak 'l3;\n}\nbreak 'ux0_11482;\n} ".to_string();
        assert!(hold_only(&[u], 16449));
    }

    #[test]
    fn the_cold_functions_are_cut_out_of_the_source_and_kept_by_name() {
        let src = "fn a() { 1 }\n#[inline(never)]\nfn cra1_2_c(s: &mut D0, _k: &mut Kernel<World>) {\n  { x }\n}\n\nfn cra1_2(s: &mut D0) { 2 }\n";
        let (rest, m) = split(src).expect("found");
        assert!(!rest.contains("cra1_2_c"), "{rest}");
        assert!(rest.contains("fn cra1_2(s"), "{rest}");
        assert!(m["cra1_2_c"].starts_with("#[inline(never)]\nfn cra1_2_c("));
        assert!(m["cra1_2_c"].ends_with("{ x }\n}"));
    }
}
