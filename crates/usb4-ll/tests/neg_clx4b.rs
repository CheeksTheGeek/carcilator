// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::single_element_loop, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Gen 4 CL0s, the CL_OFF series, the CL0s exit and the CLx exit timers: rules U4L-H3 .. U4L-H10 (USB4 4.2.1.6.2.2, 4.2.1.6.5.1.2, 4.2.1.6.5.4, Table 4-73; CTS TD 4.102 .. 4.104,
//! 4.110, 4.115). Every fault run reports exactly its own rule.
mod common;
use common::{gen4_lp, Pair};
use std::cell::Cell;
use std::rc::Rc;
use usb4_ll::line::*;
use usb4_ll::port::{fault, C4St};
use usb4_ll::t::*;

fn ids(p: &Pair) -> Vec<&'static str> {
    p.chk.rule_ids().into_iter().collect()
}

fn cl0(p: &Pair) -> bool {
    (0..p.a.n_lanes()).all(|l| p.a.lane[l].st == AdapterState::Cl0 && p.b.lane[l].st == AdapterState::Cl0)
}

fn cl0s_exit_run(fa: u32, fb: u32) -> Pair {
    let mut p = gen4_lp(Some(20 * US), Some(if fa == fault::CL0S_LFPS_EARLY { 150 * NS } else { 30 * US }), None, fa, fb);
    p.run_until(|p| p.a.c4_cl0s_out >= 1 && p.b.c4_cl0s_out >= 1 && cl0(p), 9 * MS);
    p.run_until(|_| false, 5 * US);
    p.chk.finish(p.t);
    p
}

#[test]
fn h3_the_cl_off_series_repeats_index_0() {
    let mut p = gen4_lp(Some(20 * US), None, None, fault::CLX4_BAD_INDEX, 0);
    p.a.cfg.retimers = 2;
    p.chk.cfg.retimers = 2;
    p.run_until(|p| matches!(p.a.c4, C4St::Cl0sTx { .. }), 9 * MS);
    p.run_until(|_| false, 2 * US);
    p.chk.finish(p.t);
    assert_eq!(ids(&p), vec!["U4L-H3"], "{}", p.violations());
}

#[test]
fn h4_lfps_before_tEnterLFPS1() {
    let p = cl0s_exit_run(fault::CL0S_LFPS_EARLY, 0);
    assert_eq!(ids(&p), vec!["U4L-H4"], "{}", p.violations());
}

#[test]
fn h5_16_cl0s_exit_ordered_sets_instead_of_24() {
    let p = cl0s_exit_run(0, fault::X0S_OS_SHORT);
    assert_eq!(ids(&p), vec!["U4L-H5"], "{}", p.violations());
}

#[test]
fn h6_the_phase_01t_is_never_sent() {
    // the initiator waits in TS1 and tTrainingError ends the exit with a Link Recovery inside 480 us .. 700 us: the only violation is the missing CL0s_EXIT
    let mut p = gen4_lp(Some(20 * US), Some(30 * US), None, 0, fault::X0S_SKIP_PHASE);
    p.run_until(|p| p.a.recoveries >= 1 && cl0(p), 10 * MS);
    p.run_until(|_| false, 5 * US);
    p.chk.finish(p.t);
    assert_eq!(ids(&p), vec!["U4L-H6"], "{}\n{}", p.violations(), p.dump());
    assert!(p.a.exit_to >= 1, "the Timeout Error of the exit");
}

#[test]
fn h6_the_first_cl0s_exit_comes_20_us_late() {
    let p = cl0s_exit_run(0, fault::X0S_RESP_SLOW);
    assert_eq!(ids(&p), vec!["U4L-H6"], "{}", p.violations());
}

#[test]
fn h7_the_exit_lfps_goes_on_after_the_conditions_to_stop_hold() {
    let p = cl0s_exit_run(fault::X0S_LFPS_LATE, 0);
    assert_eq!(ids(&p), vec!["U4L-H7"], "{}", p.violations());
}

#[test]
fn h8_the_first_lfps_of_a_cl1_exit_response_comes_42_us_late() {
    let mut p = gen4_lp(Some(20 * US), Some(40 * US), Some(20 * US), 0, fault::CLX4_SLOW_WARMUP);
    p.a.cfg.ll.cl2_enable = false;
    p.b.cfg.ll.cl2_enable = false;
    p.run_until(|p| p.a.c4_exits >= 1 && p.b.c4_exits >= 1 && cl0(p), 10 * MS);
    p.run_until(|_| false, 5 * US);
    p.chk.finish(p.t);
    assert_eq!(ids(&p), vec!["U4L-H8"], "{}", p.violations());
}

