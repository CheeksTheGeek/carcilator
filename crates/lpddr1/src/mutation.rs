// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; see `tools/lpddr1/mutate.sh`).
//!
//! The environment variable `LPDDR1_MUTATE=<limit name>:<delta>` offsets ONE limit of the checker: a time limit by `delta` ps, a clock-count
//! limit by `delta` clocks (the checker funnels every limit through [`ps`] / [`clk`] under its name). The device holds the mutated limits for its
//! own checks while `Device::timings()` keeps returning the pristine ones, so a test that derives its boundary from the timings pins the TRUE
//! limit and a wrong limit in the checker shows up as a failing test. `LPDDR1_MUTATE_MARK=<file>` is written once when the named limit is read.

use std::sync::OnceLock;

fn spec() -> Option<&'static (String, i64)> {
    static S: OnceLock<Option<(String, i64)>> = OnceLock::new();
    S.get_or_init(|| {
        let v = std::env::var("LPDDR1_MUTATE").ok()?;
        let (n, d) = v.rsplit_once(':').unwrap_or_else(|| panic!("bad LPDDR1_MUTATE: {v}"));
        Some((n.to_string(), d.parse::<i64>().unwrap_or_else(|_| panic!("bad LPDDR1_MUTATE delta: {v}"))))
    })
    .as_ref()
}

fn hit() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Ok(p) = std::env::var("LPDDR1_MUTATE_MARK") {
            let _ = std::fs::write(p, "applied\n");
        }
    });
}

/// A time limit in ps.
pub fn ps(name: &str, v: i64) -> i64 {
    match spec() {
        Some((n, d)) if n == name => {
            hit();
            v + d
        }
        _ => v,
    }
}

/// A clock-count limit in clocks of `tck_ps`; returns the limit in clocks.
pub fn clk(name: &str, v: i64) -> i64 {
    match spec() {
        Some((n, d)) if n == name => {
            hit();
            v + d
        }
        _ => v,
    }
}
