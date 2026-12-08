// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A clean run reports nothing; every fault is reported as exactly its own rule (and no other), and its run still makes progress (a timeout is no catch).
use versal_uref::bench::run;
use versal_uref::{Cfg, Fault};

const CYCLES: u64 = 50_000;

#[test]
fn clean_runs_report_nothing_and_make_progress() {
    for seed in 1..=5 {
        let r = run(Cfg::new(Fault::None), seed, CYCLES);
        assert!(r.viol.is_empty(), "seed {seed}: {:?}", r.viol);
        // 6 (channel, rank) masters, a request per tREFI (3900 cycles): at least 8 rounds each
        assert!(r.acks >= 6 * 8, "seed {seed}: only {} acks", r.acks);
        assert!(r.acks >= r.refs && r.acks - r.refs <= 6, "seed {seed}: {} acks, {} refs", r.acks, r.refs);
    }
}

#[test]
fn every_fault_is_caught_by_exactly_its_own_rule() {
    for &f in Fault::ALL {
        for seed in [1u64, 7] {
            let r = run(Cfg::new(f), seed, CYCLES);
            assert_eq!(r.rules(), vec![f.rule().unwrap()], "{f:?} seed {seed}: {:?}", r.viol);
            assert!(r.acks > 10, "{f:?}: the run must make progress, {} acks", r.acks);
        }
    }
}
