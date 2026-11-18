// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Lane v10-carm: the X-free branch bodies of the cold clocked arms of tier S as functions of their own (`CARC_TIER_OUTLINE`).
//!
//! The four-state arm of a unit inlines the unit's fast body as a labelled block (`'uxD_U: { .. }`) between the snapshot and the
//! compare of its outputs, so an arm (`cra<w>_<b>_t`, a match arm of `crun<w>_t`) is one function holding hundreds of such blocks
//! with all their locals. The `--two-state` build emits the same unit as a call (`uN(s)`, `#[inline]`) between the same snapshot and
//! compare. This pass moves each block of a twin into `#[inline] fn uxD_U_c(s)` (the text of the block, unchanged) and calls it:
//! exact by construction (a text move; the block names only `s`), and it gives LLVM the two-state arm's shape (a register
//! allocation per unit, the inliner's decision per call site).
//!
//! OPT-IN (measured neutral, +0.3 % instructions, docs/spikes/v10-carm.md): `CARC_TIER_OUTLINE=1` makes the functions `#[inline]`, `=never`
//! `#[inline(never)]`; default off.

use crate::tiers::{close_of, is_ident};
use std::collections::HashMap;

/// 0 = off, 1 = `#[inline]`, 2 = `#[inline(never)]`.
fn mode() -> u8 {
    match std::env::var("CARC_TIER_OUTLINE").ok().as_deref() {
        Some("1") => 1,
        Some("never") => 2,
        _ => 0,
    }
}

/// Identifiers a block may not name (they belong to the arm around it, not to the unit).
fn foreign(body: &str) -> bool {
    let b = body.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if (b[i].is_ascii_alphabetic() || b[i] == b'_') && (i == 0 || !is_ident(b[i - 1])) {
            let s = i;
            while i < b.len() && is_ident(b[i]) {
                i += 1;
            }
            let w = &body[s..i];
            // a `'label` is not a variable
            if s > 0 && b[s - 1] == b'\'' {
                continue;
            }
            if matches!(
                w,
                "k" | "_k" | "c" | "fw" | "pos" | "bit" | "m" | "b" | "ch" | "hit"
            ) || ["bq", "bx", "uf", "uc", "um", "ub", "ua"].iter().any(|p| {
                w.strip_prefix(p)
                    .is_some_and(|r| !r.is_empty() && r.bytes().all(|c| c.is_ascii_digit()))
            }) {
                return true;
            }
            continue;
        }
        i += 1;
    }
    false
}

/// `t` (a twin function item whose parameter is `s: &mut <state>`) with the unit blocks outlined; the new functions are added to
/// `fns` (`known` maps a function name to its body so that a block seen twice is one function).
pub(crate) fn outline(
    t: &str,
    fns: &mut Vec<String>,
    known: &mut HashMap<String, String>,
) -> (String, usize) {
    outline_in(t, fns, known, mode())
}

/// [`outline`] in mode `md` (the unit test sets it without the environment).
fn outline_in(
    t: &str,
    fns: &mut Vec<String>,
    known: &mut HashMap<String, String>,
    md: u8,
) -> (String, usize) {
    if md == 0 {
        return (t.to_string(), 0);
    }
    let Some(sp) = t.find("(s: &mut ") else {
        return (t.to_string(), 0);
    };
    let st_ty: String = t[sp + "(s: &mut ".len()..]
        .bytes()
        .take_while(|&c| is_ident(c))
        .map(char::from)
        .collect();
    if st_ty.is_empty() {
        return (t.to_string(), 0);
    }
    let b = t.as_bytes();
    let mut out = String::with_capacity(t.len());
    let mut last = 0usize;
    let mut n = 0usize;
    let mut i = 0usize;
    while let Some(p) = t[i..].find("'ux") {
        let at = i + p;
        i = at + 3;
        // `'ux<D>_<U>: {`
        let lab_end = at + 1 + t[at + 1..].bytes().take_while(|&c| is_ident(c)).count();
        let label = &t[at + 1..lab_end];
        let Some(num) = label.strip_prefix("ux") else {
            continue;
        };
        if num.split_once('_').is_none_or(|(a, c)| {
            a.is_empty()
                || c.is_empty()
                || !a.bytes().all(|x| x.is_ascii_digit())
                || !c.bytes().all(|x| x.is_ascii_digit())
        }) {
            continue;
        }
        if !t[lab_end..].starts_with(": {") || at < last {
            continue;
        }
        let open = lab_end + 2;
        let Some(end) = close_of(b, open) else {
            continue;
        };
        let block = &t[at..end];
        // a `break 'ux..` of another label, or the arm's own variables: leave it
        if foreign(&t[open..end]) {
            i = end;
            continue;
        }
        let fname = format!("{label}_c");
        match known.get(&fname) {
            Some(prev) if *prev != block => {
                i = end;
                continue;
            }
            Some(_) => {}
            None => {
                known.insert(fname.clone(), block.to_string());
                let attr = if md == 2 {
                    "#[inline(never)]"
                } else {
                    "#[inline]"
                };
                fns.push(format!(
                    "#[allow(unused_variables, unused_mut)]\n{attr}\nfn {fname}(s: &mut {st_ty}) {{\n{block}\n}}"
                ));
            }
        }
        out.push_str(&t[last..at]);
        out.push_str(&format!("{fname}(s);"));
        last = end;
        i = end;
        n += 1;
    }
    out.push_str(&t[last..]);
    (out, n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_block_becomes_a_function_and_foreign_names_stay() {
        let t = "pub(crate) fn cra0_1_t(s: &mut D0, _k: &mut Kernel<World>) {\n{ let bq1 = s.g3.qv1; 'ux0_7: {\nlet v0: u8 = 1;\ns.g3.qv1 = v0;\nbreak 'ux0_7;\n}  { let ch = (s.g3.qv1 != bq1) as u64; s.dm[0] |= ch; } }\n{ 'ux0_8: {\nk.x = 1;\n} }\n}";
        let mut fns = Vec::new();
        let mut known = HashMap::new();
        let (o, n) = outline_in(t, &mut fns, &mut known, 1);
        assert_eq!(n, 1);
        assert!(o.contains("ux0_7_c(s);"));
        assert!(o.contains("'ux0_8: {"), "a block naming the kernel stays");
        assert_eq!(fns.len(), 1);
        assert!(fns[0].contains("fn ux0_7_c(s: &mut D0)"));
        assert!(fns[0].contains("break 'ux0_7;"));
    }
}
