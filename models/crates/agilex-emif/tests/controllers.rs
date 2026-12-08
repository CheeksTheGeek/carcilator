// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The front end on the real controllers: DDR4 (`ddr4-mig` on the DFI-level memory) and DDR5 (`ddr5-mc` on the DDR5 PHY / device model, device checker on):
//! clean traffic of both families gives no port violation, every read is data-checked against the monitor's shadow.
use agilex_emif::bench::*;
use agilex_emif::{Cfg, Family, traffic};

#[test]
fn ddr4_clean() {
    for f in [Family::Agx5, Family::Agx7M] {
        for seed in 1..=3 {
            let r = run_ddr4(Cfg::new(f), traffic::script(f, seed, 40, 0x1000, 64, true), seed, seed % 2 == 0, 400_000);
            assert!(r.done, "{f:?} DDR4 seed {seed} not done at cycle {}", r.h.n);
            assert!(r.h.mon.violations.is_empty(), "{f:?} DDR4 seed {seed}: {:?}", r.h.mon.violations.iter().take(3).collect::<Vec<_>>());
            assert!(r.h.mon.beats_checked > 150, "{}", r.h.mon.beats_checked);
        }
    }
}

#[test]
fn ddr5_clean() {
    for f in [Family::Agx5, Family::Agx7M] {
        for seed in 1..=3 {
            let (r, dev) = run_ddr5(Cfg::new(f), traffic::script(f, seed, 40, 0x1000, 64, true), seed, seed % 2 == 0, 400_000);
            assert!(dev.is_empty(), "{f:?} DDR5 seed {seed}: device violations {dev:?}");
            assert!(r.done, "{f:?} DDR5 seed {seed} not done at cycle {}", r.h.n);
            assert!(r.h.mon.violations.is_empty(), "{f:?} DDR5 seed {seed}: {:?}", r.h.mon.violations.iter().take(3).collect::<Vec<_>>());
            assert!(r.h.mon.beats_checked > 150);
        }
    }
}
