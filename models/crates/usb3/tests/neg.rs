// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SuperSpeedPlus capability negotiation, model to model (USB 3.2 6.9.4, 6.9.5, 7.5.4): SCD1 / SCD2 / LBPM end to end, Gen 2 operation when both ports are Gen 2 capable,
//! fall back to Gen 1 otherwise (SuperSpeed partner, Gen 1x1 SuperSpeedPlus partner), the tick period of each port changing at Polling.RxEQ.

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::sim::Link;

/// A negotiating port with the long timers shortened (the Gen 1 phase and the Gen 2 phase alike).
pub fn ssp(cap_gen2: bool) -> Timing {
    let alt = Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() };
    Timing { rxdetect_quiet: 50, tseq_sets: 40, ssp: true, cap_gen2, alt: Some(Box::new(alt)), ..Timing::default() }
}

fn fast_ss() -> Timing {
    Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() }
}

fn to_u0(l: &mut Link) {
    assert!(l.run_until(4_000_000, |l| l.host.in_u0() && l.dev.in_u0() && l.host.quiescent() && l.dev.quiescent()), "did not reach U0: host {:?} dev {:?}", l.host.st, l.dev.st);
}

#[test]
fn both_gen2_capable_negotiate_gen2() {
    let mut l = Link::new(ssp(true), ssp(true));
    to_u0(&mut l);
    assert!(l.host.cfg.gen2 && l.dev.cfg.gen2);
    assert_eq!((l.host.cfg.tick_ps, l.dev.cfg.tick_ps), (G2_TICK_PS, G2_TICK_PS));
    assert_eq!(l.host.stats.recoveries + l.dev.stats.recoveries, 0);
}

#[test]
fn gen2_port_against_gen1x1_ssp_port_falls_back_to_gen1() {
    for (a, b) in [(true, false), (false, true), (false, false)] {
        let mut l = Link::new(ssp(a), ssp(b));
        to_u0(&mut l);
        assert!(!l.host.cfg.gen2 && !l.dev.cfg.gen2, "{a} {b}");
        assert_eq!(l.host.cfg.tick_ps, TICK_PS);
        assert_eq!(l.host.stats.recoveries + l.dev.stats.recoveries, 0);
    }
}

#[test]
fn ssp_port_against_superspeed_port_falls_back_to_gen1() {
    let mut l = Link::new(ssp(true), fast_ss());
    to_u0(&mut l);
    assert!(!l.host.cfg.gen2 && !l.dev.cfg.gen2);
    let mut l = Link::new(fast_ss(), ssp(true));
    to_u0(&mut l);
    assert!(!l.host.cfg.gen2 && !l.dev.cfg.gen2);
}

