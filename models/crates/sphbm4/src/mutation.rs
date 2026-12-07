// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; see `tools/sphbm4/mutate.sh`).
//!
//! `SPHBM4_MUTATE=rule:<rule name>:<+1|-1>[:lo|:hi] (or rule:<rule name>:hi:<+1|-1>)` (`hi` = the upper limit of a two-sided rule) offsets the limit of ONE rule by +-1 unit (1 tick for the channel core's checks, 1 UI or
//! 1 fs-quantum for the PHY and the init timers; the unit is the one the check works in) at the moment the checker compares it.
//! `SPHBM4_MUTATE_MARK=<file>` is touched the first time the mutated rule's limit is consulted, so the driver can tell a limit that no
//! test configuration reaches (`n/a`) from a survivor. Without the feature or the variable nothing changes.

use crate::rules::Rule;

#[cfg(feature = "mutation")]
mod imp {
    use super::Rule;
    use std::sync::OnceLock;

    struct Spec {
        rule: Rule,
        delta: i64,
        /// the upper limit of a two-sided rule (`rule:<name>:<d>:hi`); false = the (lower) limit
        hi: bool,
    }
    fn spec() -> &'static Option<Spec> {
        static S: OnceLock<Option<Spec>> = OnceLock::new();
        S.get_or_init(|| {
            let v = std::env::var("SPHBM4_MUTATE").ok()?;
            let f: Vec<&str> = v.split(':').collect();
            match f.as_slice() {
                ["rule", name, d] | ["rule", name, d, "lo"] => {
                    let rule = Rule::by_name(name).unwrap_or_else(|| panic!("SPHBM4_MUTATE: unknown rule {name}"));
                    Some(Spec { rule, delta: d.parse().unwrap_or_else(|_| panic!("bad delta {d}")), hi: false })
                }
                ["rule", name, d, "hi"] | ["rule", name, "hi", d] => {
                    let rule = Rule::by_name(name).unwrap_or_else(|| panic!("SPHBM4_MUTATE: unknown rule {name}"));
                    Some(Spec { rule, delta: d.parse().unwrap_or_else(|_| panic!("bad delta {d}")), hi: true })
                }
                _ => panic!("bad SPHBM4_MUTATE {v}"),
            }
        })
    }
    pub fn adjust(rule: Rule, v: i64) -> i64 {
        adj(rule, v, false)
    }
    /// The upper limit of a two-sided rule (a separate mutant from the lower limit).
    pub fn adjust_hi(rule: Rule, v: i64) -> i64 {
        adj(rule, v, true)
    }
    fn adj(rule: Rule, v: i64, hi: bool) -> i64 {
        match spec() {
            Some(s) if s.rule == rule && s.hi == hi => {
                // touch the marker once: a checker consults its limit on every WCK edge, a write per call would dominate the run
                static MARKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                if !MARKED.swap(true, std::sync::atomic::Ordering::Relaxed)
                    && let Ok(p) = std::env::var("SPHBM4_MUTATE_MARK")
                {
                    let _ = std::fs::write(p, b"1");
                }
                v + s.delta
            }
            _ => v,
        }
    }
}

#[cfg(feature = "mutation")]
pub use imp::{adjust, adjust_hi};

/// The limit as the checker should see it (identity unless the mutation feature names this rule).
#[cfg(not(feature = "mutation"))]
#[inline(always)]
pub fn adjust(_rule: Rule, v: i64) -> i64 {
    v
}

/// The upper limit as the checker should see it.
#[cfg(not(feature = "mutation"))]
#[inline(always)]
pub fn adjust_hi(_rule: Rule, v: i64) -> i64 {
    v
}
