// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Cluster fusion: the comb units of one cluster emitted as straight-line code over locals.
//!
//! A unit is a separate function over the state struct, so a value one unit computes for the next
//! one in the same cluster is stored into the struct, reloaded by the reader, and (for a value
//! that leaves the cluster) snapshotted, compared and marked. LLVM inlines the small units into
//! the cluster function but cannot drop a store into the struct. Here the text of a unit body is
//! placed into the cluster function and the variables that never leave the cluster become Rust
//! locals: no store, no reload through memory, no snapshot, no compare, no mark.
//!
//! Exactness (the rule of `/mnt/bulk/carc-scratch-ia/aggressive-skipping.md`, trick 1): a value
//! nobody but the cluster's own units can observe need not exist outside the cluster function.
//! A variable is a local only when all of these hold (checked in `stat.rs`):
//! * one static unit writes it, a unit of this cluster, and defines it on every path before
//!   anything reads it (`defined_vars`: a "latch" write that keeps the old value is not a local);
//! * every static reader is a unit of this cluster that runs after the writer;
//! * no clocked unit, trigger, event-driven process, port, `$display` argument of such a process,
//!   initialiser, watched input or output notification reads or writes it;
//! * the model is not traced and has no VPI (those read every variable's storage).
//!
//! Verilator code read for this: none (`V3Gate` substitutes wires design-wide; fusing inside a
//! cluster keeps the value-change cutoff at the cluster boundary, which design-wide substitution
//! loses).

use carc_ir::{Body, Idx, Op, Place, Terminator, WriteKind};
use std::collections::{BTreeSet, HashMap};

/// True when cluster fusion is off for this generation (`CARC_NO_FUSE=1`).
pub(crate) fn disabled() -> bool {
    std::env::var_os("CARC_NO_FUSE").is_some()
}

/// `CARC_FUSE_ORDER`: 0 (default) keeps the schedule's step order, 2 is the cone order (measured
/// +4 % instructions on E902: the better locality does not pay for the longer dependence chains).
pub(crate) fn order_mode() -> u32 {
    std::env::var("CARC_FUSE_ORDER")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// Steps that read a clock get clusters of their own (see `stat.rs`); `CARC_NO_CLKSEP=1`
/// (generation time) turns it off.
pub(crate) fn clksep_enabled() -> bool {
    std::env::var_os("CARC_NO_CLKSEP").is_none()
}

/// `CARC_SLICE_WIDE=1` (generation time): variables of 65..128 bit are sliced by byte like the wider ones
/// (`stat.rs`, slice marks); they then stay out of the contiguous output blocks.
pub(crate) fn slice_wide() -> bool {
    std::env::var("CARC_SLICE_WIDE").is_ok_and(|v| v != "0" && !v.is_empty())
}

/// Smallest width (exclusive) of a variable that slice marks may cut into byte pieces. Default 16: a
/// narrow variable that many clusters read through disjoint constant selects (OpenPiton's CVA6 scoreboard
/// `clobber_fu`, 36 bit, read by 64 arbiter trees) wakes only the readers of the changed bytes.
/// `CARC_NO_SLICE_NARROW=1` restores the old bounds (128, or 64 with `CARC_SLICE_WIDE`);
/// `CARC_SLICE_MIN=<bits>` sets it.
pub(crate) fn slice_min_bits() -> u32 {
    if let Some(v) = std::env::var("CARC_SLICE_MIN")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        return v;
    }
    if std::env::var_os("CARC_NO_SLICE_NARROW").is_some() {
        return if slice_wide() { 64 } else { 128 };
    }
    16
}

/// Slice marks cut a variable of at most 128 bit into pieces of one bit instead of one byte
/// (a masked xor instead of `ne_range`); `CARC_NO_SLICE_BITS=1` keeps bytes.
pub(crate) fn slice_bit_pieces() -> bool {
    std::env::var_os("CARC_NO_SLICE_BITS").is_none()
}

/// `CARC_DOMAIN=1` (generation time): clusters by wake domain, variable size (`domain_order`).
pub(crate) fn domain_clusters() -> bool {
    std::env::var("CARC_DOMAIN").is_ok_and(|v| v != "0")
}

/// (`CARC_DOM_MIN`, `CARC_DOM_MAX`): the cluster size bounds of `domain_order`.
pub(crate) fn domain_bounds() -> (usize, usize) {
    let g = |k: &str, d: usize| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    (g("CARC_DOM_MIN", 8), g("CARC_DOM_MAX", 64))
}

/// A topological order of the steps that keeps the relative order of every two steps that share
/// a variable (one writes what the other reads or writes, in the original order: RAW, WAR, WAW),
/// and places the producers of a step (depth first over the dependences) right before it, so a
/// wire read by one step tends to be written next to it. `rw[i]` = (variables read, written) of
/// step `i`, in the original order; the result lists the step indices.
pub(crate) fn cone_order(rw: &[(Vec<usize>, Vec<usize>)], nvars: usize) -> Vec<usize> {
    let n = rw.len();
    let preds = step_preds(rw, nvars);
    let mut seen = vec![false; n];
    let mut out = Vec::with_capacity(n);
    let roots: Vec<usize> = if order_mode() == 2 {
        (0..n).rev().collect()
    } else {
        (0..n).collect()
    };
    for r in roots {
        if seen[r] {
            continue;
        }
        // iterative post-order over the predecessors
        let mut stack: Vec<(usize, usize)> = vec![(r, 0)];
        seen[r] = true;
        while let Some((x, k)) = stack.pop() {
            if k < preds[x].len() {
                stack.push((x, k + 1));
                let p = preds[x][k];
                if !seen[p] {
                    seen[p] = true;
                    stack.push((p, 0));
                }
            } else {
                out.push(x);
            }
        }
    }
    out
}

/// The steps a step must run after (RAW, WAR and WAW against the earlier steps of `rw`).
fn step_preds(rw: &[(Vec<usize>, Vec<usize>)], nvars: usize) -> Vec<Vec<usize>> {
    let n = rw.len();
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
    // per variable: the last writer and the readers since it
    let mut last_w: Vec<Option<usize>> = vec![None; nvars];
    let mut readers: Vec<Vec<usize>> = vec![Vec::new(); nvars];
    for (i, (r, w)) in rw.iter().enumerate() {
        for &v in r {
            if let Some(a) = last_w[v] {
                preds[i].push(a);
            }
        }
        for &v in w {
            if let Some(a) = last_w[v] {
                preds[i].push(a);
            }
            preds[i].extend(readers[v].iter().copied());
        }
        for &v in r {
            readers[v].push(i);
        }
        for &v in w {
            last_w[v] = Some(i);
            readers[v].clear();
        }
        preds[i].retain(|a| *a != i);
        preds[i].sort_unstable();
        preds[i].dedup();
    }
    preds
}

/// `CARC_PGO=<file>`: a profile of the comb steps, one `u<def>_<unit> <wakes>` line per step (the
/// first unit names it; the wake count is how often the step's cluster ran in a profiling build
/// with `CARC_CLUSTER=1 CARC_PROF_CL=<map>`, joined by `tools/pgo_profile.py`).
pub(crate) fn pgo_profile() -> Option<HashMap<(usize, usize), u64>> {
    pgo_profile_env("CARC_PGO")
}