#[test]
fn negotiated_gen2_runs_enumeration_and_bulk() {
    let mut b = Bench::new(ssp(true), ssp(true));
    b.host.enumerate_and_loopback(&[1, 64, 1024, 3000, 0], 5, 7);
    assert!(b.run_to_done(40_000_000), "host program did not finish: {:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
    assert_eq!(b.host.stats.failed, None);
    assert_eq!(b.host.stats.mismatches, 0);
    assert!(b.host.mac.cfg.gen2 && b.dev.mac.cfg.gen2);
}

/// The checker that infers the rate: Gen 1 until the SCD / LBPM it observed say otherwise.
fn auto_checker() -> Checker {
    Checker::new(CheckCfg::auto(CheckCfg { tseq_sets: 40, ..Default::default() }, CheckCfg { tseq_sets: 40, ..CheckCfg::gen2() }))
}

fn run_checked(a: Timing, b: Timing) -> (Bench, Checker) {
    let mut bench = Bench::new(a, b);
    bench.host.enumerate_and_loopback(&[1, 64, 1024, 3000, 0], 5, 7);
    assert!(bench.run_to_done(40_000_000), "host program did not finish: {:?} host {:?} dev {:?}", bench.host.stats.failed, bench.host.mac.st, bench.dev.mac.st);
    let mut c = auto_checker();
    c.feed_taps(&bench.down, &bench.up, bench.t);
    (bench, c)
}

fn report(c: &Checker) {
    for v in c.v.iter().take(12) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
}

#[test]
fn the_checker_infers_gen2_from_the_lbpm_and_stays_silent() {
    let (b, c) = run_checked(ssp(true), ssp(true));
    report(&c);
    assert!(c.v.is_empty(), "{:?}", c.rule_set());
    assert!(c.is_gen2(), "the matched capability is Gen 2x1");
    assert!(b.host.mac.cfg.gen2);
}

#[test]
fn the_checker_infers_gen1_after_a_fallback_and_stays_silent() {
    for (a, d) in [(ssp(true), ssp(false)), (ssp(false), ssp(true)), (ssp(true), fast_ss()), (fast_ss(), ssp(true)), (ssp(false), ssp(false))] {
        let (b, c) = run_checked(a, d);
        report(&c);
        assert!(c.v.is_empty(), "{:?}", c.rule_set());
        assert!(!c.is_gen2());
        assert!(!b.host.mac.cfg.gen2);
    }
}

/// A Warm Reset takes a negotiated Gen 2 link back through Rx.Detect at the Gen 1 tick and negotiates again.
#[test]
fn a_warm_reset_renegotiates_from_the_gen1_tick() {
    let mut t = ssp(true);
    t.warm_detect = 50_000;
    t.t_reset = 200_000;
    let mut alt = *t.alt.take().unwrap();
    alt.warm_detect = 50_000 * TICK_PS / G2_TICK_PS;
    alt.t_reset = 200_000 * TICK_PS / G2_TICK_PS;
    t.alt = Some(Box::new(alt));
    let mut l = Link::new(t.clone(), t);
    to_u0(&mut l);
    assert!(l.host.cfg.gen2);
    l.host.verbose = true;
    l.dev.verbose = true;
    l.host.warm_reset();
    // both ports leave the Gen 2 tick for Rx.Detect
    assert!(l.run_until(400_000, |l| !l.host.cfg.gen2 && !l.dev.cfg.gen2), "host {:?} dev {:?}", l.host.st, l.dev.st);
    assert_eq!(l.host.cfg.tick_ps, TICK_PS);
    let ok = l.run_until(4_000_000, |l| l.host.in_u0() && l.dev.in_u0() && l.host.quiescent() && l.dev.quiescent());
    if !ok {
        for x in l.host.log.iter().chain(l.dev.log.iter()) {
            eprintln!("{x}");
        }
    }
    assert!(ok);
    assert!(l.host.cfg.gen2 && l.dev.cfg.gen2, "negotiated Gen 2 again");
    assert_eq!((l.host.stats.warm_resets, l.dev.stats.warm_resets), (1, 1));
}

/// The checker that infers the rate follows a Warm Reset back to Gen 1 (the ports negotiate again from the Gen 1 tick) and adopts Gen 2 again from the new negotiation.
#[test]
fn the_checker_follows_a_warm_reset_back_to_gen1_and_renegotiates() {
    let mut t = ssp(true);
    t.warm_detect = 50_000;
    t.t_reset = 200_000;
    let mut alt = *t.alt.take().unwrap();
    alt.warm_detect = 50_000 * TICK_PS / G2_TICK_PS;
    alt.t_reset = 200_000 * TICK_PS / G2_TICK_PS;
    t.alt = Some(Box::new(alt));
    let mk = |mut c: CheckCfg, tick: u64| {
        let w = 200_000 * TICK_PS / tick;
        c.tseq_sets = 40;
        c.warm_class = w / 12;
        c.treset = (w * 8 / 10, w * 12 / 10);
        c.treset_delay = (w / 10, w / 2);
        c
    };
    let mut c = Checker::new(CheckCfg::auto(mk(CheckCfg::default(), TICK_PS), mk(CheckCfg::gen2(), G2_TICK_PS)));
    let mut l = Link::new(t.clone(), t);
    to_u0(&mut l);
    assert!(l.host.cfg.gen2);
    l.host.warm_reset();
    // the Warm Reset LFPS ends and both ports are back in Rx.Detect at the Gen 1 tick
    assert!(l.run_until(4_000_000, |l| !l.host.cfg.gen2 && !l.dev.cfg.gen2 && l.host.st == L::RxDetectQuiet && l.dev.st == L::RxDetectQuiet), "host {:?} dev {:?}", l.host.st, l.dev.st);
    let split = l.t;
    let part = |tap: &usb3::sim::Tap, from: u64, to: u64| {
        let mut o = usb3::sim::Tap::default();
        for (i, &(t, it)) in tap.items.iter().enumerate() {
            if t >= from && t < to {
                o.push(t, it, tap.periods[i]);
            }
        }
        o
    };
    c.feed_taps(&part(&l.down, 0, split), &part(&l.up, 0, split), split);
    report(&c);
    assert!(c.v.is_empty(), "{:?}", c.rule_set());
    assert!(!c.is_gen2(), "after the Warm Reset the checker believes Gen 1 again");
    assert!(l.run_until(4_000_000, |l| l.host.in_u0() && l.dev.in_u0() && l.host.quiescent() && l.dev.quiescent()));
    let end = l.t;
    c.feed_taps(&part(&l.down, split, end + 1), &part(&l.up, split, end + 1), end);
    report(&c);
    assert!(c.v.is_empty(), "{:?}", c.rule_set());
    assert!(c.is_gen2(), "the second negotiation adopts Gen 2 again");
}
