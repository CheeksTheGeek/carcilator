// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Limit pairs for the UART line checker: the edge-position, stop-time and break tolerances (one 16x tick plus `tol_ppm` of the frame)
//! pinned to the picosecond. Written after a mutation run (tools/mutate, docs/ref/periph/mutation-report.md).

use periph::Ps;
use periph::uart::checker::{Checker, CheckerCfg, Rule};
use periph::uart::Format;

fn checker(bit: Ps, tol_ppm: u64) -> Checker {
    let mut cfg = CheckerCfg::new(bit, Format::N81);
    cfg.tol_ppm = tol_ppm;
    let mut ck = Checker::new(cfg);
    ck.eval(0, true);
    ck
}

fn rules(ck: &mut Checker) -> Vec<Rule> {
    ck.take_violations().into_iter().map(|v| v.rule).collect()
}

/// 0xFF in 8N1: the start edge at `s`, the line HIGH from the end of the start bit, then the next start edge `early` before the end of the frame.
fn next_start(bit: Ps, tol_ppm: u64, early: Ps) -> Vec<Rule> {
    let mut ck = checker(bit, tol_ppm);
    let s = 10 * bit;
    ck.eval(s, false);
    ck.eval(s + bit, true);
    let t2 = s + 10 * bit - early;
    ck.eval(t2, false);
    // the second character is 0xFF too
    ck.eval(t2 + bit, true);
    ck.eval(t2 + 12 * bit, true);
    rules(&mut ck)
}

/// The slack of the stop time is one 16x tick plus `tol_ppm` of the frame (integer ps): `early` equal to it is clean, one more is a StopTime violation.
#[test]
fn stop_time_slack_is_a_sixteenth_of_a_bit_plus_the_frame_tolerance() {
    // bit 1 us, 1 ppm of a 10 us frame is 10 ps: slack 62510 ps
    assert!(next_start(1_000_000, 1, 62_510).is_empty());
    assert_eq!(next_start(1_000_000, 1, 62_511), vec![Rule::StopTime]);
    // bit 1099999 ps: the frame is 10999990 ps, 1 ppm of it is 10 ps (10.99999 truncated): slack 68749 + 10
    assert!(next_start(1_099_999, 1, 68_759).is_empty());
    assert_eq!(next_start(1_099_999, 1, 68_760), vec![Rule::StopTime]);
}

/// An edge inside a character is at a whole bit time from the start edge within the same slack: `dev == allowed` is clean.
#[test]
fn bit_boundary_tolerance_is_inclusive() {
    for (dev, bad) in [(62_500u64, false), (62_501, true)] {
        let bit: Ps = 1_000_000;
        let mut ck = checker(bit, 0);
        let s = 10 * bit;
        ck.eval(s, false);
        ck.eval(s + bit + dev, true);
        ck.eval(s + 10 * bit, true);
        ck.eval(s + 12 * bit, true);
        let v = rules(&mut ck);
        assert_eq!(v, if bad { vec![Rule::BitTime] } else { vec![] }, "edge {dev} ps late");
    }
    // the tolerance term: k bit times * tol_ppm
    let bit: Ps = 1_000_000;
    let mut ck = checker(bit, 1_000);
    let s = 10 * bit;
    ck.eval(s, false);
    ck.eval(s + bit + 62_500 + 1_000, true); // k = 1: allowed 62500 + 1000 ps
    ck.eval(s + 12 * bit, true);
    assert!(rules(&mut ck).is_empty());
    let mut ck = checker(bit, 1_000);
    ck.eval(s, false);
    ck.eval(s + bit + 62_500 + 1_001, true);
    ck.eval(s + 12 * bit, true);
    assert_eq!(rules(&mut ck), vec![Rule::BitTime]);
}

/// A line held LOW from a start edge for a whole frame plus the slack is a break; at exactly the slack it is not yet.
fn held_low(bit: Ps, tol_ppm: u64, after_frame: Ps) -> Vec<Rule> {
    let mut ck = checker(bit, tol_ppm);
    let s = 10 * bit;
    ck.eval(s, false);
    ck.eval(s + 10 * bit + after_frame, false);
    rules(&mut ck)
}

#[test]
fn break_is_recognised_after_the_frame_plus_slack() {
    assert!(held_low(1_000_000, 1, 62_510).is_empty());
    assert_eq!(held_low(1_000_000, 1, 62_511), vec![Rule::BreakUnexpected]);
    assert!(held_low(1_099_999, 1, 68_759).is_empty());
    assert_eq!(held_low(1_099_999, 1, 68_760), vec![Rule::BreakUnexpected]);
    // the 16x tick term alone
    assert!(held_low(16_000, 0, 1_000).is_empty());
    assert_eq!(held_low(16_000, 0, 1_001), vec![Rule::BreakUnexpected]);
}
