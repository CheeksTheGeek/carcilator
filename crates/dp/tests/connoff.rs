// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CONNECTED_OFF (DP-W6): entry only after the upstream device cleared the request within 1 s, HPD kept asserted in the state, HPD de-asserted after the 1 s otherwise, to the ps.

use dp::Rule;
use dp::connoff::*;

const S: u64 = 1_000_000_000_000;

fn viol(c: &ConnOff) -> usize {
    c.viol.len()
}

#[test]
fn a_cleared_request_keeps_hpd() {
    let mut c = ConnOff::new();
    c.request(10 * S);
    c.upstream_clear(10 * S + 500_000_000_000);
    c.finish(30 * S);
    assert_eq!((viol(&c), c.entered, c.timed_out), (0, 1, 0));
    // the upstream device was disconnected: the sink goes OFF and HPD may fall
    c.upstream_gone();
    c.hpd(31 * S, false);
    assert_eq!(viol(&c), 0);
}

#[test]
fn hpd_falling_in_connected_off_is_w6() {
    let mut c = ConnOff::new();
    c.request(0);
    c.upstream_clear(S / 2);
    c.hpd(S, false);
    assert_eq!(c.viol.len(), 1);
    assert_eq!(c.viol[0].0, Rule::ConnectedOff);
}

#[test]
fn the_clear_at_exactly_one_second_counts_one_ps_later_does_not() {
    let mut c = ConnOff::new();
    c.request(5 * S);
    c.upstream_clear(6 * S);
    assert_eq!(c.entered, 1, "at 1 s");
    let mut c = ConnOff::new();
    c.request(5 * S);
    c.upstream_clear(6 * S + 1);
    assert_eq!(c.entered, 0, "1 ps late");
}

#[test]
fn an_uncleared_request_ends_with_hpd_low_between_1s_and_1s_plus_slack() {
    let go = |dt: u64| {
        let mut c = ConnOff::new();
        c.request(2 * S);
        c.hpd(2 * S + dt, false);
        (viol(&c), c.timed_out)
    };
    assert_eq!(go(S - 1), (1, 0), "1 ps before the 1 s ended");
    assert_eq!(go(S), (0, 1), "at 1 s");
    assert_eq!(go(S + SLACK_PS), (0, 1), "at the end of the slack");
    assert_eq!(go(S + SLACK_PS + 1), (1, 0), "1 ps later");
}

#[test]
fn hpd_still_asserted_after_the_timeout_is_w6() {
    let mut c = ConnOff::new();
    c.request(0);
    c.finish(S + SLACK_PS);
    assert_eq!(viol(&c), 0);
    c.finish(S + SLACK_PS + 1);
    assert_eq!(c.viol.iter().map(|v| v.0).collect::<Vec<_>>(), vec![Rule::ConnectedOff]);
}
