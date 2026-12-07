// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; runner `tools/spd/mutate.sh`).
//!
//! `SPD_MUTATE` names ONE mutant of the rule checker:
//!
//! * `<RULE-ID>:off`        the rule never reports (its check is deleted)
//! * `<RULE-ID>:on`         the rule reports on every image (its check always fails)
//! * `<RULE-ID>:th:<i>:<d>` threshold number `i` of the rule (the `th(rule, i, value)` calls in `rules.rs`) is moved by `d` (+1 or -1)
//! * `<RULE-ID>:skip:<i>`   sub-condition number `i` of the rule (the `skip(rule, i)` calls in `rules.rs`: one operand of an `||`, one
//!   parameter of a loop, one member of an accepted set) is deleted
//!
//! With `SPD_MUTATE_LIST=<file>` set, nothing is mutated and every `th` / `skip` call site reached is appended to the file as
//! `<RULE-ID> th|skip <idx>` (the runner turns the sorted unique lines into the target list).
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
pub fn skip(_rule: &str, _idx: u32) -> bool {
    false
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
        Skip(u32),
    }

    pub fn spec() -> &'static Option<(String, Mode)> {
        static S: OnceLock<Option<(String, Mode)>> = OnceLock::new();
        S.get_or_init(|| {
            let v = std::env::var("SPD_MUTATE").ok()?;
            let f: Vec<&str> = v.split(':').collect();
            let mode = match f.as_slice() {
                [_, "off"] => Mode::Off,
                [_, "on"] => Mode::On,
                [_, "skip", i] => Mode::Skip(i.parse().expect("SPD_MUTATE index")),
                [_, "th", i, d] => Mode::Th(i.parse().expect("SPD_MUTATE index"), d.parse().expect("SPD_MUTATE delta")),
                _ => panic!("bad SPD_MUTATE {v}"),
            };
            Some((f[0].to_string(), mode))
        })
    }

    pub fn list(rule: &str, kind: &str, idx: u32) {
        use std::collections::HashSet;
        use std::io::Write;
        use std::sync::Mutex;
        static F: OnceLock<Option<String>> = OnceLock::new();
        static SEEN: OnceLock<Mutex<HashSet<(String, u32, bool)>>> = OnceLock::new();
        let Some(path) = F.get_or_init(|| std::env::var("SPD_MUTATE_LIST").ok()) else { return };
        let seen = SEEN.get_or_init(|| Mutex::new(HashSet::new()));
        if seen.lock().expect("lock").insert((rule.to_string(), idx, kind == "th"))
            && let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path)
        {
            let _ = writeln!(f, "{rule} {kind} {idx}");
        }
    }

    pub fn listing() -> bool {
        static L: OnceLock<bool> = OnceLock::new();
        *L.get_or_init(|| std::env::var_os("SPD_MUTATE_LIST").is_some())
    }

    pub fn mark() {
        if let Ok(p) = std::env::var("SPD_MUTATE_MARK") {
            let _ = std::fs::write(p, b"1");
        }
    }
}

#[cfg(feature = "mutation")]
pub fn th(rule: &str, idx: u32, v: i64) -> i64 {
    if on::listing() {
        on::list(rule, "th", idx);
        return v;
    }
    match on::spec() {
        Some((r, on::Mode::Th(i, d))) if r == rule && *i == idx => {
            on::mark();
            v + d
        }
        _ => v,
    }
}

#[cfg(feature = "mutation")]
pub fn skip(rule: &str, idx: u32) -> bool {
    if on::listing() {
        on::list(rule, "skip", idx);
        return false;
    }
    match on::spec() {
        Some((r, on::Mode::Skip(i))) if r == rule && *i == idx => {
            on::mark();
            true
        }
        _ => false,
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
