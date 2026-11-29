// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The dual-lane layer (`usb3::lanes`): a healthy x2 stream is clean at every legal skew (Table 6-34: up to 6400 ps = 3.2 symbols) and the lane rules are quiet.

mod lanesneg;

use lanesneg::*;
use usb3::lanes::*;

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
