//! Unconditional comb clusters (lane v8-bpperf4).
//!
//! A comb cluster normally runs behind a test of its dirty bit. For a cluster that is dirty on most
//! rounds the test is a data-dependent branch that the predictor gets wrong in proportion to how
//! often the cluster is *not* dirty, and which cluster is next is data too. Verilator evaluates its
//! combinational functions unconditionally; this module decides, per cluster, whether the same is
//! cheaper here: running a cluster whose inputs did not change recomputes its outputs from the
//! same inputs (the cluster is a pure function of the state it reads: [`crate::stat`] only offers
//! clusters whose units are plain combinational, side-effect free and mark no array), the
//! change detection at its end finds nothing and marks nothing.
//!
//! Policy (cost model, per cluster, `p` = the probability that the cluster is dirty when its word
//! is scanned, `cost` = instructions of one run, `K` = instructions that one mispredicted test costs,
//! `T` = instructions of the test itself):
//!
//! ```text
//! unconditional  <=>  (1 - p) * cost  <=  K * min(p, 1 - p) + T
//! ```
//!
//! The left side is the work the cluster does for nothing; the right side is what the test costs:
//! a predictor that follows the majority outcome misses `min(p, 1 - p)` of the time. So a cluster
//! that is always dirty runs without its test whatever its size, and a cheap one (`cost <= K`) runs
//! without it whenever it is dirty more often than not.
//!
//! Where `p` comes from: a profile file passed explicitly (`CARC_HOT_PROFILE=<prefix>` of a
//! `CARC_PROF_CL=<prefix>` run of the same design and options: `<prefix>.counts`, `<prefix>.words`),
//! or, with no profile, [`estimate`], a static activity propagation over the cluster graph.

use std::collections::HashMap;

/// What the generator knows about one comb cluster.
#[derive(Clone, Debug, Default)]
pub(crate) struct ClInfo {
    /// Variables the cluster reads that it does not itself write.
    pub reads: Vec<usize>,
    /// Variables it writes (that something reads).
    pub writes: Vec<usize>,
    /// Instructions of one run (the generated body's size is the proxy).
    pub cost: usize,
    /// Running it with no dirty bit set is the same as skipping it (see the module doc).
    pub safe: bool,
}

/// The knobs of the policy; every one has an environment variable (generation time).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Policy {
    /// Instructions one mispredicted test costs (`CARC_HOT_K`).
    pub k: f64,
    /// Instructions of the test (`CARC_HOT_T`).
    pub t: f64,
    /// Static estimate: probability that a variable written by a state element (a register, an
    /// input) changes in a round (`CARC_HOT_Q0`).
    pub q0: f64,
    /// Static estimate: probability that an output of a cluster that runs changes (`CARC_HOT_R`);
    /// 65 % of the cluster runs of the measured designs change an output.
    pub r: f64,
    /// Bytes of generated body per instruction (`CARC_HOT_BPI`), to turn `cost` into instructions.
    pub bpi: f64,
}

impl Policy {
    pub(crate) fn from_env() -> Policy {
        let g = |k: &str, d: f64| -> f64 {
            std::env::var(k)
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(d)
        };
        Policy {
            k: g("CARC_HOT_K", 60.0),
            t: g("CARC_HOT_T", 3.0),
            q0: g("CARC_HOT_Q0", 0.1),
            r: g("CARC_HOT_R", 0.65),
            bpi: g("CARC_HOT_BPI", 4.0),
        }
    }
}

/// The measured dirty rates of a `CARC_PROF_CL` run.
pub(crate) struct Profile {
    /// Runs of each cluster.
    pub runs: Vec<u64>,
    /// Passes over the dirty word of each cluster (the tests of its bit).
    pub tests: Vec<u64>,
}

impl Profile {
    /// Reads `<prefix>.counts` (`<cluster> <runs> <changed>`) and `<prefix>.words` (a header
    /// `clusters <n>`, then `<word> <passes>`); `Err` names what is wrong (a missing file, a
    /// different number of clusters: the profile is of another design or other options).
    pub(crate) fn read(prefix: &str, ncl: usize) -> Result<Profile, String> {
        let counts = std::fs::read_to_string(format!("{prefix}.counts"))
            .map_err(|e| format!("{prefix}.counts: {e}"))?;
        let words = std::fs::read_to_string(format!("{prefix}.words"))
            .map_err(|e| format!("{prefix}.words: {e}"))?;
        let mut runs = vec![0u64; ncl];
        let mut seen = 0usize;
        for l in counts.lines() {
            let f: Vec<u64> = l
                .split_whitespace()
                .filter_map(|x| x.parse().ok())
                .collect();
            if f.len() >= 2 {
                seen += 1;
                match runs.get_mut(f[0] as usize) {
                    Some(r) => *r = f[1],
                    None => {
                        return Err(format!(
                            "{prefix}.counts has cluster {}, the design has {ncl}",
                            f[0]
                        ));
                    }
                }
            }
        }
        if seen != ncl {
            return Err(format!(
                "{prefix}.counts has {seen} clusters, the design has {ncl}: not the profile of this design and these options"
            ));
        }
        let mut wp: Vec<u64> = Vec::new();
        let mut header = None;
        for l in words.lines() {
            let f: Vec<&str> = l.split_whitespace().collect();
            match f.as_slice() {
                ["clusters", n] => header = n.parse::<usize>().ok(),
                [w, n] => {
                    if let (Ok(w), Ok(n)) = (w.parse::<usize>(), n.parse::<u64>()) {
                        if wp.len() <= w {
                            wp.resize(w + 1, 0);
                        }
                        wp[w] = n;
                    }
                }
                _ => {}
            }
        }
        if header != Some(ncl) {
            return Err(format!(
                "{prefix}.words is for {header:?} clusters, the design has {ncl}"
            ));
        }
        let tests = (0..ncl)
            .map(|c| wp.get(c / 64).copied().unwrap_or(0))
            .collect();
        Ok(Profile { runs, tests })
    }

