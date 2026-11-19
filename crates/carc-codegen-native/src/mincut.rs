//! Cost-model segmentation of the comb step sequence into clusters (lane v9-mincut).
//!
//! [`crate::fuse::activity_order`] decides the order of the steps greedily from the ready front;
//! cutting that order into clusters of a fixed number of steps then makes the partition depend on
//! where the cuts fall relative to whatever the greedy fill happened to place. This module cuts the
//! same sequence at the places that minimise a static cost of the partition, by dynamic programming
//! over the sequence (cluster sizes between bounds):
//!
//! ```text
//! cost(cluster) = P(run) * (F + b * steps + sum over crossing outputs of X(v)) + L
//! ```
//!
//! * `P(run)`: the probability that the cluster runs in an evaluation round: it runs when any value
//!   it reads from outside changes, `1 - prod(1 - D(v))` over its external reads. `D(v)` is a static
//!   activity estimate: a variable written by a clocked unit changes with `p_reg`, an input or other
//!   root with `p_in`, a clock with 1, and a comb output with `att` times the probability that one of
//!   the writer's reads changed (propagated in step order).
//! * a crossing output is a value a step of the cluster writes that a comb step outside it reads: it
//!   is snapshotted, compared, group-tested and marked at the end of every run of the cluster; a value
//!   whose readers are all in the cluster stays a local (`X` by width).
//! * `L` is what a cluster costs whether it runs or not (its bit in the dirty words, its place in the
//!   code), which keeps the segmentation from cutting into single steps.
//!
//! The segmentation is a pure function of the sequence and the graph: deterministic, and an edit
//! of a few steps changes the cut points near it only (the DP re-synchronises within a few clusters).

/// Kinds of variables of the graph (see [`var_kinds`]).
pub(crate) const COMB: u8 = 0;
pub(crate) const FLOP: u8 = 1;
pub(crate) const CLOCK: u8 = 2;
pub(crate) const ROOT: u8 = 3;

/// Default on (`CARC_NO_MINCUT=1` keeps the fixed-size clusters). An explicit `CARC_CLUSTER=<n>` asks for clusters of
/// `n` steps, so it keeps them too unless `CARC_MINCUT=1` says to cut by the model with `n` as the nominal size.
pub(crate) fn enabled() -> bool {
    if std::env::var_os("CARC_NO_MINCUT").is_some() {
        return false;
    }
    std::env::var_os("CARC_CLUSTER").is_none() || std::env::var_os("CARC_MINCUT").is_some()
}

/// `CARC_MC_ORDER=orig` (generation time): the schedule's own step order is cut, not the activity order.
pub(crate) fn order_orig() -> bool {
    std::env::var("CARC_MC_ORDER").is_ok_and(|v| v == "orig")
}

/// `CARC_MC_BLOCK=<n>` (generation time, default 128, 0 = off): the activity order reorders inside blocks of about
/// `n` steps only ([`block_starts`]): the greedy fill cannot carry a difference of the step set further than its
/// block (OpenPiton with and without the constant-X fold: 57 % of the fixed-size clusters identical, 66 % with the
/// segmentation alone, 76 % with blocks of 128).
pub(crate) fn block_size() -> usize {
    std::env::var("CARC_MC_BLOCK")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(128)
}

/// Starts of the blocks (`starts[b]..starts[b + 1]`, last entry `keys.len()`) at the steps whose key hash is
/// `0 mod block`, at least `block / 2` steps after the previous start: the cut points depend on the unit
/// identities, not on the positions, so removing or adding steps elsewhere does not move them.
pub(crate) fn block_starts(keys: &[u64], block: usize) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (i, k) in keys.iter().enumerate().skip(1) {
        if i - starts[starts.len() - 1] >= block / 2 && k % block as u64 == 0 {
            starts.push(i);
        }
    }
    starts.push(keys.len());
    starts
}

