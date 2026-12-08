// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The port monitor against hand-made pin sequences (no shell behind it): each test says what the pins do and which rule, if any, the monitor must report. They
//! close the survivors of the mutation of `src/chk.rs` (docs/ref/memshell/versal-ddr4-mutation-report.md) and pin the monitor's own limits.
mod common;
use common::*;

#[test]
fn a_clean_write_and_read_back_is_silent() {
    let mut t = T::new();
    let d = data(1);
    t.wr(0x1000, &d, u64::MAX);
    t.rd(0x1000, 6, 1, &d, 0);
    t.settle();
    t.lr(0x00, 0, false);
    t.lr(0x0c, 0, false);
    assert_eq!(t.ids(), Vec::<&str>::new());
    assert_eq!((t.m.compares, t.m.skipped), (2, 0));
}

#[test]
fn registers_are_compared_only_when_settled() {
    // an AXI transfer is outstanding, or ended less than `settle` cycles ago: the compare is skipped, not made
    let mut t = T::new();
    let d = data(2);
    t.wr(0x40, &d, u64::MAX);
    t.lr(0x00, 0, false);
    assert_eq!((t.m.compares, t.m.skipped), (0, 1), "the write ended a cycle ago");
    t.idle(SETTLE - 8);
    t.lr(0x00, 0, false);
    assert_eq!(t.m.skipped, 2, "still inside the settle time");
    t.idle(SETTLE + 1);
    t.lr(0x00, 0, false);
    assert_eq!((t.m.compares, t.m.skipped), (1, 2));
    // an address handshake without its data leaves the shell unsettled however long it takes
    use ddr4_mig::axi::{AxiIn, AxiOut};
    use versal_ddr4::core::{LiteIn, LiteOut};
    let aw = AxiIn { awvalid: true, awaddr: 0, awsize: 6, awburst: 1, ..AxiIn::default() };
    t.snap(aw, AxiOut { awready: true, ..AxiOut::default() }, LiteIn::default(), LiteOut::default(), false);
    t.idle(SETTLE * 3);
    t.lr(0x00, 0, false);
    assert_eq!(t.m.skipped, 3);
    // a read without its data likewise
    let mut t = T::new();
    let ar = AxiIn { arvalid: true, araddr: 0, arsize: 6, arburst: 1, ..AxiIn::default() };
    t.snap(ar, AxiOut { arready: true, ..AxiOut::default() }, LiteIn::default(), LiteOut::default(), false);
    t.idle(SETTLE * 3);
    t.lr(0x00, 0, false);
    assert_eq!(t.m.skipped, 1);
}

#[test]
fn fixed_burst_executed_literally_is_axi1_and_a_plain_mismatch_is_data1() {
    let (d0, d1) = (data(3), data(4));
    for lit in [0u8, 3] {
        let mut t = T::new();
        t.wr_beats(0x2000, 6, lit, &[d0, d1], u64::MAX);
        // INCR reads: word 0 holds the last beat and word 1 was never written when the type is executed literally
        t.rd(0x2000, 6, 1, &d1, 0);
        t.rd(0x2040, 6, 1, &[0; 64], 0);
        assert_eq!(t.ids(), vec!["V4-AXI-1"], "type {lit} executed as FIXED");
    }
    // a correct read-back is silent
    let mut t = T::new();
    t.wr_beats(0x2000, 6, 0, &[d0, d1], u64::MAX);
    t.rd(0x2000, 6, 1, &d0, 0);
    t.rd(0x2040, 6, 1, &d1, 0);
    assert_eq!(t.ids(), Vec::<&str>::new());
    // a wrong byte that no literal slave would produce
    let mut bad = d0;
    bad[5] ^= 0x40;
    let mut t = T::new();
    t.wr(0x2000, &d0, u64::MAX);
    t.rd(0x2000, 6, 1, &bad, 0);
    assert_eq!(t.ids(), vec!["V4-DATA-1"]);
    // an error response nobody injected: OKAY is the only answer (2 is the injection that never cleared, anything else the response rule)
    let mut t = T::new();
    t.wr(0x2000, &d0, u64::MAX);
    t.rd(0x2000, 6, 1, &d0, 1);
    assert_eq!(t.ids(), vec!["V4-AXI-2"]);
    let mut t = T::new();
    t.wr(0x2000, &d0, u64::MAX);
    t.rd(0x2000, 6, 1, &d0, 2);
    assert_eq!(t.ids(), vec!["V4-AXI-2"], "SLVERR with no injection ever written: the response rule");
    // ... but after an injection that was meant for another write, the same SLVERR on a clean word is the injection that did not clear
    let mut t = T::new();
    t.inject(0x1000, 0x6, 0, &data(9));
    t.wr(0x2000, &d0, u64::MAX);
    t.rd(0x2000, 6, 1, &flipped(&d0, 0x6), 2);
    assert_eq!(t.ids(), vec!["V4-INJ-3"]);
}

