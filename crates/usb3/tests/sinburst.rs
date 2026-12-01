// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The bulk IN stream protocol beyond one packet per stream (USB 3.2 8.12.1.4.2, Figures 8-39, 8-40): bursts that the host ends (INMvData Burst End), retries inside Move Data
//! (ACK with Rty, also at a burst end) and ACK(Deferred) (Deferred Prime Pipe / Burst End -> Idle), host and device model on Gen 1x1 and Gen 2x1, the checker silent
//! (`U3-S2`, `U3-S3`, `U3-S7` and the generic data packet rules hold).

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
    cfg.stream_eps = 1 << EP_STREAM;
    cfg.stream_out_eps = 1 << EP_STREAM_OUT;
    cfg.hub = true;
    cfg.iso_eps = 1 << EP_ISO;
    cfg.iso_out_eps = 1 << EP_ISO_OUT;
    cfg.iso_mps = ISO_MPS as u16;
    let mut c = Checker::new(cfg);
    c.feed_taps(&b.down, &b.up, b.t);
    c
}

/// `sid` (4: three packets, 5: four) with bursts of `burst` packets; `retry_at`: the nth data packet is received in error; `retry_end`: that ends the burst with Retry; `defer`: the first
/// restart is an ACK(Deferred).
fn run(gen2: bool, sid: u16, burst: u8, retry_at: Option<u32>, retry_end: bool, defer: bool) -> (Bench, Checker) {
    let mut b = bench(gen2);
    b.host.job_timeout = if gen2 { us2(20_000) } else { us(20_000) };
    b.host.enumerate_and_loopback(&[], 5, 1);
    b.host.streams_burst_program(sid, burst, retry_at, retry_end, defer);
    assert!(b.run_to_done(30_000_000), "sid {sid} burst {burst} retry {retry_at:?}/{retry_end} defer {defer}: {:?} host {:?}", b.host.stats.failed, b.host.mac.st);
    assert_eq!(b.host.stats.failed, None);
    assert_eq!(b.host.stats.mismatches, 0);
    let c = check(&b, gen2);
    for v in c.v.iter().take(8) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
    (b, c)
}

fn cases(gen2: bool) {
    // (sid, burst, retry_at, retry_end, defer, bursts the host ended, retries, deferred)
    type Row = (u16, u8, Option<u32>, bool, bool, u32, u32, u32);
    let table: [Row; 8] = [
        (4, 3, None, false, false, 0, 0, 0),
        (4, 2, None, false, false, 1, 0, 0),
        (5, 2, None, false, false, 1, 0, 0),
        (5, 1, None, false, false, 3, 0, 0),
        (4, 2, Some(1), false, false, 1, 1, 0),
        (4, 2, Some(2), true, false, 1, 1, 0),
        (4, 2, None, false, true, 1, 0, 1),
        (5, 2, Some(2), true, true, 2, 1, 1),
    ];
    for (sid, burst, rty, rend, defer, bursts, retries, deferred) in table {
        let (b, c) = run(gen2, sid, burst, rty, rend, defer);
        let what = format!("gen2 {gen2} sid {sid} burst {burst} retry {rty:?}/{rend} defer {defer}");
        assert_eq!(b.host.stats.sin_streams, 1, "{what}");
        assert_eq!(b.host.stats.sin_pkts, u32::from(sin_pkts(sid)), "{what}");
        assert_eq!(b.host.stats.sin_bursts, bursts, "{what}");
        assert_eq!(b.host.stats.sin_retries, retries, "{what}");
        assert_eq!(b.dev.sp_bursts, bursts, "{what}: device bursts");
        assert_eq!(b.dev.sp_retries, retries, "{what}");
        assert_eq!(b.dev.sp_deferred, deferred, "{what}");
        assert!(c.v.is_empty(), "{what}: {:?}", c.rule_set());
    }
}

#[test]
fn in_stream_bursts_retries_and_deferred_gen1() {
    cases(false);
}

#[test]
fn in_stream_bursts_retries_and_deferred_gen2() {
    cases(true);
}
