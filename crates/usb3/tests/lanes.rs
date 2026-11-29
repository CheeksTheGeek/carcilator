// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The dual-lane layer (`usb3::lanes`): a healthy x2 stream is clean at every legal skew (Table 6-34: up to 6400 ps = 3.2 symbols) and the lane rules are quiet.

mod lanesneg;

use lanesneg::*;
use usb3::Rule;
use usb3::lanes::*;
use usb3::lanes2::*;

#[test]
fn a_healthy_x2_stream_is_clean_up_to_the_skew_limit() {
    for skew in 0..=3 {
        let mut tx = LaneTx::new();
        let mut chk = LaneCheck::new();
        healthy(&mut tx);
        run(&mut tx, 60, skew, &mut chk);
        assert_eq!(chk.rule_set(), Vec::<&str>::new(), "skew {skew}: {:?}", chk.v);
        assert!(chk.rx.aligned());
    }
}

#[test]
fn configuration_lane_lfps_on_lane_0_is_clean() {
    let mut chk = LaneCheck::new();
    chk.lfps(0, 1000);
    assert_eq!(chk.rule_set(), Vec::<&str>::new());
}

#[test]
fn a_healthy_gen2_x2_stream_is_clean_up_to_the_skew_limit() {
    // Table 6-34: 6400 ps at the receiver input = 7.76 lane ticks of 825 ps: 7 ticks (5775 ps) are legal, 8 (6600 ps) are not (`U3-W1` negative)
    for skew in 0..=7 {
        let mut tx = LaneTx2::new();
        let mut chk = LaneCheck2::new();
        healthy2(&mut tx);
        run2(&mut tx, 200, skew, &mut chk);
        assert_eq!(chk.rule_set(), Vec::<&str>::new(), "skew {skew}: {:?}", chk.v);
        assert!(chk.rx.aligned());
    }
}

#[test]
fn the_gen2_x2_forms_of_the_lane_rules_each_report_their_own_id() {
    for (rule, id) in [(Rule::LaneSkew, "U3-W1"), (Rule::OsLanes, "U3-W2"), (Rule::LaneSeed, "U3-W3"), (Rule::ConfigLane, "U3-W4"), (Rule::LaneHeader, "U3-W5")] {
        assert_eq!(neg_rule2(rule), vec![id], "{rule:?}");
    }
}
