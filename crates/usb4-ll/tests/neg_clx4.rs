// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Gen 4 CL1 / CL2 entry and exit (USB4 4.2.1.6.2.2, 4.2.1.6.5.4) and rules U4L-H1, U4L-H2.
mod common;
use common::Pair;
use usb4_ll::line::*;
use usb4_ll::port::{fault, C4St};
use usb4_ll::t::*;

fn pair(cl2: bool, fa: u32) -> Pair {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
        c.ll.cl1_enable = true;
        c.ll.cl2_enable = cl2;
        c.clx_delay = Some(20 * US);
    }
    a.clx_exit_delay = Some(30 * US);
    a.fault = fa;
    Pair::new(a, b)
}

fn cl0(p: &Pair) -> bool {
    let n = p.a.n_lanes();
    (0..n).all(|l| p.a.lane[l].st == AdapterState::Cl0 && p.b.lane[l].st == AdapterState::Cl0)
}

#[test]
fn cl1_and_cl2_entry_and_exit_are_clean() {
    for cl2 in [false, true] {
        let mut p = pair(cl2, 0);
        assert!(p.run_until(|p| p.a.c4_entries >= 1 && p.b.c4_entries >= 1, 6 * MS), "cl2={cl2}\n{}", p.dump());
        let want = if cl2 { 2 } else { 1 };
        assert!(matches!(p.a.c4, C4St::Low { kind, .. } if kind == want), "{:?}", p.a.c4);
        assert!(p.run_until(|p| p.a.c4_exits >= 1 && p.b.c4_exits >= 1 && cl0(p), 6 * MS), "cl2={cl2} no exit\n{}", p.dump());
        p.run_until(|_| false, 60 * US);
        p.chk.finish(p.t);
        assert!(p.chk.violations().is_empty(), "cl2={cl2}\n{}", p.violations());
        assert!(p.a.err_log.is_empty() && p.b.err_log.is_empty());
    }
}

fn entry_only(fa: u32) -> Pair {
    let mut p = pair(true, fa);
    p.run_until(|p| p.a.c4_entries >= 1, 6 * MS);
    p.run_until(|_| false, 5 * US);
    p.chk.finish(p.t);
    p
}

#[test]
fn h1_one_cl_off_too_few() {
    let p = entry_only(fault::CLX4_FEW_OFF);
    assert_eq!(p.chk.rule_ids().into_iter().collect::<Vec<_>>(), vec!["U4L-H1"], "{}", p.violations());
}

#[test]
fn h2_the_transmitter_stays_on_after_the_last_cl_off() {
    let p = entry_only(fault::CLX4_TXOFF_LATE);
    assert_eq!(p.chk.rule_ids().into_iter().collect::<Vec<_>>(), vec!["U4L-H2"], "{}", p.violations());
}
