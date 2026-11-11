// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Use-ordered layout of the scalar fields of the top state struct (on by default, `CARC_LAYOUT=old` keeps the declaration order).
//!
//! The state struct `D<k>` lists its scalars `v<i>` in variable order (the elaboration order of the
//! source), and `tidy::split_state` cuts big designs into `#[repr(C)]` groups of 1 500 consecutive
//! lines: a group then holds whatever the source declared next to each other, padded where a byte
//! is followed by a quad word. This pass reorders the scalar lines instead:
//!
//! * arrays and other heap handles last, then the variables a clocked unit touches (they are
//!   read or written on every edge of their clock, so their lines are touched on every cycle:
//!   packed together they cost 400 lines instead of 650 on BlackParrot), then the rest;
//! * inside each of these by size class, widest first (no padding in a `repr(C)` group, the order
//!   rustc picks for the default representation);
//! * inside a size class by the position of the cluster of the evaluation order that writes the
//!   variable (else the first one that reads it, else a clocked unit, else nothing static touches
//!   it, the cold fields, last), so the fields one cluster function touches sit next to each other
//!   and the fields of consecutive clusters share cache lines;
//! * `n<i>` (the non-blocking shadow of `v<i>`) right after its variable.
//!
//! Verilator code read: `V3VariableOrder.cpp` `orderModuleVars` (lines 190-250): without
//! multi-threading it only stable-sorts by "stratum" (the alignment of the variable, arrays and
//! wide values last) and keeps the source order inside a stratum. Departure: the order inside a
//! stratum follows the use (the schedule), which Verilator only does per MTask writer set.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

/// Alignment class of a field type: `None` for arrays and anything that is not a plain scalar.
fn align_of(ty: &str) -> Option<u32> {
    match ty {
        "u8" | "i8" | "bool" => Some(1),
        "u16" | "i16" => Some(2),
        "u32" | "i32" => Some(4),
        "u64" | "i64" => Some(8),
        "u128" | "i128" => Some(16),
        t if t.starts_with("[u64; ") || t.starts_with("[u128; ") => Some(8),
        _ => None,
    }
}

/// `v12` / `n12` -> (12, is_shadow).
fn var_field(name: &str) -> Option<(usize, bool)> {
    // `qv<i>` (the value plane of a split two-plane variable) is ordered like the `v<i>` it replaces; its
    // unknown plane `qx<i>` is not a scalar of the list and stays at the end of the struct
    let (shadow, rest) = match name.as_bytes().first()? {
        b'v' => (false, &name[1..]),
        b'q' if name.as_bytes().get(1) == Some(&b'v') => (false, &name[2..]),
        b'n' if name.as_bytes().get(1) == Some(&b'v') => (true, &name[2..]),
        b'n' => (true, &name[1..]),
        _ => return None,
    };
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((rest.parse().ok()?, shadow))
}

