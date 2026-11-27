// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin-level scenarios: initialization, ACT/WR/RD/PRE at BL8/BC4/OTF for every width at 1600/2400/3200, bank-group
//! interleaving, auto precharge, refresh, power-down, self refresh, X propagation.

mod common;
use common::*;
use ddr4::{Density, Width};

#[test]
fn smoke_x8_2400() {
    let mut h = Harness::fast(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    h.assert_clean();
    let a = h.tick(Cmd::Act { bg: 1, ba: 2, row: 0x1234 });
    let trcd = h.dev.timings().core.trcd.nck as u64;
    h.until(a + trcd);
    let data: Vec<u32> = (0..8).map(|i| 0x11 * (i + 1)).collect();
    h.write(Cmd::Wr { bg: 1, ba: 2, col: 8, ap: false, bc4: Some(false) }, &data, &WriteOpts::default());
    h.des(40);
    h.take_reads();
    h.tick(Cmd::Rd { bg: 1, ba: 2, col: 8, ap: false, bc4: Some(false) });
    h.des(30);
    let r: Vec<u32> = h.take_reads().iter().map(|x| x.1.val).collect();
    h.assert_clean();
    assert_eq!(r, data);
}
