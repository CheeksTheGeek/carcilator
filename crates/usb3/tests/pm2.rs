// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The link power management timers as line rules, model-to-model on Gen 1x1 and Gen 2x1 (USB 3.2 7.2.4.2.1, 7.2.4.2.3, 7.2.4.2.4, 7.2.4.2.7, Table 7-8):
//! `U3-P13` Ux_EXIT_TIMER, `U3-P14` PM_ENTRY_TIMER, `U3-P15` three failed U3 entry attempts.

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::proto::Job;

fn timing(gen2: bool) -> Timing {
    timing_x(gen2, false)
}

fn timing_x(gen2: bool, x2: bool) -> Timing {
    if gen2 { Timing { x2, rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() } } else { Timing { x2, rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() } }
}

fn check(b: &Bench, gen2: bool, ux_exit_ps: Option<u64>) -> Checker {
    check_x(b, gen2, false, ux_exit_ps)
}

fn check_x(b: &Bench, gen2: bool, x2: bool, ux_exit_ps: Option<u64>) -> Checker {
    let mut cfg = match (gen2, x2) {
        (true, true) => CheckCfg { tseq_sets: 40, ..CheckCfg::gen2x2() },
        (true, false) => CheckCfg { tseq_sets: 40, ..CheckCfg::gen2() },
        (false, true) => CheckCfg { tseq_sets: 40, ..CheckCfg::gen1x2() },
        (false, false) => CheckCfg { tseq_sets: 40, ..Default::default() },
    };
    if let Some(p) = ux_exit_ps {
        cfg.ux_exit_ps = p;
    }
    let mut c = Checker::new(cfg);
    c.feed_taps(&b.down, &b.up, b.t);
    for v in c.v.iter().take(6) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    c
}

/// The host requests U3 and ignores every LAU it receives: after three failed attempts a correct port goes to eSS.Inactive; `no_u3_limit` goes on.
fn u3_attempts(gen2: bool, no_limit: bool) -> (Vec<&'static str>, u32, L) {
    let mut b = Bench::new(timing(gen2), timing(gen2));
    b.host.mac.fault = Fault::IgnoreLau;
    b.host.mac.no_u3_limit = no_limit;
    b.host.enumerate_and_loopback(&[1, 64], 5, 7);
    b.host.jobs.push_back(Job::GoUx(Ux::U3));
    let _ = b.run_to_done(3_000_000);
    let c = check(&b, gen2, None);
    (c.rule_set(), b.host.mac.stats.lgo_tx, b.host.mac.st)
}

#[test]
fn a_downstream_port_goes_inactive_after_three_failed_u3_attempts() {
    for gen2 in [false, true] {
        let (ids, lgo, st) = u3_attempts(gen2, false);
        assert_eq!(ids, Vec::<&str>::new(), "gen2 {gen2}");
        assert_eq!(lgo, 3, "gen2 {gen2}: three LGO_U3 and no fourth");
        assert_eq!(st, L::Inactive, "gen2 {gen2}");
    }
}

#[test]
fn a_port_that_goes_on_after_three_failed_u3_attempts_ends_with_u3_p15() {
    for gen2 in [false, true] {
        let (ids, lgo, _) = u3_attempts(gen2, true);
        assert_eq!(ids, vec!["U3-P15"], "gen2 {gen2}");
        assert!(lgo >= 4, "gen2 {gen2}: {lgo} LGO_U3");
    }
}

/// The host initiates a U1 exit (bulk traffic) while the device is stuck in Recovery (mute). Timers scaled (defined here): Ux_EXIT_TIMER `ux` ticks, Recovery
/// timers 3 x `ux`; the checker's Ux_EXIT_TIMER is the same time in ps.
fn ux_exit(gen2: bool, fault: Fault) -> (Vec<&'static str>, L) {
    ux_exit_run(gen2, fault, 0)
}

