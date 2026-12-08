// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Agilex 7 F/I-Series Avalon-MM front end: clean traffic gives no violation on the flat memory (20 seeds, with and without data masking, with and without write gaps)
//! and on the DDR4 controller on the DFI-level memory.
use agilex_emif::avl_bench::*;
use agilex_emif::avl_front::AvlCfg;

const BASE: u32 = 0x400;

fn cfg(dm: bool) -> AvlCfg {
    AvlCfg { dm, ..AvlCfg::new() }
}

fn clean_mem(dm: bool) {
    for seed in 1..=20u64 {
        let r = run_mem(cfg(dm), script(dm, seed, 60, BASE, 256), seed, seed % 2 == 0, 20, 400_000);
        assert!(r.done, "dm {dm} seed {seed}: not done");
        assert!(r.h.mon.violations.is_empty(), "dm {dm} seed {seed}: {:?}", &r.h.mon.violations[..r.h.mon.violations.len().min(3)]);
        assert!(r.h.mon.beats_checked > 300, "{}", r.h.mon.beats_checked);
        assert_eq!(r.h.m.spurious, 0);
        assert_eq!(r.h.m.exp, 0);
    }
}

#[test]
fn clean_mem_dm() {
    clean_mem(true);
}

#[test]
fn clean_mem_no_dm() {
    clean_mem(false);
}

#[test]
fn ready_toggles_under_load() {
    // the early-ready fault is only observable when ready changes: a long read burst fills the queue and drops ready
    let r = run_mem(cfg(true), script(true, 3, 60, BASE, 256), 3, false, 20, 400_000);
    assert!(r.h.mon.violations.is_empty());
    let mut seen_low = false;
    let mut h = Harness::new(cfg(true), script(true, 3, 60, BASE, 256), 3, false);
    let mut be = agilex_emif::back::MemBack::new(20, 5);
    for _ in 0..4000 {
        h.cycle(&mut be);
        be.tick();
        seen_low |= h.n > 40 && !h.last.ready;
    }
    assert!(seen_low, "ready never dropped after calibration");
}

#[test]
fn ddr4_clean() {
    for dm in [true, false] {
        for seed in 1..=3u64 {
            let r = run_ddr4(cfg(dm), script(dm, seed, 40, BASE, 128), seed, seed % 2 == 0, 600_000);
            assert!(r.done, "dm {dm} DDR4 seed {seed} not done at cycle {}", r.h.n);
            assert!(r.h.mon.violations.is_empty(), "dm {dm} DDR4 seed {seed}: {:?}", r.h.mon.violations.iter().take(3).collect::<Vec<_>>());
            assert!(r.h.mon.beats_checked > 150, "{}", r.h.mon.beats_checked);
        }
    }
}
