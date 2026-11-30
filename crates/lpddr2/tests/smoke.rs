// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! First end-to-end scenarios at the pins: boot, a write burst and its read back, for S4 / S2 / NVM.
mod common;
use common::*;
use lpddr2::{Cmd, Density, Kind, Width};

#[test]
fn boot_s4_x16_800() {
    let mut tb = Tb::new(cfg(Kind::S4, Width::X16, Density::Gb1, 800, 2500));
    let n = tb.boot();
    tb.run_to(n + 10);
    assert!(tb.viols.is_empty(), "{}", tb.fmt_viol());
    assert!(tb.dev.ready());
}

#[test]
fn write_read_back_s4_x16() {
    let mut tb = Tb::new(cfg(Kind::S4, Width::X16, Density::Gb1, 800, 2500));
    let mut n = tb.boot();
    let tm = tb.dev.timings().clone();
    let (rl, wl) = (tm.rl_min as u64, tm.wl_min as u64);
    n += 4;
    tb.cmd(n, Cmd::Act { ba: 1, row: 0x123 });
    let w = n + tm.trcd as u64;
    tb.cmd(w, Cmd::Wr { ba: 1, col: 8, ap: false });
    tb.wdata(w, wl, tb.tck, &[0x1111_aaaa, 0x2222_bbbb, 0x3333_cccc, 0x4444_dddd], &[0, 0, 0, 0]);
    let r = w + wl + 2 + tm.twtr as u64 + 4;
    tb.cmd(r, Cmd::Rd { ba: 1, col: 8, ap: false });
    tb.run_to(r + rl + 8);
    assert!(tb.viols.is_empty(), "{}", tb.fmt_viol());
    let b = tb.rbeats(r, rl, 4);
    let exp = [0xaaaau32, 0xbbbb, 0xcccc, 0xdddd];
    for i in 0..4 {
        assert_eq!(b[i], (exp[i], 0), "beat {i}");
    }
}
