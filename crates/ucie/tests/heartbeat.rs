// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Heartbeat mechanism and the 'Init Done' timeout flow of the sideband Management Transport path (UCIe 4.0 8.2.4.4, 8.2.5.1.3): after Init Done a gateway sends a Management Port
//! Message at most 4 ms apart (a credit return with no credits when nothing else is scheduled), the receiver's 8 ms Heartbeat timer, a control parity error on a received message, the
//! 16 ms 'Init Done' timeout, and what a gateway does after any of them (schedules nothing, discards what it receives, `mp_mgmt_up` falls 16 ms later). Rules UC-MG5, UC-MG6, UC-MG7.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::d2d::Adapter;
use ucie::link::Link;
use ucie::mpg::{Mpm, MpgCfg, MpgFlt, Ret};
use ucie::pins::{Dir, Geometry};
use ucie::seq_table::*;

fn link(fa: Option<MpgFlt>, fb: Option<MpgFlt>) -> Link {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    let (mut a, mut b) = (Adapter::new(40).with_sb_mgmt(MpgCfg::new(2)), Adapter::new(40).with_sb_mgmt(MpgCfg::new(2)));
    a.flt_mpg_sb = fa;
    b.flt_mpg_sb = fb;
    l.ada = Some(a);
    l.adb = Some(b);
    l.a.rdi_req = ucie::phy::RDI_ACTIVE;
    l.b.rdi_req = ucie::phy::RDI_ACTIVE;
    l
}

fn text(c: &Checker) -> String {
    c.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n")
}

/// Run until both Adapters are done, then `ms` more milliseconds; `at_done` runs once when they are.
fn run(l: &mut Link, ms: u64, mut at_done: impl FnMut(&mut Link, &mut Checker)) -> Checker {
    let mut chk = Checker::new(l.g, MS);
    chk.sb_mgmt = true;
    let mut done_at: Option<u64> = None;
    for _ in 0..20_000_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if done_at.is_none() && l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done()) {
            done_at = Some(l.t);
            at_done(l, &mut chk);
        }
        if done_at.is_some_and(|t0| l.t - t0 >= ms * MS) {
            break;
        }
    }
    assert!(done_at.is_some(), "the traffic never finished");
    chk
}

fn gw(l: &Link, a: bool) -> &ucie::mpg::Mpg {
    if a { l.ada.as_ref().unwrap().mpg_sb.as_ref().unwrap() } else { l.adb.as_ref().unwrap().mpg_sb.as_ref().unwrap() }
}

#[test]
fn an_idle_path_stays_up_on_heartbeats() {
    let mut l = link(None, None);
    let chk = run(&mut l, 30, |_, _| {});
    assert!(chk.rule_ids().is_empty(), "{:?}\n{}", chk.rule_ids(), text(&chk));
    for a in [true, false] {
        let g = gw(&l, a);
        assert!(g.hb_sent >= 8, "30 ms idle at 3 ms: {}", g.hb_sent);
        assert!(g.down.is_none());
    }
    assert!(!l.a.sb_mgmt_cleared && !l.b.sb_mgmt_cleared);
    assert!(chk.mg_hb >= 16, "the checker saw {} heartbeats", chk.mg_hb);
}

#[test]
fn a_gateway_that_sends_no_heartbeat_is_mg5_alone_and_the_partner_times_out_and_stops() {
    let mut l = link(None, Some(MpgFlt::NoHeartbeat));
    let chk = run(&mut l, 60, |_, _| {});
    assert_eq!(chk.rule_ids(), vec!["UC-MG5"], "{}", text(&chk));
    let a = gw(&l, true);
    assert!(a.down.is_some() && !a.down_init, "A's Heartbeat timer ran out");
    assert!(l.a.sb_mgmt_cleared, "mp_mgmt_up fell 16 ms after the timeout: SB_MGMT_UP is cleared");
    // A went down and sent nothing more, so B's receiver timed out in turn (8 ms) and its path fell 16 ms later
    assert!(gw(&l, false).down.is_some() && l.b.sb_mgmt_cleared);
}

#[test]
fn a_control_parity_error_on_a_received_message_takes_the_gateway_down() {
    let mut l = link(None, None);
    let chk = run(&mut l, 30, |l, chk| {
        // the Control Parity of a message of A is wrong on the line (a line error: the transmitter is not at fault)
        let (h, _) = ucie::mpg::sb_encode(&Mpm::Credit { rxq: 0, a: None, b: None });
        let h = ucie::sb::seal(h, None) ^ (1 << 62);
        l.a.push_sideband_mpm(h, &[]);
        chk.declare_line_error(0);
    });
    assert!(chk.rule_ids().is_empty(), "{:?}\n{}", chk.rule_ids(), text(&chk));
    assert_eq!(l.b.stats.mpm_cp_errors, 1);
    let b = gw(&l, false);
    assert!(b.down.is_some() && !b.down_init);
    // B sent nothing afterwards, so A's receiver timed out as well
    assert!(gw(&l, true).down.is_some());
}

#[test]
fn a_gateway_that_keeps_sending_after_a_heartbeat_timeout_is_mg6_alone() {
    let mut l = link(None, Some(MpgFlt::KeepSending));
    let chk = run(&mut l, 30, |l, chk| {
        let (h, _) = ucie::mpg::sb_encode(&Mpm::Credit { rxq: 0, a: None, b: None });
        let h = ucie::sb::seal(h, None) ^ (1 << 62);
        l.a.push_sideband_mpm(h, &[]);
        chk.declare_line_error(0);
    });
    assert_eq!(chk.rule_ids(), vec!["UC-MG6"], "{}", text(&chk));
}

