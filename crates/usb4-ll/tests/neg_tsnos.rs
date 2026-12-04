// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Negative tests of the Time Sync Notification rules: a fault in one Port, the checker must report exactly the rule of the fault.
mod common;
use common::Pair;
use std::collections::BTreeSet;
use usb4_ll::line::AdapterState;
use usb4_ll::port::{fault, Cfg};
use usb4_ll::t::*;

fn run(gen4: bool, fec: bool, f: u32) -> BTreeSet<&'static str> {
    let (mut a, mut b): (Cfg, Cfg) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.lanes = 2;
        c.gen4 = gen4;
        c.cable_gen4 = gen4;
        c.rsfec2 = fec;
        c.rsfec3 = fec;
    }
    a.ll.lane_bonding = true;
    a.tsnos_every = Some(7 * US);
    a.fault = f;
    let mut p = Pair::new(a, b);
    p.chk.cfg.tl_idle_only = false;
    assert!(p.run_until(|p| p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0 && (gen4 || (p.a.bonded && p.b.bonded)), 150 * MS), "no CL0");
    p.run_until(|_| false, 60 * US);
    p.chk.finish(p.t);
    p.chk.rule_ids()
}

#[test]
fn m1_gen3_tsnos_on_one_lane_of_a_symmetric_link() {
    for fec in [false, true] {
        assert_eq!(run(false, fec, fault::TSNOS_LANE1_MISSING), BTreeSet::from(["U4L-M1"]), "fec={fec}");
    }
}

#[test]
fn m2_gen4_tsnos_count() {
    assert_eq!(run(true, true, fault::TSNOS_FEW), BTreeSet::from(["U4L-M2"]));
}

#[test]
fn m2_gen4_symbols_delay_above_1000() {
    assert_eq!(run(true, true, fault::TSNOS_DELAY_BIG), BTreeSet::from(["U4L-M2"]));
}

#[test]
fn m2_gen4_symbols_delay_differs_within_a_block() {
    assert_eq!(run(true, true, fault::TSNOS_DELAY_VARIES), BTreeSet::from(["U4L-M2"]));
}

#[test]
fn a_correct_port_reports_nothing() {
    for (gen4, fec) in [(false, false), (false, true), (true, true)] {
        assert!(run(gen4, fec, 0).is_empty(), "gen4={gen4} fec={fec}");
    }
}
