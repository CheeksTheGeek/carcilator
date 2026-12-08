// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The AXI4-Lite side and the register shadow of the port monitor against hand-made pin sequences: they close the survivors of the mutation of `src/chk.rs`
//! (docs/ref/memshell/versal-ddr4-mutation-report.md). Each test names the mutant class it kills.
mod common;
use common::*;
use ddr4_mig::axi::{AxiIn, AxiOut};
use versal_ddr4::core::{LiteIn, LiteOut};

fn lite(t: &mut T, i: LiteIn, o: LiteOut) {
    t.snap(AxiIn::default(), AxiOut::default(), i, o, false);
}
fn bv(t: &mut T, resp: u8) {
    lite(t, LiteIn { bready: true, ..LiteIn::default() }, LiteOut { bvalid: true, bresp: resp, ..LiteOut::default() });
}
/// A write whose B response is not taken yet.
fn lw_nob(t: &mut T, off: u32, v: u32) {
    lite(t, LiteIn { awvalid: true, awaddr: off, wvalid: true, wdata: v, ..LiteIn::default() }, LiteOut { awready: true, wready: true, ..LiteOut::default() });
}

#[test]
fn lite_response_protocol() {
    // bvalid with no write behind it
    let mut t = T::new();
    bv(&mut t, 0);
    assert_eq!(t.ids(), vec!["V4-LITE-2"]);
    // one write, one response, then a second response nobody asked for (the due count goes 1 -> 0, never above)
    let mut t = T::new();
    t.lw(0x0c, 1);
    t.lw(0x0c, 2);
    assert_eq!(t.ids(), Vec::<&str>::new());
    bv(&mut t, 0);
    assert_eq!(t.ids(), vec!["V4-LITE-2"]);
    // two writes pending, two responses: both are answered (a response takes exactly one off the count)
    let mut t = T::new();
    lw_nob(&mut t, 0x0c, 1);
    lw_nob(&mut t, 0x0c, 2);
    bv(&mut t, 0);
    bv(&mut t, 0);
    assert_eq!(t.ids(), Vec::<&str>::new());
    // an error response
    let mut t = T::new();
    lw_nob(&mut t, 0x0c, 1);
    bv(&mut t, 2);
    assert_eq!(t.ids(), vec!["V4-LITE-1"]);
    // rvalid with no read behind it
    let mut t = T::new();
    lite(&mut t, LiteIn { rready: true, ..LiteIn::default() }, LiteOut { rvalid: true, ..LiteOut::default() });
    assert_eq!(t.ids(), vec!["V4-LITE-2"]);
    // rvalid dropped before rready
    let mut t = T::new();
    lite(&mut t, LiteIn { arvalid: true, araddr: 0, ..LiteIn::default() }, LiteOut { arready: true, ..LiteOut::default() });
    lite(&mut t, LiteIn::default(), LiteOut { rvalid: true, ..LiteOut::default() });
    lite(&mut t, LiteIn::default(), LiteOut::default());
    assert_eq!(t.ids(), vec!["V4-LITE-2"]);
    // bvalid dropped before bready
    let mut t = T::new();
    lw_nob(&mut t, 0x0c, 1);
    lite(&mut t, LiteIn::default(), LiteOut { bvalid: true, ..LiteOut::default() });
    lite(&mut t, LiteIn::default(), LiteOut::default());
    assert_eq!(t.ids(), vec!["V4-LITE-2"]);
}

#[test]
fn a_pending_b_response_keeps_the_shell_unsettled() {
    // bvalid held without bready is not a handshake: the write stays outstanding however long it is held
    let mut t = T::new();
    let d = data(20);
    t.wr_no_b(0x40, &d, u64::MAX);
    for _ in 0..SETTLE * 3 {
        t.snap(AxiIn::default(), AxiOut { bvalid: true, ..AxiOut::default() }, LiteIn::default(), LiteOut::default(), false);
    }
    t.lr(0x00, 0, false);
    assert_eq!((t.m.compares, t.m.skipped), (0, 1));
}

