// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Standard Package width degrade with traffic (UCIe 4.0 4.5.3.3.6, Table 4-9): a stuck lane in either direction (or both) degrades the link to x8, the flits flow at x8 in both
//! directions and the checker (UC-LN1 / LN3, flit CRC, sequence rules) stays quiet; the lane map codes decide the widths (`Phy::degrade_decide`).

mod common;
use common::*;
use ucie::d2d::Adapter;
use ucie::link::Link;
use ucie::pins::{Geometry, Level};

fn run(stuck_a: Option<usize>, stuck_b: Option<usize>, fmt: u8) -> (Link, Run) {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    if let Some(p) = stuck_a {
        l.a_to_b.stuck.push((p, Level::Hi));
    }
    if let Some(p) = stuck_b {
        l.b_to_a.stuck.push((p, Level::Hi));
    }
    l.ada = Some(Adapter::with_format(120, fmt));
    l.adb = Some(Adapter::with_format(120, fmt));
    let r = run_checked_ad(&mut l, 8_000_000, 120);
    (l, r)
}

#[test]
fn a_failed_lane_in_either_direction_degrades_both_directions_and_the_flits_flow() {
    let hi: Vec<usize> = (8..16).collect();
    let lo: Vec<usize> = (0..8).collect();
    // (stuck lane of A's Transmitter, of B's Transmitter, functional lanes of A's Tx / Rx and of B's Tx / Rx)
    type Case<'a> = (Option<usize>, Option<usize>, &'a Vec<usize>, &'a Vec<usize>, &'a Vec<usize>, &'a Vec<usize>);
    let cases: [Case; 3] = [
        (Some(3), None, &hi, &hi, &hi, &hi),
        (None, Some(12), &lo, &lo, &lo, &lo),
        (Some(2), Some(13), &hi, &lo, &lo, &hi),
    ];
    for (sa, sb, atx, arx, btx, brx) in cases {
        for fmt in [3u8, 2] {
            let (l, r) = run(sa, sb, fmt);
            assert!(r.reached && r.ids.is_empty(), "{sa:?} {sb:?} format {fmt}: reached {} {:?}\n{}", r.reached, r.ids, r.text);
            assert_eq!((&l.a.mbtx.map.functional, &l.a.mbrx.functional, &l.b.mbtx.map.functional, &l.b.mbrx.functional), (atx, arx, btx, brx), "{sa:?} {sb:?}");
            let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
            assert_eq!((a.cnt.payload_rx_ok, b.cnt.payload_rx_ok, a.cnt.payload_bad, b.cnt.payload_bad), (120, 120, 0, 0));
        }
    }
}
