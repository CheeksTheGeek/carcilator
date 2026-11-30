// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; tools/gddr4/mutate.sh). Without the feature every function here
//! is a constant `0` / identity and nothing changes.
//!
//! `GDDR4_MUTATE` names ONE limit of the checker and offsets it:
//!
//! * `rule:<timing.toml id>:<+1|-1>`: the resolved limit the checker uses for a timing parameter (+-1 nCK for a limit stored in clocks, +-1 ps
//!   for a limit stored in ps).
//! * `lit:<key>:<+1|-1>`: a limit that is a literal / derived in the checker (the formula rules tRTW, tWTR spacing, tDAL, the burst length, ...).
//!
//! `GDDR4_MUTATE_MARK=<file>` makes the hook touch the file when the named limit is actually looked up (so a mutant that no test
//! configuration reaches is reported "not applicable" instead of "survived"). The device keeps the mutated limits for its own checks while
//! `Device::timings()` returns the pristine ones, so a test that derives its boundary from `dev.timings()` pins the TRUE limit.

#[cfg(feature = "mutation")]
mod imp {
    use std::sync::OnceLock;

    #[derive(Clone, Debug)]
    struct Spec {
        kind: String,
        name: String,
        delta: i64,
    }

    fn parse() -> Option<Spec> {
        let full = std::env::var("GDDR4_MUTATE").ok()?;
        let f: Vec<&str> = full.split(':').collect();
        match f.as_slice() {
            [kind @ ("rule" | "lit"), name, delta] => Some(Spec {
                kind: (*kind).into(),
                name: (*name).into(),
                delta: delta
                    .parse()
                    .unwrap_or_else(|_| panic!("bad GDDR4_MUTATE delta: {full}")),
            }),
            _ => panic!("bad GDDR4_MUTATE: {full}"),
        }
    }

    fn spec() -> Option<&'static Spec> {
        static S: OnceLock<Option<Spec>> = OnceLock::new();
        S.get_or_init(parse).as_ref()
    }

    fn mark() {
        if let Ok(p) = std::env::var("GDDR4_MUTATE_MARK") {
            let _ = std::fs::write(p, b"1");
        }
    }

    pub fn delta(kind: &str, name: &str) -> i64 {
        match spec() {
            Some(s) if s.kind == kind && s.name == name => {
                mark();
                s.delta
            }
            _ => 0,
        }
    }
}

#[cfg(not(feature = "mutation"))]
mod imp {
    #[inline(always)]
    pub fn delta(_kind: &str, _name: &str) -> i64 {
        0
    }
}

/// Offset of the resolved limit of timing parameter `id`.
#[inline(always)]
pub fn rule(id: &str) -> i64 {
    imp::delta("rule", id)
}

/// Offset of a literal limit named `key`.
#[inline(always)]
pub fn lit(key: &str) -> i64 {
    imp::delta("lit", key)
}

/// `v + delta`, saturating at 0.
#[inline(always)]
pub fn adj_u32(id: &str, v: u32) -> u32 {
    (v as i64 + rule(id)).max(0) as u32
}

#[inline(always)]
pub fn adj_u64(id: &str, v: u64) -> u64 {
    (v as i64 + rule(id)).max(0) as u64
}

#[inline(always)]
pub fn adj_lit(key: &str, v: i64) -> i64 {
    v + lit(key)
}
