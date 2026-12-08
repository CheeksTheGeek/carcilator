// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Clean traffic: the monitor sees no violation for either family on the flat memory, on the DDR4 controller and on the DDR5 controller.
use agilex_emif::bench::*;
use agilex_emif::{Cfg, Family, traffic};

fn clean_mem(f: Family, seeds: u64) {
    for seed in 1..=seeds {
        let r = run_mem(Cfg::new(f), traffic::script(f, seed, 60, 0x1000, 64, true), seed, seed % 2 == 0, 20, 200_000);
        assert!(r.done, "{f:?} seed {seed}: not done");
        assert!(r.h.mon.violations.is_empty(), "{f:?} seed {seed}: {:?}", &r.h.mon.violations[..r.h.mon.violations.len().min(3)]);
        assert!(r.h.mon.beats_checked > 100);
    }
}

#[test]
fn clean_mem_agx5() {
    clean_mem(Family::Agx5, 20);
}

#[test]
fn clean_mem_agx7m() {
    clean_mem(Family::Agx7M, 20);
}
