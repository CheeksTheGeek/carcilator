// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; see `tools/hbm3/mutate.sh`).
//!
//! `HBM3_MUTATE=rule:<rule name>:<+1|-1>` offsets the half-cycle limit the checker uses for that rule (`Limits::hc` as handed to the
//! device); `HBM3_MUTATE=lit:<key>:<+1|-1>` offsets a limit that is a literal in the checker (counts and picosecond windows).
//! `Channel::limit_hc` keeps returning the pristine value, so a test that derives its boundary from it pins the TRUE limit.

use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Spec {
    pub kind: String,
    pub name: String,
    pub delta: i64,
}

fn parse() -> Option<Spec> {
    let v = std::env::var("HBM3_MUTATE").ok()?;
    let f: Vec<&str> = v.splitn(3, ':').collect();
    match f.as_slice() {
        [kind @ ("rule" | "lit"), rest @ ..] if rest.len() == 2 => {
            let delta = rest[1].parse::<i64>().unwrap_or_else(|_| panic!("bad HBM3_MUTATE delta: {v}"));
            Some(Spec { kind: (*kind).into(), name: rest[0].into(), delta })
        }
        _ => panic!("bad HBM3_MUTATE: {v}"),
    }
}

pub fn spec() -> Option<&'static Spec> {
    static S: OnceLock<Option<Spec>> = OnceLock::new();
    S.get_or_init(parse).as_ref()
}

/// Write the applied marker (file named by HBM3_MUTATE_MARK) once per process.
pub fn hit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Ok(p) = std::env::var("HBM3_MUTATE_MARK") {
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