#[test]
fn bytes_outside_the_beat_window_are_not_compared_and_unknown_bytes_are_skipped() {
    let d = data(5);
    // a narrow write: 8 bytes at 0x2008, a read of the same lane returns them, the rest of the word is don't care
    let mut t = T::new();
    t.wr_burst(0x2008, 3, &d, 0xff00);
    let mut got = [0xeeu8; 64];
    got[8..16].copy_from_slice(&d[8..16]);
    t.rd(0x2008, 3, 1, &got, 0);
    // bytes never written (partial strobes on a fresh word) are not compared either
    let mut t2 = T::new();
    t2.wr(0x4000, &d, 0x0f00);
    let mut g2 = [0x55u8; 64];
    g2[8..12].copy_from_slice(&d[8..12]);
    t2.rd(0x4000, 6, 1, &g2, 0);
    assert_eq!((t.ids(), t2.ids()), (vec![], vec![]));
    // but a written byte that reads back differently is an error
    let mut g3 = g2;
    g3[9] ^= 1;
    t2.rd(0x4000, 6, 1, &g3, 0);
    assert_eq!(t2.ids(), vec!["V4-DATA-1"]);
}

#[test]
fn correctable_error_flow_and_the_registers_that_report_it() {
    let d = data(6);
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &d);
    t.rd(0x2000, 6, 1, &d, 0); // corrected, OKAY
    t.settle();
    t.lr(0x00, 2, false);
    t.lr(0x0c, 1, false);
    t.lr(0x1c0, 0x2000, false);
    t.lr(0x1c4, 0x0100_0000, false);
    t.lr(0x100, lo(&d), false);
    t.lr(0x104, hi(&d), false);
    t.lr(0x180, chk_of(&d, 0), false);
    assert_eq!(t.ids(), Vec::<&str>::new());
    assert_eq!(t.m.compares, 7);
    // wrong capture values: address, mask (zero: V4-CAP-2, another beat: V4-INJ-1), data, check bits
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &d);
    t.rd(0x2000, 6, 1, &d, 0);
    t.settle();
    t.lr(0x1c0, 0x2000 >> 3, false);
    assert_eq!(t.ids(), vec!["V4-CAP-1"]);
    t.lr(0x1c4, 0, false);
    t.lr(0x1c4, 0x0200_0000, false);
    t.lr(0x1c4, 0x0100_0001, false);
    assert_eq!(t.ids(), vec!["V4-CAP-1", "V4-CAP-2", "V4-INJ-1"]);
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &d);
    t.rd(0x2000, 6, 1, &d, 0);
    t.settle();
    t.lr(0x100, 0, false);
    t.lr(0x104, 0, false);
    t.lr(0x180, 0, false);
    assert_eq!(t.ids(), vec!["V4-CAP-4"]);
    assert_eq!(t.m.violations.len(), 3);
}
