// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! More survivors of the mutation of `src/chk.rs` closed with hand-made pin sequences: the register shadows after a mismatch, the attribution of counter / status /
//! capture mismatches and the never-cleared hypothesis (docs/ref/memshell/versal-ddr4-mutation-report.md).
mod common;
use common::*;
use ddr4_mig::axi::{AxiIn, AxiOut};
use versal_ddr4::core::{LiteIn, LiteOut};

#[test]
fn b_valid_or_ready_alone_is_not_a_response_handshake() {
    for (valid, ready) in [(true, false), (false, true)] {
        let mut t = T::new();
        let d = data(33);
        t.wr_no_b(0x40, &d, u64::MAX);
        for _ in 0..SETTLE * 3 {
            t.snap(AxiIn { bready: ready, ..AxiIn::default() }, AxiOut { bvalid: valid, ..AxiOut::default() }, LiteIn::default(), LiteOut::default(), false);
        }
        t.idle(SETTLE + 2);
        t.lr(0x00, 0, false);
        assert_eq!((t.m.compares, t.m.skipped), (0, 1), "valid {valid} ready {ready}");
    }
}

/// Runs a scenario with the FI registers holding `fd` / `fe` that never clear.
fn hold_scenario(fd: u64, fe: u32) -> Vec<&'static str> {
    let (a, b) = (data(34), data(35));
    let mut t = T::new();
    t.inject(0x2000, fd, fe, &a);
    t.wr(0x2040, &b, u64::MAX);
    t.rd(0x2000, 6, 1, &a, 0);
    t.rd(0x2040, 6, 1, &b, 0);
    t.settle();
    t.lr(0x00, 2, false);
    t.lr(0x0c, 2, false);
    t.ids()
}

#[test]
fn the_never_cleared_hypothesis_does_not_depend_on_which_register_holds_the_flip() {
    let base = hold_scenario(0x100, 0);
    assert_eq!(hold_scenario(1, 0), base, "FI_D = 1");
    assert_eq!(hold_scenario(0, 1), base, "FI_ECC = 1");
}

#[test]
fn a_lost_error_leaves_no_count() {
    let (a, b) = (data(36), data(37));
    // a CE returned corrupted with OKAY, status 0: the error was lost: the counter reads 0 too
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &a);
    t.rd(0x2000, 6, 1, &flipped(&a, 0x100), 0);
    t.settle();
    t.lr(0x00, 0, false);
    t.lr(0x0c, 0, false);
    assert_eq!(t.ids(), vec!["V4-INJ-2"]);
    assert_eq!(t.m.violations.len(), 1, "the lost error left no count behind: the counter reading 0 is not a second report");
}

#[test]
fn a_pending_ce_is_judged_by_its_own_status_bit() {
    let a = data(38);
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &a);
    t.rd(0x2000, 6, 1, &flipped(&a, 0x100), 0);
    t.settle();
    t.lr(0x00, 1, false); // the UE bit is not the CE bit: the CE was lost
    assert!(t.ids().contains(&"V4-INJ-2") && !t.ids().contains(&"V4-DEC-1"), "{:?}", t.ids());
}

#[test]
fn the_ue_interrupt_and_the_shadows_that_follow_a_mismatch() {
    let a = data(39);
    // UE with EN_IRQ ue: the interrupt is high while the status shows it
    let mut t = T::new();
    t.lw(0x04, 1);
    t.inject(0x2000, 0x6, 0, &a);
    t.rd(0x2000, 6, 1, &flipped(&a, 6), 2);
    t.settle();
    t.lr(0x00, 1, true);
    assert_eq!(t.ids(), Vec::<&str>::new());
    t.lr(0x00, 1, false);
    assert_eq!(t.ids(), vec!["V4-ECC-3"]);
    // EN_IRQ written 3 and read back 1: the shadow holds ue = 1
    let mut t = T::new();
    t.settle();
    t.lw(0x04, 3);
    t.settle();
    t.lr(0x04, 1, false);
    t.inject(0x2000, 0x6, 0, &a);
    t.rd(0x2000, 6, 1, &flipped(&a, 6), 2);
    t.settle();
    t.lr(0x00, 1, true);
    assert_eq!(t.ids(), vec!["V4-LITE-3"]);
    // ON_OFF written 0 and read 1: the shell is on (an injection is accepted and seen)
    let mut t = T::new();
    t.lw(0x08, 0);
    t.settle();
    t.lr(0x08, 1, false);
    t.inject(0x2000, 0x6, 0, &a);
    t.rd(0x2000, 6, 1, &flipped(&a, 6), 2);
    assert_eq!(t.ids(), vec!["V4-LITE-3"]);
    // FI_ECC written before the mismatch is forgotten
    let mut t = T::new();
    t.lw(0x380, 1);
    t.lw(0x08, 0);
    t.settle();
    t.lr(0x08, 1, false);
    t.lw(0x300, 0x100);
    t.wr(0x2000, &a, u64::MAX);
    t.rd(0x2000, 6, 1, &a, 0);
    assert_eq!(t.ids(), vec!["V4-LITE-3"]);
}

