// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The arbitration judge with the timer windows of IEEE 802.3-2022 Table 73-7: break_link_timer 60 .. 75 ms and link_fail_inhibit_timer 500 .. 510 ms (10 Gb/s per lane technologies): a
//! device may leave TRANSMIT DISABLE / AN GOOD CHECK anywhere in the window, not before its start, and must have left at its end (ETH-A14).
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments)]
use eth::an::{ArbInput, ArbJudge, ArbState};
use eth::rules::AnRule;
use periph::{MS, Ps};

fn inp() -> ArbInput {
    ArbInput { consistency_match: true, ..Default::default() }
}

/// A judge brought to TRANSMIT DISABLE (nonce match) at time 1.
fn to_disable() -> ArbJudge {
    let mut j = ArbJudge::new();
    j.step(0, &inp(), ArbState::AbilityDetect);
    j.step(1, &ArbInput { ability_match: true, nonce_match: true, ..inp() }, ArbState::TransmitDisable);
    assert!(j.log.is_empty());
    j
}

/// A judge brought to AN GOOD CHECK at time 3.
fn to_good_check() -> ArbJudge {
    let mut j = ArbJudge::new();
    j.step(0, &inp(), ArbState::AbilityDetect);
    j.step(1, &ArbInput { ability_match: true, ..inp() }, ArbState::AckDetect);
    j.step(2, &ArbInput { acknowledge_match: true, ..inp() }, ArbState::CompleteAck);
    j.step(3, &ArbInput { ack_finished: true, ..inp() }, ArbState::GoodCheck);
    assert!(j.log.is_empty());
    j
}

/// The device shows `after` at `t0 + d` (and `before` at every evaluation earlier, one per `step` ps).
fn leaves(mut j: ArbJudge, t0: Ps, d: Ps, before: ArbState, after: ArbState) -> bool {
    // an evaluation just before, where the device has not left yet, then the one where it shows `after`
    j.step(t0 + d - 1, &inp(), before);
    j.step(t0 + d, &inp(), after);
    j.log.is_empty()
}

#[test]
fn break_link_timer_window() {
    use ArbState::*;
    // the device leaves at the earliest (60 ms), within the window, and at its end (75 ms)
    for d in [60 * MS, 61 * MS, 75 * MS - 2] {
        assert!(leaves(to_disable(), 1, d, TransmitDisable, Enable), "leaves after {d}");
    }
    assert!(leaves(to_disable(), 1, 75 * MS, TransmitDisable, Enable), "the device may leave at the maximum itself");
    // one ps before the minimum
    let mut j = to_disable();
    j.step(1 + 60 * MS - 1, &inp(), Enable);
    assert_eq!(j.log.ids(), vec![AnRule::Arbitration.id()], "too early");
    // still waiting at the maximum
    let mut j = to_disable();
    j.step(1 + 75 * MS - 1, &inp(), TransmitDisable);
    assert!(j.log.is_empty(), "1 ps before the maximum a device may still wait");
    j.step(1 + 75 * MS, &inp(), TransmitDisable);
    assert_eq!(j.log.ids(), vec![AnRule::Arbitration.id()], "too late");
}

#[test]
fn link_fail_inhibit_timer_window() {
    use ArbState::*;
    for d in [500 * MS, 505 * MS, 510 * MS] {
        assert!(leaves(to_good_check(), 3, d, GoodCheck, TransmitDisable), "leaves after {d}");
    }
    let mut j = to_good_check();
    j.step(3 + 500 * MS - 1, &inp(), TransmitDisable);
    assert_eq!(j.log.ids(), vec![AnRule::Arbitration.id()], "too early");
    let mut j = to_good_check();
    j.step(3 + 510 * MS - 1, &inp(), GoodCheck);
    assert!(j.log.is_empty());
    j.step(3 + 510 * MS, &inp(), GoodCheck);
    assert_eq!(j.log.ids(), vec![AnRule::Arbitration.id()], "too late");
    // with the link up the diagram goes to AN GOOD at once, not through the timer
    let mut j = to_good_check();
    j.step(4, &ArbInput { hcd_link_ok: true, ..inp() }, Good);
    assert!(j.log.is_empty());
}
