// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The hub chapter checker: a hub that does what Table 10-3, 10.9 and 10.19 say is clean (the same scenarios as the negatives of `tests/negatives.rs`, with the defect removed).

#[path = "hubneg/mod.rs"]
mod hubneg;

use hubneg::*;
use usb3::hubchk::LinkKind;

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

#[test]
fn a_u1_entry_when_the_timeout_ran_out_is_clean() {
    assert!(pm_timer(4, Some(4_500_000), false, None).is_empty());
}

#[test]
fn a_u1_entry_before_the_timeout_is_u3_h8() {
    assert_eq!(pm_timer(4, Some(2_000_000), false, None), ["U3-H8"]);
}

#[test]
fn a_port_that_never_enters_u1_is_u3_h8() {
    assert_eq!(pm_timer(4, None, false, None), ["U3-H8"]);
}

#[test]
fn a_u1_entry_far_after_the_accuracy_of_the_timer_is_u3_h8() {
    // the late entry is reported when the checker sees it: 40 us after a 4 us timeout the port was long overdue (the timer is accurate to +1 us)
    assert_eq!(pm_timer(4, Some(40_000_000), false, None), ["U3-H8"]);
}

#[test]
fn a_u1_entry_without_a_timeout_is_u3_h8_and_with_a_port_link_state_request_is_clean() {
    assert_eq!(pm_timer(0, Some(10_000_000), false, None), ["U3-H8"]);
    assert!(pm_timer(0, Some(10_000_000), true, None).is_empty());
}

#[test]
fn traffic_restarts_the_timer() {
    // a packet 3 us into a 4 us timeout moves the entry to 7 us: an entry at 4.5 us is early, one at 7.5 us clean
    assert_eq!(pm_timer(4, Some(4_500_000), false, Some(3_000_000)), ["U3-H8"]);
    assert!(pm_timer(4, Some(7_500_000 + 100_000), false, Some(3_000_000)).is_empty());
}

#[test]
fn the_u2_timeout_lmp_with_the_value_is_clean_a_missing_or_wrong_one_is_u3_h8() {
    assert!(u2_lmp(2, Some(2)).is_empty());
    assert_eq!(u2_lmp(2, None), ["U3-H8"]);
    assert_eq!(u2_lmp(2, Some(3)), ["U3-H8"]);
}

#[test]
fn bh_port_reset_that_warm_reset_the_link_before_c_bh_port_reset_is_clean() {
    assert!(bh_reset(true, false, true).is_empty());
}

#[test]
fn bh_port_reset_answered_with_a_hot_reset_or_nothing_is_u3_h7() {
    assert_eq!(bh_reset(false, true, true), ["U3-H7"]);
    assert_eq!(bh_reset(false, false, false), ["U3-H7"]);
}

#[test]
fn c_bh_port_reset_before_the_link_is_back_in_u0_is_u3_h7() {
    assert_eq!(bh_reset(true, false, false), ["U3-H7"]);
}

#[test]
fn an_upstream_reset_that_every_enabled_port_answers_with_the_same_kind_is_clean() {
    assert!(up_reset(LinkKind::HotReset, &[0, 1], LinkKind::HotReset).is_empty());
    assert!(up_reset(LinkKind::WarmReset, &[0, 1], LinkKind::WarmReset).is_empty());
}

#[test]
fn an_upstream_reset_a_port_does_not_answer_before_u0_is_u3_h9() {
    assert_eq!(up_reset(LinkKind::HotReset, &[0], LinkKind::HotReset), ["U3-H9"]);
    assert_eq!(up_reset(LinkKind::WarmReset, &[], LinkKind::WarmReset), ["U3-H9"]);
}

#[test]
fn a_warm_reset_propagated_as_a_hot_reset_is_u3_h9() {
    assert_eq!(up_reset(LinkKind::WarmReset, &[0, 1], LinkKind::HotReset), ["U3-H9"]);
}

