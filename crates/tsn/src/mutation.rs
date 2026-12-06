// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; see `tools/tsn/mutate.sh`).
//!
//! Every numeric limit a checker enforces is read through [`lim`]`(key, value)` and every rule report goes through [`enabled`]`(rule id)`.
//! With the environment variable `TSN_MUTATE` set (and the feature on), ONE of them changes:
//!
//! * `lim:<key>:<delta>`: `lim(key, v)` returns `v + delta`.
//! * `off:<rule id>`: the rule never reports.
//!
//! `TSN_MUTATE_MARK` names a file written the first time the mutation is consulted (the runner uses it to tell a no-op target from a
//! survivor). Without the feature (the default) both functions are the identity / `true` and cost nothing.

#[cfg(feature = "mutation")]
mod imp {
    use std::sync::{Once, OnceLock};

    enum Spec {
        Lim(String, i64),
        Off(String),
    }

    fn spec() -> Option<&'static Spec> {
        static S: OnceLock<Option<Spec>> = OnceLock::new();
        S.get_or_init(|| {
            let v = std::env::var("TSN_MUTATE").ok()?;
            let f: Vec<&str> = v.split(':').collect();
            Some(match f.as_slice() {
                ["lim", key, d] => Spec::Lim((*key).into(), d.parse().unwrap_or_else(|_| panic!("bad TSN_MUTATE delta: {v}"))),
                ["off", id] => Spec::Off((*id).into()),
                _ => panic!("bad TSN_MUTATE: {v}"),
            })
        })
        .as_ref()
    }

    fn hit() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            if let Ok(p) = std::env::var("TSN_MUTATE_MARK") {
                let _ = std::fs::write(p, "applied\n");
            }
        });
    }

    pub fn lim(key: &str, v: i64) -> i64 {
        match spec() {
            Some(Spec::Lim(k, d)) if k == key => {
                hit();
                v + d
            }
            _ => v,
        }
    }

    pub fn enabled(id: &str) -> bool {
        match spec() {
            Some(Spec::Off(i)) if i == id => {
                hit();
                false
            }
            _ => true,
        }
    }
}

/// A numeric limit of a checker (with the feature off: `v`).
#[cfg(feature = "mutation")]
pub fn lim(key: &str, v: i64) -> i64 {
    imp::lim(key, v)
}
/// May the rule `id` report (with the feature off: always)?
#[cfg(feature = "mutation")]
pub fn enabled(id: &str) -> bool {
    imp::enabled(id)
}
/// A numeric limit of a checker (with the feature off: `v`).
#[cfg(not(feature = "mutation"))]
#[inline(always)]
pub fn lim(_key: &str, v: i64) -> i64 {
    v
}
/// May the rule `id` report (with the feature off: always)?
#[cfg(not(feature = "mutation"))]
#[inline(always)]
pub fn enabled(_id: &str) -> bool {
    true
}

/// Is the mutation feature compiled in? (the catalogue test asserts it is not a default feature)
pub const FEATURE_ON: bool = cfg!(feature = "mutation");

/// `within!(value, "KEY", (min, max))`: is `min <= value <= max` with the limits read through [`lim`] as `KEY.min` and `KEY.max` (the mutation targets are generated from the key).
#[macro_export]
macro_rules! within {
    ($d:expr, $k:literal, $r:expr) => {{
        let (lo, hi) = $r;
        ($d as i64) >= $crate::mutation::lim(concat!($k, ".min"), lo as i64) && ($d as i64) <= $crate::mutation::lim(concat!($k, ".max"), hi as i64)
    }};
}
