// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; runner `tools/spd/mutate.sh`).
//!
//! `SPD_MUTATE` names ONE mutant of the rule checker:
//!
//! * `<RULE-ID>:off`        the rule never reports (its check is deleted)
//! * `<RULE-ID>:on`         the rule reports on every image (its check always fails)
//! * `<RULE-ID>:th:<i>:<d>` threshold number `i` of the rule (the `th(rule, i, value)` calls in `rules.rs`) is moved by `d` (+1 or -1)
//!
//! When the mutant is actually applied the file named by `SPD_MUTATE_MARK` is created, so the runner can tell "survived" from "the
//! mutated spot was never reached" (n/a). Without the feature both hooks are identity functions.

#[cfg(feature = "mutation")]
use crate::rules::Rule;
use crate::rules::Finding;

#[cfg(not(feature = "mutation"))]
#[inline(always)]
pub fn th(_rule: &str, _idx: u32, v: i64) -> i64 {
    v
}

#[cfg(not(feature = "mutation"))]
#[inline(always)]
pub fn apply(_rule: &str, _v: &mut Vec<Finding>) {}

/// Is this a build with the hook compiled in?
pub const ENABLED: bool = cfg!(feature = "mutation");

#[cfg(feature = "mutation")]
mod on {
    use std::sync::OnceLock;

    #[derive(Debug)]
    pub enum Mode {
        Off,
        On,
        Th(u32, i64),
    }

    pub fn spec() -> &'static Option<(String, Mode)> {
        static S: OnceLock<Option<(String, Mode)>> = OnceLock::new();
        S.get_or_init(|| {
            let v = std::env::var("SPD_MUTATE").ok()?;
            let f: Vec<&str> = v.split(':').collect();
            let mode = match f.as_slice() {
                [_, "off"] => Mode::Off,
                [_, "on"] => Mode::On,
                [_, "th", i, d] => Mode::Th(i.parse().expect("SPD_MUTATE index"), d.parse().expect("SPD_MUTATE delta")),
                _ => panic!("bad SPD_MUTATE {v}"),
            };
            Some((f[0].to_string(), mode))
        })
    }

    pub fn mark() {
        if let Ok(p) = std::env::var("SPD_MUTATE_MARK") {
            let _ = std::fs::write(p, b"1");
        }
    }
}

#[cfg(feature = "mutation")]
pub fn th(rule: &str, idx: u32, v: i64) -> i64 {
    match on::spec() {
        Some((r, on::Mode::Th(i, d))) if r == rule && *i == idx => {
            on::mark();
            v + d
        }
        _ => v,
    }
}

#[cfg(feature = "mutation")]
pub fn apply(rule: &str, v: &mut Vec<Finding>) {
    match on::spec() {
        Some((r, on::Mode::Off)) if r == rule => {
            on::mark();
            v.clear();
        }
        Some((r, on::Mode::On)) if r == rule => {
            on::mark();
            if v.is_empty() {
                let rule = Rule::ALL.iter().copied().find(|x| x.id() == rule).expect("rule id");
                v.push(Finding { rule, offset: 0, msg: "mutant: always fails".into() });
            }
        }
        _ => {}
    }
}
