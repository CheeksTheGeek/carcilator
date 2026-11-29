// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 2x1: host controller + device model-to-model (enumeration, bulk loopback), the link checker over the recorded line (clean and with live model faults).

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::proto::Job;

fn timing() -> Timing {
    Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() }
}

fn bench2() -> Bench {
    Bench::new(timing(), timing())
}

fn check(b: &Bench) -> Checker {
    let mut c = Checker::new(CheckCfg { tseq_sets: 40, ..CheckCfg::gen2() });
    c.feed_taps(&b.down.items, &b.up.items, b.t);
    c
}

#[test]
fn g2_enumerate_and_bulk_loopback() {
    let mut b = bench2();
    b.host.enumerate_and_loopback(&[1, 64, 1023, 1024, 1025, 3000, 0], 5, 7);
    assert!(b.run_to_done(20_000_000), "host program did not finish: {:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
    assert_eq!(b.host.stats.failed, None);
    assert_eq!(b.host.stats.controls, 6);
    assert_eq!(b.dev.stats.address, 5);
    assert_eq!(b.host.stats.mismatches, 0);
    assert_eq!(b.host.stats.bulk_in_bytes, b.host.stats.bulk_out_bytes);
    assert!(b.host.stats.itps > 0);
    assert_eq!(b.host.mac.stats.recoveries + b.dev.mac.stats.recoveries, 0);
}

#[test]
fn g2_the_checker_is_silent_on_a_clean_run() {
    let mut b = bench2();
    b.host.enumerate_and_loopback(&[1, 1024, 3000, 0], 5, 7);
    assert!(b.run_to_done(20_000_000), "{:?}", b.host.stats.failed);
    let c = check(&b);
    for v in c.v.iter().take(20) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
    assert!(c.v.is_empty(), "{} violations", c.v.len());
    assert!(c.u0_entries >= 1 && c.hp[0] > 10 && c.hp[1] > 10);
}

#[test]
fn g2_the_checker_is_silent_across_u1_and_u2() {
    let mut b = bench2();
    b.host.enumerate_and_loopback(&[100], 3, 7);
    b.host.jobs.push_back(Job::GoUx(Ux::U1));
    b.host.jobs.push_back(Job::BulkOut(vec![7; 30]));
    b.host.jobs.push_back(Job::BulkIn { expect: vec![7; 30] });
    b.host.jobs.push_back(Job::GoUx(Ux::U2));
    b.host.jobs.push_back(Job::BulkOut(vec![8; 31]));
    b.host.jobs.push_back(Job::BulkIn { expect: vec![8; 31] });
    assert!(b.run_to_done(20_000_000), "{:?}", b.host.stats.failed);
    let c = check(&b);
    for v in c.v.iter().take(20) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
    assert!(c.v.is_empty(), "{} violations", c.v.len());
    assert_eq!(b.host.mac.stats.u1_entries, 1);
    assert_eq!(b.host.mac.stats.u2_entries, 1);
}

/// Live model faults: the defect injected into one Gen 2 MAC of a running host + device pair is reported by its own rule ID.
fn faulted(dev: Fault, host: Fault, ticks: u64) -> Vec<&'static str> {
    let mut b = bench2();
    b.dev.mac.fault = dev;
    b.host.mac.fault = host;
    b.host.job_timeout = ms2(1);
    b.host.enumerate_and_loopback(&[10, 700, 2500], 4, 3);
    for _ in 0..ticks {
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
fn g2_live_model_faults_are_caught_by_their_own_rule() {
    let t = 1_000_000;
    assert_eq!(faulted(Fault::BadCrc16(3), Fault::None, t), vec!["U3-K1"]);
    assert_eq!(faulted(Fault::None, Fault::BadCrc5Lcw(13), t), vec!["U3-K2"]);
    assert_eq!(faulted(Fault::BadCrc32(2), Fault::None, t), vec!["U3-K4"]);
    assert_eq!(faulted(Fault::LcrdSkip(3), Fault::None, t), vec!["U3-L3"]);
    assert_eq!(faulted(Fault::ExtraLcrd(3), Fault::None, t), vec!["U3-L5"]);
    assert_eq!(faulted(Fault::SeqSkip(4), Fault::None, t), vec!["U3-L1"]);
}
