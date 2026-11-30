// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; see `tools/lpddr4x-nvm/mutate.sh`).
//!
//! The environment variable `LP4NVM_MUTATE` names ONE limit of the checker and offsets it:
//!
//! * `rule:<Rule::id()>:ps:<d>` / `rule:<id>:nck:<d>`: the picosecond arm or the clock-count arm of the final [`Limit`] a rule's check uses.
//! * `lit:<key>:<d>`: a literal limit of the checker (counts and sizes that are not timing parameters).
//!
//! Without the variable (or without the feature) nothing changes: [`limit`] is the identity.

use crate::rules::Rule;
use crate::timing::Limit;
use std::sync::OnceLock;

#[derive(Clone, Debug)]
pub struct Spec {
    pub kind: String,
    pub name: String,
    pub arm: String,
    pub delta: i64,
}

fn parse() -> Option<Spec> {
    let v = std::env::var("LP4NVM_MUTATE").ok()?;
    let f: Vec<&str> = v.split(':').collect();
    let d = |s: &str| s.parse::<i64>().unwrap_or_else(|_| panic!("bad LP4NVM_MUTATE delta: {v}"));
    Some(match f.as_slice() {
        ["rule", name, arm @ ("ps" | "nck"), delta] => Spec { kind: "rule".into(), name: (*name).into(), arm: (*arm).into(), delta: d(delta) },
        ["lit", name, delta] => Spec { kind: "lit".into(), name: (*name).into(), arm: String::new(), delta: d(delta) },
        _ => panic!("bad LP4NVM_MUTATE: {v}"),
    })
}

pub fn spec() -> Option<&'static Spec> {
    static S: OnceLock<Option<Spec>> = OnceLock::new();
    S.get_or_init(parse).as_ref()
}

/// Write the applied marker (file named by LP4NVM_MUTATE_MARK) once per process: the runner tells a no-op mutation from a survivor by it.
pub fn hit(detail: &str) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Ok(p) = std::env::var("LP4NVM_MUTATE_MARK") {
            let _ = std::fs::write(p, format!("applied {detail}\n"));
        }
    });
}

/// The limit a check of `rule` uses.
pub fn limit(rule: Rule, l: Limit) -> Limit {
    match spec() {
        Some(s) if s.kind == "rule" && s.name == rule.id() => {
            hit(&format!("limit ps={} nck={}", l.ps, l.nck));
            if s.arm == "ps" { Limit { ps: l.ps + s.delta, nck: l.nck } } else { Limit { ps: l.ps, nck: l.nck + s.delta } }
        }
        _ => l,
    }
}

/// Offset of the literal limit `key`.
pub fn lit(key: &str) -> i64 {
    match spec() {
        Some(s) if s.kind == "lit" && s.name == key => {
            hit("literal");
            s.delta
        }
        _ => 0,
    }
}