/// Designs of at least this many comb steps cut their blocks at instance-independent keys when `CARC_SSHARE_INST=1` (`CARC_CANON_MIN_STEPS=<n>`; `CARC_NO_CANON_BLOCKS=1` off).
pub(crate) const CANON_MIN_STEPS: usize = 150_000;

/// Are the block cut points of `steps` comb steps taken from instance-independent keys ([`strip_indices`])?
///
/// The flattened design numbers the units of every instance differently, so the hash of `u<def>_<unit>` cuts the blocks of two identical
/// tiles at different steps and their clusters differ (BlackParrot 2x2: 3 791 distinct cluster bodies for 12 070 clusters, from the same
/// 1 620 of one tile). The name of the written variable without its array indices is the same in every tile. A design of fewer steps is
/// left as it was (the sharing of instance-replicated bodies, which needs the same clusters, is on from 256 MiB of source).
pub(crate) fn canonical_blocks(steps: usize) -> bool {
    if std::env::var_os("CARC_NO_CANON_BLOCKS").is_some() || !crate::sshare::inst_opt_in() {
        return false;
    }
    let min: usize = std::env::var("CARC_CANON_MIN_STEPS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(CANON_MIN_STEPS);
    steps >= min
}

/// A hierarchical name without the instance indices: `a.y[1].x[0].t.r[3]` -> `a.y.x.t.r`.
pub(crate) fn strip_indices(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(p) = rest.find('[') {
        match rest[p + 1..].find(']') {
            Some(q) if rest[p + 1..p + 1 + q].bytes().all(|c| c.is_ascii_digit()) => {
                out.push_str(&rest[..p]);
                rest = &rest[p + 1 + q + 1..];
            }
            _ => {
                out.push_str(&rest[..=p]);
                rest = &rest[p + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// FNV-1a of a unit key.
pub(crate) fn key_hash(key: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.bytes() {
        h = (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
    }
    // the low bits of FNV are weak on short keys
    h ^ (h >> 29)
}

/// The knobs of the model; every one has an environment variable (generation time).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Params {
    /// Probability that a variable a clocked unit writes changes in a round (`CARC_MC_PREG`).
    pub p_reg: f64,
    /// Same for an input or other root (`CARC_MC_PIN`).
    pub p_in: f64,
    /// Attenuation from "a read changed" to "an output changed" (`CARC_MC_ATT`).
    pub att: f64,
    /// A state variable of `b` bits changes with `1 - (1 - p)^(b^gamma)` (`CARC_MC_GAM`).
    pub gamma: f64,
    /// Fixed cost of a run (`CARC_MC_F`).
    pub f_run: f64,
    /// Cost of a step of the body (`CARC_MC_B`).
    pub b_step: f64,
    /// Cost of a crossing output (`CARC_MC_X`), plus `x_word` per 64 bits of its width (`CARC_MC_XW`).
    pub x_out: f64,
    pub x_word: f64,
    /// Cost of a cluster whether it runs or not (`CARC_MC_L`).
    pub l_cl: f64,
    /// Size bounds in steps (`CARC_MC_MIN`, `CARC_MC_MAX`).
    pub min: usize,
    pub max: usize,
    /// Bounds of a cold cluster of a tiered build (`CARC_TIER_CMIN`, `CARC_TIER_CMAX`; [`segment_typed`]).
    pub cold_min: usize,
    pub cold_max: usize,
}

impl Params {
    /// `cs` is the fixed cluster size of the build (the bounds default to a fraction and a multiple of it).
    pub(crate) fn from_env(cs: usize) -> Params {
        let g = |k: &str, d: f64| -> f64 {
            std::env::var(k)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(d)
        };
        let u = |k: &str, d: usize| -> usize {
            std::env::var(k)
                .ok()
                .and_then(|v| v.parse().ok())
                .filter(|v: &usize| *v >= 1)
                .unwrap_or(d)
        };
        let min = u("CARC_MC_MIN", (cs / 3).max(1));
        let max = u("CARC_MC_MAX", cs * 2).max(min);
        Params {
            p_reg: g("CARC_MC_PREG", 0.01),
            p_in: g("CARC_MC_PIN", 0.5),
            att: g("CARC_MC_ATT", 0.8),
            gamma: g("CARC_MC_GAM", 0.5),
            f_run: g("CARC_MC_F", 12.0),
            b_step: g("CARC_MC_B", 6.0),
            x_out: g("CARC_MC_X", 8.0),
            x_word: g("CARC_MC_XW", 2.0),
            l_cl: g("CARC_MC_L", 3.0),
            min,
            max,
            cold_min: u("CARC_TIER_CMIN", 10),
            cold_max: u("CARC_TIER_CMAX", 64),
        }
    }
}

/// The kind of every variable id: written by a comb step ([`COMB`]), by a clocked unit ([`FLOP`]), a
/// trigger source ([`CLOCK`]), else a root ([`ROOT`]). `clocked(v)` and `clock(v)` say which ids are.
pub(crate) fn var_kinds(
    rw: &[(Vec<usize>, Vec<usize>)],
    nvars: usize,
    clocked: &dyn Fn(usize) -> bool,
    clock: &dyn Fn(usize) -> bool,
) -> Vec<u8> {
    let mut written = vec![false; nvars];
    for (_, w) in rw {
        for &v in w {
            written[v] = true;
        }
    }
    (0..nvars)
        .map(|v| {
            if clock(v) {
                CLOCK
            } else if clocked(v) {
                FLOP
            } else if written[v] {
                COMB
            } else {
                ROOT
            }
        })
        .collect()
}

/// Static activity `D(v)` of every variable (see the module doc); `rw` in step order.
pub(crate) fn activity(
    rw: &[(Vec<usize>, Vec<usize>)],
    kind: &[u8],
    bits: &[u32],
    p: &Params,
) -> Vec<f64> {
    let wide = |q: f64, b: u32| 1.0 - (1.0 - q).powf(f64::from(b.max(1)).powf(p.gamma));
    let mut d: Vec<f64> = kind
        .iter()
        .zip(bits)
        .map(|(k, b)| match *k {
            FLOP => wide(p.p_reg, *b),
            CLOCK => 1.0,
            ROOT => wide(p.p_in, *b),
            _ => 0.0,
        })
        .collect();
    // three passes: a backward edge (a comb loop, a read of a later step's output) settles
    for _ in 0..3 {
        for (r, w) in rw {
            let mut keep = 1.0f64;
            for &v in r {
                keep *= 1.0 - d[v];
            }
            let q = p.att * (1.0 - keep);
            for &v in w {
                if kind[v] == COMB && q > d[v] {
                    d[v] = q;
                }
            }
        }
    }
    d
}

/// What the segmentation needs to know about the graph, in the step order it cuts.
pub(crate) struct Graph<'a> {
    /// Reads and writes of the step at each position.
    pub rw: &'a [(Vec<usize>, Vec<usize>)],
    /// Activity of every variable ([`activity`]).
    pub d: &'a [f64],
    /// Crossing cost of every variable (0: not a comb output anything reads).
    pub x: &'a [f64],
}

/// Per-variable crossing cost: a comb-written variable with `bits` bits costs `x_out + x_word *
/// ceil(bits / 64)` at a cluster boundary (0 for any other).
pub(crate) fn crossing_costs(kind: &[u8], bits: &[u32], p: &Params) -> Vec<f64> {
    kind.iter()
        .zip(bits)
        .map(|(k, b)| {
            if *k == COMB {
                p.x_out + p.x_word * f64::from(b.div_ceil(64).max(1))
            } else {
                0.0
            }
        })
        .collect()
}

/// First and last position that reads each variable (`usize::MAX`, 0 and `false` when none does).
fn read_span(rw: &[(Vec<usize>, Vec<usize>)], nvars: usize) -> (Vec<usize>, Vec<usize>, Vec<bool>) {
    let mut lo = vec![usize::MAX; nvars];
    let mut hi = vec![0usize; nvars];
    let mut any = vec![false; nvars];
    for (pos, (r, _)) in rw.iter().enumerate() {
        for &v in r {
            lo[v] = lo[v].min(pos);
            hi[v] = hi[v].max(pos);
            any[v] = true;
        }
    }
    (lo, hi, any)
}

/// The model's view of one cluster `lo..hi` of the sequence: `(P(run), crossing outputs, crossing cost)`; `first`,
/// `last` and `any` are the [`read_span`] of the sequence.
fn cluster_terms_with(
    g: &Graph,
    first: &[usize],
    last: &[usize],
    any: &[bool],
    lo: usize,
    hi: usize,
) -> (f64, usize, f64) {
    let mut written: std::collections::HashSet<usize> = Default::default();
    let mut seen: std::collections::HashSet<usize> = Default::default();
    let mut keep = 1.0f64;
    let (mut n, mut cost) = (0usize, 0.0f64);
    for (r, w) in &g.rw[lo..hi] {
        for &v in r {
            if !written.contains(&v) && seen.insert(v) {
                keep *= 1.0 - g.d[v].min(0.999_999);
            }
        }
        for &v in w {
            if written.insert(v) && g.x[v] > 0.0 && any[v] && (first[v] < lo || last[v] >= hi) {
                n += 1;
                cost += g.x[v];
            }
        }
    }
    (1.0 - keep, n, cost)
}

/// The model cost of the cluster `lo..hi` (the DP's objective, for a partition given from outside).
pub(crate) fn partition_cost(g: &Graph, starts: &[usize], p: &Params) -> f64 {
    let (first, last, any) = read_span(g.rw, g.d.len());
    starts
        .windows(2)
        .map(|w| {
            let (pr, _, x) = cluster_terms_with(g, &first, &last, &any, w[0], w[1]);
            pr * (p.f_run + p.b_step * (w[1] - w[0]) as f64 + x) + p.l_cl
        })
        .sum()
}

/// Cluster starts (`starts[c]..starts[c + 1]`, last entry the step count) minimising the model cost
/// with every cluster of `p.min..=p.max` steps (the last may be shorter).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn segment(g: &Graph, p: &Params) -> Vec<usize> {
    segment_typed(g, p, None)
}

/// Cold steps of a tiered build (lane v10-foot): `hot[i]` per position of the sequence; a cluster never mixes the two, a hot one keeps the
/// bounds of the parameters, a cold one has `min..=max` (tier S runs cold clusters in the two-state shape, where a larger cluster pays
/// less dirty-walk, snapshot, compare and mark code per step; tier G's slow runs of them only happen at reset).
pub(crate) struct Typed<'a> {
    pub hot: &'a [bool],
    pub min: usize,
    pub max: usize,
}

/// [`segment`] with the cluster types of [`Typed`].
pub(crate) fn segment_typed(g: &Graph, p: &Params, ty: Option<&Typed>) -> Vec<usize> {
    let n = g.rw.len();
    let nv = g.d.len();
    let (first, last, any) = read_span(g.rw, nv);
    let ln1m: Vec<f64> = g.d.iter().map(|x| (1.0 - x.min(0.999_999)).ln()).collect();
    let mut best = vec![f64::INFINITY; n + 1];
    let mut from = vec![0usize; n + 1];
    best[0] = 0.0;
    let mut rd_stamp = vec![0u32; nv];
    let mut wr_stamp = vec![0u32; nv];
    let mut epoch = 0u32;
    // crossing candidates of the cluster being extended: (last reader, a reader before the cluster, cost)
    let mut outs: Vec<(usize, bool, f64)> = Vec::new();
    for i in 0..n {
        if !best[i].is_finite() {
            continue;
        }
        epoch += 1;
        outs.clear();
        let mut sumlog = 0.0f64;
        let (mn, mx) = match ty {
            Some(t) if !t.hot[i] => (t.min, t.max),
            _ => (p.min, p.max),
        };
        for j in i..n.min(i + mx) {
            if ty.is_some_and(|t| t.hot[j] != t.hot[i]) {
                break;
            }
            let (r, w) = &g.rw[j];
            for &v in r {
                if wr_stamp[v] != epoch && rd_stamp[v] != epoch {
                    rd_stamp[v] = epoch;
                    sumlog += ln1m[v];
                }
            }
            for &v in w {
                if wr_stamp[v] != epoch {
                    wr_stamp[v] = epoch;
                    if g.x[v] > 0.0 && any[v] {
                        outs.push((last[v], first[v] < i, g.x[v]));
                    }
                }
            }
            let len = j + 1 - i;
            let hi = j + 1;
            let ends_type = hi == n || ty.is_some_and(|t| t.hot[hi] != t.hot[i]);
            if len < mn && !ends_type {
                continue;
            }
            let cross: f64 = outs.iter().filter(|o| o.1 || o.0 >= hi).map(|o| o.2).sum();
            let pr = 1.0 - sumlog.exp();
            let c = best[i] + pr * (p.f_run + p.b_step * len as f64 + cross) + p.l_cl;
            if c < best[hi] {
                best[hi] = c;
                from[hi] = i;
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

#[cfg(test)]
mod tests {
    #[test]
    fn the_instance_indices_are_not_part_of_the_block_key() {
        assert_eq!(
            strip_indices("w.cc.y[1].x[0].tile.r[3].d"),
            strip_indices("w.cc.y[0].x[1].tile.r[0].d")
        );
        assert_eq!(strip_indices("w.cc.y[1].x[0].t"), "w.cc.y.x.t");
        // a slice or a non-numeric index is part of the name
        assert_eq!(strip_indices("a[1:0].b[i]"), "a[1:0].b[i]");
        // (off unless the instance sharing is asked for: `CARC_SSHARE_INST=1`)
        assert!(!canonical_blocks(1000));
    }

    use super::*;

    fn params(min: usize, max: usize) -> Params {
        Params {
            p_reg: 0.02,
            p_in: 0.5,
            att: 0.95,
            gamma: 0.0,
            f_run: 12.0,
            b_step: 6.0,
            x_out: 8.0,
            x_word: 0.0,
            l_cl: 3.0,
            min,
            max,
            cold_min: 10,
            cold_max: 64,
        }
    }

    /// Two chains of four steps, laid out one after the other: the cheapest cut is between them.
    #[test]
    fn cuts_between_independent_chains() {
        // vars: 0 root; chain A writes 1..=4 (each reads the previous), chain B writes 5..=8 from root 9
        let mut rw: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
        for k in 0..4 {
            rw.push((vec![k], vec![k + 1]));
        }
        for k in 0..4 {
            rw.push((vec![if k == 0 { 9 } else { 4 + k }], vec![5 + k]));
        }
        let kind = vec![ROOT, COMB, COMB, COMB, COMB, COMB, COMB, COMB, COMB, ROOT];
        let bits = vec![1u32; 10];
        let p = params(2, 6);
        let d = activity(&rw, &kind, &bits, &p);
        let x = crossing_costs(&kind, &bits, &p);
        let g = Graph {
            rw: &rw,
            d: &d,
            x: &x,
        };
        let s = segment(&g, &p);
        assert!(s.contains(&4), "no cut between the chains: {s:?}");
        assert_eq!(*s.first().unwrap(), 0);
        assert_eq!(*s.last().unwrap(), 8);
    }

    /// Hot and cold steps never share a cluster; a cold one may be larger than a hot one.
    #[test]
    fn typed_clusters_do_not_mix_hot_and_cold() {
        let rw: Vec<(Vec<usize>, Vec<usize>)> = (0..60).map(|k| (vec![k], vec![k + 1])).collect();
        let mut kind = vec![COMB; 61];
        kind[0] = ROOT;
        let bits = vec![1u32; 61];
        let p = params(2, 4);
        let d = activity(&rw, &kind, &bits, &p);
        let x = crossing_costs(&kind, &bits, &p);
        let g = Graph {
            rw: &rw,
            d: &d,
            x: &x,
        };
        // 0..10 hot, 10..50 cold, 50..60 hot
        let hot: Vec<bool> = (0..60).map(|i| !(10..50).contains(&i)).collect();
        let ty = Typed {
            hot: &hot,
            min: 8,
            max: 20,
        };
        let s = segment_typed(&g, &p, Some(&ty));
        assert!(s.contains(&10) && s.contains(&50), "{s:?}");
        assert_eq!((s[0], *s.last().unwrap()), (0, 60));
        for w in s.windows(2) {
            let len = w[1] - w[0];
            assert!(
                hot[w[0]..w[1]].iter().all(|h| *h == hot[w[0]]),
                "mixed cluster {w:?} in {s:?}"
            );
            if hot[w[0]] {
                assert!(len <= 4, "{s:?}");
            } else {
                assert!((8..=20).contains(&len), "{s:?}");
            }
        }
    }

    #[test]
    fn respects_the_size_bounds_and_covers_the_sequence() {
        let rw: Vec<(Vec<usize>, Vec<usize>)> = (0..50).map(|k| (vec![k], vec![k + 1])).collect();
        let mut kind = vec![COMB; 51];
        kind[0] = ROOT;
        let p = params(3, 7);
        let bits = vec![1u32; 51];
        let d = activity(&rw, &kind, &bits, &p);
        let x = crossing_costs(&kind, &bits, &p);
        let g = Graph {
            rw: &rw,
            d: &d,
            x: &x,
        };
        let s = segment(&g, &p);
        assert_eq!(s[0], 0);
        assert_eq!(*s.last().unwrap(), 50);
        for w in s.windows(2) {
            let len = w[1] - w[0];
            assert!(len <= 7 && (len >= 3 || w[1] == 50), "{s:?}");
        }
    }

    #[test]
    fn block_starts_follow_the_keys_not_the_positions() {
        let keys: Vec<u64> = (0..2000u64)
            .map(|k| k.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 7)
            .collect();
        let a = block_starts(&keys, 64);
        assert_eq!(a[0], 0);
        assert_eq!(*a.last().unwrap(), keys.len());
        assert!(
            a.windows(2)
                .all(|w| w[1] - w[0] >= 32 || w[1] == keys.len())
        );
        // one key removed near the front: every later block start is the same key
        let mut k2 = keys.clone();
        k2.remove(10);
        let b = block_starts(&k2, 64);
        let late = |v: &Vec<usize>, k: &Vec<u64>| -> Vec<u64> {
            v.iter()
                .filter(|s| **s > 400 && **s < k.len())
                .map(|s| k[*s])
                .collect()
        };
        assert_eq!(late(&a, &keys), late(&b, &k2));
    }

    #[test]
    fn deterministic_and_local() {
        // the same sequence with one extra step at the front: the later cuts are the same
        let mk = |extra: bool| {
            let mut rw: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
            if extra {
                rw.push((vec![0], vec![200]));
            }
            for k in 0..120usize {
                let r = if k % 5 == 0 { 0 } else { 1 + (k - 1) % 100 };
                rw.push((vec![r], vec![1 + k]));
            }
            rw
        };
        let p = params(2, 12);
        let run = |extra: bool| {
            let rw = mk(extra);
            let mut kind = vec![COMB; 260];
            kind[0] = ROOT;
            let bits = vec![1u32; 260];
            let d = activity(&rw, &kind, &bits, &p);
            let x = crossing_costs(&kind, &bits, &p);
            let g = Graph {
                rw: &rw,
                d: &d,
                x: &x,
            };
            segment(&g, &p)
        };
        let a = run(false);
        assert_eq!(a, run(false));
        let b: Vec<usize> = run(true).into_iter().map(|s| s.saturating_sub(1)).collect();
        let tail = |v: &Vec<usize>| v.iter().copied().filter(|s| *s > 60).collect::<Vec<_>>();
        assert_eq!(
            tail(&a),
            tail(&b),
            "an extra step at the front moved the late cuts"
        );
    }
}
