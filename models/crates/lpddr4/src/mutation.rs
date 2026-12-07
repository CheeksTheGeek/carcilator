// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`; see `tools/lpddr4/mutate.sh`).
//!
//! `LPDDR4_MUTATE=<limit name>:<ps|ck>:<+1|-1>` offsets ONE named limit of the checker by one picosecond or one clock period (the
//! clock period of the evaluation) after it was resolved. The only call site of [`apply`] is `Device::lim` (the
//! checker passes every limit it enforces through it, directly or through `Device::need`); `Timings::ps` stays unmutated, so the tests'
//! expected boundaries are never shifted and no limit is offset twice. `LPDDR4_MUTATE_MARK=<file>` is written when the named limit
//! was used at least once (the runner tells a no-op mutation from a survivor with it).

use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Spec {
    pub name: String,
    pub clocks: bool,
    pub delta: i64,
}

fn parse() -> Option<Spec> {
    let full = std::env::var("LPDDR4_MUTATE").ok()?;
    let f: Vec<&str> = full.rsplitn(3, ':').collect(); // delta, unit, name
    if f.len() != 3 {
        panic!("bad LPDDR4_MUTATE `{full}` (want name:ps|ck:+1|-1)");
    }
    Some(Spec {
        name: f[2].to_string(),
        clocks: f[1] == "ck",
        delta: f[0].parse().expect("LPDDR4_MUTATE delta"),
    })
}

pub fn spec() -> Option<&'static Spec> {
    static S: OnceLock<Option<Spec>> = OnceLock::new();
    S.get_or_init(parse).as_ref()
}

fn hit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Ok(p) = std::env::var("LPDDR4_MUTATE_MARK") {
            let _ = std::fs::write(p, "applied\n");
        }
    });
}

/// The mutated limit (ps) of limit `name` at clock period `tck_ps`.
pub fn apply(name: &str, limit_ps: i64, tck_ps: i64) -> i64 {
    match spec() {
        Some(s) if s.name == name => {
            hit();
            limit_ps + s.delta * if s.clocks { tck_ps } else { 1 }
        }
        _ => limit_ps,
    }
}
