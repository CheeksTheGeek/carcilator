// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! More hand-made pin sequences for the port monitor: the settle rule to the cycle, the hypotheses it uses to attribute a disagreement, the counters
//! behind the attribution. Each assertion names the mutant class it closes (docs/ref/memshell/versal-ddr4-mutation-report.md).
mod common;
use common::*;

// ---------------------------------------------------------------------------------------------------------------- settled()

#[test]
fn settle_time_is_exact() {
    // the write response is the last AXI event; a register read whose response handshake falls SETTLE cycles later is compared, one cycle earlier it is skipped
    let d = data(1);
    for (idle, compared) in [(SETTLE - 3, false), (SETTLE - 2, true), (SETTLE - 1, true)] {
        let mut t = T::new();
        t.wr(0x40, &d, u64::MAX);
        t.idle(idle);
        t.lr(0x00, 0, false);
        assert_eq!((t.m.compares, t.m.skipped), (compared as u64, !compared as u64), "{idle} idle cycles");
    }
}

#[test]
fn every_kind_of_outstanding_transfer_unsettles() {
    let d = data(2);
    // a data beat before its address (the write data channel is not drained)
    let mut t = T::new();
    t.w_only(&d);
    t.idle(SETTLE * 3);
    t.lr(0x00, 0, false);
    assert_eq!(t.m.skipped, 1, "w beat without aw");
    // the last beat is in but the response has not been taken
    let mut t = T::new();
    t.wr_no_b(0x40, &d, u64::MAX);
    t.idle(SETTLE * 3);
    t.lr(0x00, 0, false);
    assert_eq!(t.m.skipped, 1, "no write response yet");
    // two responses owed, one taken
    let mut t = T::new();
    t.wr_no_b(0x40, &d, u64::MAX);
    t.wr_no_b(0x80, &d, u64::MAX);
    t.b_ok();
    t.idle(SETTLE * 3);
    t.lr(0x00, 0, false);
    assert_eq!(t.m.skipped, 1, "one of two responses taken");
    t.b_ok();
    t.idle(SETTLE * 3);
    t.lr(0x00, 0, false);
    assert_eq!((t.m.compares, t.m.skipped), (1, 1), "both taken");
    // bvalid alone is not a handshake
    let mut t = T::new();
    t.wr_no_b(0x40, &d, u64::MAX);
    for _ in 0..SETTLE * 3 {
        t.snap(Default::default(), ddr4_mig::axi::AxiOut { bvalid: true, ..Default::default() }, Default::default(), Default::default(), false);
    }
    t.lr(0x00, 0, false);
    assert_eq!(t.m.skipped, 1, "bvalid without bready");
}

// ---------------------------------------------------------------------------------------------------------------- the FI registers

#[test]
fn injection_that_never_clears_is_seen_through_the_high_word_and_the_check_bits() {
    let (a, b) = (data(3), data(4));
    // FI_D[63:32] takes part: two flips, one in each word, are an uncorrectable error on every later write
    let mut t = T::new();
    t.inject(0x1000, 1 | 1 << 32, 0, &a);
    t.wr(0x2000, &b, u64::MAX);
    t.rd(0x2000, 6, 1, &flipped(&b, 1 | 1 << 32), 2);
    assert_eq!(t.ids(), vec!["V4-INJ-3"]);
    // FI_ECC alone: two check bit flips leave the data alone and answer SLVERR
    let mut t = T::new();
    t.inject(0x1000, 0, 3, &a);
    t.wr(0x2000, &b, u64::MAX);
    t.rd(0x2000, 6, 1, &b, 2);
    assert_eq!(t.ids(), vec!["V4-INJ-3"]);
}

#[test]
fn a_consumed_injection_leaves_nothing_behind() {
    // after the injection the check bits register is clear: a later FI_D write alone is a single flip (correctable), not a double one
    let (a, b) = (data(5), data(6));
    let mut t = T::new();
    t.inject(0x1000, 0x100, 1, &a);
    t.lw(0x300, 0x100);
    t.wr(0x2000, &b, u64::MAX);
    t.rd(0x2000, 6, 1, &b, 0);
    t.settle();
    t.lr(0x0c, 1, false);
    assert_eq!(t.ids(), Vec::<&str>::new());
}

// ---------------------------------------------------------------------------------------------------------------- counters and their attribution

