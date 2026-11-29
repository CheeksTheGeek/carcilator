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
    cfg.iso_out_eps = 1 << EP_ISO_OUT;
    cfg.iso_mps = ISO_MPS as u16;
    let mut c = Checker::new(cfg);
    c.feed_taps(&b.down, &b.up, b.t);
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

fn iso_out(gen2: bool, fault: u8) -> (Bench, Checker) {
    let mut b = bench(gen2);
    b.host.job_timeout = if gen2 { us2(20_000) } else { us(20_000) };
    b.host.fault_iso_out = fault;
    b.host.enumerate_and_loopback(&[], 5, 1);
    b.host.iso_out_program(6);
    assert!(b.run_to_done(30_000_000), "fault {fault}: {:?} host {:?}", b.host.stats.failed, b.host.mac.st);
    let c = check(&b, gen2);
    (b, c)
}

#[test]
fn isochronous_out_gen1_and_gen2() {
    for gen2 in [false, true] {
        let (b, c) = iso_out(gen2, 0);
        assert_eq!(b.host.stats.failed, None);
        assert_eq!(b.host.stats.iso_out_intervals, 6);
        assert_eq!((b.dev.stats.iso_out_accepted, b.dev.stats.iso_out_discarded), (12, 0), "every packet accepted, none answered");
        assert!(c.v.is_empty(), "{:?}", c.v.iter().map(|v| (v.rule.id(), v.msg.clone())).collect::<Vec<_>>());
    }
}

#[test]
fn isochronous_out_host_defects_are_found_by_their_own_rule() {
    for gen2 in [false, true] {
        // the second packet of every interval has sequence number 2: the device discards it (Table 8-35) and the rule is I5 alone
        let (b, c) = iso_out(gen2, 1);
        let mut ids: Vec<&str> = c.v.iter().map(|v| v.rule.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids, vec!["U3-I5"], "gen2 {gen2}: {:?}", c.v.iter().map(|v| v.msg.clone()).collect::<Vec<_>>());
        assert_eq!(b.dev.stats.iso_out_discarded, 6);
        // the last packet of every interval has LPF 0
        let (_, c) = iso_out(gen2, 2);
        let mut ids: Vec<&str> = c.v.iter().map(|v| v.rule.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids, vec!["U3-I6"], "gen2 {gen2}: {:?}", c.v.iter().map(|v| v.msg.clone()).collect::<Vec<_>>());
    }
}
