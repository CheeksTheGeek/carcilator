// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::single_element_loop, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! The lane behaviour of on-board Re-timers (Re-Timer Specification 2.0, 4.2, 4.6; CTS TD 4.130 .. 4.144 of the Re-timer rows): a Link with one and with two Re-timers between
//! the Ports at Gen 2, Gen 3 and Gen 4, Lane Initialization through them, data in both directions, Gen 4 CL0s / CL1 / CL2 entry (the Re-timer shuts down on its Index) and exit.
mod common;
use common::Pair;
use usb4_ll::lane_rt::{latency_max_ps, rtfault, LaneRt, LaneRtChk};
use usb4_ll::line::*;
use usb4_ll::port::C4St;
use usb4_ll::rt_exit::xfault;
use usb4_ll::rt_one::ofault;
use usb4_ll::t::*;

fn cfgs(g4: bool) -> (usb4_ll::port::Cfg, usb4_ll::port::Cfg) {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.gen4 = g4;
        c.cable_gen4 = g4;
        c.cable_gen3 = true;
        c.lanes = 2;
        c.ll.cl1_enable = true;
        c.ll.cl2_enable = true;
        c.ll.cl0s_enable = true;
    }
    (a, b)
}

fn all_cl0(p: &Pair) -> bool {
    let n = p.a.n_lanes();
    n > 0 && (0..n).all(|l| p.a.lane[l].st == AdapterState::Cl0 && p.b.lane[l].st == AdapterState::Cl0)
}

fn rt_ids(p: &Pair) -> Vec<String> {
    p.rtchk.iter().flat_map(|c| c.rule_ids().into_iter().map(|s| s.to_string())).collect()
}

fn link(g4: bool, spd: Gen, n: usize, faults: &[u32]) -> Pair {
    let (a, b) = cfgs(g4);
    Pair::new(a, b).with_retimers(spd, n, 2, faults)
}

#[test]
fn lane_initialization_and_data_through_one_and_two_retimers() {
    for (g4, spd) in [(false, Gen::G3), (true, Gen::G4)] {
        for n in [1usize, 2] {
            let mut p = link(g4, spd, n, &[]);
            assert!(p.run_until(all_cl0, 14 * MS), "gen4 {g4} retimers {n}\n{}", p.dump());
            let (ra, rb) = (p.a.tl_rx.len(), p.b.tl_rx.len());
            p.run_until(|_| false, 20 * US);
            assert!(p.a.tl_rx.len() > ra && p.b.tl_rx.len() > rb, "data flows in both directions");
            p.chk.finish(p.t);
            assert!(p.chk.violations().is_empty(), "gen4 {g4} retimers {n}\n{}", p.violations());
            assert!(rt_ids(&p).is_empty(), "{:?}", p.rtchk.iter().map(|c| c.hits().to_vec()).collect::<Vec<_>>());
            assert!(p.a.err_log.is_empty() && p.b.err_log.is_empty(), "{:?} {:?}", p.a.err_log, p.b.err_log);
            assert_eq!(p.a.disconnects + p.b.disconnects, 0);
        }
    }
}

#[test]
fn gen_2_link_through_two_retimers() {
    let (mut a, mut b) = cfgs(false);
    for c in [&mut a, &mut b] {
        c.cable_gen3 = false;
    }
    let mut p = Pair::new(a, b).with_retimers(Gen::G2, 2, 2, &[]);
    assert!(p.run_until(all_cl0, 14 * MS), "{}", p.dump());
    p.run_until(|_| false, 20 * US);
    p.chk.finish(p.t);
    assert!(p.chk.violations().is_empty(), "{}", p.violations());
    assert!(rt_ids(&p).is_empty());
}

