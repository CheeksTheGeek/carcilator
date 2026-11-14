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

/// `v12` / `n12` -> (12, is_shadow). `qx12` / `nx12` (the unknown planes) only when `planes` is set.
fn var_field(name: &str, planes: bool) -> Option<(usize, bool)> {
    // `qv<i>` (the value plane of a split two-plane variable) is ordered like the `v<i>` it replaces; its
    // unknown plane `qx<i>` follows the same order in a region of its own (`xplane_order`)
    let (shadow, rest) = match name.as_bytes().first()? {
        b'v' => (false, &name[1..]),
        b'q' if name.as_bytes().get(1) == Some(&b'v') => (false, &name[2..]),
        b'q' if planes && name.as_bytes().get(1) == Some(&b'x') => (false, &name[2..]),
        b'n' if name.as_bytes().get(1) == Some(&b'v') => (true, &name[2..]),
        b'n' if planes && name.as_bytes().get(1) == Some(&b'x') => (true, &name[2..]),
        b'n' => (true, &name[1..]),
        _ => return None,
    };
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((rest.parse().ok()?, shadow))
}

/// Region of a field: 0 value planes and plain variables, 1 the shadow value planes `nv<i>`, 2 the unknown planes
/// `qx<i>`/`nx<i>` (read only when an X-present bit is set: a cold region, ordered like the value planes).
fn plane_of(name: &str) -> u8 {
    if name.starts_with("nv") {
        1
    } else if name.starts_with("qx") || name.starts_with("nx") {
        2
    } else {
        0
    }
}

/// `CARC_NO_QX_ORDER=1` (generation time) leaves the unknown planes in variable order at the end of the struct.
fn xplane_order() -> bool {
    std::env::var_os("CARC_NO_QX_ORDER").is_none()
}

/// `src` with the scalar `v<i>`/`n<i>` lines of `pub struct D<di>` sorted as described above.
/// `rank` maps a variable to its position in the evaluation order (missing: cold). The sorted lines
/// take the place of the first scalar line. `None` when the struct is not in the emitted format.
pub(crate) fn sort_fields(
    src: &str,
    di: usize,
    rank: &HashMap<usize, usize>,
    hot: &HashSet<usize>,
    pins: &[usize],
) -> Option<String> {
    sort_fields_with(src, di, rank, hot, xplane_order(), pins)
}

