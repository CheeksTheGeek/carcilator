// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 2x2 (two lanes, 128b/132b block striping, per-lane scramblers, seven credits per class) model-to-model: the MAC pair trains with duplicated control blocks, enumerates,
//! runs the bulk loopback and low power, and the checker (per-lane block layer, destriper, BH0 / BH1, lane rules) is silent; live MAC faults are caught by their own rule.

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::proto::Job;

fn timing() -> Timing {
    Timing { x2: true, rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() }
}

fn bench() -> Bench {
    Bench::new(timing(), timing())
}

fn check(b: &Bench) -> Checker {
    let mut c = Checker::new(CheckCfg { tseq_sets: 40, ..CheckCfg::gen2x2() });
    c.feed_taps(&b.down, &b.up, b.t);
    c
}

#[test]
fn enumerate_and_bulk_loopback_at_gen2_x2() {
    let mut b = bench();
    b.host.enumerate_and_loopback(&[1, 64, 1023, 1024, 1025, 3000, 0], 5, 7);
    assert!(b.run_to_done(20_000_000), "host program did not finish: {:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
    assert_eq!(b.host.stats.failed, None);
    assert_eq!(b.host.stats.mismatches, 0);
    assert_eq!(b.host.stats.bulk_in_bytes, b.host.stats.bulk_out_bytes);
    assert_eq!(b.host.mac.stats.recoveries + b.dev.mac.stats.recoveries, 0);
    assert!(b.down.items.iter().any(|(_, it)| matches!(it, Item::Sym2(..))));
    assert!(!b.down.items.iter().any(|(_, it)| matches!(it, Item::Sym(_))));
}

#[test]
fn the_checker_is_silent_on_a_clean_gen2_x2_run() {
    let mut b = bench();
    b.host.enumerate_and_loopback(&[1, 1024, 3000, 0], 5, 7);
    b.host.jobs.push_back(Job::GoUx(Ux::U1));
    b.host.jobs.push_back(Job::BulkOut(vec![7; 30]));
    b.host.jobs.push_back(Job::BulkIn { expect: vec![7; 30] });
    b.host.jobs.push_back(Job::GoUx(Ux::U2));
    b.host.jobs.push_back(Job::BulkOut(vec![8; 31]));
    b.host.jobs.push_back(Job::BulkIn { expect: vec![8; 31] });
    assert!(b.run_to_done(30_000_000), "{:?}", b.host.stats.failed);
    let c = check(&b);
    for v in c.v.iter().take(20) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
    assert!(c.v.is_empty(), "{} violations", c.v.len());
    assert!(c.u0_entries >= 1 && c.hp[0] > 10 && c.hp[1] > 10);
}

/// Live lane faults: the defect injected into one MAC of a running Gen 2x2 host + device pair is reported by its own rule ID and by no other.
fn faulted(dev: Fault, host: Fault) -> Vec<&'static str> {
    let mut b = bench();
    b.dev.mac.fault = dev;
    b.host.mac.fault = host;
    b.host.job_timeout = ms2(1);
    b.host.enumerate_and_loopback(&[10, 700, 2500], 4, 3);
    for _ in 0..1_500_000 {
        b.tick();
        if b.host.stats.done {
            break;
        }
    }
    let c = check(&b);
    for v in c.v.iter().take(6) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    c.rule_set()
}

#[test]
fn live_gen2_lane_faults_are_caught_by_their_own_rule() {
    // 7 lane ticks = 5775 ps is inside Table 6-34's 6400 ps: the run is clean and the link works; 8 ticks = 6600 ps are not
    assert_eq!(faulted(Fault::LaneSkew(7), Fault::None), Vec::<&str>::new());
    assert_eq!(faulted(Fault::LaneSkew(8), Fault::None), vec!["U3-W1"]);
    assert_eq!(faulted(Fault::None, Fault::LaneSkew(8)), vec!["U3-W1"]);
    assert_eq!(faulted(Fault::LaneSkp(3), Fault::None), vec!["U3-W2"]);
    assert_eq!(faulted(Fault::LaneIdle(40), Fault::None), vec!["U3-W3"]);
    assert_eq!(faulted(Fault::LaneLfps(1), Fault::None), vec!["U3-W4"]);
    assert_eq!(faulted(Fault::LaneHeader(40), Fault::None), vec!["U3-W5"]);
}

#[test]
fn gen2_x2_has_seven_header_buffer_credits_per_class() {
    let mut b = bench();
    b.host.enumerate_and_loopback(&[64], 5, 7);
    assert!(b.run_to_done(20_000_000), "{:?}", b.host.stats.failed);
    // the advertisement LCRD1_A..G / LCRD2_A..G gave each port seven credits of both classes (7.2.4.1.1); an x1 Gen 2 port has four
    assert_eq!(b.host.mac.credit_state(), ([7, 7], 7));
    assert_eq!(b.dev.mac.credit_state(), ([7, 7], 7));
    let mut x1 = Bench::new(Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() }, Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() });
    x1.host.enumerate_and_loopback(&[64], 5, 7);
    assert!(x1.run_to_done(20_000_000));
    assert_eq!(x1.host.mac.credit_state(), ([4, 4], 4));
}

#[test]
fn gen2_x2_credit_letters_run_a_to_g_and_the_credit_rules_apply() {
    assert_eq!(faulted(Fault::LcrdSkip(3), Fault::None), vec!["U3-L3"]);
    assert_eq!(faulted(Fault::ExtraLcrd(3), Fault::None), vec!["U3-L5"]);
}

#[test]
fn the_x2_timers_are_doubled() {
    // Table 7-8 (PM_LC_TIMER 4 -> 8 us, PM_ENTRY_TIMER 8 -> 16 us) and Table 7-12 (Polling.Active / Polling.Configuration 12 -> 24 ms)
    let m = Mac::new(Role::Down, timing());
    assert_eq!(m.x2_timer_scale(), 2);
    let m = Mac::new(Role::Down, Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() });
    assert_eq!(m.x2_timer_scale(), 1);
}
