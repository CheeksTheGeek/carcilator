// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Isochronous service intervals of more than two data packets (USB 3.2 8.12.6.1, Table 8-33): an IN interval is read with several ACK TPs of at most bMaxBurst + 1 packets, the
//! next one carrying Seq Num[i+1] = Seq Num[i] + NumP[i] and no PING before it; an OUT interval is the host's packets back to back. Gen 1x1 and Gen 2x1; the device answers an
//! ACK TP with the wrong sequence number with nothing; the `U3-I8` negative (more packets than NumP) is a line negative in `negatives.rs`: on a line a device that sends more than NumP is indistinguishable from one answering the host's next ACK TP early.

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::proto::*;

fn bench(gen2: bool) -> Bench {
    let t = if gen2 { Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() } } else { Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() } };
    Bench::new(t.clone(), t)
}

fn check(b: &Bench, gen2: bool) -> Checker {
    let mut cfg = if gen2 { CheckCfg { tseq_sets: 40, ..CheckCfg::gen2() } } else { CheckCfg { tseq_sets: 40, ..Default::default() } };
    cfg.iso_eps = 1 << EP_ISO;
    cfg.iso_out_eps = 1 << EP_ISO_OUT;
    cfg.iso_mps = ISO_MPS as u16;
    let mut c = Checker::new(cfg);
    c.feed_taps(&b.down, &b.up, b.t);
    for v in c.v.iter().take(6) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    c
}

fn run_in(gen2: bool, pkts: u8, burst: u8) -> (Bench, Checker) {
    let mut b = bench(gen2);
    b.host.job_timeout = if gen2 { us2(20_000) } else { us(20_000) };
    b.host.iso_pkts = pkts;
    b.host.iso_burst = burst;
    b.dev.iso_pkts = pkts;
    b.host.enumerate_and_loopback(&[], 5, 1);
    b.host.jobs.push_back(Job::IsoIn { intervals: 6 });
    assert!(b.run_to_done(60_000_000), "pkts {pkts} burst {burst}: {:?} host {:?}", b.host.stats.failed, b.host.mac.st);
    assert_eq!(b.host.stats.failed, None);
    let c = check(&b, gen2);
    (b, c)
}

#[test]
fn intervals_of_three_to_eight_packets_in_bursts() {
    for gen2 in [false, true] {
        for (pkts, burst) in [(3u8, 3u8), (3, 2), (4, 2), (6, 4), (8, 3), (5, 1), (1, 2)] {
            let (b, c) = run_in(gen2, pkts, burst);
            assert!(c.v.is_empty(), "gen2 {gen2} pkts {pkts} burst {burst}");
            assert_eq!(b.dev.stats.iso_dps, 6 * u32::from(pkts), "gen2 {gen2} pkts {pkts} burst {burst}");
            assert_eq!(b.dev.stats.ping_responses, 6, "one PING per service interval, none before a further ACK TP");
            assert_eq!(b.host.stats.mismatches, 0);
        }
    }
}

#[test]
fn isochronous_out_of_three_to_eight_packets() {
    for gen2 in [false, true] {
        for pkts in [3u8, 5, 8] {
            let mut b = bench(gen2);
            b.host.job_timeout = if gen2 { us2(20_000) } else { us(20_000) };
            b.host.iso_pkts = pkts;
            b.host.enumerate_and_loopback(&[], 5, 1);
            b.host.iso_out_program(6);
            assert!(b.run_to_done(60_000_000), "pkts {pkts}: {:?}", b.host.stats.failed);
            assert_eq!(b.host.stats.failed, None);
            assert_eq!((b.dev.stats.iso_out_accepted, b.dev.stats.iso_out_discarded), (6 * u32::from(pkts), 0), "gen2 {gen2} pkts {pkts}");
            let c = check(&b, gen2);
            assert!(c.v.is_empty(), "gen2 {gen2} pkts {pkts}");
        }
    }
}

/// A further ACK TP with the wrong sequence number is `U3-I3` (the device ignores it: the interval never completes, so the host program times out).
#[test]
fn a_further_ack_tp_with_the_wrong_sequence_number_is_i3() {
    let mut b = bench(false);
    b.host.job_timeout = us(300);
    b.host.iso_pkts = 4;
    b.host.iso_burst = 2;
    b.dev.iso_pkts = 4;
    b.host.fault_iso_seq = true;
    b.host.enumerate_and_loopback(&[], 5, 1);
    b.host.jobs.push_back(Job::IsoIn { intervals: 2 });
    let _ = b.run_to_done(8_000_000);
    let c = check(&b, false);
    assert_eq!(c.rule_set(), vec!["U3-I3"]);
}
