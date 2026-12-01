// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The hub chapter checker: a hub that does what Table 10-3, 10.9 and 10.19 say is clean (the same scenarios as the negatives of `tests/negatives.rs`, with the defect removed).

#[path = "hubneg/mod.rs"]
mod hubneg;

use hubneg::*;

#[test]
fn a_header_packet_forwarded_within_400_ns_is_clean() {
    assert_eq!(forward(100 * NS, false), Vec::<&str>::new());
    assert_eq!(forward(400 * NS, false), Vec::<&str>::new());
}

#[test]
fn a_late_header_packet_marked_delayed_is_clean() {
    assert_eq!(forward(900 * NS, true), Vec::<&str>::new());
}

#[test]
fn a_packet_for_a_sleeping_port_is_woken_deferred_and_queued_clean() {
    assert_eq!(sleeping(Some(300 * NS), true, 0), Vec::<&str>::new());
}

#[test]
fn a_wake_up_after_tdownlinkstatechange_is_u3_h3() {
    assert_eq!(sleeping(Some(500 * NS), true, 0), vec!["U3-H3"]);
}

#[test]
fn a_deferred_copy_with_another_hub_depth_is_u3_h4() {
    assert_eq!(sleeping(Some(300 * NS), true, 3), vec!["U3-H4"]);
}

#[test]
fn a_regenerated_itp_with_the_delay_applied_is_clean() {
    assert_eq!(itp_regen(100 * NS, 1000 + 12 - 50, false), Vec::<&str>::new());
}

#[test]
fn a_slow_itp_without_the_delayed_mark_is_u3_h5() {
    // the second port's ITP is 100 ns, the first one's 300 ns: 200 ns more than the fastest, not marked delayed
    let mut h = hub();
    h.up_event(&hp(0, 1_000_000, itp(1000, 0)));
    h.down_event(1, &hp(0, 1_000_000 + 40 * NS + 100 * NS, itp(962, 0)));
    h.down_event(0, &hp(0, 1_000_000 + 40 * NS + 300 * NS, itp(1000 + 37 - 50, 0)));
    assert_eq!(ids(&mut h), vec!["U3-H5"]);
}

#[test]
fn a_slow_itp_marked_delayed_is_clean() {
    let mut h = hub();
    h.up_event(&hp(0, 1_000_000, itp(1000, 0)));
    h.down_event(1, &hp(0, 1_000_000 + 40 * NS + 100 * NS, itp(962, 0)));
    h.down_event(0, &hp_m(0, 1_000_000 + 40 * NS + 300 * NS, itp(1000 + 37 - 50, 0), false, true, 0));
    assert_eq!(ids(&mut h), Vec::<&str>::new());
}

#[test]
fn a_payload_error_forwarded_aborted_and_a_good_payload_forwarded_good_are_clean() {
    assert_eq!(payload(false, true), Vec::<&str>::new());
    assert_eq!(payload(true, false), Vec::<&str>::new());
}

#[test]
fn a_good_payload_forwarded_aborted_is_u3_h6() {
    assert_eq!(payload(true, true), vec!["U3-H6"]);
}

#[test]
fn a_port_reset_that_reset_the_link_before_c_port_reset_is_clean() {
    assert_eq!(port_reset(true, true), Vec::<&str>::new());
}

#[test]
fn c_port_reset_while_the_hot_reset_is_still_going_is_u3_h7() {
    assert_eq!(port_reset(true, false), vec!["U3-H7"]);
}

#[test]
fn a_packet_for_a_port_in_u0_that_is_never_forwarded_is_u3_h2() {
    let mut h = hub();
    h.up_event(&hp(0, 1_000_000, tp(2, usb3::hdr::SUB_ACK)));
    assert_eq!(ids(&mut h), vec!["U3-H2"]);
}

#[test]
fn a_packet_for_a_port_that_does_not_exist_is_silently_discarded() {
    let mut h = hub();
    h.up_event(&hp(0, 1_000_000, tp(5, usb3::hdr::SUB_ACK)));
    assert_eq!(ids(&mut h), Vec::<&str>::new());
}

/// A deferred packet from a hub below, forwarded by this hub with its own Hub Depth: `U3-H4` (DF and Hub Depth are not reset by a subsequent hub, Table 8-2).
#[test]
fn a_hub_that_resets_the_hub_depth_of_a_deferred_packet_from_below_is_u3_h4() {
    let mut h = hub();
    let dw = tp(0, usb3::hdr::SUB_ACK);
    h.down_event(0, &hp_m(1, 1_000_000, dw, true, false, 2));
    h.up_event(&hp_m(1, 1_200_000, dw, true, false, 0));
    assert_eq!(ids(&mut h), vec!["U3-H4"]);
    let mut h = hub();
    h.down_event(0, &hp_m(1, 1_000_000, dw, true, false, 2));
    h.up_event(&hp_m(1, 1_200_000, dw, true, false, 2));
    assert_eq!(ids(&mut h), Vec::<&str>::new());
}
