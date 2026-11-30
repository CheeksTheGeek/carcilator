// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! x2 capability negotiation (USB 3.2 7.5.4.5, Tables 7-13, 7-14, 7-15), model to model: the PHY Capability LBPM carries the dual-lane bit (b6), the ports settle on the common
//! capability of Table 7-14, a matched Gen 1x2 link trains both lanes and runs the protocol, and the inferring checker follows the Rust models to the same width.

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::neg::*;
use usb3::sim::Link;

/// A negotiating port of highest capability `(gen2, x2)` with the long timers shortened.
fn ssp(gen2: bool, x2: bool) -> Timing {
    let alt = Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() };
    Timing { rxdetect_quiet: 50, tseq_sets: 40, ssp: true, cap_gen2: gen2, cap_x2: x2, alt: Some(Box::new(alt)), ..Timing::default() }
}

fn to_u0(l: &mut Link) {
    assert!(l.run_until(4_000_000, |l| l.host.in_u0() && l.dev.in_u0() && l.host.quiescent() && l.dev.quiescent()), "did not reach U0: host {:?} dev {:?}", l.host.st, l.dev.st);
}

#[test]
fn table_7_14_start_up_match_for_every_pair_of_capabilities() {
    // rows UFP, columns DFP, in the order Gen 1x1, Gen 1x2, Gen 2x1, Gen 2x2 (Table 7-14); (gen2, x2)
    let caps = [(false, false), (false, true), (true, false), (true, true)];
    let table = [
        [(false, false), (false, false), (false, false), (false, false)],
        [(false, false), (false, true), (false, false), (false, true)],
        [(false, false), (false, false), (true, false), (true, false)],
        [(false, false), (false, true), (true, false), (true, true)],
    ];
    for (u, ufp) in caps.iter().enumerate() {
        for (d, dfp) in caps.iter().enumerate() {
            assert_eq!(startup_match(*ufp, *dfp), table[u][d], "UFP {ufp:?} DFP {dfp:?}");
        }
    }
}

#[test]
fn table_7_15_fallback_order() {
    assert_eq!(fallback((true, true)), Some((true, false)));
    assert_eq!(fallback((true, false)), Some((false, true)));
    assert_eq!(fallback((false, true)), Some((false, false)));
    assert_eq!(fallback((false, false)), None);
}

#[test]
fn lbpm_carries_the_dual_lane_bit() {
    assert_eq!(decode_lbpm(cap_byte2(false, true)), Lbpm::Cap { gen2: false, x2: true });
    assert_eq!(decode_lbpm(cap_byte2(true, true)), Lbpm::Cap { gen2: true, x2: true });
    assert_eq!(cap_byte2(false, true), 0x40);
}

#[test]
fn the_ports_settle_on_table_7_14_and_the_width_follows() {
    // (host capability, device capability) -> expected (gen2, x2) of both ports (Table 7-14)
    let cases = [
        ((true, true), (true, true), (true, true)),
        ((true, true), (true, false), (true, false)),
        ((true, false), (true, true), (true, false)),
        ((true, true), (false, true), (false, true)),
        ((false, true), (true, true), (false, true)),
        ((true, true), (false, false), (false, false)),
        ((false, true), (false, true), (false, true)),
        ((false, true), (false, false), (false, false)),
        ((false, false), (false, true), (false, false)),
        ((false, true), (true, false), (false, false)),
        ((true, false), (false, true), (false, false)),
        ((true, false), (true, false), (true, false)),
        ((false, false), (false, false), (false, false)),
    ];
    for (h, d, want) in cases {
        let mut l = Link::new(ssp(h.0, h.1), ssp(d.0, d.1));
        to_u0(&mut l);
        assert_eq!((l.host.cfg.gen2, l.host.x2_on()), want, "host {h:?} dev {d:?}");
        assert_eq!((l.dev.cfg.gen2, l.dev.x2_on()), want, "host {h:?} dev {d:?}");
        assert_eq!(l.host.stats.recoveries + l.dev.stats.recoveries, 0);
    }
}

fn auto_checker() -> Checker {
    Checker::new(CheckCfg::auto(CheckCfg { tseq_sets: 40, ..Default::default() }, CheckCfg { tseq_sets: 40, ..CheckCfg::gen2() }))
}

#[test]
fn a_negotiated_x2_link_enumerates_and_the_inferring_checker_is_silent() {
    for (h, d, x2) in [((false, true), (false, true), true), ((false, true), (false, false), false), ((false, false), (false, true), false), ((true, true), (true, true), true), ((true, true), (true, false), false), ((true, true), (false, true), true)] {
        let mut b = Bench::new(ssp(h.0, h.1), ssp(d.0, d.1));
        b.host.enumerate_and_loopback(&[1, 64, 1024, 3000, 0], 5, 7);
        assert!(b.run_to_done(40_000_000), "{:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
        assert_eq!(b.host.stats.failed, None);
        assert_eq!(b.host.stats.mismatches, 0);
        assert_eq!(b.host.mac.x2_on(), x2);
        assert_eq!(b.down.items.iter().any(|(_, it)| matches!(it, Item::Sym2(..))), x2);
        let mut c = auto_checker();
        c.feed_taps(&b.down, &b.up, b.t);
        for v in c.v.iter().take(12) {
            eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
        }
        assert!(c.v.is_empty(), "host {h:?} dev {d:?}: {} violations", c.v.len());
        assert!(c.is_x2() == x2, "the checker believes x2 = {}", c.is_x2());
    }
}
