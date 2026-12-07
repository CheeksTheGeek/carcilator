// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; see `tools/gddr6/mutate.sh`).
//!
//! The environment variable `GDDR6_MUTATE` names ONE limit of the checker and offsets it by `+1` or `-1` (nCK for a clock limit):
//!
//! * `param:<timing.toml name>:min|max:<delta>`: the resolved min or max of a `Timings` row as the checker sees it (`delta` whole clocks).
//! * `rule:<rule name>:<delta>`: the final nCK limit handed to the checker for a derived rule (Table 53 formulas such as tWTR + WL + 2).
//! * `lit:<key>:<delta>`: a limit that is a literal in the checker (refresh counts, initialization waits, ...).
//!
//! The device holds the mutated `Timings` for its own checks while `Device::timings()` keeps returning the pristine ones, so a test that derives its boundary
//! from `dev.timings()` pins the TRUE limit and a wrong limit in the checker shows up as a failing test.

use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Spec {
    pub kind: String,
    pub name: String,
    pub max: bool,
    pub delta: i64,
}

fn parse() -> Option<Spec> {
    let v = std::env::var("GDDR6_MUTATE").ok()?;
    let f: Vec<&str> = v.split(':').collect();
    let d = |s: &str| s.parse::<i64>().unwrap_or_else(|_| panic!("bad GDDR6_MUTATE delta: {v}"));
    Some(match f.as_slice() {
        ["param", name, side, delta] => Spec { kind: "param".into(), name: (*name).into(), max: *side == "max", delta: d(delta) },
        [kind @ ("rule" | "lit"), name, delta] => Spec { kind: (*kind).into(), name: (*name).into(), max: false, delta: d(delta) },
        _ => panic!("bad GDDR6_MUTATE: {v}"),
    })
}

/// The active mutation, if any.
pub fn spec() -> Option<&'static Spec> {
    static S: OnceLock<Option<Spec>> = OnceLock::new();
    S.get_or_init(parse).as_ref()
}

/// Write the applied marker (file named by GDDR6_MUTATE_MARK) once per process: the runner tells a no-op mutation from a survivor by it.
pub fn hit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Ok(p) = std::env::var("GDDR6_MUTATE_MARK") {
            let _ = std::fs::write(p, "applied\n");
        }
    });
}

/// Offset to add to the final nCK limit of `rule` (kind `rule`).
pub fn rule_delta(rule: &str) -> i64 {
    spec().map_or(0, |s| {
        if s.kind == "rule" && s.name == rule {
            hit();
            s.delta
        } else {
            0
        }
    })
}

/// Offset to add to the literal limit `key` (kind `lit`).
pub fn lit_delta(key: &str) -> i64 {
    spec().map_or(0, |s| {
        if s.kind == "lit" && s.name == key {
            hit();
            s.delta
        } else {
            0
        }
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn mutation_feature_is_never_a_default_feature() {
        let m = include_str!("../Cargo.toml");
        assert!(!m.contains("default = [\"mutation\"]") && !m.lines().any(|l| l.trim_start().starts_with("default") && l.contains("mutation")));
    }
}