#[test]
fn a_partner_that_never_sends_init_done_runs_the_16_ms_flow_and_the_gateway_stops() {
    let mut l = link(None, Some(MpgFlt::NoInitDone));
    let chk = run(&mut l, 40, |_, _| {});
    assert!(chk.rule_ids().is_empty(), "{:?}\n{}", chk.rule_ids(), text(&chk));
    let a = gw(&l, true);
    assert!(a.down.is_some() && a.down_init, "A's 'Init Done' timeout");
    assert!(l.a.sb_mgmt_cleared);
}

#[test]
fn a_gateway_that_keeps_sending_after_its_init_done_timeout_is_mg7_alone() {
    let mut l = link(Some(MpgFlt::KeepSending), Some(MpgFlt::NoInitDone));
    let chk = run(&mut l, 40, |_, _| {});
    assert_eq!(chk.rule_ids(), vec!["UC-MG7"], "{}", text(&chk));
}

// ---- the limits, tick by tick ---------------------------------------------------------------------------------------------------------------------------------------------

fn up(c: &mut Checker, n: &mut u64) {
    c.sb_mgmt = true;
    c.assume_state(0, S_ACTIVE);
    c.assume_state(1, S_ACTIVE);
    for i in 0..2 {
        c.inject_mpm(i, &Mpm::Cap { num_vc: 0, port_id: 1 });
    }
    for i in 0..2 {
        c.inject_mpm(i, &Mpm::Credit { rxq: 0, a: Some(Ret { vc: 0, resp: false, cr: 12 }), b: Some(Ret { vc: 0, resp: true, cr: 12 }) });
        c.inject_mpm(i, &Mpm::InitDone { rxq: 0 });
    }
    *n = 0;
}

fn idle(c: &mut Checker, n: &mut u64, ticks: u64) {
    let d = Dir::reset(Geometry::STD16);
    for _ in 0..ticks {
        c.tick(&d, &d, S_ACTIVE, S_ACTIVE);
        *n += 1;
    }
}

fn hb() -> Mpm {
    Mpm::Credit { rxq: 0, a: None, b: None }
}

#[test]
fn the_4_ms_limit_is_tick_exact() {
    // after the Init Done of both modules, module 0 sends a heartbeat `gap` ticks later and module 1 keeps its own 3 ms rhythm
    let run_gap = |gap: u64| {
        let (mut c, mut n) = (Checker::new(Geometry::STD16, MS), 0);
        up(&mut c, &mut n);
        let mut left = gap;
        while left > 0 {
            let step = left.min(3 * MS);
            idle(&mut c, &mut n, step);
            left -= step;
            c.inject_mpm(1, &hb());
        }
        c.inject_mpm(0, &hb());
        c.rule_ids().contains(&"UC-MG5")
    };
    let first_bad = (4 * MS - 40..4 * MS + 40).find(|g| run_gap(*g)).expect("a late heartbeat is reported");
    assert_eq!(first_bad, 4 * MS + 1, "one tick over 4 ms is the first report");
    assert!(!run_gap(4 * MS), "exactly 4 ms is in time");
}

#[test]
fn a_message_after_the_timeout_is_judged_from_the_flight_allowance() {
    let run_at = |k: u64| {
        let (mut c, mut n) = (Checker::new(Geometry::STD16, MS), 0);
        up(&mut c, &mut n);
        // a control parity error on a message of module 1: module 0's gateway goes down now
        c.declare_line_error(1);
        c.inject_mpm_cp_error(1);
        idle(&mut c, &mut n, k);
        c.inject_mpm(0, &hb());
        c.rule_ids().contains(&"UC-MG6")
    };
    let first_bad = (1000..6000).find(|k| run_at(*k)).expect("a message long after the timeout is reported");
    assert_eq!(first_bad, 3001, "the allowance is 3000 ticks, defined here");
}

#[test]
fn the_16_ms_init_done_timeout_is_tick_exact() {
    // module 0 sends its Capabilities message; the partner's Init Done arrives `late` ticks after the 16 ms: in time (late = 0) or not
    let run_late = |late: u64| {
        let (mut c, mut n) = (Checker::new(Geometry::STD16, MS), 0);
        c.sb_mgmt = true;
        c.assume_state(0, S_ACTIVE);
        c.assume_state(1, S_ACTIVE);
        c.inject_mpm(0, &Mpm::Cap { num_vc: 0, port_id: 1 });
        c.inject_mpm(1, &Mpm::Cap { num_vc: 0, port_id: 1 });
        c.inject_mpm(1, &Mpm::Credit { rxq: 0, a: Some(Ret { vc: 0, resp: false, cr: 12 }), b: Some(Ret { vc: 0, resp: true, cr: 12 }) });
        idle(&mut c, &mut n, 16 * MS + late);
        c.inject_mpm(1, &Mpm::InitDone { rxq: 0 });
        // module 0 now sends (long after the flight allowance if it was down)
        idle(&mut c, &mut n, 5000);
        c.inject_mpm(0, &Mpm::Credit { rxq: 0, a: Some(Ret { vc: 0, resp: false, cr: 12 }), b: Some(Ret { vc: 0, resp: true, cr: 12 }) });
        c.rule_ids().contains(&"UC-MG7")
    };
    let first_bad = (0..50).find(|l| run_late(*l)).expect("a late Init Done is reported");
    assert_eq!(first_bad, 1, "an Init Done one tick after the 16 ms is too late, one at the 16 ms is in time");
}
