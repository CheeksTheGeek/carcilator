// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Two Rust modules train over the channel: sideband initialization, MBINIT, MBTRAIN, LINKINIT.

use ucie::link::Link;
use ucie::phy::*;
use ucie::pins::Geometry;
use ucie::seq_table::*;

fn cfgs(g: Geometry) -> (PhyCfg, PhyCfg) {
    (PhyCfg::new(g, 20_000), PhyCfg::new(g, 20_000))
}

fn go(l: &mut Link) -> bool {
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    l.run_until(4_000_000, |l| l.a.st == S_ACTIVE && l.b.st == S_ACTIVE)
}

#[test]
fn reversed_board_is_detected_and_applied() {
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = Link::new(a, b, true);
    assert!(go(&mut l), "a={:x?}", &l.a.trace[l.a.trace.len().saturating_sub(12)..]);
    assert!(l.a.mbtx.map.reversed && l.b.mbtx.map.reversed);
}

#[test]
fn std16_with_a_failed_lane_degrades_to_x8() {
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = Link::new(a, b, false);
    l.a_to_b.stuck.push((3, ucie::pins::Level::Lo));
    assert!(go(&mut l), "a={:x?}", &l.a.trace[l.a.trace.len().saturating_sub(12)..]);
    assert_eq!(l.a.mbtx.map.functional, (8..16).collect::<Vec<_>>());
    assert_eq!(l.b.mbrx.functional, (8..16).collect::<Vec<_>>());
    // the link runs at x8 in both directions: the partner of the degraded Transmitter takes its width (`Phy::degrade_decide`)
    assert_eq!(l.b.mbtx.map.functional, (8..16).collect::<Vec<_>>());
    assert_eq!(l.a.mbrx.functional, (8..16).collect::<Vec<_>>());
}

#[test]
fn adv64_with_a_failed_lane_is_repaired() {
    let (a, b) = cfgs(Geometry::ADV64);
    let mut l = Link::new(a, b, false);
    l.a_to_b.stuck.push((5, ucie::pins::Level::Hi));
    assert!(go(&mut l), "a={:x?}", &l.a.trace[l.a.trace.len().saturating_sub(12)..]);
    assert_eq!(l.a.mbtx.map.bad, vec![5]);
}

#[test]
fn continuous_clock_and_8gt_are_negotiated() {
    let (mut a, mut b) = cfgs(Geometry::STD16);
    a.cont = true;
    b.cont = true;
    let mut l = Link::new(a, b, false);
    assert!(go(&mut l));
    assert!(l.a.cont_neg && l.a.rate == RATE_8);
}

#[test]
fn std16_trains_to_active() {
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = Link::new(a, b, false);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let ok = l.run_until(3_000_000, |l| l.a.st == S_ACTIVE && l.b.st == S_ACTIVE);
    assert!(ok, "did not reach ACTIVE: a={:02x} b={:02x} stats {:?} {:?}", l.a.st, l.b.st, l.a.stats, l.b.stats);
}