#[test]
fn ce_cnt_saturation_attribution() {
    let d = data(7);
    // 255 events and a counter that reads 254: lost events, not a wrapped counter
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &d);
    for _ in 0..255 {
        t.rd(0x2000, 6, 1, &d, 0);
    }
    t.settle();
    t.lr(0x0c, 254, false);
    assert_eq!(t.ids(), vec!["V4-INJ-2"]);
    // 256 events and a counter that wrapped
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &d);
    for _ in 0..256 {
        t.rd(0x2000, 6, 1, &d, 0);
    }
    t.settle();
    t.lr(0x0c, 0, false);
    assert_eq!(t.ids(), vec!["V4-ECC-5"]);
    // saturated at 255 and reading 255 is right
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &d);
    for _ in 0..300 {
        t.rd(0x2000, 6, 1, &d, 0);
    }
    t.settle();
    t.lr(0x0c, 255, false);
    assert_eq!(t.ids(), Vec::<&str>::new());
}

#[test]
fn missing_status_is_attributed_by_where_the_event_came_from() {
    let (a, b) = (data(8), data(9));
    // a correctable error found only by the read phase of a read-modify-write, status missing: V4-CAP-3
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &a);
    t.wr(0x2000, &b, 0xffff_ffff_ffff_fff0);
    t.settle();
    t.lr(0x00, 0, false);
    assert_eq!(t.ids(), vec!["V4-CAP-3"]);
    // the same with a read event as well: the shell lost a read's error: V4-INJ-2
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &a);
    t.rd(0x2000, 6, 1, &a, 0);
    t.wr(0x2000, &b, 0xffff_ffff_ffff_fff0);
    t.settle();
    t.lr(0x00, 0, false);
    assert_eq!(t.ids(), vec!["V4-INJ-2"]);
    // the counter, the same way
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &a);
    t.wr(0x2000, &b, 0xffff_ffff_ffff_fff0);
    t.settle();
    t.lr(0x0c, 0, false);
    assert_eq!(t.ids(), vec!["V4-CAP-3"]);
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &a);
    t.rd(0x2000, 6, 1, &a, 0);
    t.wr(0x2000, &b, 0xffff_ffff_ffff_fff0);
    t.settle();
    t.lr(0x0c, 1, false); // 2 expected
    assert_eq!(t.ids(), vec!["V4-INJ-2"]);
    // uncorrectable, status bit 0
    let mut t = T::new();
    t.inject(0x2000, 0x6, 0, &a);
    t.wr(0x2000, &b, 0xffff_ffff_ffff_fff0);
    t.settle();
    t.lr(0x00, 0, false);
    assert_eq!(t.ids(), vec!["V4-CAP-3"]);
    let mut t = T::new();
    t.inject(0x2000, 0x6, 0, &a);
    t.rd(0x2000, 6, 1, &flipped(&a, 0x6), 2);
    t.wr(0x2000, &b, 0xffff_ffff_ffff_fff0);
    t.settle();
    t.lr(0x00, 0, false);
    assert_eq!(t.ids(), vec!["V4-INJ-2"]);
}

#[test]
fn extra_status_and_counts_are_attributed_to_the_off_state_or_to_an_injection_that_did_not_clear() {
    let d = data(10);
    // status shows a bit nobody caused
    let mut t = T::new();
    t.settle();
    t.lr(0x00, 3, false);
    assert_eq!(t.ids(), vec!["V4-INJ-3"]);
    assert_eq!(t.m.violations.len(), 2);
    t.lr(0x0c, 7, false);
    assert_eq!(t.m.violations.len(), 3);
    // ECC off, an error read, the status shows it anyway: the off state
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &d);
    t.lw(0x08, 0);
    t.rd(0x2000, 6, 1, &flipped(&d, 0x100), 0);
    t.settle();
    t.lr(0x00, 2, false);
    t.lr(0x0c, 1, false);
    assert_eq!(t.ids(), vec!["V4-ECC-4"]);
    assert_eq!(t.m.violations.len(), 2);
}

#[test]
fn clearing_status_and_the_write_of_zero() {
    let d = data(11);
    // a write of 0 to ECC_STATUS clears nothing; a status that went away after it is V4-ECC-2
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &d);
    t.rd(0x2000, 6, 1, &d, 0);
    t.settle();
    t.lw(0x00, 0);
    t.lr(0x00, 0, false);
    assert_eq!(t.ids(), vec!["V4-ECC-2"]);
    // the same for the uncorrectable bit
    let mut t = T::new();
    t.inject(0x2000, 0x6, 0, &d);
    t.rd(0x2000, 6, 1, &flipped(&d, 6), 2);
    t.settle();
    t.lw(0x00, 0);
    t.lr(0x00, 0, false);
    assert_eq!(t.ids(), vec!["V4-ECC-2"]);
    // writing the CE bit clears only the CE side
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &d);
    t.rd(0x2000, 6, 1, &d, 0);
    t.inject(0x2040, 0x6, 0, &d);
    t.rd(0x2040, 6, 1, &flipped(&d, 6), 2);
    t.settle();
    t.lw(0x00, 2);
    t.lr(0x00, 1, false);
    t.lw(0x00, 1);
    t.lr(0x00, 0, false);
    assert_eq!(t.ids(), Vec::<&str>::new());
}