#[test]
fn counter_mismatch_attribution() {
    let a = data(40);
    // after the status was cleared by a write the counter is still 1: reading 0 is a lost count (INJ-2), not an RMW read phase
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &a);
    t.rd(0x2000, 6, 1, &a, 0);
    t.settle();
    t.lw(0x00, 2);
    t.settle();
    t.lr(0x0c, 0, false);
    assert_eq!(t.ids(), vec!["V4-INJ-2"]);
    // too high a count with no off-state read: an injection that did not clear (INJ-3); a matching read of the counter in between does not change that
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &a);
    t.rd(0x2000, 6, 1, &a, 0);
    t.settle();
    t.lr(0x0c, 1, false);
    t.lr(0x0c, 5, false);
    assert_eq!(t.ids(), vec!["V4-INJ-3"]);
    // saturation: 300 corrected reads, the counter reads 3 (ECC-5) and the shadow stays at 255
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &a);
    for _ in 0..300 {
        t.rd(0x2000, 6, 1, &a, 0);
    }
    t.settle();
    t.lr(0x0c, 3, false);
    assert_eq!(t.ids(), vec!["V4-ECC-5"]);
    t.lr(0x0c, 255, false);
    assert_eq!(t.ids(), vec!["V4-ECC-5"]);
    assert_eq!(t.m.violations.len(), 1);
}

#[test]
fn an_unexpected_status_is_an_injection_that_did_not_clear_and_the_shadow_adopts_what_it_read() {
    let a = data(41);
    // nothing logged, the status reads CE: INJ-3 (not a missing status)
    let mut t = T::new();
    t.settle();
    t.lr(0x00, 2, false);
    assert_eq!(t.ids(), vec!["V4-INJ-3"]);
    // a missing status is reported once: the shadow takes the register's value, and the capture registers of that side are not checked any more
    for (fd, resp, cap) in [(0x100u64, 0u8, 0x1c0u32), (0x6, 2, 0x2c0)] {
        let mut t = T::new();
        t.inject(0x2000, fd, 0, &a);
        t.rd(0x2000, 6, 1, &(if resp == 2 { flipped(&a, fd) } else { a }), resp);
        t.settle();
        t.lr(0x00, 0, false);
        let n = t.m.violations.len();
        assert_eq!(n, 1, "fd {fd:#x} {:?}", t.ids());
        t.lr(0x00, 0, false);
        t.lr(cap, 0x4321, false);
        assert_eq!(t.m.violations.len(), n, "fd {fd:#x}: the second read and the capture read add nothing");
    }
}

