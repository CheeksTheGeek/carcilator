// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 1x2 is a SuperSpeedPlus configuration (USB 3.2 7.1.1: "The Gen 1x2 operation shall be based on SuperSpeedPlus USB"), so its link layer is the SuperSpeedPlus one on a Gen 1
//! line: 4-bit header sequence numbers (modulo 16, 7.2.2.1, 7.2.4.1), Type 1 / Type 2 Rx buffer credits LCRD1_A..D / LCRD2_A..D (7.2.4.1.8), the SuperSpeedPlus Link Control Word,
//! one good link command word is enough (7.3.5), reserved Port Capability fields (Table 8-7). Gen 1 framing, 8b/10b and the SKP rules of 6.4.3.2 stay. Model to model: the sequence
//! numbers reach 15 and Type 2 credits flow on a clean run (the checker is silent), a port that wraps its sequence numbers modulo 8 (the old behaviour) is caught.

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;

fn timing() -> Timing {
    Timing { x2: true, rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() }
}

fn check(b: &Bench) -> Checker {
    let mut c = Checker::new(CheckCfg { tseq_sets: 40, ..CheckCfg::gen1x2() });
    c.feed_taps(&b.down, &b.up, b.t);
    c
}

fn run(fault: Fault) -> (Bench, Checker) {
    let mut b = Bench::new(timing(), timing());
    b.host.mac.fault = fault;
    b.host.enumerate_and_loopback(&[1, 64, 1024, 3000, 0], 5, 7);
    let _ = b.run_to_done(6_000_000);
    let c = check(&b);
    (b, c)
}

#[test]
fn gen1x2_runs_the_superspeedplus_link_layer() {
    let (b, c) = run(Fault::None);
    assert_eq!(b.host.stats.failed, None);
    assert_eq!(b.host.stats.mismatches, 0);
    assert!(b.host.mac.splus() && b.dev.mac.splus() && !b.host.mac.cfg.gen2);
    for v in c.v.iter().take(8) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
    assert!(c.v.is_empty(), "{} violations", c.v.len());
    // header sequence numbers count past 7 (a 3-bit counter wraps there) up to 15 in both directions
    assert!(c.max_seq[0] > 7 && c.max_seq[1] > 7, "largest sequence numbers {:?}", c.max_seq);
    // asynchronous data packets are Type 2: their credits come back as LCRD2_x
    assert!(c.lcrd2[0] > 0 && c.lcrd2[1] > 0, "LCRD2 counts {:?}", c.lcrd2);
}

#[test]
fn a_three_bit_sequence_wrap_at_gen1x2_is_flagged() {
    // the old model: the port wraps at 8 as a SuperSpeed port; on this SuperSpeedPlus link the checker expects 8 after 7
    let (_, c) = run(Fault::Ss3Bit);
    let ids = c.rule_set();
    assert!(ids.contains(&"U3-L1"), "{ids:?}");
}
