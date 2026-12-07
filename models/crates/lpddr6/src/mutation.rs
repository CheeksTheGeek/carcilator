// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`; tools/lpddr6/mutate.sh). `LPDDR6_MUTATE` names ONE limit of the checker and offsets it:
//!
//! * `rule:<rule name>:<delta>`: the final nCK limit handed to `Device::need` for that rule (+ or - n clocks). Commands sit only on even
//!   clocks, so for a limit on the command lattice a delta changes behaviour only when it moves the limit past an even slot: `hit()` is
//!   written (the "applied" marker) only then, so an equivalent mutant is reported `na`, never `survived`.
//! * `lit:<key>:<delta>`: a literal limit of the checker (initialisation waits, refresh counts).
//!
//! The device uses the mutated limit for its own checks; tests derive their boundary from the pristine `Timings`, so a wrong limit shows up as a failing test.

use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Spec {
    pub kind: String,
    pub name: String,
    pub delta: i64,
}

fn parse() -> Option<Spec> {
    let full = std::env::var("LPDDR6_MUTATE").ok()?;
    let f: Vec<&str> = full.split(':').collect();
    match f.as_slice() {
        [kind @ ("rule" | "lit"), name, delta] => Some(Spec {
            kind: (*kind).into(),
            name: (*name).into(),
            delta: delta.parse().unwrap_or_else(|_| panic!("bad LPDDR6_MUTATE delta: {full}")),
        }),
        _ => panic!("bad LPDDR6_MUTATE: {full}"),
    }
}

pub fn spec() -> Option<&'static Spec> {
    static S: OnceLock<Option<Spec>> = OnceLock::new();
    S.get_or_init(parse).as_ref()
}

/// Write the applied marker (file named by LPDDR6_MUTATE_MARK) once per process.
pub fn hit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Ok(p) = std::env::var("LPDDR6_MUTATE_MARK") {
            let _ = std::fs::write(p, "applied\n");
        }
    });
}

/// Mutated nCK limit of `rule` given the pristine `limit`. `parity` = Some(p) when the measured value `now - since` can only take values of parity `p`
/// (commands sit on a lattice: relative limits between two command R2 cycles are even, absolute limits compared against an odd R2 cycle are odd); the
/// mutant is applied (marker written) only when the offset moves the limit past a reachable value.
pub fn rule_limit(rule: &str, limit: i64, parity: Option<i64>) -> i64 {
    // a comparison against "never happened" (a sentinel reference) or an unset limit cannot be mutated observably
    // (a limit of 0 or less is a bank that was never operated on: no constraint)
    if limit <= 0 || limit >= (1 << 60) {
        return limit;
    }
    match spec() {
        Some(s) if s.kind == "rule" && s.name == rule => {
            let m = limit + s.delta;
            // the smallest spacing two commands can have: an ACT is two commands (ACT-1, ACT-2) so a limit measured between an ACT-2 and a
            // refresh command (or another ACT) below 4 nCK can never be violated
            let floor = if matches!(rule, "tdbR2act" | "tRRD") { 4 } else { 0 };
            let eff = |x: i64| {
                let x = match parity {
                    Some(p) => x + ((x - p) & 1),
                    None => x,
                };
                x.max(floor)
            };
            if eff(m) != eff(limit) {
                hit();
            }
            m
        }
        _ => limit,
    }
}

/// Offset to add to the literal limit `key` (the marker is written whenever the mutated literal is evaluated).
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