/// `src` with the scalar `v<i>`/`n<i>` lines of `pub struct D<di>` sorted as described above.
/// `rank` maps a variable to its position in the evaluation order (missing: cold). The sorted lines
/// take the place of the first scalar line. `None` when the struct is not in the emitted format.
pub(crate) fn sort_fields(
    src: &str,
    di: usize,
    rank: &HashMap<usize, usize>,
    hot: &HashSet<usize>,
) -> Option<String> {
    let head = format!("pub struct D{di} {{\n");
    let h = src.find(&head)?;
    let body_start = h + head.len();
    let body_end = body_start + src[body_start..].find("\n}\n")? + 1;
    let body = &src[body_start..body_end];
    // (four-state shadow plane `nv<i>`, not a scalar, cold, widest first, rank, shadow, position)
    type Key = (bool, bool, bool, Reverse<u32>, usize, bool, usize);
    let mut scalars: Vec<(Key, &str)> = Vec::new();
    let mut first: Option<usize> = None;
    let mut out_lines: Vec<Option<&str>> = Vec::new();
    for (idx, l) in body.lines().enumerate() {
        let f = l.trim().strip_prefix("pub ")?;
        let (name, ty) = f.split_once(": ")?;
        match var_field(name) {
            Some((v, shadow)) => {
                let ty = ty.trim_end_matches(',');
                // the shadow planes of the four-state variables come after every value plane (they are touched at the
                // commit of a clocked unit only): the value planes keep the two-state layout
                let key: Key = (
                    name.starts_with("nv"),
                    align_of(ty).is_none(),
                    !hot.contains(&v),
                    Reverse(align_of(ty).unwrap_or(0)),
                    rank.get(&v).copied().unwrap_or(usize::MAX),
                    shadow,
                    idx,
                );
                scalars.push((key, l));
                if first.is_none() {
                    first = Some(idx);
                    out_lines.push(None);
                }
            }
            None => out_lines.push(Some(l)),
        }
    }
    // a shadow follows its variable: sort the pair by the variable's key
    let by_var: HashMap<usize, Key> = scalars
        .iter()
        .filter_map(|(k, l)| {
            let name = l.trim().strip_prefix("pub ")?.split(':').next()?;
            let (v, shadow) = var_field(name)?;
            (!shadow).then_some((v, *k))
        })
        .collect();
    for (k, l) in &mut scalars {
        let name = l.trim().strip_prefix("pub ")?.split(':').next()?;
        let (v, shadow) = var_field(name)?;
        if shadow
            && !name.starts_with("nv")
            && let Some(vk) = by_var.get(&v)
        {
            *k = (vk.0, vk.1, vk.2, vk.3, vk.4, true, vk.6);
        }
    }
    scalars.sort_by_key(|(k, _)| *k);
    let mut new_body = String::with_capacity(body.len());
    for l in out_lines {
        match l {
            Some(l) => {
                new_body.push_str(l);
                new_body.push('\n');
            }
            None => {
                for (_, s) in &scalars {
                    new_body.push_str(s);
                    new_body.push('\n');
                }
            }
        }
    }
    let mut out = String::with_capacity(src.len());
    out.push_str(&src[..body_start]);
    out.push_str(&new_body);
    out.push_str(&src[body_end..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(src: &str) -> Vec<String> {
        src.lines()
            .filter_map(|l| l.trim().strip_prefix("pub "))
            .filter(|f| !f.starts_with("struct"))
            .filter_map(|f| f.split(':').next())
            .map(str::to_string)
            .collect()
    }

    const SRC: &str = "#[derive(Clone)]\npub struct D0 {\n    pub v1: u8,\n    pub v2: u64,\n    pub tp0: u8,\n    pub v3: u8,\n    pub n3: u8,\n    pub v4: Vec<u8>,\n    pub v5: u32,\n    pub v6: u64,\n    pub init_done: bool,\n}\n\nimpl D0 {}\n";

    #[test]
    fn widest_first_then_by_cluster_rank_cold_last() {
        // v6 is written by cluster 0, v2 by cluster 3, v1/v3/v5 by 1/2/9, v4 an array
        let rank: HashMap<usize, usize> = [(6, 0), (1, 1), (3, 2), (2, 3), (5, 9)].into();
        let out = sort_fields(SRC, 0, &rank, &HashSet::new()).expect("sorted");
        assert_eq!(
            names(&out),
            ["v6", "v2", "v5", "v1", "v3", "n3", "v4", "tp0", "init_done"],
            "{out}"
        );
        assert!(out.ends_with("impl D0 {}\n"));
    }

    #[test]
    fn hot_variables_come_before_the_others_of_any_size() {
        // v1 (u8) is touched every cycle, v6 (u64) is not: the u8 goes first, each class by size
        let rank: HashMap<usize, usize> = [(6, 0), (1, 1), (3, 2), (2, 3), (5, 9)].into();
        let hot: HashSet<usize> = [1, 3].into();
        let out = sort_fields(SRC, 0, &rank, &hot).expect("sorted");
        assert_eq!(
            names(&out),
            ["v1", "v3", "n3", "v6", "v2", "v5", "v4", "tp0", "init_done"],
            "{out}"
        );
    }

    #[test]
    fn a_cold_variable_goes_behind_the_ranked_ones_of_its_size() {
        let rank: HashMap<usize, usize> = [(6, 7)].into();
        let out = sort_fields(SRC, 0, &rank, &HashSet::new()).expect("sorted");
        assert_eq!(&names(&out)[..2], ["v6", "v2"], "{out}");
    }

    #[test]
    fn a_struct_that_is_not_in_the_emitted_format_is_left_alone() {
        assert!(
            sort_fields(
                "pub struct D1 {\n    pub v1: u8,\n}\n",
                0,
                &HashMap::new(),
                &HashSet::new()
            )
            .is_none()
        );
    }
}