/// A profile file named by the environment variable `var` (see [`pgo_profile`]).
pub(crate) fn pgo_profile_env(var: &str) -> Option<HashMap<(usize, usize), u64>> {
    let path = std::env::var_os(var)?;
    let text = std::fs::read_to_string(&path).ok()?;
    let mut m = HashMap::new();
    for l in text.lines() {
        let mut it = l.split_whitespace();
        let (Some(k), Some(n)) = (it.next(), it.next()) else {
            continue;
        };
        let Some((d, u)) = k.strip_prefix('u').and_then(|k| k.split_once('_')) else {
            continue;
        };
        if let (Ok(d), Ok(u), Ok(n)) = (d.parse(), u.parse(), n.parse()) {
            m.insert((d, u), n);
        }
    }
    Some(m)
}

/// `CARC_XLIVE=<file>` (lane v8-xbody): the steps whose four-state bodies run in most of their runs ("X-live": the
/// RAM macros return X for contents never written and the core's selects hide it, so a static rule cannot see it).
/// One `u0_<unit> <fast> <four_state>` line per unit of the top Definition, made by `tools/xlive_profile.py` from a profiling build
/// of the same design and options (`CARC_XSPEC_STATS=1`, run with `CARC_RT_STATS=1 CARC_XSPEC_ALL=1`: the unit numbers of a
/// replanned design depend on the options). A unit is live when its four-state body ran at least `CARC_XLIVE_SLOW` (default 1000) times
/// and in at least `CARC_XLIVE_MIN` percent (default 0: not tested) of the runs counted. The same file always gives the same set:
/// the generated code is a function of (design, options, profile file).
pub(crate) fn xlive_profile() -> Option<std::collections::HashSet<(usize, usize)>> {
    // (`CARC_NO_XLIVE=1`: the profile is ignored, for the reducer that proves the mechanism)
    if std::env::var_os("CARC_NO_XLIVE").is_some() {
        return None;
    }
    let path = std::env::var_os("CARC_XLIVE")?;
    let text = std::fs::read_to_string(&path).ok()?;
    let env = |k: &str, d: u64| -> u64 {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    Some(xlive_parse(
        &text,
        env("CARC_XLIVE_MIN", 0),
        env("CARC_XLIVE_SLOW", 1000),
    ))
}

/// The units of a `CARC_XLIVE` file's text that are live: `min_slow` four-state runs, at least `min` percent of the runs counted.
pub(crate) fn xlive_parse(
    text: &str,
    min: u64,
    min_slow: u64,
) -> std::collections::HashSet<(usize, usize)> {
    let mut m = std::collections::HashSet::new();
    for l in text.lines() {
        let mut it = l.split_whitespace();
        let (Some(k), Some(f), Some(s)) = (it.next(), it.next(), it.next()) else {
            continue;
        };
        let Some((d, u)) = k.strip_prefix('u').and_then(|k| k.split_once('_')) else {
            continue;
        };
        if let (Ok(d), Ok(u), Ok(f), Ok(s)) = (
            d.parse::<usize>(),
            u.parse::<usize>(),
            f.parse::<u64>(),
            s.parse::<u64>(),
        ) && s > 0
            && s >= min_slow
            && s * 100 >= (f + s) * min
        {
            m.insert((d, u));
        }
    }
    m
}

/// Cluster starts over the steps in `order`: a run of steps of one liveness (`live[i]`, indexed by step) is cut into
/// clusters of at most `cap_live` (live) or `cap_dead` (not live) steps, and no cluster mixes the two. A live cluster
/// takes its slow sequence at nearly every run, so each live step is best in a cluster of its own, where the slow
/// sequence does not repeat for units whose inputs did not change; a dead one takes its fast branch, and the larger
/// it is the less guard, epilogue, dirty-walk and branch cost it pays per step.
pub(crate) fn xlive_starts(
    order: &[usize],
    live: &[bool],
    cap_live: usize,
    cap_dead: usize,
) -> Vec<usize> {
    if order.is_empty() {
        return vec![0];
    }
    let mut starts = vec![0usize];
    let mut len = 0usize;
    for p in 0..order.len() {
        if p > 0 {
            let (a, b) = (live[order[p - 1]], live[order[p]]);
            let cap = if b { cap_live } else { cap_dead };
            if a != b || len >= cap.max(1) {
                starts.push(p);
                len = 0;
            }
        }
        len += 1;
    }
    starts.push(order.len());
    starts
}

/// Activity class of a step from its wake count: 0 never woken, then one class per power of two.
pub(crate) fn activity_class(wakes: u64) -> u32 {
    if wakes == 0 { 0 } else { 1 + wakes.ilog2() }
}

/// Another topological order of the steps (same dependences as [`cone_order`]) that fills each
/// cluster of `cs` consecutive steps with steps of one activity class (`class[i]`): a cluster
/// runs whenever any of its steps has something new to read, and runs them all, so a rarely
/// woken step next to a hot one costs a run per wake of the hot one. Greedy list scheduling: a
/// cluster is started by the ready step that comes first in the original order and filled with
/// the ready steps of its class, the nearest class when none is ready, steps of one class
/// in the original order.
pub(crate) fn activity_order(
    rw: &[(Vec<usize>, Vec<usize>)],
    nvars: usize,
    class: &[u32],
    cs: usize,
) -> Vec<usize> {
    activity_order_with(rw, nvars, class, cs, cluster_affinity())
}

/// [`activity_order`] inside blocks of the original order (`starts[b]..starts[b + 1]`): every step of a block comes
/// before every step of the next, so a difference in the step set cannot change the order beyond its block.
pub(crate) fn blocked_activity_order(
    rw: &[(Vec<usize>, Vec<usize>)],
    nvars: usize,
    class: &[u32],
    cs: usize,
    starts: &[usize],
) -> Vec<usize> {
    let mut out = Vec::with_capacity(rw.len());
    for w in starts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let sub = activity_order(&rw[a..b], nvars, &class[a..b], cs);
        out.extend(sub.into_iter().map(|i| i + a));
    }
    out
}

/// [`activity_order`] with the affinity given (see [`cluster_affinity`]).
pub(crate) fn activity_order_with(
    rw: &[(Vec<usize>, Vec<usize>)],
    nvars: usize,
    class: &[u32],
    cs: usize,
    aff_on: bool,
) -> Vec<usize> {
    use std::collections::BTreeSet;
    let n = rw.len();
    let preds = step_preds(rw, nvars);
    let mut succs: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut missing: Vec<usize> = preds.iter().map(Vec::len).collect();
    for (i, ps) in preds.iter().enumerate() {
        for &p in ps {
            succs[p].push(i);
        }
    }
    // ready steps per class, ordered by (affinity to the cluster being filled, original index):
    // with the affinity on, a step that reads what the cluster already holds comes first, so a
    // value is more often written and read inside one cluster (no change detection at its boundary)
    let mut aff: Vec<u32> = vec![0; n];
    let key = |aff: &[u32], i: usize| (std::cmp::Reverse(if aff_on { aff[i] } else { 0 }), i);
    let mut ready: std::collections::BTreeMap<u32, BTreeSet<(std::cmp::Reverse<u32>, usize)>> =
        Default::default();
    let mut first_ready: BTreeSet<usize> = BTreeSet::new();
    for (i, m) in missing.iter().enumerate() {
        if *m == 0 {
            ready.entry(class[i]).or_default().insert(key(&aff, i));
            first_ready.insert(i);
        }
    }
    let mut out = Vec::with_capacity(n);
    let mut in_cluster: Vec<usize> = Vec::new();
    while out.len() < n {
        let Some(&head) = first_ready.iter().next() else {
            break;
        };
        let want = class[head];
        // the affinity counts the steps of the cluster being filled only
        for &i in &in_cluster {
            for &s in &succs[i] {
                aff[s] = 0;
            }
        }
        in_cluster.clear();
        // rebuild the keys of the ready steps (their affinity is 0 again)
        if aff_on {
            for set in ready.values_mut() {
                let items: Vec<usize> = set.iter().map(|(_, i)| *i).collect();
                set.clear();
                for i in items {
                    set.insert(key(&aff, i));
                }
            }
        }
        for _ in 0..cs {
            if first_ready.is_empty() {
                break;
            }
            // the nearest class with a ready step
            let cls = ready
                .iter()
                .filter(|(_, s)| !s.is_empty())
                .min_by_key(|(c, _)| (c.abs_diff(want), **c))
                .map(|(c, _)| *c)
                .expect("a ready step");
            let k0 = *ready[&cls].iter().next().expect("non-empty");
            let i = k0.1;
            ready.get_mut(&cls).map(|s| s.remove(&k0));
            first_ready.remove(&i);
            out.push(i);
            in_cluster.push(i);
            for &s in &succs[i] {
                missing[s] -= 1;
                if aff_on {
                    // a ready step changes its place in its class
                    aff[s] += 1;
                    if missing[s] == 0 {
                        ready.entry(class[s]).or_default().insert(key(&aff, s));
                        first_ready.insert(s);
                    }
                } else if missing[s] == 0 {
                    ready.entry(class[s]).or_default().insert(key(&aff, s));
                    first_ready.insert(s);
                }
            }
        }
    }
    out
}

