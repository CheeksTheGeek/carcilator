// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Isochronous IN transfers (PING / PING_RESPONSE, ITP-paced service intervals) and bulk IN streams (Prime, device-started and host-started streams, rejection) between the
//! host and the device model on Gen 1x1 and Gen 2x1, with the link checker silent (stream endpoint 2, isochronous endpoint 3 are named in the checker configuration).

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::proto::*;

fn bench(gen2: bool) -> Bench {
    let t = if gen2 { Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() } } else { Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() } };
    Bench::new(t.clone(), t)
}

pub fn check(b: &Bench, gen2: bool) -> Checker {
    let mut cfg = if gen2 { CheckCfg { tseq_sets: 40, ..CheckCfg::gen2() } } else { CheckCfg { tseq_sets: 40, ..Default::default() } };
    cfg.stream_eps = 1 << EP_STREAM;
    cfg.iso_eps = 1 << EP_ISO;
    cfg.iso_mps = ISO_MPS as u16;
    let mut c = Checker::new(cfg);
    c.feed_taps(&b.down.items, &b.up.items, b.t);
    c
}

fn silent(b: &Bench, gen2: bool) {
    let c = check(b, gen2);
    for v in c.v.iter().take(10) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
    assert!(c.v.is_empty(), "{} violations", c.v.len());
}

fn streams(gen2: bool) {
    for (n, reject) in [(1u16, false), (3, false), (1, true), (3, true)] {
        let mut b = bench(gen2);
        b.host.job_timeout = if gen2 { us2(20_000) } else { us(20_000) };
        b.host.enumerate_and_loopback(&[], 5, 1);
        b.host.streams_program(n, reject);
        assert!(b.run_to_done(30_000_000), "n {n} reject {reject}: {:?} host {:?}", b.host.stats.failed, b.host.mac.st);
        assert_eq!(b.host.stats.failed, None);
        assert_eq!(b.dev.stats.stream_dps, n as u32, "every stream delivered once");
        assert_eq!(b.host.stats.mismatches, 0);
        silent(&b, gen2);
    }
}

#[test]
fn streams_gen1() {
    streams(false);
}

#[test]
fn streams_gen2() {
    streams(true);
}

fn iso(gen2: bool) {
    let mut b = bench(gen2);
    b.host.job_timeout = if gen2 { us2(20_000) } else { us(20_000) };
    b.host.enumerate_and_loopback(&[], 5, 1);
    b.host.jobs.push_back(Job::IsoIn { intervals: 6 });
    assert!(b.run_to_done(30_000_000), "{:?} host {:?}", b.host.stats.failed, b.host.mac.st);
    assert_eq!(b.host.stats.failed, None);
    assert_eq!(b.dev.stats.iso_dps, 12);
    assert_eq!(b.dev.stats.ping_responses, 6);
    silent(&b, gen2);
}

#[test]
fn isochronous_gen1() {
    iso(false);
}

#[test]
fn isochronous_gen2() {
    iso(true);
}