#[test]
fn a_bitmap_with_the_port_that_has_a_change_bit_is_clean() {
    assert!(status_change(0x10, Some(0b10), false).is_empty());
    // a bit for a port without a reported change bit is not judged (a change the host has not seen yet)
    assert!(status_change(0x10, Some(0b110), false).is_empty());
}

#[test]
fn a_bitmap_that_lacks_the_port_or_has_bits_of_ports_the_hub_does_not_have_is_u3_h10() {
    assert_eq!(status_change(0x10, Some(0b01), false), ["U3-H10"]);
    assert_eq!(status_change(0x10, Some(0b1010), false), ["U3-H10"]);
}

#[test]
fn an_nrdy_followed_by_a_change_and_an_erdy_is_clean_without_the_erdy_it_is_u3_h10() {
    assert!(status_change(0x00, None, true).is_empty());
    assert_eq!(status_change(0x00, None, false), ["U3-H10"]);
}

#[test]
fn remote_wake_answered_within_1_us_is_clean_late_or_unanswered_it_is_u3_h11() {
    assert!(remote_wake(false, Some(500_000), None, None).is_empty());
    assert_eq!(remote_wake(false, Some(5_000_000), None, None), ["U3-H11"]);
    assert_eq!(remote_wake(false, None, None, None), ["U3-H11"]);
}

#[test]
fn remote_wake_through_a_hub_in_u3_is_propagated_upstream_and_completed_downstream() {
    assert!(remote_wake(true, None, Some(200_000_000), Some(100_000_000)).is_empty());
    // the upstream wake-up 1.2 ms late, never, the downstream completion 600 us late, never
    assert_eq!(remote_wake(true, None, Some(1_200_000_000), Some(100_000_000)), ["U3-H11"]);
    assert_eq!(remote_wake(true, None, None, Some(100_000_000)), ["U3-H11"]);
    assert_eq!(remote_wake(true, None, Some(200_000_000), Some(600_000_000)), ["U3-H11"]);
    assert_eq!(remote_wake(true, None, Some(200_000_000), None), ["U3-H11"]);
}

#[test]
fn the_ldm_link_delay_is_in_the_regenerated_itp_from_the_second_exchange_on() {
    // a round trip of 400 ns is a Link Delay of 200 ns = 25 units after the second TS Response; 100 ns in the hub = 12 units, wHubDelay 50 units: Delta 1000 + 25 + 12 - 50
    assert!(itp_ldm(400, 2, 1000 + 25 + 12 - 50).is_empty());
    // after the first exchange only the nominal delay (0 at Gen 1) applies
    assert!(itp_ldm(400, 1, 1000 + 12 - 50).is_empty());
    // a hub that leaves the measured delay out of the ITP
    assert_eq!(itp_ldm(400, 2, 1000 + 12 - 50), ["U3-H5"]);
}

#[test]
fn eight_held_header_packets_and_an_immediate_route_for_the_free_port_are_clean() {
    assert!(header_buffer(8, 8, Some(100 * NS)).is_empty());
}

#[test]
fn fewer_than_eight_held_or_a_packet_for_the_free_port_held_up_is_u3_h13() {
    assert_eq!(header_buffer(5, 8, Some(100 * NS)), ["U3-H13"]);
    assert_eq!(header_buffer(8, 8, None), ["U3-H13"]);
}

#[test]
fn the_weighted_round_robin_order_is_clean_and_another_order_is_u3_h14() {
    // the order selectPacket() gives for weights 4, 8, 4 with every port holding four packets: the reference arbiter's own
    let mut a = usb3::ssp::UpArbiter::new(vec![4, 8, 4]);
    let mut left = [4u32; 3];
    let mut order = Vec::new();
    while left.iter().any(|&l| l > 0) {
        let cand: Vec<bool> = left.iter().map(|&l| l > 0).collect();
        let (p, _) = a.select(&[false; 3], &[false; 3], &cand).unwrap();
        left[p] -= 1;
        order.push(p);
    }
    assert!(ssp_arbitration(&order, false).is_empty(), "{order:?}");
    // plain round robin is not the weighted one
    assert_eq!(ssp_arbitration(&[0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 2], false), ["U3-H14"]);
}
