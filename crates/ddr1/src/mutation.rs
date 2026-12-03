// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; see `tools/ddr1/mutate.sh`). Without the feature every function here is inert.
//!
//! The environment variable `DDR1_MUTATE` names ONE limit of the checker and offsets it by `+1` or `-1`:
//!
//! * `param:<timing.toml name>:min|max:<+1|-1>`: the resolved min or max of a `Timings` row as the checker sees it (a `Time` moves by 1 nCK and 1 ps,
//!   a tCK-relative row by 1 ps worth of millionths). The speed-bin core rows tRCD, tRP, tRAS, tRC, tRAS(max) are rows of the same table.
//! * `paramk:<name>:min|max:<n>`: like `param` but the offset is `n` whole clocks (n nCK, n x tCK ps).
//! * `rule:<rule name>:<+1|-1>`: the final nCK limit handed to `Device::need` (derived limits such as tRTW, tWTR + start offsets).
//! * `lit:<key>:<+1|-1>`: a limit that is a literal in the checker (initialization waits, refresh counts, ...).
//!
//! The device holds the mutated [`crate::Timings`] for its own checks while `Device::timings()` keeps returning the pristine ones, so a test that
//! derives its boundary from `dev.timings()` pins the TRUE limit and a wrong limit in the checker shows up as a failing test.

#[derive(Clone, Debug)]
pub struct Spec {
    pub kind: String,
    pub name: String,
    pub max: bool,
    pub delta: i64,
}

#[cfg(feature = "mutation")]
fn parse() -> Option<Spec> {
    let v = std::env::var("DDR1_MUTATE").ok()?;
    let f: Vec<&str> = v.split(':').collect();
    let d = |s: &str| {
        s.parse::<i64>()
            .unwrap_or_else(|_| panic!("bad DDR1_MUTATE delta: {v}"))
    };
    Some(match f.as_slice() {
        [kind @ ("param" | "paramk"), name, side, delta] => Spec {
            kind: (*kind).into(),
            name: (*name).into(),
            max: *side == "max",
            delta: d(delta),
        },
        [kind @ ("rule" | "lit"), name, delta] => Spec {
            kind: (*kind).into(),
            name: (*name).into(),
            max: false,
            delta: d(delta),
        },
        _ => panic!("bad DDR1_MUTATE: {v}"),
    })
}

/// The active mutation, if any.
#[cfg(feature = "mutation")]
pub fn spec() -> Option<&'static Spec> {
    static S: std::sync::OnceLock<Option<Spec>> = std::sync::OnceLock::new();
    S.get_or_init(parse).as_ref()
}

#[cfg(not(feature = "mutation"))]
pub fn spec() -> Option<&'static Spec> {
    None
}

/// Write the applied marker (file named by DDR1_MUTATE_MARK) once per process (the runner uses it to tell a no-op mutation from a survivor).
pub fn hit() {
    #[cfg(feature = "mutation")]
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            if let Ok(p) = std::env::var("DDR1_MUTATE_MARK") {
                let _ = std::fs::write(p, "applied\n");
            }
        });
    }
}

/// Offset to add to the final nCK limit of `rule` (kind `rule`).
pub fn rule_delta(rule: &str) -> i64 {
    match spec() {
        Some(s) if s.kind == "rule" && s.name == rule => {
            hit();
            s.delta
        }
        _ => 0,
    }
}

/// Offset to add to the literal limit `key` (kind `lit`).
pub fn lit_delta(key: &str) -> i64 {
    match spec() {
        Some(s) if s.kind == "lit" && s.name == key => {
            hit();
            s.delta
        }
        _ => 0,
    }
}
