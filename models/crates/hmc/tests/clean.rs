// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Legal traffic produces no violation, with and without link errors, for both packet revisions.
mod common;
use common::*;
use hmc::chk::{C2H, H2C};
use hmc::pkt::Rev;

fn dump(s: &Sim) -> String {
    s.chk.violations.iter().take(8).map(|v| v.to_string()).collect::<Vec<_>>().join("\n")
}

#[test]
fn clean_traffic_rev_2_1_has_no_violation() {
    for seed in 1..=5 {
        let mut s = Sim::new(Rev::V2_1, seed, 300);
        s.train();
        s.run_until_done(200_000);
        assert!(s.chk.violations.is_empty(), "seed {seed}:\n{}", dump(&s));
        assert!(s.host.done(), "seed {seed}: completed {} of {}", s.host.completed, s.host.issued);
        assert!(s.chk.stats.requests >= 300 && s.chk.stats.atomics > 5 && s.chk.stats.reads_checked > 30, "{:?}", s.chk.stats);
    }
}

#[test]
fn clean_traffic_rev_1_1_has_no_violation() {
    let mut s = Sim::new(Rev::V1_1, 3, 200);
    s.train();
    s.run_until_done(200_000);
    assert!(s.chk.violations.is_empty(), "{}", dump(&s));
    assert!(s.host.done());
}

#[test]
fn link_errors_are_legal_and_recovered() {
    for (dir, at) in [(H2C, 300u64), (C2H, 400), (H2C, 700), (C2H, 900)] {
        let mut s = Sim::new(Rev::V2_1, 7, 300);
        s.train();
        let base = s.c;
        s.flip[dir] = Some((base + at, 1u128 << 90));
        s.run_until_done(300_000);
        assert_eq!(s.hits, 1);
        assert!(s.chk.violations.is_empty(), "dir {dir} at {at}:\n{}", dump(&s));
        assert!(s.host.done(), "host completed {} of {}", s.host.completed, s.host.issued);
        assert!(s.chk.stats.retries >= 1 && s.chk.stats.replayed >= 1, "{:?}", s.chk.stats);
        let _ = C2H;
    }
}
