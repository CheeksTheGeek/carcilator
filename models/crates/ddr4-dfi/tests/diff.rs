// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Differential test: the same DFI traffic through the composed path (DfiPhy + DDR4 devices at the pins) and the fast path
//! (DfiMem): identical read data at identical DFI phase slots, no DFI violations, no device violations.

use ddr4::{Density, Uninit, Width};
use ddr4_dfi::tb::{FastBench, PinBench, Player, Script};
use ddr4_dfi::traffic::random_traffic;
use ddr4_dfi::{DfiCfg, DramParams};

fn run_both(nph: usize, seed: u64, rounds: usize) -> (usize, usize) {
    let p = DramParams::new(Width::X8, Density::Gb4, "DDR4-2666U", 750, true).unwrap();
    let cfg = DfiCfg::new(nph, 8, p.wl(), p.rl());
    let mut s = Script::default();
    let ready = s.init(&p, 2700, 2700);
    let end = random_traffic(&mut s, &p, 8, ready, seed, rounds);
    let cycles = end / nph as u64 + 4;
    let mut pb = PinBench::new(cfg, &p, 2_000_000, 2_000_000);
    pb.run(cycles, &mut Player::new(s.clone(), cfg));
    let mut fb = FastBench::new(cfg, Uninit::Zero);
    fb.run(cycles, &cfg, &mut Player::new(s, cfg));
    for v in pb.log.dfi_violations.iter().take(5) {
        eprintln!("composed DFI: {v}");
    }
    for v in pb.log.device_violations.iter().take(8) {
        eprintln!("device: {v}");
    }
    for v in fb.log.dfi_violations.iter().take(5) {
        eprintln!("fast DFI: {v}");
    }
    assert!(pb.log.dfi_violations.is_empty(), "composed DFI violations");
    assert!(fb.log.dfi_violations.is_empty(), "fast DFI violations");
    assert!(pb.log.device_violations.is_empty(), "device violations");
    assert_eq!(pb.log.init_complete_cycle, fb.log.init_complete_cycle);
    assert!(!pb.log.reads.is_empty());
    assert_eq!(pb.log.reads.len(), fb.log.reads.len(), "read clock count");
    for (a, b) in pb.log.reads.iter().zip(fb.log.reads.iter()) {
        assert_eq!(a.0, b.0, "read slot");
        assert_eq!(a.1.v, b.1.v, "read data at slot {}", a.0);
        assert_eq!(a.1.x, b.1.x, "read unknowns at slot {}", a.0);
    }
    (pb.log.reads.len(), fb.mem.stats.writes as usize)
}

#[test]
fn diff_ratio_4() {
    let (r, w) = run_both(4, 7, 40);
    assert!(r > 20 && w > 10, "traffic too thin: {r} read clocks, {w} writes");
}

#[test]
fn diff_ratio_2() {
    run_both(2, 11, 25);
}

#[test]
fn diff_ratio_1() {
    run_both(1, 13, 20);
}
