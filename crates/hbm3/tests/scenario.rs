// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin-level scenarios: initialization, write then read back, refresh.
#![allow(clippy::field_reassign_with_default)]
mod common;
use common::*;

fn ready() -> Bench {
    Bench::new(cfg_default()).ready()
}

#[test]
fn init_is_clean() {
    let b = ready();
    b.assert_clean();
}

#[test]
fn write_read_roundtrip() {
    let mut b = ready();
    let bk = bank(0, 0, 3);
    let h = b.cur;
    b.act(h, bk, 5);
    let hw = h + 2 * 24;
    b.wr(hw, bk, 7, false);
    let w = WData::pattern(7);
    b.run_to(hw + 1);
    b.write_data(0, hw, &w);
    // read after tWTRL
    let hr = hw + 2 * 60;
    b.rd(hr, bk, 7, false);
    b.run_to(hr + 1);
    let anchor = b.read_strobe(0, hr, 0, false);
    b.run_to(hr + 2 * 40);
    b.flush();
    b.assert_clean();
    for k in 0..8 {
        let r = b.read_ui(0, anchor, k);
        assert!(r.oe, "UI {k} not driven");
        assert_eq!(r.dq, w.dq[k], "UI {k}");
    }
}
