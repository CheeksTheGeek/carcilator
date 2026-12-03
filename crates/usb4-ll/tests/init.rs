// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Lane Initialization and training between two reference Ports.
mod common;
use common::Pair;
use usb4_ll::line::*;
use usb4_ll::t::*;

fn both_cl0(p: &Pair) -> bool {
    p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0
}

fn bonded(p: &Pair) -> bool {
    p.a.bonded && p.b.bonded
}

fn idle_only(v: &[u8]) -> bool {
    v.len() > 100 && v.chunks(4).all(|c| c == [8, 1, 0, 0x11] || c.len() < 4)
}

#[test]
fn gen3_single_lane_trains_to_cl0() {
    for fec in [false, true] {
        let (mut a, mut b) = Pair::default_cfgs(100);
        a.lanes = 1;
        b.lanes = 1;
        a.rsfec3 = fec;
        b.rsfec3 = fec;
        let mut p = Pair::new(a, b);
        assert!(p.run_until(both_cl0, 100 * MS), "fec={fec}\n{}", p.dump());
        p.run_until(|_| false, 20 * US);
        assert!(idle_only(&p.a.tl_rx), "fec={fec}");
        assert!(idle_only(&p.b.tl_rx), "fec={fec}");
    }
}

#[test]
fn gen3_two_lanes_bond() {
    for fec in [false, true] {
        let (mut a, mut b) = Pair::default_cfgs(100);
        a.rsfec3 = fec;
        b.rsfec3 = fec;
        a.ll.lane_bonding = true;
        let mut p = Pair::new(a, b);
        assert!(p.run_until(bonded, 100 * MS), "fec={fec}\n{}", p.dump());
        p.run_until(|_| false, 30 * US);
        assert!(idle_only(&p.a.tl_rx), "fec={fec} {:?}", &p.a.tl_rx[..16.min(p.a.tl_rx.len())]);
        assert!(idle_only(&p.b.tl_rx), "fec={fec}");
    }
}

#[test]
fn gen2_trains_and_bonds() {
    for fec in [false, true] {
        let (mut a, mut b) = Pair::default_cfgs(100);
        a.gen3 = false;
        b.gen3 = false;
        a.rsfec2 = fec;
        b.rsfec2 = fec;
        a.ll.lane_bonding = true;
        let mut p = Pair::new(a, b);
        assert!(p.run_until(bonded, 100 * MS), "fec={fec}\n{}", p.dump());
        p.run_until(|_| false, 30 * US);
        assert!(idle_only(&p.a.tl_rx), "fec={fec}");
    }
}
