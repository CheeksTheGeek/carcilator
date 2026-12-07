// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 1 scrambling disable (USB3 6.3.1.3, Table 6-6 bit 3, 7.5.4.10.1 and 7.5.10.5.1 bullets "The port in Gen 1 operation shall disable the scrambling if directed, or if the Disabling
//! Scrambling bit is asserted in the TS2 ordered set received"): both ports send their logical idle symbols as plain 00h from the Idle state on; the training sets are unchanged.
//! Gen 1x1 and Gen 1x2, Polling.Idle and Recovery.Idle; a port that keeps scrambling is `U3-G10` alone (Gen 1x1).

mod common;

use common::*;
use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::proto::Job;
use usb3::sym::Sym;

fn timing(x2: bool) -> Timing {
    Timing { x2, rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() }
}

/// Plain 00h data symbols on the line, per direction.
fn plain_zero(b: &Bench) -> [usize; 2] {
    let n = |tap: &usb3::sim::Tap| {
        tap.items
            .iter()
            .map(|(_, it)| match it {
                Item::Sym(s) => usize::from(*s == Sym::d(0)),
                Item::Sym2(a, c) => usize::from(*a == Sym::d(0)) + usize::from(*c == Sym::d(0)),
                _ => 0,
            })
            .sum::<usize>()
    };
    [n(&b.down), n(&b.up)]
}

fn run(x2: bool, host_off: bool, dev_fault: Fault, recovery: bool) -> (Vec<&'static str>, Bench) {
    let mut b = Bench::new(timing(x2), timing(x2));
    b.host.mac.disable_scrambling = host_off;
    b.dev.mac.fault = dev_fault;
    b.host.enumerate_and_loopback(&[1, 64, 1024], 5, 7);
    if recovery {
        b.host.jobs.push_back(Job::GoUx(Ux::U1));
        b.host.jobs.push_back(Job::BulkOut(vec![7; 30]));
        b.host.jobs.push_back(Job::BulkIn { expect: vec![7; 30] });
    }
    let ok = b.run_to_done(8_000_000);
    assert!(ok, "x2 {x2}: {:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
    let mut c = Checker::new(CheckCfg { tseq_sets: 40, ..if x2 { CheckCfg::gen1x2() } else { CheckCfg::default() } });
    c.feed_taps(&b.down, &b.up, b.t);
    for v in c.v.iter().take(5) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    (c.rule_set(), b)
}

#[test]
fn a_directed_gen1_port_and_its_partner_send_plain_idle_after_the_ts2() {
    for x2 in [false, true] {
        for recovery in [false, true] {
            let (ids, b) = run(x2, true, Fault::None, recovery);
            assert_eq!(ids, Vec::<&str>::new(), "x2 {x2} recovery {recovery}");
            let want = if recovery { 2 } else { 1 };
            assert!(b.host.mac.stats.scr_off >= want && b.dev.mac.stats.scr_off >= want, "x2 {x2}: both ports saw the bit");
            let raw = plain_zero(&b);
            assert!(raw[0] > 100 && raw[1] > 100, "x2 {x2} recovery {recovery}: plain 00h idle symbols on the line in both directions, {raw:?}");
        }
    }
}

#[test]
fn without_the_bit_gen1_idle_stays_scrambled() {
    for x2 in [false, true] {
        let (ids, b) = run(x2, false, Fault::None, true);
        assert_eq!(ids, Vec::<&str>::new());
        assert_eq!(b.host.mac.stats.scr_off + b.dev.mac.stats.scr_off, 0);
        // plain 00h appears only in the training sets (D0.0), zero payload and 1 / 256 of the scrambled idle symbols: far fewer than with the bit asserted
        let raw = plain_zero(&b);
        let (_, off) = run(x2, true, Fault::None, true);
        let off = plain_zero(&off);
        assert!(raw[0] * 5 < off[0] && raw[1] * 5 < off[1], "x2 {x2}: {raw:?} against {off:?} with the bit");
    }
}

#[test]
fn a_gen1_port_that_keeps_scrambling_is_g10_alone() {
    let (ids, _) = run(false, true, Fault::KeepScrambling, false);
    assert_eq!(ids, vec!["U3-G10"]);
}

/// Line level (the checker's own tracking): the downstream port asserts the bit in its TS2 and sends plain idle, the upstream port keeps scrambling (G10, once: the receiver follows the line);
/// with both following the bit the line is clean; a bit seen with both ports scrambling is G10 too.
#[test]
fn the_checker_reads_the_gen1_bits_per_direction() {
    let mut w = W::new();
    w.lf1 = [8, 0];
    w.scr1 = [true, true];
    w.to_u0();
    w.run(200);
    assert_eq!(w.end(), Vec::<&str>::new(), "bit asserted by one port, both send plain idle");
    let mut w = W::new();
    w.lf1 = [8, 0];
    w.scr1 = [true, false];
    w.to_u0();
    w.run(200);
    assert_eq!(w.end(), vec!["U3-G10"], "the upstream port keeps scrambling");
    let mut w = W::new();
    w.lf1 = [8, 0];
    w.scr1 = [false, false];
    w.to_u0();
    w.run(200);
    assert_eq!(w.end(), vec!["U3-G10"], "the bit was asserted and nobody stopped scrambling");
}
