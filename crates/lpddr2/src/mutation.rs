// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; see `tools/lpddr2/mutate.sh`).
//!
//! The environment variable `LPDDR2_MUTATE` names ONE limit of the checker and offsets it by `+1` or `-1`:
//!
//! * `param:<timing.toml name>:min|max:<+1|-1>`: the min or max cell of a parameter row as the checker resolves it (a time moves
//!   by 1 nCK and 1 ps, a tCK fraction by 1 ps).
//! * `rule:<rule name>:<+1|-1>`: the final nCK limit handed to `Device::need` (derived limits such as tRTW, tWTR + 1).
//! * `lit:<key>:<+1|-1>`: a limit that is a literal in the checker (refresh counts, init waits, ...).
//!
//! The device holds the mutated [`crate::Timings`] for its own checks while `Device::timings()` keeps returning the pristine
//! ones, so a test that derives its boundary from `dev.timings()` pins the TRUE limit and a wrong limit in the checker shows up
//! as a failing test. Without the variable (or without the feature) nothing changes.

#[cfg(feature = "mutation")]
mod imp {
    use std::sync::OnceLock;

    #[derive(Clone, Debug)]
    pub struct Spec {
        pub kind: String,
        pub name: String,
        pub max: bool,
        pub delta: i64,
    }

    fn parse() -> Option<Spec> {
        let v = std::env::var("LPDDR2_MUTATE").ok()?;
        let f: Vec<&str> = v.split(':').collect();
        let d = |s: &str| s.parse::<i64>().unwrap_or_else(|_| panic!("bad LPDDR2_MUTATE delta: {v}"));
        Some(match f.as_slice() {
            ["param", name, side, delta] => Spec { kind: "param".into(), name: (*name).into(), max: *side == "max", delta: d(delta) },
            [kind @ ("rule" | "lit"), name, delta] => Spec { kind: (*kind).into(), name: (*name).into(), max: false, delta: d(delta) },
            _ => panic!("bad LPDDR2_MUTATE: {v}"),
        })
    }

    pub fn spec() -> Option<&'static Spec> {
        static S: OnceLock<Option<Spec>> = OnceLock::new();
        S.get_or_init(parse).as_ref()
    }

    /// Write the applied marker (file named by LPDDR2_MUTATE_MARK) once per process: the runner tells a no-op mutation from a survivor.
    pub fn hit() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            if let Ok(p) = std::env::var("LPDDR2_MUTATE_MARK") {
                let _ = std::fs::write(p, "applied\n");
            }
        });
    }

    pub fn param_delta(name: &str, max: bool) -> i64 {
        spec().map_or(0, |s| {
            if s.kind == "param" && s.name == name && s.max == max {
                hit();
                s.delta
            } else {
                0
            }
        })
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
}

#[cfg(feature = "mutation")]
pub use imp::*;

#[cfg(not(feature = "mutation"))]
mod stub {
    pub fn param_delta(_: &str, _: bool) -> i64 {
        0
    }
    pub fn rule_delta(_: &str) -> i64 {
        0
    }
    pub fn lit_delta(_: &str) -> i64 {
        0
    }
}

#[cfg(not(feature = "mutation"))]
pub use stub::*;