    /// The dirty rate of cluster `c`: its runs per pass over its word (1 when the word was never scanned
    /// but the cluster ran, 0 when neither).
    pub(crate) fn rate(&self, c: usize) -> f64 {
        match (self.runs[c], self.tests[c]) {
            (_, 0) => 0.0,
            (r, t) => (r as f64 / t as f64).min(1.0),
        }
    }
}

/// Static estimate of the dirty rate of every cluster (in schedule order): a variable written by an
/// earlier cluster changes with the rate of that cluster times `r`; any other variable the
/// cluster reads (registers, inputs, outputs of later clusters) with `q0`; the cluster is dirty when
/// any of its variables changed.
pub(crate) fn estimate(cl: &[ClInfo], pol: &Policy) -> Vec<f64> {
    let mut qv: HashMap<usize, f64> = HashMap::new();
    let mut p = vec![0.0; cl.len()];
    for (c, info) in cl.iter().enumerate() {
        let mut keep = 1.0f64;
        for v in &info.reads {
            keep *= 1.0 - qv.get(v).copied().unwrap_or(pol.q0);
        }
        p[c] = 1.0 - keep;
        for v in &info.writes {
            let q = (p[c] * pol.r).min(1.0);
            let e = qv.entry(*v).or_insert(0.0);
            *e = e.max(q);
        }
    }
    p
}

/// Whether the cost model says that a cluster with dirty rate `p` and `cost` bytes of body runs
/// without its test.
pub(crate) fn unconditional(p: f64, cost: usize, pol: &Policy) -> bool {
    let instrs = cost as f64 / pol.bpi;
    (1.0 - p) * instrs <= pol.k * p.min(1.0 - p) + pol.t
}

/// The clusters that run without their test: `safe` ones for which [`unconditional`] holds, with the
/// rates of `prof` when given, the static estimate otherwise. Also returns the rates used.
pub(crate) fn choose(cl: &[ClInfo], prof: Option<&Profile>, pol: &Policy) -> (Vec<bool>, Vec<f64>) {
    let est = estimate(cl, pol);
    let rates: Vec<f64> = (0..cl.len())
        .map(|c| prof.map_or(est[c], |p| p.rate(c)))
        .collect();
    let hot = cl
        .iter()
        .enumerate()
        .map(|(c, i)| i.safe && unconditional(rates[c], i.cost, pol))
        .collect();
    (hot, rates)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pol() -> Policy {
        Policy {
            k: 60.0,
            t: 3.0,
            q0: 0.1,
            r: 0.65,
            bpi: 4.0,
        }
    }

    #[test]
    fn always_dirty_runs_unconditionally_whatever_its_size() {
        assert!(unconditional(1.0, 40_000, &pol()));
    }

    #[test]
    fn big_cluster_dirty_most_of_the_time_keeps_its_test() {
        // 90 % dirty, 400 instructions: 40 wasted against 6 saved
        assert!(!unconditional(0.9, 1600, &pol()));
    }

    #[test]
    fn cheap_cluster_dirty_more_often_than_not_runs_unconditionally() {
        // 60 instructions at 70 %: 18 wasted against 18 saved
        assert!(unconditional(0.7, 240, &pol()));
        assert!(!unconditional(0.3, 240, &pol()));
    }

    #[test]
    fn estimate_propagates_activity_along_the_writes() {
        let cl = vec![
            ClInfo {
                reads: vec![1],
                writes: vec![2],
                cost: 10,
                safe: true,
            },
            ClInfo {
                reads: vec![2],
                writes: vec![3],
                cost: 10,
                safe: true,
            },
        ];
        let p = estimate(&cl, &pol());
        assert!((p[0] - 0.1).abs() < 1e-9);
        assert!((p[1] - 0.065).abs() < 1e-9);
    }

    #[test]
    fn unsafe_clusters_are_never_chosen() {
        let cl = vec![ClInfo {
            reads: vec![],
            writes: vec![],
            cost: 1,
            safe: false,
        }];
        let prof = Profile {
            runs: vec![10],
            tests: vec![10],
        };
        assert_eq!(choose(&cl, Some(&prof), &pol()).0, vec![false]);
    }
}