/// As `ux_exit`, then `more` ms of the line after the host program ended (the ports retrain from eSS.Inactive).
fn ux_exit_run(gen2: bool, fault: Fault, more: u64) -> (Vec<&'static str>, L) {
    let tick = if gen2 { 825 } else { 2000 };
    let ux = 1_000_000_000 / tick; // 1 ms in ticks
    let t = || Timing { ux_exit: ux, rec_active_timeout: 3 * ux, rec_config_timeout: 3 * ux, rec_idle_timeout: 3 * ux, ..timing(gen2) };
    let mut b = Bench::new(t(), t());
    b.host.mac.fault = fault;
    b.dev.mac.fault = Fault::MuteRecovery;
    b.host.enumerate_and_loopback(&[1, 64], 5, 7);
    b.host.jobs.push_back(Job::GoUx(Ux::U1));
    b.host.jobs.push_back(Job::BulkOut(vec![7; 30]));
    let _ = b.run_to_done(20_000_000);
    let end = b.t + more * 1_000_000_000;
    while b.t < end {
        b.tick();
    }
    let c = check(&b, gen2, Some(ux * tick));
    (c.rule_set(), b.host.mac.st)
}

#[test]
fn a_port_whose_ux_exit_timer_ran_out_is_inactive_and_one_that_ignores_it_ends_with_u3_p13() {
    for gen2 in [false, true] {
        let (ids, st) = ux_exit(gen2, Fault::None);
        assert_eq!((ids, st), (Vec::<&str>::new(), L::Inactive), "gen2 {gen2}: the timer takes the port to eSS.Inactive, nothing is on the line after it");
        let (ids, _) = ux_exit(gen2, Fault::NoUxExitTimer);
        assert_eq!(ids, vec!["U3-P13"], "gen2 {gen2}: the port sends TS1 until its Recovery timer (3 x) runs out");
    }
}

/// Known hole closed: a port that retrains from eSS.Inactive after its Ux_EXIT_TIMER ran out sends LFPS and TSEQ far later than 1.5 x Ux_EXIT_TIMER after the exit LFPS;
/// that is a new training attempt, not a violation of `U3-P13` (7.2.4.2.7, 7.5.3).
#[test]
fn a_port_that_retrains_after_ux_exit_inactive_is_not_reported_by_u3_p13() {
    for gen2 in [false, true] {
        let (ids, _) = ux_exit_run(gen2, Fault::None, 40);
        assert_eq!(ids, Vec::<&str>::new(), "gen2 {gen2}: the retraining after eSS.Inactive is not the exit still going on");
        let (ids, _) = ux_exit_run(gen2, Fault::NoUxExitTimer, 40);
        assert!(ids.contains(&"U3-P13"), "gen2 {gen2}: the port that ignores the timer is still reported: {ids:?}");
    }
}

/// The LPMA is lost (the requester enters U1 without sending it): the LAU sender enters U1 when its PM_ENTRY_TIMER runs out and the line stays clean.
#[test]
fn a_lost_lpma_makes_the_lau_sender_enter_ux_at_pm_entry_timer() {
    for (gen2, x2) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut b = Bench::new(timing_x(gen2, x2), timing_x(gen2, x2));
        b.host.mac.fault = Fault::NoLpma;
        b.host.enumerate_and_loopback(&[1, 64], 5, 7);
        b.host.jobs.push_back(Job::GoUx(Ux::U1));
        b.host.jobs.push_back(Job::BulkOut(vec![7; 30]));
        b.host.jobs.push_back(Job::BulkIn { expect: vec![7; 30] });
        assert!(b.run_to_done(8_000_000), "gen2 {gen2} x2 {x2}: {:?}", b.host.stats.failed);
        let c = check_x(&b, gen2, x2, None);
        assert_eq!(c.rule_set(), Vec::<&str>::new(), "gen2 {gen2} x2 {x2}");
        assert!(b.host.mac.stats.u1_entries >= 1 && b.dev.mac.stats.u1_entries >= 1, "gen2 {gen2} x2 {x2}: both ports entered U1");
    }
}
