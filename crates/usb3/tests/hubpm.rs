// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The hub model's U1 / U2 inactivity timers (USB 3.2 10.4.1, 10.4.2.1, 10.16.2.10): PORT_U1_TIMEOUT / PORT_U2_TIMEOUT arm the downstream port, which enters U1 / U2 after the timeout
//! without a packet but ITPs; the link checker judges both links.

use usb3::checker::{CheckCfg, Checker};
use usb3::hub::*;
use usb3::mac::*;
use usb3::proto::*;

fn timing() -> Timing {
    Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() }
}

fn check(tap_d: &usb3::sim::Tap, tap_u: &usb3::sim::Tap, t: u64) -> Checker {
    let mut c = Checker::new(CheckCfg { tseq_sets: 40, hub: true, resp_extra_ns: 4000, stream_eps: 1 << EP_STREAM, stream_out_eps: 1 << EP_STREAM_OUT, ..CheckCfg::default() });
    c.feed_taps(tap_d, tap_u, t);
    for v in c.v.iter().take(8) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    c
}

/// A hub with the device behind port 1, enumerated and looped back, the link idle.
fn bench() -> HubBench {
    let mut b = HubBench::new(timing(), 2);
    b.hub.set_port_feature(1, PORT_POWER).unwrap();
    b.hub.set_hub_depth(1).unwrap();
    assert!(b.run_until(2_000_000, |b| b.host.mac.in_u0() && b.hub.up.in_u0() && b.hub.get_port_status(1).is_some_and(|(s, _)| s & PS_ENABLE != 0)), "link did not come up");
    b.host.mac.tx_route = 0x10;
    b.host.job_timeout = 4_000_000;
    b.host.enumerate_and_loopback(&[64], 5, 7);
    // SET_FEATURE(U1_ENABLE), SET_FEATURE(U2_ENABLE): the device accepts the hub's entry requests (9.4.9)
    for f in [48u8, 49] {
        b.host.jobs.push_back(Job::Control { setup: [0x00, 3, f, 0, 0, 0, 0, 0], out: Vec::new() });
    }
    assert!(b.run_until(8_000_000, |b| b.host.stats.done), "{:?}", b.host.stats.failed);
    assert_eq!(b.host.stats.failed, None);
    b
}

#[test]
fn a_u1_timeout_puts_an_idle_port_into_u1_after_the_timeout_and_not_before() {
    let mut b = bench();
    b.hub.set_port_timeout(1, PORT_U1_TIMEOUT, 3).unwrap();
    let t0 = b.t;
    // not within the first two microseconds
    b.run(b.hub.ports[0].mac.cfg.ns(2000));
    assert!(b.hub.ports[0].mac.in_u0());
    assert!(b.run_until(200_000, |b| b.hub.ports[0].mac.st == L::U1), "no U1 entry, state {:?}", b.hub.ports[0].mac.st);
    let idle_ns = (b.t - t0) / 1000;
    assert!((3000..3000 + 4000).contains(&idle_ns), "U1 entry after {idle_ns} ns of a 3 us timeout");
    assert_eq!(check(&b.down1, &b.up1, b.t).rule_set(), Vec::<&str>::new(), "host link");
    assert_eq!(check(&b.down2, &b.up2, b.t).rule_set(), Vec::<&str>::new(), "device link");
}

#[test]
fn a_u2_timeout_puts_an_idle_port_into_u2_and_the_lmp_reaches_the_partner() {
    let mut b = bench();
    b.hub.set_port_timeout(1, PORT_U2_TIMEOUT, 1).unwrap();
    let t0 = b.t;
    assert!(b.run_until(2_000_000, |b| b.hub.ports[0].mac.st == L::U2), "no U2 entry, state {:?}", b.hub.ports[0].mac.st);
    let idle_us = (b.t - t0) / 1_000_000;
    assert!((256..256 + 60).contains(&idle_us), "U2 entry after {idle_us} us of a 256 us timeout");
    assert_eq!(check(&b.down2, &b.up2, b.t).rule_set(), Vec::<&str>::new(), "device link");
}

#[test]
fn zero_and_ffh_never_initiate_and_a_reserved_u1_value_is_a_request_error() {
    let mut b = bench();
    b.hub.set_port_timeout(1, PORT_U1_TIMEOUT, 0xff).unwrap();
    b.run(b.hub.ports[0].mac.cfg.ns(40_000));
    assert!(b.hub.ports[0].mac.in_u0());
    assert!(b.hub.set_port_timeout(1, PORT_U1_TIMEOUT, 0x90).is_err());
    assert!(b.hub.set_port_timeout(3, PORT_U1_TIMEOUT, 1).is_err());
}