#[test]
fn register_addresses_ignore_the_low_two_bits() {
    // a write to 0x0b is a write to ECC_ON_OFF, a read of 0x09 is a read of it
    let mut t = T::new();
    t.lw(0x0b, 0);
    t.settle();
    t.lr(0x08, 0, false);
    t.lr(0x0a, 0, false);
    assert_eq!((t.ids(), t.m.compares), (vec![], 2));
    let mut t = T::new();
    t.settle();
    t.lr(0x09, 1, false);
    assert_eq!((t.ids(), t.m.compares), (vec![], 1));
    // reserved registers answer 0xDEADDEAD at any byte address, and each read is one compare
    let mut t = T::new();
    t.lr(0x13, 0xDEAD_DEAD, false);
    t.lr(0x14, 0x1, false);
    assert_eq!((t.ids(), t.m.compares), (vec!["V4-ECC-1"], 2));
}

/// The scenario of the never-cleared hypothesis with the three FI registers written at byte offset `o` of their word.
fn fi_scenario(o: u32) -> (Vec<&'static str>, u64) {
    let (a, b) = (data(21), data(22));
    let mut t = T::new();
    t.lw(0x300 + o, 0x100);
    t.lw(0x304 + o, 0);
    t.lw(0x380 + o, 0);
    t.wr(0x2000, &a, u64::MAX);
    t.wr(0x2040, &b, u64::MAX);
    // the second write was corrupted too: the injection was never cleared
    t.rd(0x2000, 6, 1, &a, 0);
    t.rd(0x2040, 6, 1, &b, 0);
    t.settle();
    t.lr(0x00, 2, false);
    t.lr(0x0c, 2, false);
    (t.ids(), t.m.compares)
}

#[test]
fn fi_registers_are_decoded_by_word() {
    let base = fi_scenario(0);
    for o in 1..4 {
        assert_eq!(fi_scenario(o), base, "byte offset {o}");
    }
}

#[test]
fn a_register_write_that_is_not_an_fi_register_does_not_rearm_a_consumed_injection() {
    let (a, b) = (data(23), data(24));
    for reg in [0x0c, 0x384, 0x2fc, 0x07c] {
        let mut t = T::new();
        t.inject(0x2000, 0x100, 0, &a);
        t.lw(reg, 0);
        t.wr(0x2040, &b, u64::MAX);
        t.rd(0x2040, 6, 1, &b, 0);
        t.settle();
        t.lr(0x00, 0, false);
        assert_eq!(t.ids(), Vec::<&str>::new(), "write to {reg:#x}");
    }
}

#[test]
fn fi_d_is_not_writable_while_ecc_is_off_and_its_high_word_is_a_register_too() {
    // ECC off: FI_D[1] ignored (FI_ECC is not), so the later write is clean
    let a = data(25);
    let mut t = T::new();
    t.lw(0x08, 0);
    t.lw(0x304, 0x8000_0000);
    t.lw(0x08, 1);
    t.wr(0x2000, &a, u64::MAX);
    t.rd(0x2000, 6, 1, &a, 0);
    t.settle();
    t.lr(0x00, 0, false);
    assert_eq!(t.ids(), Vec::<&str>::new());
    // the high word counts: a double error made of bit 31 of the low word and bit 0 of the high word, and one of bit 0 and bit 63 (UE, SLVERR, data as read)
    for fd in [1u64 << 31 | 1 << 32, 1 | 1 << 63, 1 << 32 | 1 << 33] {
        let mut t = T::new();
        t.inject(0x2000, fd, 0, &a);
        t.rd(0x2000, 6, 1, &flipped(&a, fd), 2);
        t.settle();
        t.lr(0x00, 1, false);
        assert_eq!(t.ids(), Vec::<&str>::new(), "fd {fd:#x}");
    }
}

#[test]
fn a_zero_write_of_the_status_register_is_recorded_only_against_a_set_bit() {
    let d = data(26);
    // no status bit set: a write of 0 is nothing; the later missing status is a lost error, not a status that was written away
    for (fd, bit) in [(0x100u64, 2u32), (0x6, 1)] {
        let mut t = T::new();
        t.lw(0x00, 0);
        t.inject(0x2000, fd, 0, &d);
        t.rd(0x2000, 6, 1, &(if bit == 1 { flipped(&d, fd) } else { d }), if bit == 1 { 2 } else { 0 });
        t.settle();
        t.lr(0x00, 0, false);
        assert!(t.ids().contains(&"V4-INJ-2") && !t.ids().contains(&"V4-ECC-2"), "{:?}", t.ids());
        // a set bit written with a value that has its bit 0 / 1 clear (the other bit written): zero written for this bit
        let mut t = T::new();
        t.inject(0x2000, fd, 0, &d);
        t.rd(0x2000, 6, 1, &(if bit == 1 { flipped(&d, fd) } else { d }), if bit == 1 { 2 } else { 0 });
        t.settle();
        t.lw(0x00, if bit == 1 { 2 } else { 1 });
        t.settle();
        t.lr(0x00, 0, false);
        assert!(t.ids().contains(&"V4-ECC-2"), "{:?}", t.ids());
    }
}

