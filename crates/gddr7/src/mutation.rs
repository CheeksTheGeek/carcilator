// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Test-only mutation hook (cargo feature `mutation`, off by default; see `tools/gddr7/mutate.sh`).
//!
//! The environment variable `GDDR7_MUTATE` names ONE limit of the checker and offsets it by `+1` or `-1`:
//!
//! * `param:<field>:<+1|-1>`: a resolved limit of [`Timings`] (nCK4) as the checker sees it;
//! * `rule:<rule name>:<+1|-1>`: the final nCK4 limit a delay-matrix rule hands to the checker (formula constants such as `+ 2` / `+ 3` of Table 150);
//! * `lat:<rl|dqerl|wl|bl8|wrcrc2err|ras|wr|rtpsb>:<+1|-1>`: a programmed latency as the checker reads it;
//! * `lit:<key>:<+1|-1>`: a literal of the checker (initialisation counts, CATX length, picosecond limits, refresh multiples).
//!
//! The device holds the mutated [`Timings`] for its own checks while `Device::timings()` keeps returning the pristine ones, so a test that derives
//! its boundary from `dev.timings()` pins the TRUE limit and a wrong limit in the checker shows up as a failing test. `GDDR7_MUTATE_MARK=<file>`
//! is created when the mutated value is actually read (so "survived because the limit never ran" is told from "survived while exercised").
//! Without the variable (or without the feature) nothing changes.

use crate::gap::Lat;
use crate::profile::Timings;
use crate::rules::Rule;

#[cfg(feature = "mutation")]
mod imp {
    use std::sync::OnceLock;

    #[derive(Clone, Debug)]
    pub struct Spec {
        pub kind: String,
        pub name: String,
        pub delta: i64,
    }

    pub fn spec() -> Option<&'static Spec> {
        static S: OnceLock<Option<Spec>> = OnceLock::new();
        S.get_or_init(|| {
            let v = std::env::var("GDDR7_MUTATE").ok()?;
            let f: Vec<&str> = v.split(':').collect();
            if f.len() != 3 {
                panic!("bad GDDR7_MUTATE: {v}");
            }
            Some(Spec { kind: f[0].into(), name: f[1].into(), delta: f[2].parse().unwrap_or_else(|_| panic!("bad GDDR7_MUTATE delta: {v}")) })
        })
        .as_ref()
    }

    /// Create the mark file once (a literal is read thousands of times: one write per process).
    pub fn mark() {
        static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if DONE.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        if let Ok(p) = std::env::var("GDDR7_MUTATE_MARK") {
            let _ = std::fs::write(p, b"1");
        }
    }
}

#[cfg(feature = "mutation")]
macro_rules! fields {
    ($t:expr, $s:expr, $($f:ident),*) => {
        match $s.name.as_str() {
            $(stringify!($f) => { $t.$f = ($t.$f as i64 + $s.delta) as _; imp::mark(); })*
            _ => {}
        }
    };
}

/// Apply a `param:` mutation to the resolved limits.
#[allow(unused_variables)]
pub fn timings(t: &mut Timings) {
    #[cfg(feature = "mutation")]
    if let Some(s) = imp::spec().filter(|s| s.kind == "param") {
        fields!(
            t, s, trcdrd, trcdwr, trcdtr, tras_min, tras_max, trp, trrd, trrefd, trtpsb, twr, twtr, twtrsb, trfcab, trfcpb, tko, trfmab, trfmpb, tref_i, tmrd, tmod,
            txp, tpd_max, tsr, tsre2ldff, tsre2rdtr, tsre2wrtr, tsleep, tslx, tcsp_pre, tcsp_post, tcatx, tdrfm_per_brc, tltltr, tltrtr, tird2ird, rck_hs_min, rck2lz, rck2hz, tmodrck,
            tdcc, tdqe_post_ps, tcate_ps, tslx_cat_ps, rck_lz_ps, rck_hz_ps, cate2rck_ps, slxcat2rck_ps, aon_catx_ps, aon_slx_ps, catx_stop_ps, tslx_ecs_ps, tcsp2ird_ecs_ps, tsrfslp_ps, thsleep_ps, tslxfc_ps, tvs_ps, txhp_ps, txsh_ps, tpgm_ps, tpgmpst_ps, tref_ecs_pde
        );
    }
}

/// The offset of a delay-matrix rule.
#[allow(unused_variables)]
pub fn rule_delta(r: Rule) -> i64 {
    #[cfg(feature = "mutation")]
    if let Some(s) = imp::spec().filter(|s| s.kind == "rule" && s.name == r.name()) {
        imp::mark();
        return s.delta;
    }
    0
}

/// Apply a `lat:` mutation to the programmed latencies.
#[allow(unused_variables)]
pub fn lat(l: &mut Lat) {
    #[cfg(feature = "mutation")]
    if let Some(s) = imp::spec().filter(|s| s.kind == "lat") {
        let d = s.delta;
        match s.name.as_str() {
            "rl" => l.rl += d,
            "dqerl" => l.dqerl += d,
            "wl" => l.wl += d,
            "bl8" => l.bl8 += d,
            "wrcrc2err" => l.wrcrc2err += d,
            "ras" => l.ras += d,
            "wr" => l.wr += d,
            "rtpsb" => l.rtpsb += d,
            "rcken" => l.rcken += d,
            "rck_ls" => l.rck_ls += d,
            "rckstop_lat" => l.rckstop_lat += d,
            _ => return,
        }
        imp::mark();
    }
}

/// A literal of the checker, offset when `lit:<key>` is mutated.
#[allow(unused_variables)]
pub fn lit(key: &str, v: i64) -> i64 {
    #[cfg(feature = "mutation")]
    if let Some(s) = imp::spec().filter(|s| s.kind == "lit" && s.name == key) {
        imp::mark();
        return v + s.delta;
    }
    v
}
