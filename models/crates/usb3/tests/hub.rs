// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A device behind a hub (USB 3.2 chapter 10, 8.9): port power, port status and change bits, Port Reset, SET_HUB_DEPTH, route string routing of the host's TPs and data packets
//! to the right downstream port, the upward traffic, ITP regeneration; both links are judged by the link checker.

use usb3::checker::{CheckCfg, Checker};
use usb3::hub::*;
use usb3::mac::*;
use usb3::proto::Job;

fn timing() -> Timing {
    Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() }
}

fn check(tap_d: &usb3::sim::Tap, tap_u: &usb3::sim::Tap, t: u64) -> Checker {
    // the host link sees the device's answers through the hub's store and forward latency (10.7: implementation specific, here a few microseconds)
    let mut c = Checker::new(CheckCfg { tseq_sets: 40, hub: true, resp_extra_ns: 4000, ..Default::default() });
    c.feed_taps(tap_d, tap_u, t);
    for v in c.v.iter().take(8) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    c
}

/// Power port 1 (the device is on it), wait for the connection, reset the port, return the bench ready for the host's program with the route string of the device.
fn up(depth: u8) -> HubBench {
    let mut b = HubBench::new(timing(), 3);
    b.hub.set_port_feature(1, PORT_POWER).unwrap();
    b.hub.set_hub_depth(depth).unwrap();
    assert!(b.run_until(2_000_000, |b| b.host.mac.in_u0() && b.hub.up.in_u0() && b.hub.get_port_status(1).is_some_and(|(s, _)| s & PS_ENABLE != 0)), "link did not come up");
    b
}

#[test]
fn port_status_power_connection_and_reset() {
    let mut b = up(0);
    let (s, c) = b.hub.get_port_status(1).unwrap();
    assert_eq!(s & (PS_CONNECTION | PS_ENABLE | PS_POWER), PS_CONNECTION | PS_ENABLE | PS_POWER);
    assert_eq!((s >> 5) & 15, 0, "Port Link State U0");
    assert_ne!(c & PC_CONNECTION, 0, "C_PORT_CONNECTION after the connection");
    b.hub.clear_port_feature(1, C_PORT_CONNECTION).unwrap();
    assert_eq!(b.hub.get_port_status(1).unwrap().1 & PC_CONNECTION, 0);
    // an unpowered port with nothing connected
    let (s2, c2) = b.hub.get_port_status(2).unwrap();
    assert_eq!((s2, c2), (5 << 5, 0), "Rx.Detect, no power, no connection");
    // Port Reset: the bit is set while the link goes through Hot Reset, C_PORT_RESET when it is back in U0
    b.hub.set_port_feature(1, PORT_RESET).unwrap();
    assert_ne!(b.hub.get_port_status(1).unwrap().0 & PS_RESET, 0);
    assert!(b.run_until(2_000_000, |b| b.hub.get_port_status(1).unwrap().1 & PC_RESET != 0), "reset did not complete");
    let (s, _) = b.hub.get_port_status(1).unwrap();
    assert_eq!(s & PS_RESET, 0);
    assert_ne!(s & PS_ENABLE, 0, "the port is enabled again");
    b.hub.clear_port_feature(1, C_PORT_RESET).unwrap();
    // a depth above 4 is a request error
    assert!(b.hub.set_hub_depth(5).is_err());
    assert!(b.hub.set_port_feature(9, PORT_POWER).is_err(), "no such port");
}

#[test]
fn a_device_behind_a_hub_enumerates_and_loops_bulk_data_back() {
    for (depth, route) in [(0u8, 0x1u32), (1, 0x10), (2, 0x100)] {
        let mut b = up(depth);
        b.host.mac.tx_route = route;
        b.host.job_timeout = 2_000_000;
        b.host.enumerate_and_loopback(&[1, 64, 300, 1024], 5, 7);
        b.host.jobs.push_back(Job::GoUx(Ux::U1));
        b.host.jobs.push_back(Job::BulkOut(vec![7; 30]));
        b.host.jobs.push_back(Job::BulkIn { expect: vec![7; 30] });
        assert!(b.run_until(8_000_000, |b| b.host.stats.done), "depth {depth}: {:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
        assert_eq!(b.host.stats.failed, None);
        assert_eq!(b.host.stats.mismatches, 0);
        assert!(b.hub.stats.down_forwarded > 20 && b.hub.stats.up_forwarded > 20, "depth {depth}: {:?}", b.hub.stats);
        assert_eq!(b.hub.stats.dropped_unrouted, 0, "depth {depth}");
        assert!(b.hub.stats.itps > 0, "ITPs are regenerated downstream");
        let c1 = check(&b.down1, &b.up1, b.t / 2000);
        let c2 = check(&b.down2, &b.up2, b.t / 2000);
        assert_eq!(c1.rule_set(), Vec::<&str>::new(), "host link, depth {depth}");
        assert_eq!(c2.rule_set(), Vec::<&str>::new(), "device link, depth {depth}");
    }
}

/// A route string that names another port (here port 2, nobody there) reaches nobody: the packet is dropped, not delivered to the device on port 1.
#[test]
fn a_route_string_for_another_port_does_not_reach_the_device() {
    let mut b = up(0);
    b.host.mac.tx_route = 0x2;
    b.host.job_timeout = 300_000;
    b.host.enumerate_and_loopback(&[], 5, 7);
    let _ = b.run_until(2_000_000, |b| b.host.stats.done);
    assert!(b.hub.stats.dropped_unrouted > 0);
    assert_eq!(b.dev.stats.address, 0, "the device never saw a request");
}

/// Until SET_HUB_DEPTH the hub ignores the route string: nothing is forwarded.
#[test]
fn before_set_hub_depth_nothing_is_routed() {
    let mut b = HubBench::new(timing(), 3);
    b.hub.set_port_feature(1, PORT_POWER).unwrap();
    assert!(b.run_until(2_000_000, |b| b.host.mac.in_u0() && b.hub.up.in_u0() && b.hub.get_port_status(1).is_some_and(|(s, _)| s & PS_ENABLE != 0)));
    b.host.mac.tx_route = 1;
    b.host.job_timeout = 300_000;
    b.host.enumerate_and_loopback(&[], 5, 7);
    let _ = b.run_until(2_000_000, |b| b.host.stats.done);
    assert_eq!(b.hub.stats.down_forwarded, 0);
    assert_eq!(b.dev.stats.address, 0);
}
