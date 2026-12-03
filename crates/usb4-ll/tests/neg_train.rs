// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::single_element_loop, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Lane skew and the Gen 2 / Gen 3 training timers (USB4 4.2.1.3.3, 4.4.2 Table 4-67, 4.4.4; CTS TD 4.020, 4.032, 4.033, 4.042, 4.043): rules U4L-D1 .. U4L-D4, each with its
//! negative test and the clean flow it protects.
mod common;
use common::Pair;
use usb4_ll::line::*;
use usb4_ll::port::fault;
use usb4_ll::t::*;

fn cfgs(g: Gen, lanes: usize, fec: bool, tscale: u64) -> (usb4_ll::port::Cfg, usb4_ll::port::Cfg) {
    let (mut a, mut b) = Pair::default_cfgs(tscale);
    for c in [&mut a, &mut b] {
        c.lanes = lanes;
        c.gen3 = g != Gen::G2;
        c.gen4 = g == Gen::G4;
        c.cable_gen4 = g == Gen::G4;
        c.rsfec2 = fec;
        c.rsfec3 = fec;
    }
    a.ll.lane_bonding = lanes == 2;
    (a, b)
}

fn up(p: &Pair) -> bool {
    let n = p.a.n_lanes();
    (0..n).all(|l| p.a.lane[l].st == AdapterState::Cl0 && p.b.lane[l].st == AdapterState::Cl0) && (n == 1 || p.a.gn == Gen::G4 || (p.a.bonded && p.b.bonded))
}

fn ids(p: &Pair) -> Vec<&'static str> {
    p.chk.rule_ids().into_iter().collect()
}

// ---- U4L-D1 transmit skew --------------------------------------------------------------------------------------------------------------------------

#[test]
fn d1_a_transmitter_whose_lanes_are_27_ns_apart() {
    for (g, fec) in [(Gen::G2, true), (Gen::G3, false), (Gen::G3, true), (Gen::G4, true)] {
        let (mut a, b) = cfgs(g, 2, fec, 20);
        a.fault = fault::TX_SKEW;
        let mut p = Pair::new(a, b);
        p.run_until(up, 100 * MS);
        p.run_until(|_| false, 200 * US);
        p.chk.finish(p.t);
        assert_eq!(ids(&p), vec!["U4L-D1"], "{g:?} fec={fec}\n{}", p.violations());
    }
}

#[test]
fn d1_no_skew_on_a_clean_link() {
    for (g, fec) in [(Gen::G2, false), (Gen::G2, true), (Gen::G3, false), (Gen::G3, true), (Gen::G4, true)] {
        let (a, b) = cfgs(g, 2, fec, 20);
        let mut p = Pair::new(a, b);
        assert!(p.run_until(up, 100 * MS), "{g:?} fec={fec}\n{}", p.dump());
        p.run_until(|_| false, 200 * US);
        p.chk.finish(p.t);
        assert!(p.chk.violations().is_empty(), "{g:?} fec={fec}\n{}", p.violations());
        assert_eq!(p.a.max_skew_ps.max(p.b.max_skew_ps), 0);
    }
}

// ---- U4L-D2 a restart without a cause --------------------------------------------------------------------------------------------------------------

#[test]
fn d2_a_receiver_that_cannot_hold_the_skew_the_specification_requires() {
    // a de-skew buffer of 20 ns against a line skew of 33 ns (5 units of 6.6 ns, below the 44 ns of Table 3-9): Training restarts for no cause
    for (g, fec) in [(Gen::G2, false), (Gen::G3, true)] {
        let (mut a, b) = cfgs(g, 2, fec, 20);
        a.fault = fault::DESKEW_SMALL;
        let mut p = Pair::new(a, b);
        p.skew[0].set([0, 5, 0]);
        p.skew[1].set([0, 5, 0]);
        p.run_until(|p| p.a.dbe_count > 0, 100 * MS);
        p.run_until(|_| false, 100 * US);
        p.chk.finish(p.t);
        assert!(p.a.dbe_count > 0, "{g:?}: the faulty Port did not restart\n{}", p.dump());
        assert_eq!(ids(&p), vec!["U4L-D2"], "{g:?} fec={fec}\n{}", p.violations());
    }
}

#[test]
fn d2_gen_4_link_recovery_for_a_skew_within_the_tolerance() {
    let (mut a, b) = cfgs(Gen::G4, 2, true, 20);
    a.fault = fault::DESKEW_SMALL;
    let mut p = Pair::new(a, b);
    p.skew[0].set([0, 30, 0]);
    p.skew[1].set([0, 30, 0]);
    p.chk.cfg.recovery_expected = false;
    p.run_until(|p| p.a.dbe_count > 0, 100 * MS);
    p.run_until(|_| false, 400 * US);
    p.chk.finish(p.t);
    assert!(p.a.dbe_count > 0, "{}", p.dump());
    assert_eq!(ids(&p), vec!["U4L-D2"], "{}", p.violations());
}