#[test]
fn clearing_the_ue_status_forgets_that_its_error_came_from_reads() {
    // UE by a read, cleared, then an error found only by a read-modify-write whose status is missing: V4-CAP-3 (no read contributed after the clear)
    let (a, b) = (data(27), data(28));
    let mut t = T::new();
    t.inject(0x2000, 0x6, 0, &a);
    t.rd(0x2000, 6, 1, &flipped(&a, 6), 2);
    t.settle();
    t.lw(0x00, 1);
    t.settle();
    t.inject(0x2040, 0x6, 0, &a);
    t.wr(0x2040, &b, 0xffff_ffff_ffff_fff0);
    t.settle();
    t.lr(0x00, 0, false);
    assert_eq!(t.ids(), vec!["V4-CAP-3"]);
}

#[test]
fn en_irq_bit_0_is_the_ue_enable_only() {
    let d = data(29);
    // EN_IRQ = 1 (UE only): a CE shows no interrupt
    let mut t = T::new();
    t.lw(0x04, 1);
    t.inject(0x2000, 0x100, 0, &d);
    t.rd(0x2000, 6, 1, &d, 0);
    t.settle();
    t.lr(0x00, 2, false);
    assert_eq!(t.ids(), Vec::<&str>::new());
    t.lr(0x04, 1, false);
    assert_eq!(t.ids(), Vec::<&str>::new());
}

#[test]
fn the_irq_enable_and_on_off_shadows_follow_what_the_shell_holds_after_a_mismatch() {
    let d = data(30);
    // EN_IRQ written as 3, read back as 1: one report, and the shadow now holds 1 (the CE interrupt is not expected)
    let mut t = T::new();
    t.settle();
    t.lw(0x04, 3);
    t.settle();
    t.lr(0x04, 1, false);
    assert_eq!(t.ids(), vec!["V4-LITE-3"]);
    t.inject(0x2000, 0x100, 0, &d);
    t.rd(0x2000, 6, 1, &d, 0);
    t.settle();
    t.lr(0x00, 2, false);
    assert_eq!(t.ids(), vec!["V4-LITE-3"]);
    // read back as 2: the UE enable is off, the CE enable on
    let mut t = T::new();
    t.settle();
    t.lw(0x04, 3);
    t.settle();
    t.lr(0x04, 2, false);
    t.inject(0x2000, 0x6, 0, &d);
    t.rd(0x2000, 6, 1, &flipped(&d, 6), 2);
    t.settle();
    t.lr(0x00, 1, false);
    assert_eq!(t.ids(), vec!["V4-LITE-3"]);
    // ON_OFF written 0, read 1: the shell is on, no injection is pending, FI registers are zero
    let mut t = T::new();
    t.lw(0x300, 0x100);
    t.lw(0x08, 0);
    t.settle();
    t.lr(0x08, 1, false);
    assert_eq!(t.ids(), vec!["V4-LITE-3"]);
    // ON_OFF written 1, read 0 (and bit 1 set is ignored): off
    let mut t = T::new();
    t.settle();
    t.lw(0x08, 1);
    t.settle();
    t.lr(0x08, 0, false);
    assert_eq!(t.ids(), vec!["V4-LITE-3"]);
    t.inject(0x2000, 0x100, 0, &d);
    t.rd(0x2000, 6, 1, &d, 0);
    assert_eq!(t.ids(), vec!["V4-LITE-3"]);
    t.lr(0x08, 2, false);
    assert_eq!(t.ids().len(), 1);
}

#[test]
fn fixed_burst_literal_is_not_tried_on_an_error_response() {
    // FIXED burst [d0, d1]: a literal slave holds d1 at word 0. Reading d1 with rresp 1 is a response error (V4-AXI-2), not the burst-type rule
    let (d0, d1) = (data(31), data(32));
    let mut t = T::new();
    t.wr_beats(0x2000, 6, 0, &[d0, d1], u64::MAX);
    t.rd(0x2000, 6, 1, &d1, 1);
    assert_eq!(t.ids(), vec!["V4-AXI-2"]);
}