// ---------------------------------------------------------------------------------------------------------------- hypotheses at the read

#[test]
fn read_observations_and_the_rule_they_fit() {
    let d = data(12);
    let run = |fd: u64, on: bool, data_out: [u8; 64], resp: u8| -> Vec<&'static str> {
        let mut t = T::new();
        t.inject(0x2000, fd, 0, &d);
        if !on {
            t.lw(0x08, 0);
        }
        t.rd(0x2000, 6, 1, &data_out, resp);
        t.m.ids()
    };
    let raw = |fd: u64| flipped(&d, fd);
    // expected behaviour
    assert_eq!(run(0x100, true, d, 0), Vec::<&str>::new());
    assert_eq!(run(0x6, true, raw(6), 2), Vec::<&str>::new());
    assert_eq!(run(0x100, false, raw(0x100), 0), Vec::<&str>::new());
    // CE on: SLVERR with the right data is the response rule, SLVERR with other data is not (DEC-1: the data is neither)
    assert_eq!(run(0x100, true, d, 2), vec!["V4-AXI-2"]);
    assert_eq!(run(0x100, true, raw(0x100), 2), vec!["V4-DEC-1"]);
    // UE on: corrected-looking data with SLVERR is the decode path, not the response rule
    assert_eq!(run(0x6, true, d, 2), vec!["V4-DEC-1"]);
    // CE off: corrected data is the decode wiring; with an odd response the response rule
    assert_eq!(run(0x100, false, d, 0), vec!["V4-DEC-1"]);
    assert_eq!(run(0x100, false, d, 1), vec!["V4-AXI-2"]);
    // UE off: corrected data is the decode wiring too
    assert_eq!(run(0x6, false, d, 0), vec!["V4-DEC-1"]);
    // a response code that is neither OKAY nor SLVERR on an error word
    assert_eq!(run(0x6, true, raw(6), 3), vec!["V4-AXI-2"]);
}

#[test]
fn silent_errors_wait_for_the_status_registers_to_say_why() {
    let d = data(13);
    // data corrupted, OKAY, no error signalled: UE (status bit 0) and CE (bit 1); the status decides between the response / decode rule and a lost error
    for (fd, bit, logged) in [(0x6u64, 1u32, "V4-AXI-2"), (0x100, 2, "V4-DEC-1")] {
        let mut t = T::new();
        t.inject(0x2000, fd, 0, &d);
        t.rd(0x2000, 6, 1, &flipped(&d, fd), 0);
        assert_eq!(t.ids(), Vec::<&str>::new(), "nothing before the status is read");
        t.settle();
        t.lr(0x00, bit, false);
        assert_eq!(t.ids(), vec![logged], "the error was logged");
        let mut t = T::new();
        t.inject(0x2000, fd, 0, &d);
        t.rd(0x2000, 6, 1, &flipped(&d, fd), 0);
        t.settle();
        t.lr(0x00, 0, false);
        assert_eq!(t.ids(), vec!["V4-INJ-2"], "the error was lost");
    }
    // data that is neither the corrected nor the corrupted word is not a silent error
    let mut t = T::new();
    t.inject(0x2000, 0x100, 0, &d);
    let mut junk = d;
    junk[40] ^= 0x80;
    t.rd(0x2000, 6, 1, &junk, 0);
    t.settle();
    t.lr(0x00, 0, false);
    assert_eq!(t.ids(), vec!["V4-DEC-1", "V4-INJ-2"], "the junk is reported at once; the missing status afterwards");
}

#[test]
fn the_error_in_the_second_beat_and_the_literal_burst_with_an_injection() {
    let d = data(14);
    // UE flips in the second beat instead of the first
    let mut t = T::new();
    t.inject(0x2000, 0x6, 0, &d);
    t.rd(0x2000, 6, 1, &flipped_beat1(&d, 0x6), 2);
    assert_eq!(t.ids(), vec!["V4-INJ-1"]);
    // an injection into the first write of a FIXED burst: the literal slave overwrites it with the second beat
    let mut t = T::new();
    let (d0, d1) = (data(15), data(16));
    t.lw(0x300, 0x100);
    t.lw(0x304, 0);
    t.lw(0x380, 0);
    t.wr_beats(0x2000, 6, 0, &[d0, d1], u64::MAX);
    t.rd(0x2000, 6, 1, &d1, 0);
    assert_eq!(t.ids(), vec!["V4-AXI-1"]);
}
