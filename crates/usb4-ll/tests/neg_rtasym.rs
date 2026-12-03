// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::single_element_loop, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! The Re-timers in an asymmetric transition (Re-Timer Specification 2.0, 4.4.1; USB4 4.2.2.5, 4.2.2.6): a Link with one and with two on-board Re-timers goes from Symmetric
//! to 3 receivers and back, each Re-timer shuts the switching lane down on its CL_OFF Index (U4L-X5), forwards the new lane's LFPS (U4L-X6, U4L-X10) and runs its own TS1 / TS2 and
//! clock switch on it (U4L-X7 .. X9). One faulty Re-timer per rule.
mod common;
use common::Pair;
use usb4_ll::lane_rt::rtfault;
use usb4_ll::line::*;
use usb4_ll::rt_one::ofault;
use usb4_ll::t::*;

fn pair(n: usize, faults: &[u32]) -> Pair {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
        c.cable_asym = true;
        c.asym3tx = true;
        c.asym3rx = true;
    }
    let mut p = Pair::new(a, b).with_retimers(Gen::G4, n, 3, faults);
    p.chk.cfg.cable_asym = true;
    p
}

fn link_up(p: &mut Pair) {
    assert!(p.run_until(|p| (0..2).all(|l| p.a.lane[l].st == AdapterState::Cl0 && p.b.lane[l].st == AdapterState::Cl0), 8 * MS), "{}", p.dump());
    p.run_until(|_| false, 100 * US);
}

/// `init` starts the flow; `to` is its target (2: three receivers, 0: Symmetric). Returns false when the transition did not finish.
fn transition(p: &mut Pair, a_initiates: bool, to: u8) -> bool {
    let partner_target = if to == 2 { 1 } else { 0 };
    let (i, r) = if a_initiates { (&mut p.a, &mut p.b) } else { (&mut p.b, &mut p.a) };
    i.cfg.ll.target_asym = to;
    r.cfg.ll.target_asym = partner_target;
    i.cfg.ll.start_asym_flow = true;
    let (da, db) = (p.a.asym_done, p.b.asym_done);
    let ok = p.run_until(|p| (p.a.asym_done > da && p.b.asym_done > db) || p.rtchk.iter().any(|c| !c.hits().is_empty()), 12 * MS);
    p.run_until(|_| false, 20 * US);
    ok && p.a.asym_done > da && p.b.asym_done > db
}

fn rt_ids(p: &Pair, i: usize) -> Vec<String> {
    p.rtchk[i].rule_ids().into_iter().map(|s| s.to_string()).collect()
}

#[test]
fn the_link_goes_asymmetric_and_back_through_one_and_two_retimers() {
    for n in [1usize, 2] {
        let mut p = pair(n, &[]);
        link_up(&mut p);
        assert!(transition(&mut p, true, 2), "retimers {n}: no transition to 3 receivers\n{}", p.dump());
        // A switched its Tx1 to a receiver: every Re-timer shut Lane 1 of the direction A to B down on its CL_OFF
        assert!((0..n).all(|i| p.rts[i].lane_is_off(0, 1)), "retimers {n}: Lane 1 of the direction A to B is off");
        assert!((0..n).all(|i| !p.rts[i].lane_is_off(1, 2)), "retimers {n}: the new lane is open");
        let (rx0, bx0) = (p.a.tl_rx.len(), p.b.tl_rx.len());
        p.run_until(|_| false, 5 * US);
        assert!(p.a.tl_rx.len() > rx0 && p.b.tl_rx.len() > bx0, "data flows through the Re-timers in both directions");
        assert!(transition(&mut p, false, 0), "retimers {n}: no transition back\n{}", p.dump());
        assert!((0..n).all(|i| !p.rts[i].lane_is_off(0, 1)), "retimers {n}: the lane that was off carries LFPS again");
        assert!((0..n).all(|i| p.rts[i].lane_is_off(1, 2)), "retimers {n}: Lane 2 of the direction B to A is off");
        assert!(transition(&mut p, false, 2), "retimers {n}: B to 3 receivers\n{}", p.dump());
        assert!(transition(&mut p, true, 0), "retimers {n}: back again\n{}", p.dump());
        p.chk.finish(p.t);
        assert!(p.chk.violations().is_empty(), "retimers {n}\n{}", p.violations());
        for i in 0..n {
            assert!(rt_ids(&p, i).is_empty(), "retimers {n} #{i}: {:?}", p.rtchk[i].hits());
        }
        // the Ports count an OSE where a Re-timer's clock switch changes the pseudo-random sequence of the Training Sequences they receive (optional, Table 4-67)
        assert!(p.a.err_log.iter().chain(p.b.err_log.iter()).all(|e| *e == LlErr::Ose), "{:?} {:?}", p.a.err_log, p.b.err_log);
        assert_eq!(p.a.disconnects + p.b.disconnects, 0);
    }
}

// ---- one defect in one Re-timer, exactly one rule ---------------------------------------------------------------------------------------------------

fn faulty(f: u32) -> Vec<String> {
    faulty_n(f, 1)
}

/// `n` Re-timers, the defect in the first.
fn faulty_n(f: u32, n: usize) -> Vec<String> {
    let mut p = pair(n, &[f, 0]);
    link_up(&mut p);
    transition(&mut p, true, 2);
    p.run_until(|_| false, 50 * US);
    rt_ids(&p, 0)
}

#[test]
fn x5_the_switching_lane_shuts_down_late() {
    // the CL_OFF run of the second Re-timer follows, so the late shutdown of the first is visible
    assert_eq!(faulty_n(rtfault::TX_OFF_LATE, 2), ["U4L-X5"]);
}

#[test]
fn x5_the_switching_lane_shuts_down_early() {
    assert_eq!(faulty(rtfault::TX_OFF_EARLY), ["U4L-X5"]);
}

#[test]
fn x6_the_new_lanes_lfps_is_forwarded_late() {
    assert_eq!(faulty(ofault::FWD_LATE), ["U4L-X6"]);
}

#[test]
fn x10_the_new_transmitter_sends_lfps_before_tactivatenewtx() {
    assert_eq!(faulty(ofault::LFPS_EARLY), ["U4L-X10"]);
}

/// The premature LFPS of the Re-timer makes the Port answer with CL0s_EXIT Ordered Sets before the responder's own LFPS: the Link checker follows the exit from what arrives at the Port
/// (`Checker::feed_arrival`), so only the Re-timer observer reports the defect (U4L-X10) and the Link checker stays quiet.
#[test]
fn x10_the_link_checker_follows_the_exit_from_the_arrival_view() {
    let mut p = pair(1, &[ofault::LFPS_EARLY, 0]);
    link_up(&mut p);
    transition(&mut p, true, 2);
    p.run_until(|_| false, 50 * US);
    p.chk.finish(p.t);
    assert_eq!(rt_ids(&p, 0), ["U4L-X10"]);
    assert!(p.chk.violations().is_empty(), "{}", p.violations());
}

#[test]
fn x7_the_new_lanes_lfps_stops_early() {
    assert_eq!(faulty(ofault::LFPS_SHORT), ["U4L-X7"]);
}

#[test]
fn x8_ts2_before_phase_01t_on_the_new_lane() {
    assert_eq!(faulty(ofault::TS2_EARLY), ["U4L-X8"]);
}

#[test]
fn x9_the_clock_switch_on_the_new_lane_starts_late() {
    assert_eq!(faulty(ofault::SWITCH_LATE), ["U4L-X9"]);
}
