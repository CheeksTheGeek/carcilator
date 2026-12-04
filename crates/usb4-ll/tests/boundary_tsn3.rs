// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::field_reassign_with_default)]
//! U4L-M1 (USB4 4.2.2.2: any Ordered Set of a Symmetric Link is sent on both Lanes simultaneously; 7.2.1: the Gen 2 / Gen 3 Time Sync Notification Ordered Set) at its limits, on
//! synthetic TSNOS instants: written for the survivors of `tools/mutate/mutate.py` on `checker.rs` lines 885 .. 899.
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::t::*;

const TOL: u64 = 2 * 1094;

fn chk() -> Checker {
    let mut cfg = CheckCfg::default();
    cfg.tol = TOL;
    Checker::new(cfg)
}

fn m1(c: &Checker) -> usize {
    c.violations().iter().filter(|v| v.rule.id() == "U4L-M1").count()
}

#[test]
fn a_lane_1_tsnos_later_than_the_tolerance_after_the_lane_0_one_is_flagged_at_the_limit() {
    let t0 = 1_000_000u64;
    for (dt, flagged) in [(0u64, false), (TOL, false), (TOL + 1, true), (50_000, true)] {
        let mut c = chk();
        c.test_tsn3_item(0, 0, t0, true);
        c.test_tsn3_item(0, 1, t0 + dt, true);
        assert_eq!(m1(&c) > 0, flagged, "lane 1 {dt} ps after lane 0");
    }
    // a Link of two Single-Lane Links is not judged
    let mut c = chk();
    c.test_tsn3_item(0, 0, t0, false);
    c.test_tsn3_item(0, 1, t0 + 50_000, false);
    assert_eq!(m1(&c), 0);
}

#[test]
fn a_lane_1_tsnos_without_a_lane_0_one_pending_is_not_compared_with_a_time_that_does_not_exist() {
    // defined here: a lane 1 TSNOS is compared only with the lane 0 TSNOS that is pending (the lane 0 one, not yet paired); after the pair the next one that arrives on lane 1 alone is not judged
    // by this comparison (a lane 0 TSNOS without one on lane 1 is, by the periodic check)
    let mut c = chk();
    c.test_tsn3_item(0, 0, 1_000_000, true);
    c.test_tsn3_item(0, 1, 1_000_000, true);
    c.test_tsn3_item(0, 1, 5_000_000, true);
    assert_eq!(m1(&c), 0);
    // the pending time is the instant itself, also the first unit of the capture
    let mut c = chk();
    c.test_tsn3_item(0, 0, 1, true);
    c.test_tsn3_item(0, 1, 50_000, true);
    assert_eq!(m1(&c), 1, "a lane 0 TSNOS at 1 ps is pending");
}

#[test]
fn a_lane_0_tsnos_without_one_on_lane_1_is_flagged_4_units_plus_the_tolerance_after_it() {
    let p = 1_000_000u64;
    let lim = p + 4 * TICK_G23_PS + TOL;
    for (at, flagged) in [(lim - 1, false), (lim, false), (lim + 1, true)] {
        let mut c = chk();
        c.test_tsn3_item(0, 0, p, true);
        c.test_tsn3_tick(at);
        assert_eq!(m1(&c) > 0, flagged, "checked at {at} (limit {lim})");
    }
    // a pair that arrived in time is never reported by the periodic check
    let mut c = chk();
    c.test_tsn3_item(0, 0, p, true);
    c.test_tsn3_item(0, 1, p, true);
    c.test_tsn3_tick(p + 1_000_000);
    assert_eq!(m1(&c), 0);
}
