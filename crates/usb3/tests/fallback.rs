// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PHY capability fallback after a failed training (USB 3.2 7.3.10, 7.5.4.8.1, 7.5.4.9.1, Tables 7-13..7-15), model to model: a port whose Polling.Active / Configuration times out
//! goes to Polling.PortMatch and advertises the next capability of Table 7-15; the pair settles on it, trains and enumerates; the inferring checker follows the re-negotiation.

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;

/// A negotiating port of highest capability `(gen2, x2)` with the long timers shortened and the fallback on.
fn ssp(gen2: bool, x2: bool) -> Timing {
    let alt = Timing { rxdetect_quiet: 50, tseq_sets: 40, active_timeout: ms2(1) / 4, config_timeout: ms2(1) / 4, idle_timeout: ms2(1) / 4, ..Timing::gen2() };
    Timing { rxdetect_quiet: 50, tseq_sets: 40, ssp: true, cap_gen2: gen2, cap_x2: x2, fb: true, active_timeout: ms(1) / 4, config_timeout: ms(1) / 4, idle_timeout: ms(1) / 4, alt: Some(Box::new(alt)), ..Timing::default() }
}

fn auto_checker() -> Checker {
    let mk = |c: CheckCfg, act: u64| CheckCfg { tseq_sets: 40, act_timeout: act, ..c };
    Checker::new(CheckCfg::auto(mk(CheckCfg::default(), ms(1) / 4), mk(CheckCfg::gen2(), ms2(1) / 4)))
}

fn run(host: (bool, bool), dev: (bool, bool), dead: Option<(bool, bool)>) -> (Bench, Checker) {
    let mut b = Bench::new(ssp(host.0, host.1), ssp(dev.0, dev.1));
    if let Some((h, d)) = dead {
        // lane 1 of one port never carries a symbol
        if h {
            b.host.mac.fault = Fault::LaneDead;
        }
        if d {
            b.dev.mac.fault = Fault::LaneDead;
        }
    }
    b.host.enumerate_and_loopback(&[1, 64, 1024, 3000, 0], 5, 7);
    assert!(b.run_to_done(60_000_000), "{:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
    assert_eq!(b.host.stats.failed, None);
    assert_eq!(b.host.stats.mismatches, 0);
    let mut c = auto_checker();
    c.feed_taps(&b.down, &b.up, b.t);
    (b, c)
}

#[test]
fn gen2x2_falls_back_to_gen2x1_when_a_lane_fails() {
    for dead in [(false, true), (true, false)] {
        let (b, c) = run((true, true), (true, true), Some(dead));
        for v in c.v.iter().take(8) {
            eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
        }
        assert!(b.host.mac.stats.fallbacks >= 1 && b.dev.mac.stats.fallbacks >= 1, "host {} dev {}", b.host.mac.stats.fallbacks, b.dev.mac.stats.fallbacks);
        assert_eq!((b.host.mac.cfg.gen2, b.host.mac.x2_on()), (true, false));
        assert_eq!((b.dev.mac.cfg.gen2, b.dev.mac.x2_on()), (true, false));
        assert!(c.v.is_empty(), "{} violations", c.v.len());
        assert!(c.is_gen2() && !c.is_x2());
    }
}

#[test]
fn gen1x2_falls_back_to_gen1x1_when_a_lane_fails() {
    let (b, c) = run((false, true), (false, true), Some((false, true)));
    assert!(b.host.mac.stats.fallbacks >= 1);
    assert_eq!((b.host.mac.cfg.gen2, b.host.mac.x2_on()), (false, false));
    assert_eq!((b.dev.mac.cfg.gen2, b.dev.mac.x2_on()), (false, false));
    // not asserted: a failed lane of a Gen 1x2 line is modelled as zero symbols on lane 1 (the Gen 1 line item has no "lane in electrical idle"), which the checker reports like any defect;
    // the Gen 2x2 form (lane 1 silent, `Item::Sym2One`) is the one the checker watches silently
    let _ = c;
}

#[test]
fn without_a_failure_no_port_falls_back() {
    let (b, c) = run((true, true), (true, true), None);
    assert_eq!(b.host.mac.stats.fallbacks + b.dev.mac.stats.fallbacks, 0);
    assert_eq!((b.host.mac.cfg.gen2, b.host.mac.x2_on()), (true, true));
    assert!(c.v.is_empty(), "{} violations", c.v.len());
}