#[test]
fn d2_a_line_error_is_a_cause_for_a_restart() {
    // one illegal sync header on the line (injected after the checker's observation point): the Port restarts Training, the checker sees a cause
    let (a, b) = cfgs(Gen::G3, 1, false, 20);
    let mut p = Pair::new(a, b);
    assert!(p.run_until(up, 100 * MS));
    p.run_until(|_| false, 50 * US);
    let mut done = false;
    p.line_tap = Some(Box::new(move |_t, dir, pins| {
        if dir == 1 && !done && pins.lane[0].kind == Kind::Blk {
            done = true;
            pins.lane[0].s = 0b0000;
            return true;
        }
        false
    }));
    assert!(p.run_until(|p| p.a.err_log.contains(&LlErr::Ale), 1 * MS), "{}", p.dump());
    p.run_until(|_| false, 20 * US);
    p.chk.finish(p.t);
    assert!(p.chk.violations().is_empty(), "{}", p.violations());
}

// ---- U4L-D3 / U4L-D4 training timers ---------------------------------------------------------------------------------------------------------------

fn stalled(fa: u32, fb: u32) -> Pair {
    let (mut a, mut b) = cfgs(Gen::G3, 1, false, 25);
    a.fault = fa;
    b.fault = fb;
    Pair::new(a, b)
}

#[test]
fn d3_both_ports_disconnect_after_tTrainingAbort1_when_the_link_does_not_train() {
    // B never leaves Training.TS1, so A waits in TS2 forever: tTrainingAbort1 (1 s / 25) after Training began from CLd both Ports drive SBTX low
    let mut p = stalled(0, fault::TRAIN_STALL_TS1);
    p.run_until(|p| p.a.disconnects > 0 && p.b.disconnects > 0, 60 * MS);
    p.run_until(|_| false, 200 * US);
    p.chk.finish(p.t);
    assert!(p.a.disconnects > 0 && p.b.disconnects > 0, "no Disconnect\n{}", p.dump());
    assert!(p.chk.violations().is_empty(), "{}", p.violations());
}

#[test]
fn d3_a_disconnect_before_tTrainingAbort1() {
    let mut p = stalled(fault::ABORT_EARLY, fault::TRAIN_STALL_TS1);
    p.run_until(|p| p.a.disconnects > 0 && p.b.disconnects > 0, 60 * MS);
    p.run_until(|_| false, 200 * US);
    p.chk.finish(p.t);
    assert_eq!(ids(&p), vec!["U4L-D3"], "{}", p.violations());
}

#[test]
fn d3_no_disconnect_at_all() {
    let mut p = stalled(fault::NO_ABORT, fault::TRAIN_STALL_TS1);
    p.run_until(|_| false, 64 * MS);
    p.chk.finish(p.t);
    assert_eq!(ids(&p), vec!["U4L-D3"], "{}", p.violations());
}

fn cl0_then_stall(fa: u32, fb: u32) -> Pair {
    let mut p = stalled(fa, fb);
    assert!(p.run_until(up, 100 * MS), "{}", p.dump());
    p.run_until(|_| false, 50 * US);
    // one illegal sync header on the line toward A: A goes to Training, B follows on A's SLOS
    let mut done = false;
    p.line_tap = Some(Box::new(move |_t, dir, pins| {
        if dir == 1 && !done && pins.lane[0].kind == Kind::Blk {
            done = true;
            pins.lane[0].s = 0b0000;
            return true;
        }
        false
    }));
    p
}

#[test]
fn d4_timeout_error_restarts_training_and_the_link_recovers() {
    // B stalls in TS1 after the restart until its Timeout Error (tTrainingError 490 us): the Timeout Error returns both Adapters to LOCK1 and the Link comes back to CL0
    let mut p = cl0_then_stall(0, fault::TRAIN_STALL_ONCE);
    assert!(p.run_until(|p| p.b.te_count > 0, 5 * MS), "no Timeout Error\n{}", p.dump());
    assert!(p.run_until(up, 5 * MS), "no recovery\n{}", p.dump());
    p.run_until(|_| false, 50 * US);
    p.chk.finish(p.t);
    assert!(p.b.err_log.contains(&LlErr::Te) && p.b.events.iter().any(|e| *e == LlEvent::ErrLink(LlErr::Te)));
    assert!(p.chk.violations().is_empty(), "{}", p.violations());
    assert_eq!(p.a.disconnects + p.b.disconnects, 0);
}

#[test]
fn d4_no_timeout_error() {
    // B stays in TS1 and never raises a Timeout Error: it neither reaches CL0 nor returns to LOCK1 within tTrainingError
    let mut p = cl0_then_stall(0, fault::STALL_NO_TE);
    p.run_until(|_| false, 3 * MS);
    p.chk.finish(p.t);
    assert_eq!(ids(&p), vec!["U4L-D4"], "{}", p.violations());
    assert_eq!(p.b.te_count, 0);
}
