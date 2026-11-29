// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Protocol-layer retransmission, model-to-model on Gen 1x1 and Gen 2x1: the host sends an OUT data packet again after an ACK with the Retry bit (payload error), the
//! data still arrives intact, and the checker reports only the injected payload CRC error.

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;

fn run(gen2: bool, n: u32) -> (Bench, Vec<&'static str>) {
    let t = if gen2 { Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() } } else { Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() } };
    let mut b = Bench::new(t.clone(), t);
    b.host.mac.fault = Fault::BadCrc32(n);
    b.host.job_timeout = if gen2 { ms2(5) } else { ms(5) };
    b.host.enumerate_and_loopback(&[3000, 100], 4, 3);
    assert!(b.run_to_done(60_000_000), "n={n}: {:?}", b.host.stats.failed);
    let cfg = if gen2 { CheckCfg { tseq_sets: 40, ..CheckCfg::gen2() } } else { CheckCfg { tseq_sets: 40, ..Default::default() } };
    let mut c = Checker::new(cfg);
    c.feed_taps(&b.down.items, &b.up.items, b.t);
    for v in c.v.iter().take(5) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    let r = c.rule_set();
    (b, r)
}

fn retransmission(gen2: bool) {
    let mut hit = 0;
    for n in 7..14 {
        let (b, rules) = run(gen2, n);
        assert_eq!(b.host.stats.failed, None);
        assert_eq!(b.host.stats.mismatches, 0, "n={n}: data intact after the retry");
        assert_eq!(b.host.stats.bulk_in_bytes, 3100);
        if b.host.stats.retries > 0 {
            hit += 1;
            assert_eq!(rules, vec!["U3-K4"], "n={n}");
        }
    }
    assert!(hit >= 2, "the payload CRC fault hit a bulk OUT data packet in {hit} runs");
}

#[test]
fn out_retransmission_after_ack_with_retry_gen1() {
    retransmission(false);
}

#[test]
fn out_retransmission_after_ack_with_retry_gen2() {
    retransmission(true);
}
