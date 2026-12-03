// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook of the sdx checkers (cargo feature `sdx-mutation`, off by default; see `tools/sdx/mutate.sh`).
//!
//! The environment variable `SDX_MUTATE` names ONE mutation of the checker:
//!
//! * `lim:<key>:<+1|-1>`: the numeric limit `<key>` (every limit of the checker is read through [`lim`] under a key) is moved by the delta
//!   in its own unit (clocks, bytes, ps);
//! * `off:<RULE-ID>`: the rule never reports (every rule must be killed by its negative test);
//!
//! Without the feature (or without the variable) nothing changes. `SDX_MUTATE_MARK=<file>` is created when the mutation was applied at
//! least once, so a mutation that no test ever reaches is reported as "not applied" rather than as a survivor.

#[cfg(feature = "sdx-mutation")]
mod imp {
    use std::sync::OnceLock;

    pub struct Spec {
        pub kind: String,
        pub key: String,
        pub delta: i64,
    }

    pub fn spec() -> Option<&'static Spec> {
        static S: OnceLock<Option<Spec>> = OnceLock::new();
        S.get_or_init(|| {
            let v = std::env::var("SDX_MUTATE").ok()?;
            let f: Vec<&str> = v.split(':').collect();
            match f.as_slice() {
                ["lim", key, d] => Some(Spec { kind: "lim".into(), key: (*key).into(), delta: d.parse().expect("SDX_MUTATE delta") }),
                ["off", id] => Some(Spec { kind: "off".into(), key: (*id).into(), delta: 0 }),
                _ => panic!("bad SDX_MUTATE: {v}"),
            }
        })
        .as_ref()
    }

    pub fn mark() {
        // once: the hooks sit on per-clock paths
        static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if DONE.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        if let Ok(p) = std::env::var("SDX_MUTATE_MARK") {
            let _ = std::fs::write(p, b"1");
        }
    }
}

/// A numeric limit of the checker under its mutation key.
#[inline]
pub fn lim(_key: &str, v: u64) -> u64 {
    #[cfg(feature = "sdx-mutation")]
    if let Some(s) = imp::spec()
        && s.kind == "lim"
        && s.key == _key
    {
        imp::mark();
        return v.saturating_add_signed(s.delta);
    }
    v
}

/// Is rule `id` switched off by the mutation?
#[inline]
pub fn rule_off(_id: &str) -> bool {
    #[cfg(feature = "sdx-mutation")]
    if let Some(s) = imp::spec()
        && s.kind == "off"
        && s.key == _id
    {
        imp::mark();
        return true;
    }
    false
}
