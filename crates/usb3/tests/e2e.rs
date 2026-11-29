// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host controller + device model-to-model: enumeration over the default control pipe and bulk loopback.

use usb3::bench::Bench;
use usb3::mac::*;
use usb3::proto::{CONFIG_LEN, Job};

fn bench() -> Bench {
    let t = Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() };
    Bench::new(t.clone(), t)
}

#[test]
fn enumerate_and_bulk_loopback() {
    let mut b = bench();
    b.host.enumerate_and_loopback(&[1, 64, 1023, 1024, 1025, 3000, 0], 5, 7);
    assert!(b.run_to_done(5_000_000), "host program did not finish: {:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
    assert_eq!(b.host.stats.failed, None);
    assert_eq!(b.host.stats.controls, 6);
    assert_eq!(b.host.stats.got_descriptor.len(), CONFIG_LEN as usize);
    assert_eq!(b.dev.stats.address, 5);
    assert!(b.dev.stats.configured);
    assert_eq!(b.host.stats.mismatches, 0);
    assert_eq!(b.host.stats.bulk_out_bytes, 1 + 64 + 1023 + 1024 + 1025 + 3000);
    assert_eq!(b.host.stats.bulk_in_bytes, b.host.stats.bulk_out_bytes);
    assert!(b.host.stats.itps > 0);
    assert_eq!(b.host.mac.stats.recoveries + b.dev.mac.stats.recoveries, 0);
}

#[test]
fn u1_between_transfers() {
    let mut b = bench();
    b.host.enumerate_and_loopback(&[], 2, 1);
    let data: Vec<u8> = (0..100u32).map(|i| i as u8).collect();
    b.host.jobs.push_back(Job::GoUx(Ux::U1));
    b.host.jobs.push_back(Job::BulkOut(data.clone()));
    b.host.jobs.push_back(Job::BulkIn { expect: data });
    assert!(b.run_to_done(5_000_000), "{:?}", b.host.stats.failed);
    assert_eq!(b.host.stats.failed, None);
    assert_eq!(b.host.mac.stats.u1_entries, 1);
    assert!(b.host.mac.stats.ux_exits >= 1);
}

#[test]
fn delayed_echo_gives_nrdy_then_erdy() {
    let mut b = bench();
    b.dev.echo_delay = us(50);
    b.host.enumerate_and_loopback(&[10, 2000], 2, 1);
    assert!(b.run_to_done(5_000_000), "{:?}", b.host.stats.failed);
    assert_eq!(b.host.stats.failed, None);
    assert!(b.host.stats.nrdy >= 1 && b.host.stats.erdy >= 1, "nrdy {} erdy {}", b.host.stats.nrdy, b.host.stats.erdy);
}

fn check(b: &Bench) -> usb3::checker::Checker {
    let mut c = usb3::checker::Checker::new(usb3::checker::CheckCfg { tseq_sets: 40, ..Default::default() });
    c.feed_taps(&b.down.items, &b.up.items, b.t);
    c
}

#[test]
fn the_checker_is_silent_on_a_clean_run() {
    let mut b = bench();
    b.host.enumerate_and_loopback(&[1, 1024, 3000, 0], 5, 7);
    assert!(b.run_to_done(5_000_000), "{:?}", b.host.stats.failed);
    let c = check(&b);
    for v in c.v.iter().take(20) {
        eprintln!("{}", v.rule.id().to_string() + " " + &v.msg + " t=" + &v.t.to_string());
    }
    assert!(c.v.is_empty(), "{} violations", c.v.len());
    assert!(c.u0_entries >= 1 && c.hp[0] > 10 && c.hp[1] > 10);
}

#[test]
fn the_checker_is_silent_across_u1_and_u2() {
    let mut b = bench();
    b.host.enumerate_and_loopback(&[100], 3, 7);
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
    assert_eq!(b.host.mac.stats.u1_entries, 1);
    assert_eq!(b.host.mac.stats.u2_entries, 1);
}

/// Live model faults: the defect injected into one MAC of a running host + device pair is reported by its own rule ID.
fn faulted(dev: Fault, host: Fault, ticks: u64) -> Vec<&'static str> {
    let mut b = bench();
    b.dev.mac.fault = dev;
    b.host.mac.fault = host;
    b.host.job_timeout = ms(1);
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
fn live_model_faults_are_caught_by_their_own_rule() {
    let t = 400_000;
    assert_eq!(faulted(Fault::BadCrc16(3), Fault::None, t), vec!["U3-K1"]);
    assert_eq!(faulted(Fault::None, Fault::BadCrc5Lcw(9), t), vec!["U3-K2"]);
    assert_eq!(faulted(Fault::BadCrc32(2), Fault::None, t), vec!["U3-K4"]);
    assert_eq!(faulted(Fault::LcrdSkip(3), Fault::None, t), vec!["U3-L3"]);
    assert_eq!(faulted(Fault::ExtraLcrd(3), Fault::None, t), vec!["U3-L5"]);
}