#[test]
fn gen_4_cl0s_entry_and_exit_with_retimers_shuts_each_retimer_on_its_index() {
    for n in [1usize, 2] {
        let (mut a, mut b) = cfgs(true);
        a.clx_delay = Some(20 * US);
        a.clx_exit_delay = Some(30 * US);
        b.fault = 0;
        let mut p = Pair::new(a, b).with_retimers(Gen::G4, n, 2, &[]);
        assert!(p.run_until(|p| matches!(p.a.c4, C4St::Cl0sTx { .. }) && matches!(p.b.c4, C4St::Cl0sRx { .. }), 14 * MS), "retimers {n}: no CL0s\n{}", p.dump());
        // the CL_OFF series is over: every Re-timer shut its transmitters down in the direction A to B and none in the direction B to A
        p.run_until(|_| false, 3 * US);
        assert!((0..n).all(|i| p.rts[i].is_off(0)), "retimers {n}: every Re-timer is off in direction A to B");
        assert!((0..n).all(|i| !p.rts[i].is_off(1)), "B still sends data");
        assert!(p.run_until(|p| p.a.c4_cl0s_out >= 1 && p.b.c4_cl0s_out >= 1 && all_cl0(p), 14 * MS), "retimers {n}: no exit\n{}", p.dump());
        p.run_until(|_| false, 5 * US);
        assert!((0..n).all(|i| !p.rts[i].is_off(0)), "the LFPS of the exit woke every Re-timer");
        p.chk.finish(p.t);
        assert!(p.chk.violations().is_empty(), "retimers {n}\n{}", p.violations());
        assert!(rt_ids(&p).is_empty(), "{:?}", p.rtchk.iter().map(|c| c.hits().to_vec()).collect::<Vec<_>>());
        assert_eq!(p.a.disconnects + p.b.disconnects, 0);
    }
}

#[test]
fn gen_4_cl1_and_cl2_entry_and_exit_with_two_retimers() {
    for (cl2, label) in [(true, "CL2"), (false, "CL1")] {
        let (mut a, mut b) = cfgs(true);
        a.ll.cl2_enable = cl2;
        b.ll.cl2_enable = cl2;
        a.clx_delay = Some(20 * US);
        b.clx_delay = Some(25 * US);
        a.clx_exit_delay = Some(80 * US);
        let mut p = Pair::new(a, b).with_retimers(Gen::G4, 2, 2, &[]);
        assert!(p.run_until(|p| p.a.link_state() == LinkState::LowPower && p.b.link_state() == LinkState::LowPower && matches!(p.a.c4, C4St::Low { .. }), 14 * MS), "{label}: no low power state\n{}", p.dump());
        p.run_until(|_| false, 3 * US);
        assert!((0..2).all(|i| p.rts[i].is_off(0) && p.rts[i].is_off(1)), "{label}: both Re-timers are off in both directions");
        assert!(p.run_until(all_cl0, 14 * MS), "{label}: no exit\n{}", p.dump());
        p.run_until(|_| false, 5 * US);
        p.chk.finish(p.t);
        assert!(p.chk.violations().is_empty(), "{label}\n{}", p.violations());
        assert!(rt_ids(&p).is_empty(), "{label}: {:?}", p.rtchk.iter().map(|c| c.hits().to_vec()).collect::<Vec<_>>());
    }
}

#[test]
fn gen_3_cl0s_cl1_and_cl2_entry_and_exit_through_re_timers() {
    for (cl2, cl1, cl0s, label) in [(false, true, false, "CL1"), (true, true, false, "CL2"), (false, false, true, "CL0s")] {
        for n in [1usize, 2] {
            let (mut a, mut b) = Pair::default_cfgs(20);
            for c in [&mut a, &mut b] {
                c.lanes = 1;
                c.ll.cl2_enable = cl2;
                c.ll.cl1_enable = cl1;
                c.ll.cl0s_enable = cl0s;
            }
            a.clx_delay = Some(20 * US);
            a.clx_exit_delay = Some(30 * US);
            let mut p = Pair::new(a, b).with_retimers(Gen::G3, n, 1, &[]);
            assert!(p.run_until(|p| p.a.clx.exited >= 1 && p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0 && !p.a.tl_rx.is_empty(), 80 * MS), "{label} retimers {n}: no exit\n{}", p.dump());
            p.run_until(|_| false, 30 * US);
            assert!(p.a.clx.entered >= 1 && p.b.clx.entered >= 1, "{label} retimers {n}");
            p.chk.finish(p.t);
            assert!(p.chk.violations().is_empty(), "{label} retimers {n}\n{}", p.violations());
            assert!(rt_ids(&p).is_empty(), "{label} retimers {n}: {:?}", p.rtchk.iter().map(|c| c.hits().to_vec()).collect::<Vec<_>>());
            assert_eq!(p.a.disconnects + p.b.disconnects, 0, "{label} retimers {n}");
        }
    }
}

