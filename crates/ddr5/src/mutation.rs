// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; see `tools/ddr5/mutate.sh`).
//!
//! `DDR5_MUTATE` names ONE limit of the checker and offsets it by an integer:
//! * `rule:<rule name>:<delta>`: the final nCK limit handed to `Device::need` (also `rule:tCK(avg):<delta>` in ps on the minimum).
//! * `lit:<key>:<delta>`: a limit that is a literal in the checker (ps for the `*_ps` keys, cycles for the `tMC_*`/`tMPC_CS_*` keys).
//! `DDR5_MUTATE_MARK` names a file written once when the mutated limit is first consulted (distinguishes a no-op from a survivor).

use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Spec {
    pub kind: String,
    pub name: String,
    pub delta: i64,
}

fn parse() -> Option<Spec> {
    let full = std::env::var("DDR5_MUTATE").ok()?;
    let mut it = full.rsplitn(2, ':');
    let delta: i64 = it.next()?.parse().ok()?;
    let rest = it.next()?;
    let (kind, name) = rest.split_once(':')?;
    Some(Spec { kind: kind.into(), name: name.into(), delta })
}

pub fn spec() -> Option<&'static Spec> {
    static S: OnceLock<Option<Spec>> = OnceLock::new();
    S.get_or_init(parse).as_ref()
}

pub fn hit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Ok(p) = std::env::var("DDR5_MUTATE_MARK") {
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
