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

/// The function `cra<w>_<b>_c` of an arm.
pub(crate) fn arm_fn(w: usize, b: usize, tdi: &str, units: &str, outs: &[(String, MarkParts)]) -> String {
    format!(
        "#[allow(unused_variables)]\n#[inline(never)]\nfn cra{w}_{b}_c(s: &mut D{tdi}, _k: &mut Kernel<World>) {{\n{units}\n{}\n}}\n\n",
        merged_marks(outs)
    )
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
            if let Some(r) = l.strip_prefix("fn cra")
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
        let o = merged_marks(&[("s.qv1 != bq1".into(), p.clone()), ("s.qv2 != bq2".into(), p)]);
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
        assert!(o.contains("s.dm[3] |= (uc0 & 0x1u64) | (uc1 & 0x2u64);"), "{o}");
        assert!(o.contains("s.cm[0] |= (uc0 & 0x4u64);"), "{o}");
        assert!(o.starts_with("let uf0 = (x); let uf1 = (y); if uf0 | uf1 {"), "{o}");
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