#[test]
fn the_index_of_each_direction_is_counted_from_its_router() {
    let rt = LaneRt::new(Gen::G4, 1, 2, 2, 0);
    assert_eq!((rt.index(0), rt.index(1)), (1, 2));
    let rt = LaneRt::new(Gen::G4, 2, 2, 2, 0);
    assert_eq!((rt.index(0), rt.index(1)), (2, 1));
}

#[test]
fn the_latency_of_a_channel_is_inside_tlatency() {
    for (spd, n) in [(Gen::G2, 1usize), (Gen::G3, 1), (Gen::G4, 2)] {
        let rt = LaneRt::new(spd, 1, n, 2, 0);
        assert!(rt.latency_ps() <= latency_max_ps(spd) && rt.latency_ps() + 2 * spd.tick_ps() >= latency_max_ps(spd) / 2, "{spd:?} {}", rt.latency_ps());
    }
}

// ---- one defect in one Re-timer, exactly one rule ---------------------------------------------------------------------------------------------------

fn faulty(f: u32) -> Vec<String> {
    let (mut a, b) = cfgs(true);
    a.clx_delay = Some(20 * US);
    a.clx_exit_delay = Some(30 * US);
    let mut p = Pair::new(a, b).with_retimers(Gen::G4, 2, 2, &[f, 0]);
    p.run_until(|p| p.a.c4_cl0s_out >= 1 && p.b.c4_cl0s_out >= 1 && all_cl0(p) && p.t > 600 * US, 24 * MS);
    p.run_until(|_| false, 200 * US);
    let mut v: Vec<String> = p.rtchk[0].rule_ids().into_iter().map(|s| s.to_string()).collect();
    v.dedup();
    assert!(p.rtchk[1].rule_ids().is_empty(), "the other Re-timer is clean");
    v
}

#[test]
fn x3_a_retimer_slower_than_tlatency() {
    assert_eq!(faulty(rtfault::LATENCY_HIGH), ["U4L-X3"]);
}

#[test]
fn x4_a_retimer_that_changes_a_trit() {
    assert_eq!(faulty(rtfault::MODIFY), ["U4L-X4"]);
}

#[test]
fn x5_a_retimer_that_shuts_down_late() {
    assert_eq!(faulty(rtfault::TX_OFF_LATE), ["U4L-X5"]);
}

#[test]
fn x5_a_retimer_that_shuts_down_early() {
    assert_eq!(faulty(rtfault::TX_OFF_EARLY), ["U4L-X5"]);
}

#[test]
fn a_clean_retimer_has_no_violation_in_the_cl0s_flow() {
    assert!(faulty(0).is_empty());
}

// ---- the observer at the limit (synthetic streams, no Port) -----------------------------------------------------------------------------------------

fn set_word(v: u128) -> Word {
    Word { kind: Kind::Set, s: 0, d: v, first: false, unk: false }
}

fn one_unit(lat_ticks: u64) -> Vec<String> {
    let rt = LaneRt::new(Gen::G4, 1, 1, 2, 0);
    let mut c = LaneRtChk::new(Gen::G4, &rt, 2);
    let tick = Gen::G4.tick_ps();
    let mut pins = Pins::IDLE;
    pins.lane[0] = set_word(5);
    c.feed(1000, 0, &pins, &Pins::IDLE);
    c.feed(1000 + lat_ticks * tick, 0, &Pins::IDLE, &pins);
    c.rule_ids().into_iter().map(|s| s.to_string()).collect()
}

