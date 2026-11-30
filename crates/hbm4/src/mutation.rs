// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; see `tools/hbm4/mutate.sh`).
//!
//! `HBM4_MUTATE` names ONE limit of the checker and offsets it:
//!
//! * `rule:<rule name>:<delta>`: the final limit of the named rule: +-delta half clocks for a spacing rule, +-delta x 1 ps for a time rule
//!   (the value handed to `Device::need_hc` / `Device::need_fs`);
//! * `t:<field>:<delta>`: a resolved limit of `Timings` (half clocks, ps for `*_fs` fields, counts for pulse counts);
//! * `lit:<key>:<delta>`: a literal limit of the checker (counts, flags), +-delta.
//!
//! Without the variable (or without the feature) nothing changes. `HBM4_MUTATE_MARK=<file>` is written once the offset was applied.

use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Spec {
    pub kind: String,
    pub name: String,
    pub delta: i64,
}

fn parse() -> Option<Spec> {
    let full = std::env::var("HBM4_MUTATE").ok()?;
    let f: Vec<&str> = full.rsplitn(2, ':').collect();
    let delta: i64 = f[0].parse().unwrap_or_else(|_| panic!("bad HBM4_MUTATE delta: {full}"));
    let (kind, name) = f[1].split_once(':').unwrap_or_else(|| panic!("bad HBM4_MUTATE: {full}"));
    assert!(kind == "rule" || kind == "lit" || kind == "t", "bad HBM4_MUTATE kind: {full}");
    Some(Spec { kind: kind.into(), name: name.into(), delta })
}

pub fn spec() -> Option<&'static Spec> {
    static S: OnceLock<Option<Spec>> = OnceLock::new();
    S.get_or_init(parse).as_ref()
}

pub fn hit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Ok(p) = std::env::var("HBM4_MUTATE_MARK") {
            let _ = std::fs::write(p, "applied\n");
        }
    });
}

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

/// `t:<field>:<delta>`: the checker's resolved limit `field` of [`crate::Timings`] is offset (see `Timings::mutate`); the pristine copy stays
/// available through `Device::timings()`.
pub fn mutated(mut t: crate::Timings) -> crate::Timings {
    if let Some(s) = spec() {
        if s.kind == "t" && t.mutate(&s.name, s.delta) {
            hit();
        }
    }
    t
}
