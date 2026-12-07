// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; see `tools/lpddr5/mutate.sh`).
//!
//! The environment variable `LPDDR5_MUTATE` names ONE limit of the checker and offsets it by `+1` or `-1`:
//!
//! * `param:<name>:<+1|-1>`: the resolved nCK value of a `Timings` entry as the checker sees it.
//! * `rule:<rule name>:<+1|-1>`: the final nCK limit handed to the checker for that rule (derived limits such as tWTR + WL + BL/n).
//! * `lit:<key>:<+1|-1>`: a limit that is a literal in the checker (initialization counts, refresh counts, ...).
//!
//! The device holds the mutated limits for its own checks while `Device::timings()` keeps returning the pristine ones, so a test that
//! derives its boundary from `dev.timings()` pins the TRUE limit and a wrong limit in the checker shows up as a failing test.

use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Spec {
    pub kind: String,
    pub name: String,
    pub delta: i64,
}

fn parse() -> Option<Spec> {
    let v = std::env::var("LPDDR5_MUTATE").ok()?;
    let f: Vec<&str> = v.split(':').collect();
    match f.as_slice() {
        [kind @ ("param" | "rule" | "lit"), name, delta] => Some(Spec {
            kind: (*kind).into(),
            name: (*name).into(),
            delta: delta.parse::<i64>().unwrap_or_else(|_| panic!("bad LPDDR5_MUTATE delta: {v}")),
        }),
        _ => panic!("bad LPDDR5_MUTATE: {v}"),
    }
}

pub fn spec() -> Option<&'static Spec> {
    static S: OnceLock<Option<Spec>> = OnceLock::new();
    S.get_or_init(parse).as_ref()
}

/// Write the applied marker (file named by LPDDR5_MUTATE_MARK) once per process.
pub fn hit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Ok(p) = std::env::var("LPDDR5_MUTATE_MARK") {
            let _ = std::fs::write(p, "applied\n");
        }
    });
}

fn delta_for(kind: &str, name: &str) -> i64 {
    spec().map_or(0, |s| {
        if s.kind == kind && s.name == name {
            hit();
            s.delta
        } else {
            0
        }
    })
}

pub fn param_delta(name: &str) -> i64 {
    delta_for("param", name)
}
pub fn rule_delta(name: &str) -> i64 {
    delta_for("rule", name)
}
pub fn lit_delta(key: &str) -> i64 {
    delta_for("lit", key)
}