#[test]
fn x3_latency_at_the_limit() {
    let max_ticks = latency_max_ps(Gen::G4) / Gen::G4.tick_ps();
    assert!(one_unit(max_ticks).is_empty(), "exactly tLatency4");
    assert!(one_unit(max_ticks + 1).is_empty(), "within one unit of the line grid");
    assert_eq!(one_unit(max_ticks + 2), ["U4L-X3"], "two units beyond");
}

#[test]
fn x4_a_unit_that_was_not_received_is_an_addition() {
    let rt = LaneRt::new(Gen::G4, 1, 1, 2, 0);
    let mut c = LaneRtChk::new(Gen::G4, &rt, 2);
    let mut pins = Pins::IDLE;
    pins.lane[0] = set_word(5);
    c.feed(1000, 0, &Pins::IDLE, &pins);
    assert_eq!(c.rule_ids().into_iter().collect::<Vec<_>>(), ["U4L-X4"]);
}

#[test]
fn x4_a_unit_that_never_leaves_is_a_discard_after_twice_tlatency() {
    let tick = Gen::G4.tick_ps();
    let t0 = 1_000_000u64;
    // 2 * 30 ns + one unit of tolerance = 61094 ps: 56 units flag it, 55 units do not
    for (units, bad) in [(55u64, false), (56, true)] {
        let rt = LaneRt::new(Gen::G4, 1, 1, 2, 0);
        let mut c = LaneRtChk::new(Gen::G4, &rt, 2);
        let mut pins = Pins::IDLE;
        pins.lane[0] = set_word(5);
        c.feed(t0, 0, &pins, &Pins::IDLE);
        c.feed(t0 + units * tick, 0, &Pins::IDLE, &Pins::IDLE);
        assert_eq!(c.rule_ids().contains("U4L-X4"), bad, "{units} units");
    }
}

// ---- the CL1 / CL2 exit flow of a Re-timer (rules U4L-X6 .. X9) -------------------------------------------------------------------------------------

/// A Gen 4 Link with one Re-timer whose exit flow has the defect `f`; both Ports enter CL1 / CL2 and A exits. Returns the rule IDs of the Re-timer's observer and of the line checker.
fn exit_faulty(f: u32, cl2: bool) -> (Vec<String>, String) {
    let (mut a, mut b) = cfgs(true);
    a.ll.cl2_enable = cl2;
    b.ll.cl2_enable = cl2;
    a.clx_delay = Some(20 * US);
    b.clx_delay = Some(25 * US);
    a.clx_exit_delay = Some(80 * US);
    let mut p = Pair::new(a, b).with_retimers(Gen::G4, 1, 2, &[f]);
    p.run_until(|p| matches!(p.a.c4, C4St::Low { .. }) && p.b.link_state() == LinkState::LowPower, 14 * MS);
    p.run_until(|p| p.a.c4_exits >= 1 && p.b.c4_exits >= 1 && all_cl0(p), 14 * MS);
    p.run_until(|_| false, 150 * US);
    p.chk.finish(p.t);
    let mut v: Vec<String> = p.rtchk[0].rule_ids().into_iter().map(|s| s.to_string()).collect();
    v.dedup();
    (v, p.violations())
}

#[test]
fn a_clean_exit_flow_has_no_violation_in_cl1_and_cl2() {
    for cl2 in [false, true] {
        let (v, chk) = exit_faulty(0, cl2);
        assert!(v.is_empty() && chk.is_empty(), "cl2 {cl2}: {v:?}\n{chk}");
    }
}

#[test]
fn x6_the_lfps_is_forwarded_late() {
    assert_eq!(exit_faulty(xfault::FWD_LATE, false).0, ["U4L-X6"]);
}

#[test]
fn x6_the_router_is_answered_late() {
    assert_eq!(exit_faulty(xfault::ANSWER_LATE, false).0, ["U4L-X6"]);
}

