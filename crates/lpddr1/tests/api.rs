// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin-level scenario tests of the public API: initialization, write/read data, refresh, bursts.

mod common;
use common::*;
use lpddr1::Width;

#[test]
fn init_is_clean_and_completes() {
    let h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default());
    assert!(h.dev.initialized());
    assert_eq!(h.dev.mode_registers().bl(), Some(4));
    assert_eq!(h.dev.mode_registers().cl(), Some(3));
}

#[test]
fn write_then_read_back_bl4() {
    let mut h = Harness::ready("LPDDR400", 5000, Width::X32, &MrSetup::default());
    let a = h.open(0, 5);
    h.until(a + 4);
    let w = h.write(0, 8, false, &[0x11, 0x22, 0x33, 0x44]);
    // read after tWTR from the end of the data: n + 1 + 2 + tWTR
    let r = w + 1 + 2 + 2 + 1;
    h.at_cycle(r, Cmd::Rd { ba: 0, col: 8, ap: false });
    h.nops(10);
    h.settle();
    h.assert_clean();
    let beats = h.take_reads();
    let v: Vec<u32> = beats.iter().map(|b| b.val).collect();
    assert_eq!(v, vec![0x11, 0x22, 0x33, 0x44], "{beats:?}");
}
