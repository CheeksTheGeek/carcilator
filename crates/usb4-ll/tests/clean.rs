// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! A compliant link between two reference Ports raises no violation (every generation, with and without RS-FEC, single lane and bonded).
mod common;
use common::Pair;
use usb4_ll::line::*;
use usb4_ll::t::*;

fn run(mut p: Pair, cond: fn(&Pair) -> bool, max: u64, name: &str) {
    assert!(p.run_until(cond, max), "{name}: did not train\n{}", p.dump());
    p.run_until(|_| false, 30 * US);
    p.chk.finish(p.t);
    assert!(p.chk.violations().is_empty(), "{name}:\n{}", p.violations());
}

fn bonded(p: &Pair) -> bool {
    p.a.bonded && p.b.bonded
}

fn cl0_all(p: &Pair) -> bool {
    let n = p.a.n_lanes();
    (0..n).all(|l| p.a.lane[l].st == AdapterState::Cl0 && p.b.lane[l].st == AdapterState::Cl0)
}

#[test]
fn clean_gen3() {
    for (fec, lanes) in [(false, 1), (true, 1), (false, 2), (true, 2)] {
        let (mut a, mut b) = Pair::default_cfgs(20);
        for c in [&mut a, &mut b] {
            c.rsfec3 = fec;
            c.lanes = lanes;
        }
        a.ll.lane_bonding = true;
        run(Pair::new(a, b), if lanes == 2 { bonded } else { cl0_all }, 100 * MS, &format!("gen3 fec={fec} lanes={lanes}"));
    }
}

#[test]
fn clean_gen2() {
    for (fec, lanes) in [(false, 1), (true, 2)] {
        let (mut a, mut b) = Pair::default_cfgs(20);
        for c in [&mut a, &mut b] {
            c.gen3 = false;
            c.rsfec2 = fec;
            c.lanes = lanes;
        }
        a.ll.lane_bonding = true;
        run(Pair::new(a, b), if lanes == 2 { bonded } else { cl0_all }, 100 * MS, &format!("gen2 fec={fec} lanes={lanes}"));
    }
}

#[test]
fn clean_gen4() {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
    }
    run(Pair::new(a, b), cl0_all, 5 * MS, "gen4");
}
