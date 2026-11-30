// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 2 scrambling disable (USB3 6.3.1.3, Table 6-6 bit 3, 7.5.4.10.1, 7.5.10.5.1): a port directed to disable scrambling asserts the bit in its TS2; both ports stop scrambling
//! their data blocks after the SDS (training sets stay scrambled); the idle symbols after the SDS then are 5Ah on the line. Gen 2x1 and Gen 2x2, Polling.Idle and Recovery.Idle;
//! a port that keeps scrambling is `U3-G10`.

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::proto::Job;
use usb3::sym::Sym;

fn timing(x2: bool) -> Timing {
    Timing { x2, rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() }
}

fn raw_idle_symbols(b: &Bench) -> [usize; 2] {
    let n = |tap: &usb3::sim::Tap| {
        tap.items
            .iter()
            .map(|(_, it)| match it {
                Item::Sym(s) => usize::from(*s == Sym::d(0x5a)),
                Item::Sym2(a, c) => usize::from(*a == Sym::d(0x5a)) + usize::from(*c == Sym::d(0x5a)),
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
        // U1 and back: the exit goes through Recovery, whose Recovery.Idle sends an SDS again
        b.host.jobs.push_back(Job::GoUx(Ux::U1));
        b.host.jobs.push_back(Job::BulkOut(vec![7; 30]));
        b.host.jobs.push_back(Job::BulkIn { expect: vec![7; 30] });
    }
    let ok = b.run_to_done(8_000_000);
    assert!(ok, "x2 {x2}: {:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
    let mut c = Checker::new(CheckCfg { tseq_sets: 40, ..if x2 { CheckCfg::gen2x2() } else { CheckCfg::gen2() } });
    c.feed_taps(&b.down, &b.up, b.t);
    for v in c.v.iter().take(5) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    (c.rule_set(), b)
}

#[test]
fn a_directed_port_and_its_partner_stop_scrambling_after_the_sds() {
    for x2 in [false, true] {
        for recovery in [false, true] {
            let (ids, b) = run(x2, true, Fault::None, recovery);
            assert_eq!(ids, Vec::<&str>::new(), "x2 {x2} recovery {recovery}");
            assert!(b.host.mac.stats.scr_off >= if recovery { 2 } else { 1 } && b.dev.mac.stats.scr_off >= if recovery { 2 } else { 1 }, "x2 {x2}: both ports saw the bit");
            let raw = raw_idle_symbols(&b);
            assert!(raw[0] > 100 && raw[1] > 100, "x2 {x2} recovery {recovery}: idle symbols 5Ah on the line in both directions, {raw:?}");
        }
    }
}

#[test]
fn without_the_bit_the_data_blocks_stay_scrambled() {
    for x2 in [false, true] {
        let (ids, b) = run(x2, false, Fault::None, true);
        assert_eq!(ids, Vec::<&str>::new());
        assert_eq!(b.host.mac.stats.scr_off + b.dev.mac.stats.scr_off, 0);
        let raw = raw_idle_symbols(&b);
        // scrambled idle is 5Ah in about one symbol of 256
        let total: usize = b.down.items.len().max(1);
        assert!(raw[0] * 50 < total && raw[1] * 50 < total, "x2 {x2}: {raw:?} of {total}");
    }
}

#[test]
fn a_port_that_keeps_scrambling_is_g10_alone() {
    for x2 in [false, true] {
        let (ids, _) = run(x2, true, Fault::KeepScrambling, false);
        assert_eq!(ids, vec!["U3-G10"], "x2 {x2}");
    }
}
