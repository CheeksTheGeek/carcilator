// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! An intended Disconnect (SBTX low for tDisconnectTx): the partner sees it on SBRX, both Ports start Lane Initialization again, the Link trains again and carries data, and the Link
//! checker (told that the Disconnect is intended) starts over without a violation.
mod common;
use common::traffic::Traffic;
use common::Pair;
use usb4_ll::line::AdapterState;
use usb4_ll::t::*;

fn run(gen4: bool, lanes: usize, fec: bool, from_dfp: bool) {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.lanes = lanes;
        c.gen4 = gen4;
        c.cable_gen4 = gen4;
        c.rsfec2 = fec;
        c.rsfec3 = fec;
        c.reconnect = true;
    }
    a.ll.lane_bonding = lanes == 2;
    let mut p = Pair::new(a, b);
    p.chk.cfg.tl_idle_only = false;
    p.chk.cfg.reconnect = true;
    let up = |p: &Pair| p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0 && (lanes == 1 || gen4 || (p.a.bonded && p.b.bonded));
    assert!(p.run_until(up, 150 * MS), "no CL0\n{}", p.dump());
    let mut t = Traffic::new();
    t.run(&mut p, 2, 3 * US, 50 * US);
    if from_dfp {
        p.a.disconnect();
    } else {
        p.b.disconnect();
    }
    // the Disconnect lasts 50 ms / 20, the Link then trains again
    assert!(p.run_until(|p| p.a.reconnects >= 1 && p.b.reconnects >= 1, 20 * MS), "no reconnect\n{}", p.dump().lines().rev().take(12).collect::<Vec<_>>().join("\n"));
    assert!(p.run_until(up, 150 * MS), "no CL0 after the Disconnect\n{}", p.dump().lines().rev().take(12).collect::<Vec<_>>().join("\n"));
    let mut t2 = Traffic::new();
    t2.run(&mut p, 2, 3 * US, 100 * US);
    assert!(t2.ab.got > 10 && t2.ba.got > 10, "no data after the reconnect: {} {}", t2.ab.got, t2.ba.got);
    assert!(t2.verdict(64).is_ok(), "{:?}", t2.verdict(64));
    assert!(p.chk.violations().is_empty(), "{}\n{}", p.violations().lines().take(6).collect::<Vec<_>>().join("\n"), p.dump().lines().filter(|l| l.contains("Disconnect") || l.contains("phase")).collect::<Vec<_>>().join("\n"));
    assert_eq!(p.chk.disconnects, 1);
}

#[test]
fn gen3_bonded_link_retrains_after_an_intended_disconnect() {
    run(false, 2, true, true);
    run(false, 2, true, false);
}

#[test]
fn gen3_single_lane_and_gen4_retrain_after_an_intended_disconnect() {
    run(false, 1, false, true);
    run(true, 2, true, true);
}
