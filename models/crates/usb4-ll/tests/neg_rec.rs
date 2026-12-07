// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Gen 4 Link Recovery (USB4 4.4.7): the flow end to end, and rules U4L-R1 .. U4L-R3.
mod common;
use common::Pair;
use usb4_ll::line::*;
use usb4_ll::port::fault;
use usb4_ll::t::*;

fn cl0(p: &Pair) -> bool {
    let n = p.a.n_lanes();
    (0..n).all(|l| p.a.lane[l].st == AdapterState::Cl0 && p.b.lane[l].st == AdapterState::Cl0)
}

fn pair4(fa: u32, fb: u32) -> Pair {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
    }
    a.fault = fa;
    b.fault = fb;
    Pair::new(a, b)
}

fn to_cl0(p: &mut Pair) {
    assert!(p.run_until(cl0, 4 * MS), "{}", p.dump());
    p.run_until(|_| false, 30 * US);
    // the recovery timers of 1 ms and above run at tscale 5 (defined here): tRecoveryAbort is 2 ms, a Gen 4 training takes about 1 ms
    p.a.cfg.tscale = 5;
    p.b.cfg.tscale = 5;
    p.chk.cfg.tscale = 5;
}

#[test]
fn recovery_restarts_phase_4_and_returns_to_cl0_without_violations() {
    for from_a in [true, false] {
        let mut p = pair4(0, 0);
        to_cl0(&mut p);
        if from_a {
            p.a.cfg.ll.initiate_gen4_recovery = true;
        } else {
            p.b.cfg.ll.initiate_gen4_recovery = true;
        }
        let r = p.run_until(|p| p.a.recoveries == 1 && p.b.recoveries == 1 && cl0(p), 6 * MS);
        assert!(r, "{}", p.dump());
        p.run_until(|_| false, 60 * US);
        p.chk.finish(p.t);
        assert!(p.chk.violations().is_empty(), "{}", p.violations());
        assert!(p.a.err_log.is_empty() && p.b.err_log.is_empty());
    }
}

#[test]
fn both_ports_initiate_at_once() {
    let mut p = pair4(0, 0);
    to_cl0(&mut p);
    p.a.cfg.ll.initiate_gen4_recovery = true;
    p.b.cfg.ll.initiate_gen4_recovery = true;
    assert!(p.run_until(|p| p.a.recoveries == 1 && p.b.recoveries == 1 && cl0(p), 6 * MS), "{}", p.dump());
    p.chk.finish(p.t);
    assert!(p.chk.violations().is_empty(), "{}", p.violations());
}

#[test]
fn recovery_disabled_gives_a_disconnect() {
    let mut p = pair4(0, 0);
    to_cl0(&mut p);
    p.a.cfg.ll.enable_gen4_recovery = false;
    p.a.cfg.ll.initiate_gen4_recovery = true;
    p.run_until(|_| false, 200 * US);
    assert_eq!(p.a.phase, usb4_ll::port::Phase::Disconnecting, "{}", p.dump());
}

fn recover_with(fa: u32, fb: u32, ms: u64) -> Pair {
    let mut p = pair4(fa, fb);
    to_cl0(&mut p);
    p.a.cfg.ll.initiate_gen4_recovery = true;
    p.run_until(|_| false, ms * MS);
    p.chk.finish(p.t);
    p
}

#[test]
fn r1_the_response_comes_late() {
    let p = recover_with(0, fault::REC_SLOW_RESP, 1);
    assert_eq!(p.chk.rule_ids().into_iter().collect::<Vec<_>>(), vec!["U4L-R1"], "{}", p.violations());
}

#[test]
fn r1_the_transmitter_goes_off_late() {
    let p = recover_with(0, fault::REC_TXOFF_LATE, 1);
    assert_eq!(p.chk.rule_ids().into_iter().collect::<Vec<_>>(), vec!["U4L-R1"], "{}", p.violations());
}

#[test]
fn r2_no_disconnect_when_the_link_does_not_come_back() {
    // B never restarts; A (which should give up after tRecoveryAbort) does not disconnect
    let p = recover_with(fault::REC_NO_ABORT, fault::REC_STALL, 3);
    assert_eq!(p.chk.rule_ids().into_iter().collect::<Vec<_>>(), vec!["U4L-R2"], "{}", p.violations());
}

#[test]
fn r2_the_abort_disconnects_when_it_is_taken() {
    let p = recover_with(0, fault::REC_STALL, 3);
    assert!(p.chk.violations().is_empty(), "{}", p.violations());
    assert_eq!(p.a.phase, usb4_ll::port::Phase::Disconnecting, "{}", p.dump());
}

#[test]
fn r3_elt_recovery_on_a_gen_3_link() {
    let (mut a, b) = Pair::default_cfgs(20);
    a.lanes = 1;
    let mut b = b;
    b.lanes = 1;
    let mut p = Pair::new(a, b);
    assert!(p.run_until(|p| p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0, 4 * MS), "{}", p.dump());
    p.a.send_elt_recovery_unchecked();
    p.run_until(|_| false, 100 * US);
    p.chk.finish(p.t);
    assert!(p.chk.rule_ids().contains("U4L-R3"), "{:?}", p.chk.rule_ids());
}
