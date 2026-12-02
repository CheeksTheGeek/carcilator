// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! CL0s / CL1 / CL2 entry and exit at Gen 2 / Gen 3 between two reference Ports.
mod common;
use common::Pair;
use usb4_ll::line::*;
use usb4_ll::t::*;

fn cfgs(fec: bool, cl2: bool, cl1: bool, cl0s: bool) -> (usb4_ll::port::Cfg, usb4_ll::port::Cfg) {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.lanes = 1;
        c.rsfec3 = fec;
        c.ll.cl2_enable = cl2;
        c.ll.cl1_enable = cl1;
        c.ll.cl0s_enable = cl0s;
    }
    a.clx_delay = Some(20 * US);
    a.clx_exit_delay = Some(30 * US);
    (a, b)
}

fn run_clx(fec: bool, cl2: bool, cl1: bool, cl0s: bool, name: &str) -> Pair {
    let (a, b) = cfgs(fec, cl2, cl1, cl0s);
    let mut p = Pair::new(a, b);
    assert!(p.run_until(|p| p.a.clx.exited >= 1 && p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0 && !p.a.tl_rx.is_empty(), 80 * MS), "{name}: no exit\n{}", p.dump());
    p.run_until(|_| false, 30 * US);
    p
}

#[test]
fn cl1_entry_and_exit() {
    for fec in [false, true] {
        let p = run_clx(fec, false, true, false, &format!("cl1 fec={fec}"));
        assert!(p.a.clx.entered >= 1 && p.b.clx.entered >= 1);
        assert!(p.chk.violations().is_empty(), "{}", p.violations());
    }
}

#[test]
fn cl2_entry_and_exit() {
    for fec in [false, true] {
        let p = run_clx(fec, true, true, false, &format!("cl2 fec={fec}"));
        assert!(p.a.clx.entered >= 1 && p.b.clx.entered >= 1);
        assert!(p.chk.violations().is_empty(), "{}", p.violations());
    }
}

#[test]
fn cl0s_entry_and_exit() {
    for fec in [false, true] {
        let (mut a, mut b) = cfgs(fec, false, false, true);
        a.ll.cl1_enable = false;
        b.ll.cl1_enable = false;
        a.clx_exit_delay = Some(30 * US);
        let mut p = Pair::new(a, b);
        assert!(p.run_until(|p| p.a.clx.exited >= 1 && p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0, 6 * MS), "cl0s fec={fec}\n{}", p.dump());
        p.run_until(|_| false, 30 * US);
        assert!(p.a.clx.entered >= 1);
        assert!(p.chk.violations().is_empty(), "{}", p.violations());
    }
}

#[test]
fn clx_exit_from_the_other_side_and_bonded() {
    let (mut a, mut b) = cfgs(true, true, true, false);
    a.lanes = 2;
    b.lanes = 2;
    a.ll.lane_bonding = true;
    a.clx_exit_delay = None;
    b.clx_exit_delay = Some(30 * US);
    let mut p = Pair::new(a, b);
    assert!(p.run_until(|p| p.b.clx.exited >= 1 && p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0 && p.a.lane[1].st == AdapterState::Cl0, 80 * MS), "{}", p.dump());
    p.run_until(|_| false, 30 * US);
    assert!(p.chk.violations().is_empty(), "{}", p.violations());
}