#[test]
fn capture_register_attribution() {
    let (a, b) = (data(42), data(43));
    // the address high word: the mask byte decides between the mask rules and the address rule
    let mk = || {
        let mut t = T::new();
        t.inject(0x2000, 0x100, 0, &a);
        t.rd(0x2000, 6, 1, &a, 0);
        t.settle();
        t
    };
    let mut t = mk();
    t.lr(0x1c4, 0x0100_0001, false);
    assert_eq!(t.ids(), vec!["V4-CAP-1"]);
    let mut t = mk();
    t.lr(0x1c4, 0x0200_0000, false);
    assert_eq!(t.ids(), vec!["V4-INJ-1"]);
    let mut t = mk();
    t.lr(0x1c4, 0, false);
    assert_eq!(t.ids(), vec!["V4-CAP-2"]);
    // two correctable errors: the capture holds the first; reading the second's registers is ECC-6, for the high data word too; a zero that is in another
    // capture is CAP-4 (the first-error rule needs a nonzero value)
    let mut b0 = b;
    b0[..4].copy_from_slice(&[0; 4]);
    let two = || {
        let mut t = T::new();
        t.inject(0x2000, 0x100, 0, &a);
        t.rd(0x2000, 6, 1, &a, 0);
        t.inject(0x2040, 0x100, 0, &b0);
        t.rd(0x2040, 6, 1, &b0, 0);
        t.settle();
        t
    };
    let mut t = two();
    t.lr(0x104, hi(&b0), false);
    assert_eq!(t.ids(), vec!["V4-ECC-6"]);
    let mut t = two();
    t.lr(0x100, lo(&b0), false);
    assert_eq!(t.ids(), vec!["V4-CAP-4"]);
    let mut t = two();
    t.lr(0x180, chk_of(&b0, 0), false);
    assert_eq!(t.ids(), vec!["V4-ECC-6"]);
}

/// One injection with the three FI registers written at byte offset `o` of their word: a clean, single report-free flow whatever the offset.
#[test]
fn fi_registers_written_at_any_byte_of_the_word_inject_once() {
    let a = data(44);
    for o in 0..4 {
        let mut t = T::new();
        t.lw(0x300 + o, 0x100);
        t.lw(0x304 + o, 0);
        t.lw(0x380 + o, 0);
        t.wr(0x2000, &a, u64::MAX);
        t.rd(0x2000, 6, 1, &a, 0);
        t.settle();
        t.lr(0x00, 2, false);
        t.lr(0x0c, 1, false);
        assert_eq!(t.ids(), Vec::<&str>::new(), "byte offset {o}");
    }
}

/// An uncorrectable injection that never clears, registers written at byte offset `o`: the second write is corrupted too (INJ-3 is the only explanation).
#[test]
fn the_never_cleared_hypothesis_follows_the_registers_at_any_byte_offset() {
    let (a, b) = (data(45), data(46));
    let run = |o: u32| {
        let mut t = T::new();
        t.lw(0x300 + o, 6);
        t.lw(0x304 + o, 0);
        t.lw(0x380 + o, 0);
        t.wr(0x2000, &a, u64::MAX);
        t.wr(0x2040, &b, u64::MAX);
        t.rd(0x2000, 6, 1, &flipped(&a, 6), 2);
        t.rd(0x2040, 6, 1, &flipped(&b, 6), 2);
        (t.ids(), t.m.violations.len())
    };
    let base = run(0);
    assert_eq!(base.0, vec!["V4-INJ-3"]);
    for o in 1..4 {
        assert_eq!(run(o), base, "byte offset {o}");
    }
}

#[test]
fn address_high_word_and_mask_attribution_at_the_edges() {
    let a = data(47);
    // a word above 2 GiB: its address high word is 0, not 1
    let mut t = T::new();
    t.inject(0x8000_2000, 0x100, 0, &a);
    t.rd(0x8000_2000, 6, 1, &a, 0);
    t.settle();
    t.lr(0x1c0, 0x8000_2000, false);
    t.lr(0x1c4, 0x0100_0000, false);
    assert_eq!(t.ids(), Vec::<&str>::new());
    // a wrong address bit next to a wrong mask is the address rule
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &a);
    t.rd(0x2000, 6, 1, &a, 0);
    t.settle();
    t.lr(0x1c4, 0x0200_0001, false);
    assert_eq!(t.ids(), vec!["V4-CAP-1"]);
}

#[test]
fn a_capture_mask_of_the_wrong_beat_is_the_injection_rule_not_the_zero_mask_rule() {
    let d = data(48);
    let mut t = T::new();
    t.inject(0x2000, 0x6, 0, &d);
    t.rd(0x2000, 6, 1, &flipped_beat1(&d, 0x6), 2);
    assert_eq!(t.ids(), vec!["V4-INJ-1"]);
    t.settle();
    t.lr(0x2c4, 0x0100_0000, false);
    assert_eq!(t.ids(), vec!["V4-INJ-1"], "the shadow holds mask 2 (second beat): mask 1 is another beat, not a zero mask");
}