#[test]
fn x7_the_lfps_is_too_short() {
    assert_eq!(exit_faulty(xfault::LFPS_SHORT, false).0, ["U4L-X7"]);
}

#[test]
fn x7_tpredata_is_too_long() {
    assert_eq!(exit_faulty(xfault::PREDATA_LONG, false).0, ["U4L-X7"]);
}

#[test]
fn x8_ts2_after_too_few_ts1() {
    assert_eq!(exit_faulty(xfault::TS1_FEW, false).0, ["U4L-X8"]);
}

#[test]
fn x8_the_clock_switch_starts_before_ts3() {
    assert_eq!(exit_faulty(xfault::SWITCH_EARLY, false).0, ["U4L-X8"]);
}

#[test]
fn x9_the_clock_switch_starts_late() {
    assert_eq!(exit_faulty(xfault::SWITCH_LATE, false).0, ["U4L-X9"]);
}

#[test]
fn x9_ts2_clksw_is_too_short() {
    assert_eq!(exit_faulty(xfault::CLKSW_SHORT, false).0, ["U4L-X9"]);
}

#[test]
fn x9_ts2_clksw_is_too_long() {
    assert_eq!(exit_faulty(xfault::CLKSW_LONG, false).0, ["U4L-X9"]);
}

// ---- the CL0s exit of a Re-timer: its own LFPS, TS1, TS2 and clock switch on the Port of the Router that sleeps (rules U4L-X6 .. X9) -----------------------------

/// A Gen 4 Link with one Re-timer whose one-direction exit has the defect `f`: A enters CL0s (TX) and exits. Returns the rule IDs of the Re-timer's observer and the line checker's text.
fn cl0s_faulty(f: u32) -> (Vec<String>, String) {
    let (mut a, b) = cfgs(true);
    a.clx_delay = Some(20 * US);
    a.clx_exit_delay = Some(30 * US);
    let mut p = Pair::new(a, b).with_retimers(Gen::G4, 1, 2, &[f]);
    // a defect that hangs the exit ends the run a settle window after its first violation (a fault run counts through its rule ID, never through a timeout)
    p.run_until(|p| (p.a.c4_cl0s_out >= 1 && p.b.c4_cl0s_out >= 1 && all_cl0(p)) || !p.rtchk[0].hits().is_empty(), 24 * MS);
    p.run_until(|_| false, 150 * US);
    p.chk.finish(p.t);
    let mut v: Vec<String> = p.rtchk[0].rule_ids().into_iter().map(|s| s.to_string()).collect();
    v.dedup();
    (v, p.violations())
}

#[test]
fn a_clean_cl0s_exit_has_no_violation() {
    let (v, chk) = cl0s_faulty(0);
    assert!(v.is_empty() && chk.is_empty(), "{v:?}\n{chk}");
}

#[test]
fn x6_cl0s_the_lfps_is_forwarded_late() {
    assert_eq!(cl0s_faulty(ofault::FWD_LATE).0, ["U4L-X6"]);
}

#[test]
fn x7_cl0s_the_lfps_stops_before_phase_00t() {
    assert_eq!(cl0s_faulty(ofault::LFPS_SHORT).0, ["U4L-X7"]);
}

#[test]
fn x7_cl0s_tpredata_is_too_long() {
    assert_eq!(cl0s_faulty(ofault::PREDATA_LONG).0, ["U4L-X7"]);
}

#[test]
fn x8_cl0s_ts2_before_phase_01t() {
    assert_eq!(cl0s_faulty(ofault::TS2_EARLY).0, ["U4L-X8"]);
}

#[test]
fn x9_cl0s_the_clock_switch_starts_late() {
    assert_eq!(cl0s_faulty(ofault::SWITCH_LATE).0, ["U4L-X9"]);
}

#[test]
fn x9_cl0s_ts2_clksw_is_too_short() {
    assert_eq!(cl0s_faulty(ofault::CLKSW_SHORT).0, ["U4L-X9"]);
}
