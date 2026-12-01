// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Gen 4 Lane Initialization: LFPS handshake, TS1 .. TS4, scrambling and RS-FEC in CL0.
mod common;
use common::Pair;
use usb4_ll::line::*;
use usb4_ll::t::*;

fn cl0(p: &Pair) -> bool {
    let n = p.a.n_lanes();
    (0..n).all(|l| p.a.lane[l].st == AdapterState::Cl0 && p.b.lane[l].st == AdapterState::Cl0)
}

#[test]
fn gen4_two_lanes_reach_cl0() {
    let (mut a, mut b) = Pair::default_cfgs(100);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
    }
    let mut p = Pair::new(a, b);
    assert!(p.run_until(cl0, 3 * MS), "{}", p.dump());
    p.run_until(|_| false, 20 * US);
    let ok = |v: &Vec<u8>| v.len() > 400 && v.chunks(4).all(|c| c == [8, 1, 0, 0x11] || c.len() < 4);
    assert!(ok(&p.a.tl_rx), "{:?}\n{}", &p.a.tl_rx[..16.min(p.a.tl_rx.len())], p.dump());
    assert!(ok(&p.b.tl_rx));
    assert!(p.a.err_log.is_empty() && p.b.err_log.is_empty(), "{:?}", p.a.err_log);
}

#[test]
fn gen4_single_lane_reaches_cl0() {
    let (mut a, mut b) = Pair::default_cfgs(100);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
        c.lanes = 1;
    }
    let mut p = Pair::new(a, b);
    // Gen 4 needs both lanes enabled (Table 4-30): a single-lane pair falls back to Gen 3
    assert!(p.run_until(|p| p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0, 3 * MS), "{}", p.dump());
    assert_eq!(p.a.gn, Gen::G3);
}