/// [`sort_fields`] with the unknown planes ordered like the value planes (`planes`) or left at the end in variable order.
fn sort_fields_with(
    src: &str,
    di: usize,
    rank: &HashMap<usize, usize>,
    hot: &HashSet<usize>,
    planes: bool,
    pins: &[usize],
) -> Option<String> {
    let head = format!("pub struct D{di} {{\n");
    let h = src.find(&head)?;
    let body_start = h + head.len();
    let body_end = body_start + src[body_start..].find("\n}\n")? + 1;
    let body = &src[body_start..body_end];
    // (region: value planes, `nv<i>`, unknown planes; not a scalar, cold, widest first, rank, shadow, position)
    type Key = (u8, bool, bool, Reverse<u32>, usize, bool, usize);
    // lane v9-trig: the pinned variables' planes (`qv<i>`, `qx<i>`) come first of their region, in pin order, so the trigger
    // sources of the vector sampler form one run per plane
    let pin_at: HashMap<usize, usize> = pins.iter().enumerate().map(|(k, v)| (*v, k)).collect();
    let mut scalars: Vec<(Key, &str)> = Vec::new();
    let mut first: Option<usize> = None;
    let mut out_lines: Vec<Option<&str>> = Vec::new();
    for (idx, l) in body.lines().enumerate() {
        let f = l.trim().strip_prefix("pub ")?;
        let (name, ty) = f.split_once(": ")?;
        match var_field(name, planes) {
            Some((v, shadow)) => {
                let ty = ty.trim_end_matches(',');
                // the shadow planes of the four-state variables come after every value plane (they are touched at the
                // commit of a clocked unit only): the value planes keep the two-state layout
                let mut key: Key = (
                    plane_of(name),
                    align_of(ty).is_none(),
                    !hot.contains(&v),
                    Reverse(align_of(ty).unwrap_or(0)),
                    rank.get(&v).copied().unwrap_or(usize::MAX),
                    shadow,
                    idx,
                );
                if !shadow
                    && matches!(plane_of(name), 0 | 2)
                    && (name.starts_with("qv") || name.starts_with("qx"))
                    && let Some(k) = pin_at.get(&v)
                {
                    key = (
                        plane_of(name),
                        false,
                        false,
                        Reverse(u32::MAX),
                        *k,
                        false,
                        idx,
                    );
                }
                scalars.push((key, l));
                if first.is_none() {
                    first = Some(idx);
                    out_lines.push(None);
                }
            }
            None => out_lines.push(Some(l)),
        }
    }
    // a shadow follows its variable: sort the pair by the variable's key (per region: the unknown plane `nx<i>` follows
    // `qx<i>`, `n<i>` follows `v<i>`; `nv<i>` has its own region and key)
    let by_var: HashMap<(usize, u8), Key> = scalars
        .iter()
        .filter_map(|(k, l)| {
            let name = l.trim().strip_prefix("pub ")?.split(':').next()?;
            let (v, shadow) = var_field(name, planes)?;
            (!shadow).then_some(((v, plane_of(name)), *k))
        })
        .collect();
    for (k, l) in &mut scalars {
        let name = l.trim().strip_prefix("pub ")?.split(':').next()?;
        let (v, shadow) = var_field(name, planes)?;
        if shadow
            && !name.starts_with("nv")
            && let Some(vk) = by_var.get(&(v, plane_of(name)))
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

/// (size, alignment) of an emitted field type of the state struct.
fn size_align(ty: &str) -> (usize, usize) {
    let scalar = |t: &str| match t {
        "u8" | "i8" | "bool" => Some((1, 1)),
        "u16" | "i16" => Some((2, 2)),
        "u32" | "i32" => Some((4, 4)),
        "u64" | "i64" => Some((8, 8)),
        "u128" | "i128" => Some((16, 16)),
        _ => None,
    };
    if let Some(r) = scalar(ty) {
        return r;
    }
    if let Some(r) = ty.strip_prefix('[').and_then(|r| r.strip_suffix(']'))
        && let Some((e, n)) = r.split_once("; ")
        && let (Some((es, ea)), Ok(n)) = (scalar(e), n.parse::<usize>())
    {
        return (es * n, ea);
    }
    (24, 8)
}

/// `CARC_LAYOUT_STATS=1` (measurement): the mean number of 64-byte lines the value planes (`v`/`qv`) and the unknown planes
/// (`qx`) of the variables of one cluster (`reads`, `writes`) cover in the struct `src` laid out as `repr(C)` in its order.
pub(crate) fn layout_stats(src: &str, di: usize, clusters: &[Vec<usize>]) -> Option<String> {
    let head = format!("pub struct D{di} {{\n");
    let h = src.find(&head)?;
    let body = &src[h + head.len()..];
    let body = &body[..body.find("\n}\n")?];
    let (mut off, mut vals, mut xs) = (0usize, HashMap::new(), HashMap::new());
    for l in body.lines() {
        let (name, ty) = l.trim().strip_prefix("pub ")?.split_once(": ")?;
        let (sz, al) = size_align(ty.trim_end_matches(','));
        off = off.div_ceil(al) * al;
        if let Some((v, false)) = var_field(name, true) {
            if name.starts_with("qx") {
                xs.insert(v, (off, sz));
            } else if !name.starts_with("nv") {
                vals.insert(v, (off, sz));
            }
        }
        off += sz;
    }
    let lines = |vs: &[usize], m: &HashMap<usize, (usize, usize)>| {
        let mut set = HashSet::new();
        for v in vs {
            if let Some((o, s)) = m.get(v) {
                for l in o / 64..=(o + s.max(&1) - 1) / 64 {
                    set.insert(l);
                }
            }
        }
        set.len()
    };
    let n = clusters.len().max(1);
    let lv: usize = clusters.iter().map(|c| lines(c, &vals)).sum();
    let lx: usize = clusters.iter().map(|c| lines(c, &xs)).sum();
    Some(format!(
        "LAYOUT-STATS D{di}: {} clusters, value-plane lines/cluster {:.3}, unknown-plane lines/cluster {:.3}, struct {off} bytes",
        clusters.len(),
        lv as f64 / n as f64,
        lx as f64 / n as f64
    ))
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
        let out = sort_fields(SRC, 0, &rank, &HashSet::new(), &[]).expect("sorted");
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
        let out = sort_fields(SRC, 0, &rank, &hot, &[]).expect("sorted");
        assert_eq!(
            names(&out),
            ["v1", "v3", "n3", "v6", "v2", "v5", "v4", "tp0", "init_done"],
            "{out}"
        );
    }

    #[test]
    fn a_cold_variable_goes_behind_the_ranked_ones_of_its_size() {
        let rank: HashMap<usize, usize> = [(6, 7)].into();
        let out = sort_fields(SRC, 0, &rank, &HashSet::new(), &[]).expect("sorted");
        assert_eq!(&names(&out)[..2], ["v6", "v2"], "{out}");
    }

    const SPLIT: &str = "#[derive(Clone)]\npub struct D0 {\n    pub qv1: u8,\n    pub qv2: u64,\n    pub qv3: u8,\n    pub qv4: u32,\n    pub nv3: u8,\n    pub n9: u8,\n    pub tp0: u8,\n    pub qx1: u8,\n    pub qx2: u64,\n    pub qx3: u8,\n    pub qx4: u32,\n    pub nx3: u8,\n}\n\nimpl D0 {}\n";

    #[test]
    fn unknown_planes_follow_the_order_of_the_value_planes_in_a_region_of_their_own() {
        // cluster ranks: v3 (0), v4 (1), v2 (2), v1 (3); in variable order the unknown planes would read 1 2 3 4
        let rank: HashMap<usize, usize> = [(3, 0), (4, 1), (2, 2), (1, 3)].into();
        let out = sort_fields(SPLIT, 0, &rank, &HashSet::new(), &[]).expect("sorted");
        assert_eq!(
            names(&out),
            [
                // value planes: widest first, then by rank; then the shadow value planes; then the unknown planes in the
                // same order (`nx3` right after `qx3`); the fields that are no variable stay behind
                "qv2", "qv4", "qv3", "qv1", "n9", "nv3", "qx2", "qx4", "qx3", "nx3", "qx1", "tp0"
            ],
            "{out}"
        );
        // `CARC_NO_QX_ORDER=1`: the unknown planes stay where the emitter put them
        let kept = sort_fields_with(SPLIT, 0, &rank, &HashSet::new(), false, &[]).expect("sorted");
        let n = names(&kept);
        assert_eq!(
            &n[n.len() - 5..],
            ["qx1", "qx2", "qx3", "qx4", "nx3"],
            "{kept}"
        );
    }

    #[test]
    fn a_struct_that_is_not_in_the_emitted_format_is_left_alone() {
        assert!(
            sort_fields(
                "pub struct D1 {\n    pub v1: u8,\n}\n",
                0,
                &HashMap::new(),
                &HashSet::new(),
                &[]
            )
            .is_none()
        );
    }
}
