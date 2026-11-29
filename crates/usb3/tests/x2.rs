// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 1x2 (two lanes, symbol striping, per-lane scramblers) model-to-model: the MAC pair trains over lane 0 LFPS and two-lane training sets, enumerates, runs the bulk
//! loopback and low power, and the checker (destriping, per-lane 8b/10b, lane rules) is silent; the live MAC faults of the x1 bench are caught by the same rules.

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::proto::Job;

fn timing() -> Timing {
    Timing { x2: true, rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() }
}

fn bench() -> Bench {
    Bench::new(timing(), timing())
}

fn check(b: &Bench) -> Checker {
    let mut c = Checker::new(CheckCfg { tseq_sets: 40, ..CheckCfg::gen1x2() });
    c.feed_taps(&b.down, &b.up, b.t);
    c
}

#[test]
fn enumerate_and_bulk_loopback_at_x2() {
    let mut b = bench();
    b.host.enumerate_and_loopback(&[1, 64, 1023, 1024, 1025, 3000, 0], 5, 7);
    assert!(b.run_to_done(5_000_000), "host program did not finish: {:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
    assert_eq!(b.host.stats.failed, None);
    assert_eq!(b.host.stats.mismatches, 0);
    assert_eq!(b.host.stats.bulk_in_bytes, b.host.stats.bulk_out_bytes);
    assert_eq!(b.host.mac.stats.recoveries + b.dev.mac.stats.recoveries, 0);
    // both ports sent two-lane symbols
    assert!(b.down.items.iter().any(|(_, it)| matches!(it, Item::Sym2(..))));
    assert!(!b.down.items.iter().any(|(_, it)| matches!(it, Item::Sym(_))));
}

#[test]
fn the_checker_is_silent_on_a_clean_x2_run() {
    let mut b = bench();
    b.host.enumerate_and_loopback(&[1, 1024, 3000, 0], 5, 7);
    b.host.jobs.push_back(Job::GoUx(Ux::U1));
    b.host.jobs.push_back(Job::BulkOut(vec![7; 30]));
    b.host.jobs.push_back(Job::BulkIn { expect: vec![7; 30] });
    b.host.jobs.push_back(Job::GoUx(Ux::U2));
    b.host.jobs.push_back(Job::BulkOut(vec![8; 31]));
    b.host.jobs.push_back(Job::BulkIn { expect: vec![8; 31] });
    assert!(b.run_to_done(8_000_000), "{:?}", b.host.stats.failed);
    let c = check(&b);
    for v in c.v.iter().take(20) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
    assert!(c.v.is_empty(), "{} violations", c.v.len());
    assert!(c.u0_entries >= 1 && c.hp[0] > 10 && c.hp[1] > 10);
}

#[test]
fn x2_moves_data_in_fewer_ticks_than_x1() {
    let run = |t: Timing| {
        let mut b = Bench::new(t.clone(), t);
        b.host.enumerate_and_loopback(&[3000, 3000], 5, 7);
        assert!(b.run_to_done(5_000_000));
        b.t
    };
    let x1 = run(Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() });
    let x2 = run(timing());
    assert!(x2 < x1, "x2 {x2} ps, x1 {x1} ps");
}

/// Live lane faults: the defect injected into one MAC of a running x2 host + device pair is reported by its own rule ID and by no other.
fn faulted(dev: Fault, host: Fault) -> Vec<&'static str> {
    let mut b = bench();
    b.dev.mac.fault = dev;
    b.host.mac.fault = host;
    b.host.job_timeout = ms(1);
    b.host.enumerate_and_loopback(&[10, 700, 2500], 4, 3);
    for _ in 0..400_000 {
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
fn live_lane_faults_are_caught_by_their_own_rule() {
    // 3 lane ticks = 6000 ps is inside Table 6-34's 6400 ps: the run is clean and the link works
    assert_eq!(faulted(Fault::LaneSkew(3), Fault::None), Vec::<&str>::new());
    assert_eq!(faulted(Fault::LaneSkew(4), Fault::None), vec!["U3-W1"]);
    assert_eq!(faulted(Fault::None, Fault::LaneSkew(4)), vec!["U3-W1"]);
    assert_eq!(faulted(Fault::LaneSkp(3), Fault::None), vec!["U3-W2"]);
    assert_eq!(faulted(Fault::LaneIdle(40), Fault::None), vec!["U3-W3"]);
    assert_eq!(faulted(Fault::LaneLfps(1), Fault::None), vec!["U3-W4"]);
}
