// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; see `tools/ddr4/mutate.sh`).
//!
//! The environment variable `DDR4_MUTATE` names ONE limit of the checker and offsets it by `+1` or `-1`:
//!
//! * `param:<timing.toml name>:min|max:<+1|-1>`: the resolved min or max of a `Timings` row as the checker sees it
//!   (a `Time` moves by 1 nCK and 1 ps, a tCK-relative row by 1 ps worth of millionths, an exclusive bound by 1 ps).
//! * `paramk:<name>:min|max:<n>`: like `param` but the offset is `n` whole clocks (n nCK, n x tCK ps), for limits whose
//!   effect is quantized to the CK lattice (device-produced waveforms); `n` is any integer.
//! * `core:<trcd|trp|tras|tras_max|trc|taa>:<+1|-1>`: a speed-bin core timing (1 nCK and 1 ps).
//! * `rule:<rule name>:<+1|-1>`: the final nCK limit handed to `Device::need` (derived limits such as tRTW, tWTR+1).
//! * `lit:<key>:<+1|-1>`: a limit that is a literal in the checker (initialization waits, refresh counts, ...).
//!
//! The device holds the mutated [`crate::Timings`] for its own checks while `Device::timings()` keeps returning the
//! pristine ones, so a test that derives its boundary from `dev.timings()` pins the TRUE limit and a wrong limit in the
//! checker shows up as a failing test. Without the variable (or without the feature) nothing changes.

use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Spec {
    pub kind: String,
    pub name: String,
    pub max: bool,
    pub delta: i64,
}

fn parse() -> Option<Spec> {
    let v = std::env::var("DDR4_MUTATE").ok()?;
    let f: Vec<&str> = v.split(':').collect();
    let d = |s: &str| {
        s.parse::<i64>()
            .unwrap_or_else(|_| panic!("bad DDR4_MUTATE delta: {v}"))
    };
    Some(match f.as_slice() {
        ["param", name, side, delta] => Spec {
            kind: "param".into(),
            name: (*name).into(),
            max: *side == "max",
            delta: d(delta),
        },
        ["paramk", name, side, delta] => Spec {
            kind: "paramk".into(),
            name: (*name).into(),
            max: *side == "max",
            delta: d(delta),
        },
        [kind @ ("core" | "rule" | "lit"), name, delta] => Spec {
            kind: (*kind).into(),
            name: (*name).into(),
            max: false,
            delta: d(delta),
        },
        _ => panic!("bad DDR4_MUTATE: {v}"),
    })
}

/// The active mutation, if any.
pub fn spec() -> Option<&'static Spec> {
    static S: OnceLock<Option<Spec>> = OnceLock::new();
    S.get_or_init(parse).as_ref()
}

/// Write the applied marker (file named by DDR4_MUTATE_MARK) once per process (the runner uses it to tell a no-op mutation from a survivor).
pub fn hit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Ok(p) = std::env::var("DDR4_MUTATE_MARK") {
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
