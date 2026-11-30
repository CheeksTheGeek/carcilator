// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; see `tools/gddr5x/mutate.sh`).
//!
//! The environment variable `GDDR5X_MUTATE` names ONE limit of the checker and offsets it:
//!
//! * `rule:<Rule ident>:<+n|-n>`: the final limit handed to the check of that rule moves by n clocks (n x tCK ps),
//! * `ps:<Rule ident>:<+n|-n>`: the final limit moves by n picoseconds (rules with exact-ps limits: tCMDS, tAS, tDIVW, ...),
//! * `lit:<key>:<+n|-n>`: a literal of the checker (initialization floors, counts), named at its use site.
//!
//! The device checks with the mutated limit while `Device::timings()` keeps returning the pristine ones, so a test that derives
//! its boundary from `dev.timings()` pins the TRUE limit and a wrong limit in the checker shows up as a failing test.

use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Spec {
    pub kind: String,
    pub name: String,
    pub delta: i64,
}

fn parse() -> Option<Spec> {
    let v = std::env::var("GDDR5X_MUTATE").ok()?;
    let f: Vec<&str> = v.split(':').collect();
    match f.as_slice() {
        [kind @ ("rule" | "ps" | "lit"), name, d] => {
            Some(Spec { kind: (*kind).into(), name: (*name).into(), delta: d.parse().unwrap_or_else(|_| panic!("bad GDDR5X_MUTATE delta: {v}")) })
        }
        _ => panic!("bad GDDR5X_MUTATE: {v}"),
    }
}

pub fn spec() -> Option<&'static Spec> {
    static S: OnceLock<Option<Spec>> = OnceLock::new();
    S.get_or_init(parse).as_ref()
}

/// Write the applied marker (file named by GDDR5X_MUTATE_MARK) once per process: the runner tells a no-op mutation from a survivor by it.
pub fn hit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Ok(p) = std::env::var("GDDR5X_MUTATE_MARK") {
            let _ = std::fs::write(p, "applied\n");
        }
    });
}

/// Offset in ps to add to the limit of `rule` (0 when the variable names another rule).
pub fn rule_delta(rule: &str, tck_ps: i64) -> i64 {
    match spec() {
        Some(s) if s.name == rule && s.kind == "rule" => {
            hit();
            s.delta * tck_ps
        }
        Some(s) if s.name == rule && s.kind == "ps" => {
            hit();
            s.delta
        }
        _ => 0,
    }
}

/// Offset of a literal named `key`.
pub fn lit_delta(key: &str) -> i64 {
    match spec() {
        Some(s) if s.kind == "lit" && s.name == key => s.delta,
        _ => 0,
    }
}
