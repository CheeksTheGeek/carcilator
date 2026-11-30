// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (feature `mutation`): `HBM2_MUTATE=<rule id>:<delta>` offsets the limit of one rule by `delta` (nCK for rules checked
//! in clocks, ps for rules checked in picoseconds) at every place the checker evaluates it (the single accessor `Channel::need`). When
//! `HBM2_MUTATE_MARK=<file>` is set the file is created the first time the mutated limit is evaluated, so a run can tell "survived" from
//! "the limit was never reached" (n/a).

use crate::rules::Rule;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

static MARKED: AtomicBool = AtomicBool::new(false);

fn spec() -> &'static Option<(Rule, i64)> {
    static S: OnceLock<Option<(Rule, i64)>> = OnceLock::new();
    S.get_or_init(|| {
        let s = std::env::var("HBM2_MUTATE").ok()?;
        let (id, d) = s.split_once(':')?;
        let rule = Rule::by_id(id).unwrap_or_else(|| panic!("HBM2_MUTATE: unknown rule `{id}`"));
        let d: i64 = d.trim_start_matches('+').parse().unwrap_or_else(|_| panic!("HBM2_MUTATE: bad delta `{d}`"));
        Some((rule, d))
    })
}

/// The offset to apply to `rule`'s limit (0 unless it is the mutated rule).
pub fn delta(rule: Rule) -> i64 {
    match spec() {
        Some((r, d)) if *r == rule => {
            if !MARKED.swap(true, Ordering::Relaxed)
                && let Ok(p) = std::env::var("HBM2_MUTATE_MARK")
            {
                let _ = std::fs::write(p, b"1");
            }
            *d
        }
        _ => 0,
    }
}
