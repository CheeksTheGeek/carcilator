// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Link Delay Measurement between the host model (LDM Responder) and the device model (LDM Requester) on Gen 1x1 and Gen 2x1 (USB 3.2 8.4.8): the exchanges complete, the
//! measured link delay is the one-way time of the bench, and the checker rules `U3-M1` / `U3-M2` / `U3-M3` stay silent; a requester that repeats its sequence number is `U3-M2`.

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;

fn run(gen2: bool, fault: bool) -> (Bench, Vec<&'static str>) {
    let t = if gen2 { Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() } } else { Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() } };
    let mut b = Bench::new(t.clone(), t);
    b.dev.enable_ldm();
    b.dev.fault_ldm_seq = fault;
    b.host.enumerate_and_loopback(&[1, 64], 5, 7);
    assert!(b.run_to_done(8_000_000), "{:?}", b.host.stats.failed);
    // let the exchanges finish
    let end = b.t + 400_000_000;
    while b.t < end {
        b.tick();
    }
    let mut c = Checker::new(if gen2 { CheckCfg { tseq_sets: 40, ..CheckCfg::gen2() } } else { CheckCfg { tseq_sets: 40, ..Default::default() } });
    c.feed_taps(&b.down, &b.up, b.t);
    for v in c.v.iter().take(5) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    let ids = c.rule_set();
    (b, ids)
}

#[test]
fn ldm_exchanges_complete_and_the_checker_is_silent() {
    for gen2 in [false, true] {
        let (b, ids) = run(gen2, false);
        assert_eq!(ids, Vec::<&str>::new(), "gen2 {gen2}");
        let rq = b.dev.ldm.as_ref().unwrap();
        assert_eq!(rq.exchanges, 3, "gen2 {gen2}");
        assert!(rq.ldm_valid);
        assert!(rq.link_delay_ps.abs() < 1_000_000, "gen2 {gen2}: link delay {} ps", rq.link_delay_ps);
        assert_eq!(b.host.ldm_resp.answered, 3);
    }
}

#[test]
fn a_requester_that_repeats_its_sequence_number_is_m2() {
    let (_, ids) = run(false, true);
    assert_eq!(ids, vec!["U3-M2"]);
}
