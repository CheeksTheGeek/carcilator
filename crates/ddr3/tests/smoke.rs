// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
mod common;
use common::*;
use ddr3::{Density, Width};

#[test]
fn init_write_read_roundtrip_under_eval_stress() {
    set_stress(true);
    init_write_read_roundtrip();
    set_stress(false);
}

#[test]
fn init_write_read_roundtrip() {
    let mut h = Harness::fast(Width::X8, Density::Gb2, "DDR3-1600K");
    h.init(&MrSetup::default());
    h.assert_clean();
    let a = h.tick(Cmd::Act { ba: 0, row: 3 });
    let trcd = h.dev.timings().t("tRCD").nck as u64;
    h.until(a + trcd);
    let d = [1u32, 2, 3, 4, 5, 6, 7, 8];
    let w = h.write(
        Cmd::Wr {
            ba: 0,
            col: 8,
            ap: false,
            bc4: Some(false),
        },
        &d,
        &WriteOpts::default(),
    );
    let lat = *h.dev.latency();
    let r = w + (lat.wl() + 4 + h.dev.timings().t("tWTR").nck) as u64;
    h.until(r);
    h.tick(Cmd::Rd {
        ba: 0,
        col: 8,
        ap: false,
        bc4: Some(false),
    });
    h.des(40);
    let got: Vec<u32> = h.take_reads().iter().map(|r| r.1.val).collect();
    h.assert_clean();
    assert_eq!(got, d.to_vec());
}