#[test]
fn h9_ts2_is_sent_before_the_cl0s_exit_01t_arrived() {
    let p = cl0s_exit_run(fault::X0S_TS_EARLY, 0);
    assert_eq!(ids(&p), vec!["U4L-H9"], "{}", p.violations());
}

// ---- U4L-H10 -------------------------------------------------------------------------------------------------------------------------------------

/// A CL0s exit of A during which the line drops A's Sets toward B for 3 ms (the checker is told): B cannot answer, the exit stalls.
fn dropped_exit(fa: u32, fb: u32) -> Pair {
    let mut p = gen4_lp(Some(20 * US), Some(30 * US), None, fa, fb);
    assert!(p.run_until(|p| p.a.c4 == C4St::X0sInit, 9 * MS), "{}", p.dump());
    let until = Rc::new(Cell::new(p.t + 3 * MS));
    let u2 = until.clone();
    let mut once = false;
    p.line_tap = Some(Box::new(move |t, dir, pins| {
        if dir == 0 && t < u2.get() && pins.lane.iter().any(|w| w.kind == Kind::Set) {
            for w in pins.lane.iter_mut() {
                if w.kind == Kind::Set {
                    *w = Word::EI;
                }
            }
            let first = !once;
            once = true;
            return first;
        }
        false
    }));
    p
}

#[test]
fn h10_the_exit_that_does_not_reach_cl0_ends_in_a_link_recovery_between_480_and_700_us() {
    let mut p = dropped_exit(0, 0);
    let t0 = p.t;
    assert!(p.run_until(|p| p.a.exit_to >= 1, 2 * MS), "{}", p.dump());
    let dt = p.a.log.iter().find(|(_, m)| m.contains("tTrainingError expired")).map(|(t, _)| *t - t0).unwrap();
    assert!(dt + 40 * US >= T_TRAINING_ERROR_IMPL && dt <= T_TRAINING_ERROR_MAX, "the Port's timer fired {dt} ps after the exit");
    p.run_until(|p| p.a.recoveries >= 1 && p.b.recoveries >= 1 && cl0(p), 10 * MS);
    p.run_until(|_| false, 5 * US);
    p.chk.finish(p.t);
    assert!(p.chk.violations().is_empty(), "{}", p.violations());
}

#[test]
fn h10_link_recovery_after_300_us() {
    let mut p = dropped_exit(fault::TE_EARLY, 0);
    p.run_until(|p| p.a.exit_to >= 1, 2 * MS);
    p.run_until(|_| false, 60 * US);
    p.chk.finish(p.t);
    assert_eq!(ids(&p), vec!["U4L-H10"], "{}", p.violations());
}

#[test]
fn h10_no_link_recovery_by_700_us() {
    let mut p = dropped_exit(fault::TE_NEVER, fault::TE_NEVER);
    p.run_until(|_| false, 1 * MS);
    p.chk.finish(p.t);
    assert_eq!(ids(&p), vec!["U4L-H10"], "{}", p.violations());
}

#[test]
fn h10_a_cl1_exit_with_a_stalled_partner_ends_in_link_recovery_and_comes_back() {
    let mut p = gen4_lp(Some(20 * US), Some(40 * US), Some(20 * US), 0, fault::EXIT_STALL);
    assert!(p.run_until(|p| p.a.exit_to >= 1 || p.b.exit_to >= 1, 10 * MS), "{}", p.dump());
    assert!(p.run_until(|p| p.a.recoveries >= 1 && p.b.recoveries >= 1 && cl0(p), 10 * MS), "{}", p.dump());
    p.run_until(|_| false, 5 * US);
    p.chk.finish(p.t);
    assert!(p.chk.violations().is_empty(), "{}", p.violations());
}

#[test]
fn h10_a_cl1_exit_recovery_after_300_us() {
    let mut p = gen4_lp(Some(20 * US), Some(40 * US), Some(20 * US), fault::TE_EARLY, fault::EXIT_STALL);
    p.run_until(|p| p.a.exit_to >= 1, 10 * MS);
    p.run_until(|_| false, 60 * US);
    p.chk.finish(p.t);
    assert_eq!(ids(&p), vec!["U4L-H10"], "{}", p.violations());
}
