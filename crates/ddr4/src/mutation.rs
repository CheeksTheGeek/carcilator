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
    /// `param`/`paramk` only: apply the offset just to lookups made from a source location whose `file:line` contains
    /// this text (`@odt.rs`, `@odt.rs:376`), so a row shared by several rules can be mutated for one use at a time.
    pub caller: Option<String>,
}

impl Spec {
    /// Does a lookup at `loc` see the mutated row?
    pub fn caller_ok(&self, loc: &std::panic::Location<'_>) -> bool {
        self.caller.as_ref().is_none_or(|c| {
            let at = format!("{}:{}", loc.file(), loc.line());
            // With a line the text must end the location (`device.rs:242` is not `device.rs:2427`).
            if c.contains(':') {
                at.ends_with(c.as_str())
            } else {
                at.contains(c.as_str())
            }
        })
    }
}

fn parse() -> Option<Spec> {
    let full = std::env::var("DDR4_MUTATE").ok()?;
    let (v, caller) = match full.split_once('@') {
        Some((a, b)) => (a.to_string(), Some(b.to_string())),
        None => (full, None),
    };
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
            caller,
        },
        ["paramk", name, side, delta] => Spec {
            kind: "paramk".into(),
            name: (*name).into(),
            max: *side == "max",
            delta: d(delta),
            caller,
        },
        [kind @ ("core" | "rule" | "lit"), name, delta] => Spec {
            kind: (*kind).into(),
            name: (*name).into(),
            max: false,
            delta: d(delta),
            caller: None,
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