/// Cluster affinity of [`activity_order`], on unless `CARC_NO_CL_AFF=1` (generation time): among the
/// ready steps of a class the one that reads from most steps of the cluster being filled comes first
/// (then the schedule's own order). A value is then more often written and read inside one cluster:
/// it stays a local, with no snapshot, compare, group test or wake mark at a cluster boundary.
pub(crate) fn cluster_affinity() -> bool {
    std::env::var_os("CARC_NO_CL_AFF").is_none()
}

/// `CARC_RDSEP=<mode>` (generation time, 0/unset off): see [`read_classes`].
pub(crate) fn rdsep_mode() -> u32 {
    std::env::var("CARC_RDSEP")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// Class of every step by what it reads (no profile): the *dominant read* of a step is the variable
/// it reads that no comb step writes (a flop output or an input, a "root") and that most steps
/// read (`fan`), among those read by at least `min_fan` steps; clocks (`clock[v]`) are the
/// separate class [`CLOCK_CLASS`] as before. Classes are numbered by the first step that uses the
/// root, so classes close in number are close in the schedule (`activity_order` fills a cluster
/// with the nearest class when its own runs dry). A step with no dominant root takes the majority
/// class of the steps that produce what it reads (a wire follows its cone); with none, class 0.
/// Mode 1: roots first (a step that reads a dominant root takes its class, whatever else it reads);
/// mode 2: cone first (a step that reads a wire written by a classified step takes the producers'
/// majority class, roots only for steps that read nothing but roots).
pub(crate) fn read_classes(
    rw: &[(Vec<usize>, Vec<usize>)],
    nvars: usize,
    clock: &[bool],
    min_fan: usize,
    mode: u32,
) -> Vec<u32> {
    let n = rw.len();
    let mut written = vec![false; nvars];
    for (_, w) in rw {
        for &v in w {
            written[v] = true;
        }
    }
    let mut fan = vec![0usize; nvars];
    for (r, _) in rw {
        for &v in r {
            fan[v] += 1;
        }
    }
    let preds = step_preds(rw, nvars);
    let mut class = vec![0u32; n];
    let mut root_class: HashMap<usize, u32> = HashMap::new();
    for i in 0..n {
        let r = &rw[i].0;
        if r.iter().any(|&v| !written[v] && clock[v]) {
            class[i] = CLOCK_CLASS;
            continue;
        }
        let dom = r
            .iter()
            .copied()
            .filter(|&v| !written[v] && fan[v] >= min_fan)
            .max_by_key(|&v| (fan[v], std::cmp::Reverse(v)));
        let from_cone = || -> u32 {
            let mut votes: HashMap<u32, usize> = HashMap::new();
            for &p in &preds[i] {
                if class[p] != 0 && class[p] != CLOCK_CLASS {
                    *votes.entry(class[p]).or_default() += 1;
                }
            }
            votes
                .into_iter()
                .max_by_key(|&(c, k)| (k, std::cmp::Reverse(c)))
                .map_or(0, |(c, _)| c)
        };
        let mut from_root = || -> u32 {
            dom.map_or(0, |v| {
                let k = root_class.len() as u32 + 1;
                *root_class.entry(v).or_insert(k)
            })
        };
        class[i] = if mode == 2 {
            match from_cone() {
                0 => from_root(),
                c => c,
            }
        } else {
            match from_root() {
                0 => from_cone(),
                c => c,
            }
        };
    }
    class
}

/// The class of the steps that read a clock (far from every read class).
pub(crate) const CLOCK_CLASS: u32 = 1 << 24;

/// Wake domain of a step: the set of roots (variables no step writes: inputs, clocked and dynamic
/// outputs) whose change can reach it, as a 2048-bit hashed set (union = OR); [`domain_weight`] estimates how many roots it holds.
pub(crate) const DOM_WORDS: usize = 32;
pub(crate) type Domain = [u64; DOM_WORDS];

/// The wake domain of every step of `rw` (see [`Domain`]): a root is a variable no step writes
/// and sets the bit its hash picks; a written variable's domain is the union over its writers,
/// a step's the union over what it reads (iterated for backward edges).
pub(crate) fn wake_domains(rw: &[(Vec<usize>, Vec<usize>)], nvars: usize) -> Vec<Domain> {
    let mut written = vec![false; nvars];
    for (_, w) in rw {
        for &v in w {
            written[v] = true;
        }
    }
    let bit = |v: usize| -> Domain {
        let mut x = (v as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^= x >> 31;
        let b = (x % (64 * DOM_WORDS as u64)) as usize;
        let mut d = [0u64; DOM_WORDS];
        d[b / 64] = 1 << (b % 64);
        d
    };
    let mut dv: Vec<Domain> = (0..nvars)
        .map(|v| if written[v] { [0; DOM_WORDS] } else { bit(v) })
        .collect();
    let mut sd: Vec<Domain> = vec![[0; DOM_WORDS]; rw.len()];
    for _ in 0..8 {
        let mut changed = false;
        for (i, (r, w)) in rw.iter().enumerate() {
            let mut d = [0u64; DOM_WORDS];
            for &v in r {
                for k in 0..DOM_WORDS {
                    d[k] |= dv[v][k];
                }
            }
            sd[i] = d;
            for &v in w {
                for k in 0..DOM_WORDS {
                    let n = dv[v][k] | d[k];
                    changed |= n != dv[v][k];
                    dv[v][k] = n;
                }
            }
        }
        if !changed {
            break;
        }
    }
    sd
}

/// The domain of a name's instance path: the first `depth` components of the hierarchical name
/// (split at `.`), hashed to one bit.
pub(crate) fn path_domain(name: &str, depth: usize) -> Domain {
    let mut parts: Vec<&str> = name.split('.').collect();
    parts.pop();
    parts.truncate(depth);
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts
        .iter()
        .flat_map(|p| p.bytes().chain(std::iter::once(b'.')))
    {
        h = (h ^ u64::from(p)).wrapping_mul(0x100_0000_01b3);
    }
    let b = (h % (64 * DOM_WORDS as u64)) as usize;
    let mut d = [0u64; DOM_WORDS];
    d[b / 64] = 1 << (b % 64);
    d
}

/// Cluster boundaries over the given step order (no reordering, so cone locality and the wires
/// that stay local are untouched): the cut points minimising the sum over clusters of
/// `(fixed + size) * P(wake)`, with `P(wake) = 1 - exp(-lambda * roots)` of the union of the
/// members' domains (a cluster runs when any root of any member changes; the cost of a run is
/// its fixed bookkeeping plus its steps). Clusters of at most `max` steps, `starts[c]..starts[c+1]`.
pub(crate) fn segment_by_domain(dom: &[Domain], fixed: f64, lambda: f64, max: usize) -> Vec<usize> {
    let n = dom.len();
    let w = |d: &Domain| 1.0 - (-lambda * domain_weight(d)).exp();
    let mut best = vec![f64::INFINITY; n + 1];
    let mut from = vec![0usize; n + 1];
    best[0] = 0.0;
    for j in 1..=n {
        let mut u = [0u64; DOM_WORDS];
        for i in (j.saturating_sub(max)..j).rev() {
            for k in 0..DOM_WORDS {
                u[k] |= dom[i][k];
            }
            let c = best[i] + (fixed + (j - i) as f64) * w(&u);
            if c < best[j] {
                best[j] = c;
                from[j] = i;
            }
        }
    }
    let mut starts = vec![n];
    let mut j = n;
    while j > 0 {
        j = from[j];
        starts.push(j);
    }
    starts.reverse();
    starts
}

/// `CARC_CONE=1` (generation time, default off): consecutive busy clusters are merged into one
/// straight-line cluster (see [`cone_groups`]).
pub(crate) fn cone_enabled() -> bool {
    std::env::var("CARC_CONE").is_ok_and(|v| v != "0" && !v.is_empty())
}

/// Merge runs of consecutive hot base clusters (`sizes[c]` steps each) into groups of at most
/// `max` steps; a cold cluster stays alone. Returns the step index where each group starts, plus
/// the end.
pub(crate) fn cone_merge(hot: &[bool], sizes: &[usize], max: usize) -> Vec<usize> {
    let mut starts = vec![0usize];
    let mut at = 0usize;
    let mut run = 0usize; // steps in the open hot group (0 = none)
    for (c, &n) in sizes.iter().enumerate() {
        if hot[c] && run > 0 && run + n <= max {
            run += n;
        } else {
            if c > 0 {
                starts.push(at);
            }
            run = if hot[c] { n } else { 0 };
        }
        at += n;
    }
    starts.push(at);
    starts
}

/// The cluster starts of the cone mode: the fixed clusters of `cs` steps over `dom.len()` steps,
/// merged where [`cone_merge`] says. A base cluster is hot when its wake domain (the union over
/// its steps) holds at least `CARC_CONE_T` roots, or, with `CARC_CONE_PROF=<file>` (lines
/// `<cluster> <runs> <changed>` of a `CARC_PROF_CL` run of the same fixed clustering) and
/// `CARC_CONE_CYC=<evals>`, when it ran in at least `CARC_CONE_R` (0.9) of the evaluations.
/// `CARC_CONE_MAX` (256) bounds a group; `CARC_CONE_LOG=1` prints the per-cluster inputs.
pub(crate) fn cone_groups(dom: &[Domain], cs: usize) -> Vec<usize> {
    let g = |k: &str, d: f64| -> f64 {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    let n = dom.len();
    let ncl = n.div_ceil(cs);
    let sizes: Vec<usize> = (0..ncl).map(|c| cs.min(n - c * cs)).collect();
    let weights: Vec<f64> = (0..ncl)
        .map(|c| {
            let mut u = [0u64; DOM_WORDS];
            for d in &dom[c * cs..c * cs + sizes[c]] {
                for k in 0..DOM_WORDS {
                    u[k] |= d[k];
                }
            }
            domain_weight(&u)
        })
        .collect();
    let rates: Option<Vec<f64>> = std::env::var_os("CARC_CONE_PROF").map(|p| {
        let cyc = g("CARC_CONE_CYC", 1.0);
        let mut r = vec![0.0; ncl];
        for l in std::fs::read_to_string(p).unwrap_or_default().lines() {
            let f: Vec<u64> = l
                .split_whitespace()
                .filter_map(|x| x.parse().ok())
                .collect();
            if f.len() >= 2 && (f[0] as usize) < ncl {
                r[f[0] as usize] = f[1] as f64 / cyc;
            }
        }
        r
    });
    // `CARC_CONE=2`: no hot/cold flag at all. A cluster joins the open group when it adds (almost)
    // no root to the group's wake domain: `weight(group | c) <= (1 + CARC_CONE_EPS) * max(weight(group), weight(c))`,
    // so the merged group wakes about as often as its busiest member and the members that
    // would have waited run for free only rarely.
    if std::env::var("CARC_CONE").is_ok_and(|v| v == "2") {
        let eps = g("CARC_CONE_EPS", 0.1);
        let max = g("CARC_CONE_MAX", 256.0) as usize;
        let uni: Vec<Domain> = (0..ncl)
            .map(|c| {
                let mut u = [0u64; DOM_WORDS];
                for d in &dom[c * cs..c * cs + sizes[c]] {
                    for k in 0..DOM_WORDS {
                        u[k] |= d[k];
                    }
                }
                u
            })
            .collect();
        let mut starts = vec![0usize];
        let mut at = 0usize;
        let mut open: Option<(Domain, usize)> = None;
        for c in 0..ncl {
            let join = open.as_ref().and_then(|(gd, gn)| {
                let mut u = *gd;
                for k in 0..DOM_WORDS {
                    u[k] |= uni[c][k];
                }
                let (wg, wc, wu) = (domain_weight(gd), weights[c], domain_weight(&u));
                (gn + sizes[c] <= max && wu <= (1.0 + eps) * wg.max(wc))
                    .then_some((u, gn + sizes[c]))
            });
            match join {
                Some(j) => open = Some(j),
                None => {
                    if c > 0 {
                        starts.push(at);
                    }
                    open = Some((uni[c], sizes[c]));
                }
            }
            at += sizes[c];
        }
        starts.push(at);
        if std::env::var_os("CARC_CONE_LOG").is_some() {
            eprintln!("CONE2 base {ncl} groups {}", starts.len() - 1);
        }
        return starts;
    }
    let (t, rmin, rmax) = (
        g("CARC_CONE_T", 40.0),
        g("CARC_CONE_R", 0.9),
        g("CARC_CONE_RMAX", 1.15),
    );
    let hot: Vec<bool> = (0..ncl)
        .map(|c| match &rates {
            // a cluster that runs several times per evaluation round would drag its group along
            Some(r) => r[c] >= rmin && r[c] <= rmax,
            None => weights[c] >= t,
        })
        .collect();
    let starts = cone_merge(&hot, &sizes, g("CARC_CONE_MAX", 256.0) as usize);
    if std::env::var_os("CARC_CONE_LOG").is_some() {
        for c in 0..ncl {
            eprintln!(
                "CONE c {c} steps {} w {:.1} rate {:.3} hot {}",
                sizes[c],
                weights[c],
                rates.as_ref().map_or(-1.0, |r| r[c]),
                hot[c]
            );
        }
        eprintln!(
            "CONE base {ncl} hot {} groups {}",
            hot.iter().filter(|h| **h).count(),
            starts.len() - 1
        );
    }
    starts
}

/// Estimated number of roots in a domain (linear counting over the hashed set).
pub(crate) fn domain_weight(d: &Domain) -> f64 {
    let m = (64 * DOM_WORDS) as f64;
    let set: u32 = d.iter().map(|w| w.count_ones()).sum();
    let free = (m - f64::from(set)).max(0.5);
    -m * (free / m).ln()
}

/// The step's wake-frequency class: half-powers of two of its root count (a step many roots
/// can wake is woken more often than one that waits for a single root).
pub(crate) fn domain_class(d: &Domain) -> u32 {
    (2.0 * (domain_weight(d) + 1.0).log2()).round() as u32
}

/// Another topological order of the steps (same dependences as [`cone_order`]) and the cluster
/// boundaries: cluster `c` is `out[starts[c]..starts[c + 1]]`. A list scheduler: a cluster is
/// started by the ready step that comes first in the original order and takes the ready steps of
/// its wake domain (the same set of roots, so they wake together) up to `max`; when none is left
/// it takes the nearest domain (fewest differing roots) until it holds `min` steps, else it is cut.
pub(crate) fn domain_order(
    rw: &[(Vec<usize>, Vec<usize>)],
    nvars: usize,
    dom: &[Domain],
    min: usize,
    max: usize,
    classes: bool,
) -> (Vec<usize>, Vec<usize>) {
    use std::collections::BTreeSet;
    let n = rw.len();
    let preds = step_preds(rw, nvars);
    let mut succs: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut missing: Vec<usize> = preds.iter().map(Vec::len).collect();
    for (i, ps) in preds.iter().enumerate() {
        for &p in ps {
            succs[p].push(i);
        }
    }
    let mut ids: HashMap<Domain, usize> = HashMap::new();
    let mut doms: Vec<Domain> = Vec::new();
    let did: Vec<usize> = dom
        .iter()
        .map(|d| {
            *ids.entry(*d).or_insert_with(|| {
                doms.push(*d);
                doms.len() - 1
            })
        })
        .collect();
    let dcl: Vec<u32> = doms.iter().map(domain_class).collect();
    let dclass_on = classes;
    let mut ready: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); doms.len()];
    // domains with a ready step
    let mut live: BTreeSet<usize> = BTreeSet::new();
    let mut first_ready: BTreeSet<usize> = BTreeSet::new();
    for (i, m) in missing.iter().enumerate() {
        if *m == 0 {
            ready[did[i]].insert(i);
            live.insert(did[i]);
            first_ready.insert(i);
        }
    }
    let dist = |a: usize, b: usize| -> u32 {
        (0..DOM_WORDS)
            .map(|k| (doms[a][k] ^ doms[b][k]).count_ones())
            .sum()
    };
    let mut out = Vec::with_capacity(n);
    let mut starts = vec![0usize];
    while out.len() < n {
        let Some(&head) = first_ready.iter().next() else {
            break;
        };
        let want = did[head];
        let begin = out.len();
        while out.len() - begin < max.max(1) {
            let cls = if live.contains(&want) {
                want
            } else if let Some(c) = (dclass_on)
                .then(|| {
                    live.iter()
                        .filter(|c| dcl[**c] == dcl[want])
                        .min_by_key(|c| (dist(**c, want), **c))
                })
                .flatten()
            {
                *c
            } else if out.len() - begin < min {
                match live
                    .iter()
                    .min_by_key(|c| (dcl[**c].abs_diff(dcl[want]), dist(**c, want), **c))
                {
                    Some(c) => *c,
                    None => break,
                }
            } else {
                break;
            };
            let i = *ready[cls].iter().next().expect("a live domain has a step");
            ready[cls].remove(&i);
            if ready[cls].is_empty() {
                live.remove(&cls);
            }
            first_ready.remove(&i);
            out.push(i);
            for &s in &succs[i] {
                missing[s] -= 1;
                if missing[s] == 0 {
                    ready[did[s]].insert(s);
                    live.insert(did[s]);
                    first_ready.insert(s);
                }
            }
        }
        starts.push(out.len());
    }
    (out, starts)
}

thread_local! {
    /// The model's variables are observed by something that reads their storage (a trace, VPI).
    static OBSERVED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Set by the design emitter: the model is traced or has VPI, so no variable may be a local.
pub(crate) fn set_observed(on: bool) {
    OBSERVED.with(|c| c.set(on));
}

pub(crate) fn observed() -> bool {
    OBSERVED.with(|c| c.get())
}

/// Variables of the Definition the body assigns as a whole on every path, before anything reads
/// them (or writes part of them): the body defines their value from its inputs alone, so nothing
/// of the previous value survives. Empty for a body with anything the analysis does not model
/// (calls, system tasks, non-blocking or forced writes, places outside the Definition, loops).
pub(crate) fn defined_vars(body: &Body) -> BTreeSet<usize> {
    let none = BTreeSet::new();
    if body.may_suspend() {
        return none;
    }
    // reachable blocks, in discovery order; only the plain CFG terminators are understood
    let mut reach: Vec<carc_ir::BlockId> = Vec::new();
    let mut seen: BTreeSet<usize> = BTreeSet::new();
    let mut work = vec![body.entry];
    while let Some(b) = work.pop() {
        if !seen.insert(b.index()) {
            continue;
        }
        reach.push(b);
        match &body.blocks[b].term {
            Terminator::Jump(_)
            | Terminator::Branch { .. }
            | Terminator::Switch { .. }
            | Terminator::Return(None) => work.extend(body.blocks[b].term.successors()),
            _ => return none,
        }
    }
    // the ops: reads and writes of the Definition's variables, and pure value operations
    for b in &reach {
        for &v in &body.blocks[*b].ops {
            match &body.values[v].op {
                Op::Read(p) | Op::Write { place: p, .. } => match p.root() {
                    Some(Place::Var(_)) | Some(Place::Local(_)) => {}
                    _ => return none,
                },
                Op::Const(_)
                | Op::Un(..)
                | Op::Bin(..)
                | Op::Inside(..)
                | Op::Concat(_)
                | Op::Replicate(..)
                | Op::Extract { .. }
                | Op::ZExt(_)
                | Op::SExt(_)
                | Op::Trunc(_)
                | Op::Cast(_)
                | Op::Mux(..) => {}
                _ => return none,
            }
        }
    }
    // writes of whole variables per block, in order
    let whole_write = |v: carc_ir::ValueId| -> Option<usize> {
        match &body.values[v].op {
            Op::Write {
                place: Place::Var(x),
                kind: WriteKind::Blocking,
                ..
            } => Some(x.index()),
            _ => None,
        }
    };
    // forward must-analysis: the variables defined on every path into each block (`None` = all)
    let mut inn: HashMap<usize, Option<BTreeSet<usize>>> = HashMap::new();
    let mut out: HashMap<usize, Option<BTreeSet<usize>>> = HashMap::new();
    for b in &reach {
        inn.insert(b.index(), None);
        out.insert(b.index(), None);
    }
    inn.insert(body.entry.index(), Some(BTreeSet::new()));
    let mut preds: HashMap<usize, Vec<usize>> = HashMap::new();
    for b in &reach {
        for s in body.blocks[*b].term.successors() {
            preds.entry(s.index()).or_default().push(b.index());
        }
    }
    let mut changed = true;
    let mut rounds = 0;
    while changed {
        changed = false;
        rounds += 1;
        if rounds > 10_000 {
            return none;
        }
        for b in &reach {
            let bi = b.index();
            if bi != body.entry.index() {
                // intersection of the predecessors' outs (`None` is the identity)
                let mut acc: Option<BTreeSet<usize>> = None;
                for p in preds.get(&bi).into_iter().flatten() {
                    if let Some(o) = &out[p] {
                        acc = Some(match acc {
                            None => o.clone(),
                            Some(a) => a.intersection(o).copied().collect(),
                        });
                    }
                }
                if acc != inn[&bi] {
                    inn.insert(bi, acc);
                    changed = true;
                }
            }
            let Some(mut cur) = inn[&bi].clone() else {
                continue;
            };
            for &v in &body.blocks[*b].ops {
                if let Some(x) = whole_write(v) {
                    cur.insert(x);
                }
            }
            if out[&bi].as_ref() != Some(&cur) {
                out.insert(bi, Some(cur));
                changed = true;
            }
        }
    }
    // a read, or a partial or other kind of write, of a variable not yet defined there
    let mut bad: BTreeSet<usize> = BTreeSet::new();
    let mut exit: Option<BTreeSet<usize>> = None;
    for b in &reach {
        let Some(mut cur) = inn[&b.index()].clone() else {
            continue;
        };
        for &v in &body.blocks[*b].ops {
            match &body.values[v].op {
                Op::Read(p) => {
                    if let Some(Place::Var(x)) = p.root()
                        && !cur.contains(&x.index())
                    {
                        bad.insert(x.index());
                    }
                }
                Op::Write { place, .. } => {
                    if let Some(x) = whole_write(v) {
                        cur.insert(x);
                    } else if let Some(Place::Var(x)) = place.root()
                        && !cur.contains(&x.index())
                    {
                        // part of the variable, or a non-blocking/forced store: not a definition
                        bad.insert(x.index());
                    }
                }
                _ => {}
            }
        }
        if matches!(body.blocks[*b].term, Terminator::Return(_)) {
            exit = Some(match exit {
                None => cur,
                Some(e) => e.intersection(&cur).copied().collect(),
            });
        }
    }
    let mut res = exit.unwrap_or_default();
    for x in &bad {
        res.remove(x);
    }
    res
}

/// What a straight-line unit body does to the variables of its Definition, for the coverage rule of
/// `stat.rs` (a variable assembled from constant-position part writes before anything reads it).
#[derive(Default)]
pub(crate) struct PartIo {
    /// Variables read (the whole of them or a part).
    pub reads: BTreeSet<usize>,
    /// Variables assigned as a whole by a blocking write, on every path (the body is one block).
    pub whole: BTreeSet<usize>,
    /// Blocking writes of `width` bits at the constant position `lsb` of a variable: `(var, lsb, width)`.
    pub ranges: Vec<(usize, u32, u32)>,
    /// Variables the body writes in a way this analysis does not follow (non-blocking, forced, a
    /// variable position, a member, an unpacked element): never a coverage local.
    pub other: BTreeSet<usize>,
}

/// The constant value of `v` when it is a plain literal of at most 64 bits with no unknown bits.
fn const_u64(body: &Body, v: carc_ir::ValueId) -> Option<u64> {
    match &body.values[v].op {
        Op::Const(carc_ir::Const::Bits(b))
            if b.width <= 64 && b.unknown.iter().all(|u| *u == 0) && !b.value.is_empty() =>
        {
            Some(b.value[0])
        }
        _ => None,
    }
}

/// `PartIo` of a body that is one block ending in `return` with plain value operations only, or
/// `None` (a branch, a loop, a call, a system task, anything that may suspend: not analysed).
/// `bit_select(x)` tells whether `Index(Var(x), i)` is a one-bit select of a plain packed vector.
pub(crate) fn part_io(body: &Body, bit_select: &dyn Fn(usize) -> bool) -> Option<PartIo> {
    if body.may_suspend() {
        return None;
    }
    let blk = &body.blocks[body.entry];
    if !matches!(blk.term, Terminator::Return(None)) {
        return None;
    }
    let mut io = PartIo::default();
    for &v in &blk.ops {
        match &body.values[v].op {
            Op::Read(p) => match p.root() {
                Some(Place::Var(x)) => {
                    io.reads.insert(x.index());
                }
                Some(Place::Local(_)) => {}
                _ => return None,
            },
            Op::Write { place, kind, .. } => {
                let root = place.root()?;
                match root {
                    Place::Local(_) => continue,
                    Place::Var(_) => {}
                    _ => return None,
                }
                let Place::Var(x) = root else { return None };
                let x = x.index();
                if *kind != WriteKind::Blocking {
                    io.other.insert(x);
                    continue;
                }
                match place {
                    Place::Var(_) => {
                        io.whole.insert(x);
                    }
                    Place::Index(b, i) if matches!(&**b, Place::Var(_)) && bit_select(x) => {
                        match const_u64(body, *i).and_then(|c| u32::try_from(c).ok()) {
                            Some(c) => io.ranges.push((x, c, 1)),
                            None => {
                                io.other.insert(x);
                            }
                        }
                    }
                    Place::Slice(b, i, w, _) if matches!(&**b, Place::Var(_)) && bit_select(x) => {
                        match const_u64(body, *i).and_then(|c| u32::try_from(c).ok()) {
                            Some(c) => io.ranges.push((x, c, *w)),
                            None => {
                                io.other.insert(x);
                            }
                        }
                    }
                    _ => {
                        io.other.insert(x);
                    }
                }
            }
            Op::Const(_)
            | Op::Un(..)
            | Op::Bin(..)
            | Op::Inside(..)
            | Op::Concat(_)
            | Op::Replicate(..)
            | Op::Extract { .. }
            | Op::ZExt(_)
            | Op::SExt(_)
            | Op::Trunc(_)
            | Op::Cast(_)
            | Op::Mux(..) => {}
            _ => return None,
        }
    }
    Some(io)
}

/// A unit body ready to be placed into a cluster function.
pub(crate) struct UnitBody {
    /// The text between the function's braces.
    pub text: String,
    /// The variables it names as `s.v<N>`.
    pub vars: BTreeSet<usize>,
}

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The state field named at `i` (`s.v<N>`, the value plane `s.qv<N>` or the unknown plane `s.qx<N>` of a split
/// two-plane variable): the variable number, the end of the field and the length of the `s.<kind>` prefix.
fn state_field(b: &[u8], text: &str, i: usize) -> Option<(usize, usize, usize)> {
    if b.get(i + 1) != Some(&b'.') {
        return None;
    }
    let pre = match (b.get(i + 2), b.get(i + 3)) {
        (Some(b'v'), _) => 3,
        (Some(b'q'), Some(b'v' | b'x')) => 4,
        _ => return None,
    };
    let d = b[i + pre..]
        .iter()
        .take_while(|c| c.is_ascii_digit())
        .count();
    let end = i + pre + d;
    if d > 0 && (end >= b.len() || !is_ident(b[end])) {
        return Some((text[i + pre..end].parse::<usize>().ok()?, end, pre));
    }
    None
}

/// The `s.v<N>` accesses of `text`, and `None` when `s` is used any other way (passed to a
/// function, another field): the unit then reaches state this scan cannot see.
pub(crate) fn state_vars(text: &str) -> Option<BTreeSet<usize>> {
    let b = text.as_bytes();
    let mut vars = BTreeSet::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b's' && (i == 0 || !(is_ident(b[i - 1]) || b[i - 1] == b'.')) {
            // a whole identifier `s`?
            if i + 1 < b.len() && is_ident(b[i + 1]) {
                // another identifier (`sum`)
                while i < b.len() && is_ident(b[i]) {
                    i += 1;
                }
                continue;
            }
            if let Some((v, end, _)) = state_field(b, text, i) {
                vars.insert(v);
                i = end;
                continue;
            }
            // the X-present bitmap and its count (the checks of a four-state store) name no variable
            if b.get(i + 1) == Some(&b'.')
                && matches!(
                    b.get(i + 2..i + 4),
                    Some(b"xb") | Some(b"xn") | Some(b"xd") | Some(b"xm")
                )
                && b.get(i + 4).is_none_or(|c| !is_ident(*c))
            {
                i += 4;
                continue;
            }
            // the bitmap functions of the counters (`xbp(s, bit, on)`, `xbc(s, bit)`) name no variable either; nor do the counters
            // of the fast bodies' own tests (`s.xd`, `s.xm`, `xdh(s, bit)`, lane v9-dom)
            if (text[..i].ends_with("xbp(")
                || text[..i].ends_with("xbc(")
                || text[..i].ends_with("xdh("))
                && b.get(i + 1) == Some(&b',')
            {
                i += 1;
                continue;
            }
            return None;
        }
        if is_ident(b[i]) {
            // skip the rest of an identifier that does not start at `s`
            while i < b.len() && is_ident(b[i]) {
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    Some(vars)
}

/// The body of the unit function `name` over `s: &mut D<def>` as text between the braces, or
/// `None` when the function is not a plain single-function unit (a wrapper, a context argument,
/// extra items, a value return) or uses the state in a way `state_vars` cannot follow.
pub(crate) fn unit_body(text: &str, name: &str, def: usize) -> Option<UnitBody> {
    let head = format!("pub fn {name}(s: &mut D{def}) {{\n");
    let at = text.find(&head)?;
    if text.matches("fn ").count() != 1 || !text.ends_with("}\n\n") {
        return None;
    }
    let body = &text[at + head.len()..text.len() - "}\n\n".len()];
    if body.matches("return").count() != body.matches("return;").count() {
        return None;
    }
    let vars = state_vars(body)?;
    Some(UnitBody {
        text: body.to_string(),
        vars,
    })
}

/// [`unit_body`] without the scan of the state accesses: the text between the braces of the plain single-function unit `name` (a
/// clocked unit's arm inlines it whole, so it may name any field of the state: shadows, bitmaps, queues).
pub(crate) fn unit_body_text(text: &str, name: &str, def: usize) -> Option<String> {
    let head = format!("pub fn {name}(s: &mut D{def}) {{\n");
    // (a unit with system calls also takes the context `c`: the arm that inlines the body declares it, lane v9-sva2)
    let head_c = format!("pub fn {name}(s: &mut D{def}, c: &mut Context) {{\n");
    let (head, at) = match text.find(&head) {
        Some(at) => (head, at),
        None => (head_c.clone(), text.find(&head_c)?),
    };
    if text.matches("fn ").count() != 1 || !text.ends_with("}\n\n") {
        return None;
    }
    let body = &text[at + head.len()..text.len() - "}\n\n".len()];
    if body.matches("return").count() != body.matches("return;").count() {
        return None;
    }
    Some(body.to_string())
}

/// `text` with every `s.v<N>` of `locals` replaced by its local, `return;` by `break '<label>;`.
pub(crate) fn rewrite(text: &str, locals: &HashMap<usize, String>, label: &str) -> String {
    let t = text.replace("return;", &format!("break '{label};"));
    if locals.is_empty() {
        return t;
    }
    let b = t.as_bytes();
    let mut out = String::with_capacity(t.len());
    let mut last = 0;
    let mut i = 0;
    while i + 3 < b.len() {
        if b[i] == b's'
            && b[i + 1] == b'.'
            && (i == 0 || !(is_ident(b[i - 1]) || b[i - 1] == b'.'))
            && let Some((v, end, pre)) = state_field(b, &t, i)
            // a value plane `s.qv<N>` is the variable too; its unknown plane `s.qx<N>` is not rewritten
            && !(pre == 4 && b[i + 3] == b'x')
            && let Some(l) = locals.get(&v)
        {
            out.push_str(&t[last..i]);
            out.push_str(l);
            last = end;
            i = end;
            continue;
        }
        i += 1;
    }
    out.push_str(&t[last..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_state_variables_and_refuses_other_uses() {
        let t = "let v0: u8 = s.v14623;\nlet sum = 3;\ns.v7 = v0;\nreturn;\n";
        assert_eq!(
            state_vars(t).unwrap(),
            [7usize, 14623].into_iter().collect::<BTreeSet<_>>()
        );
        assert!(state_vars("f0_3(s, 1);").is_none());
        assert!(state_vars("s.dm[0] |= 1;").is_none());
        assert!(state_vars("let x = s.v1x;").is_none());
        assert!(state_vars("let x = w.s.v1;").is_some());
    }

    /// Two interleaved chains of one class, clusters of three: in the schedule's order each cluster takes
    /// a step of each chain (every value crosses a cluster boundary); with the affinity a cluster holds a
    /// chain (the value stays in the cluster). Every order keeps the dependences.
    #[test]
    fn cluster_affinity_keeps_a_chain_in_one_cluster() {
        let mut rw = Vec::new();
        for i in 0..6usize {
            // steps 0,2,4 chain A, 1,3,5 chain B: each reads what the previous of its chain wrote
            let prev = if i >= 2 { vec![i - 2] } else { vec![] };
            rw.push((prev, vec![i]));
        }
        let class = vec![0u32; 6];
        for aff in [false, true] {
            let order = activity_order_with(&rw, 6, &class, 3, aff);
            let pos = |i: usize| order.iter().position(|x| *x == i).unwrap();
            for i in 2..6usize {
                assert!(pos(i - 2) < pos(i), "affinity {aff}: {order:?}");
            }
            let same = |a: usize, b: usize| pos(a) / 3 == pos(b) / 3;
            if !aff {
                assert!(!same(2, 4), "{order:?}");
            } else {
                assert!(
                    same(0, 2) && same(2, 4) && same(1, 3) && same(3, 5),
                    "affinity {aff}: {order:?}"
                );
            }
        }
    }

    #[test]
    fn activity_order_groups_classes_and_keeps_dependences() {
        // two interleaved chains: hot steps 0,2,4,6 (class 9) read the previous one, cold steps
        // 1,3,5,7 (class 1) likewise; with clusters of 4 each cluster holds one class
        let mut rw = Vec::new();
        for i in 0..8usize {
            let prev = if i >= 2 { vec![i - 2] } else { vec![] };
            rw.push((prev, vec![i]));
        }
        let class: Vec<u32> = (0..8).map(|i| if i % 2 == 0 { 9 } else { 1 }).collect();
        let o = activity_order(&rw, 8, &class, 4);
        assert_eq!(o.len(), 8);
        let at = |x: usize| o.iter().position(|y| *y == x).unwrap();
        for i in 2..8 {
            assert!(at(i - 2) < at(i), "dependence {} -> {}", i - 2, i);
        }
        assert!(o[..4].iter().all(|i| class[*i] == class[o[0]]), "{o:?}");
        assert!(o[4..].iter().all(|i| class[*i] == class[o[4]]), "{o:?}");
        // the original order interleaves them
        let o0 = cone_order(&rw, 8);
        assert!(!o0[..4].iter().all(|i| class[*i] == class[o0[0]]));
    }

    #[test]
    fn blocked_activity_order_keeps_blocks_contiguous_and_dependences() {
        // a chain 0 -> 1 -> ... -> 11 (var k written by step k, read by step k + 1), blocks of 4
        let rw: Vec<(Vec<usize>, Vec<usize>)> = (0..12)
            .map(|k| (if k == 0 { vec![] } else { vec![k] }, vec![k + 1]))
            .collect();
        let class = vec![0u32; 12];
        let order = blocked_activity_order(&rw, 14, &class, 2, &[0, 4, 8, 12]);
        assert_eq!(order, (0..12).collect::<Vec<_>>());
        // independent steps stay inside their block even when a later one would be a better fill
        let rw: Vec<(Vec<usize>, Vec<usize>)> = (0..8).map(|k| (vec![], vec![k])).collect();
        let class: Vec<u32> = (0..8).map(|k| u32::from(k % 2 == 0)).collect();
        let order = blocked_activity_order(&rw, 8, &class, 2, &[0, 4, 8]);
        assert!(order[..4].iter().all(|i| *i < 4) && order[4..].iter().all(|i| *i >= 4));
    }

    #[test]
    fn xlive_clusters_never_mix_liveness_and_respect_the_caps() {
        let live = [
            false, false, false, true, true, true, false, false, false, false, true,
        ];
        let order: Vec<usize> = (0..live.len()).collect();
        let s = xlive_starts(&order, &live, 1, 3);
        assert_eq!(s, vec![0, 3, 4, 5, 6, 9, 10, 11]);
        let s = xlive_starts(&order, &live, 2, 32);
        assert_eq!(s, vec![0, 3, 5, 6, 10, 11]);
        assert_eq!(xlive_starts(&[], &[], 1, 3), vec![0]);
        let l = xlive_parse(
            "u0_5 4 6\nu0_6 6 4\nu1_2 0 0\nbad line\nu0_7 0 4\nu0_8 99 1\n",
            50,
            4,
        );
        assert!(l.contains(&(0, 5)) && l.contains(&(0, 7)));
        assert!(!xlive_parse("u0_5 4 6\n", 50, 7).contains(&(0, 5)));
        assert!(!l.contains(&(0, 6)) && !l.contains(&(1, 2)));
    }

    #[test]
    fn wake_domain_follows_the_roots_through_the_graph() {
        // vars: 0,1 roots (never written); step0: a=f(0); step1: b=f(1); step2: c=f(a,b); step3: d=f(a)
        let rw = vec![
            (vec![0], vec![2]),
            (vec![1], vec![3]),
            (vec![2, 3], vec![4]),
            (vec![2], vec![5]),
        ];
        let d = wake_domains(&rw, 6);
        assert_ne!(d[0], d[1]);
        assert_eq!(d[3], d[0], "a reader of a only wakes with a's root");
        let union: Vec<u64> = d[0].iter().zip(&d[1]).map(|(a, b)| a | b).collect();
        assert_eq!(d[2].to_vec(), union, "a reader of both wakes with either");
    }

    #[test]
    fn domain_order_cuts_clusters_at_domain_changes() {
        // interleaved chains of two domains: even steps read root 0, odd steps read root 1,
        // each a chain on its own previous step; clusters must be pure, of variable size
        let rw: Vec<_> = (0..10usize).map(|i| (vec![i], vec![2 + i])).collect();
        let dom = wake_domains(&rw, 12);
        let (o, starts) = domain_order(&rw, 12, &dom, 1, 64, false);
        assert_eq!(o.len(), 10);
        assert_eq!(*starts.first().unwrap(), 0);
        assert_eq!(*starts.last().unwrap(), 10);
        let at = |x: usize| o.iter().position(|y| *y == x).unwrap();
        for i in 2..10 {
            assert!(at(i - 2) < at(i));
        }
        assert_eq!(starts.len(), 3, "two clusters of five: {starts:?} {o:?}");
        for w in starts.windows(2) {
            let c = &o[w[0]..w[1]];
            assert!(c.iter().all(|i| i % 2 == c[0] % 2), "{c:?}");
        }
    }

    #[test]
    fn domain_order_respects_the_size_bounds() {
        // one domain, 10 independent steps: max 4 -> clusters of 4, 4, 2
        let rw: Vec<_> = (0..10usize).map(|i| (vec![0], vec![1 + i])).collect();
        let dom = wake_domains(&rw, 11);
        let (_, starts) = domain_order(&rw, 11, &dom, 1, 4, true);
        assert_eq!(starts, vec![0, 4, 8, 10]);
    }

    #[test]
    fn segmentation_cuts_between_unrelated_domains() {
        // two runs of four steps with disjoint domains: with a high fixed cost one cluster per
        // run, never a cluster across the change
        let rw: Vec<_> = (0..8usize)
            .map(|i| (vec![if i < 4 { 0 } else { 1 }], vec![2 + i]))
            .collect();
        let dom = wake_domains(&rw, 10);
        let starts = segment_by_domain(&dom, 4.0, 0.9, 64);
        assert_eq!(starts, vec![0, 4, 8]);
        // the clusters never exceed the bound
        let starts = segment_by_domain(&dom, 4.0, 0.9, 2);
        assert!(starts.windows(2).all(|w| w[1] - w[0] <= 2), "{starts:?}");
        assert_eq!((starts[0], *starts.last().unwrap()), (0, 8));
    }

    #[test]
    fn path_domain_is_the_instance_prefix() {
        assert_eq!(path_domain("a.b.c.x", 2), path_domain("a.b.d.y", 2));
        assert_ne!(path_domain("a.b.c.x", 3), path_domain("a.b.d.y", 3));
        assert_eq!(path_domain("top_wire", 4), path_domain("other_wire", 4));
    }

    #[test]
    fn cone_merge_joins_runs_of_hot_clusters() {
        let sizes = [32, 32, 32, 32, 32, 8];
        let hot = [true, true, false, true, true, true];
        assert_eq!(cone_merge(&hot, &sizes, 256), vec![0, 64, 96, 168]);
        // the bound cuts a run
        assert_eq!(cone_merge(&hot, &sizes, 64), vec![0, 64, 96, 160, 168]);
        assert_eq!(
            cone_merge(&[false; 3], &sizes[..3], 256),
            vec![0, 32, 64, 96]
        );
    }

    #[test]
    fn activity_class_is_logarithmic() {
        assert_eq!(activity_class(0), 0);
        assert_eq!(activity_class(1), 1);
        assert_eq!(activity_class(1000), 10);
    }

    #[test]
    fn cone_order_keeps_conflicting_pairs_in_order() {
        // 0 writes a; 1 writes b; 2 reads a (+ writes c); 3 reads b, c; 4 rewrites a
        let rw = vec![
            (vec![], vec![0]),
            (vec![], vec![1]),
            (vec![0], vec![2]),
            (vec![1, 2], vec![3]),
            (vec![], vec![0]),
        ];
        let o = cone_order(&rw, 4);
        let at = |x: usize| o.iter().position(|y| *y == x).unwrap();
        assert_eq!(o.len(), 5);
        assert!(at(0) < at(2) && at(2) < at(3) && at(1) < at(3));
        // the second writer of `a` stays after the reader of the first value (WAR) and the first writer (WAW)
        assert!(at(2) < at(4) && at(0) < at(4));
    }

    #[test]
    fn rewrites_only_the_named_locals() {
        let l: HashMap<usize, String> = [(7usize, "fv7".to_string())].into_iter().collect();
        let t = "s.v7 = s.v70 + s.v7; return;";
        assert_eq!(rewrite(t, &l, "u3"), "fv7 = s.v70 + fv7; break 'u3;");
    }

    #[test]
    fn unit_body_needs_a_plain_function() {
        let t = "#[allow(unused_variables)]\n#[inline]\npub fn u0_1(s: &mut D0) {\nlet v0: u8 = s.v1;\ns.v2 = v0;\nreturn;\n}\n\n";
        let b = unit_body(t, "u0_1", 0).unwrap();
        assert!(b.text.contains("s.v2 = v0;"));
        assert_eq!(b.vars.len(), 2);
        let wrapped = format!("{t}pub fn u0_1_b(s: &mut D0) {{\n}}\n\n");
        assert!(unit_body(&wrapped, "u0_1", 0).is_none());
        assert!(unit_body(t, "u0_2", 0).is_none());
    }
}
