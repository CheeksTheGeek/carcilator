// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The hub (USB 3.2 chapter 10, 8.9) at Gen 1x1 and Gen 2x1: the hub class requests as real control transfers on the hub's endpoint 0, Deferred and Delayed bit propagation
//! (10.9.4.4.1, Table 10-3), and a device behind a Gen 2 hub; both links are judged by the link checker.

use usb3::checker::{CheckCfg, Checker};
use usb3::hub::*;
use usb3::mac::*;
use usb3::proto::*;

fn timing(gen2: bool) -> Timing {
    if gen2 {
        Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() }
    } else {
        Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() }
    }
}

fn check(tap_d: &usb3::sim::Tap, tap_u: &usb3::sim::Tap, t: u64, gen2: bool) -> Checker {
    let base = if gen2 { CheckCfg::gen2() } else { CheckCfg::default() };
    let mut c = Checker::new(CheckCfg { tseq_sets: 40, hub: true, resp_extra_ns: 4000, stream_eps: 1 << EP_STREAM, stream_out_eps: 1 << EP_STREAM_OUT, ..base });
    c.feed_taps(tap_d, tap_u, t);
    for v in c.v.iter().take(8) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    c
}

fn setup(rt: u8, req: u8, val: u16, idx: u16, len: u16) -> Job {
    let mut s = [rt, req, 0, 0, 0, 0, 0, 0];
    s[2..4].copy_from_slice(&val.to_le_bytes());
    s[4..6].copy_from_slice(&idx.to_le_bytes());
    s[6..8].copy_from_slice(&len.to_le_bytes());
    Job::Control { setup: s, out: Vec::new() }
}

fn ticks(gen2: bool) -> u64 {
    if gen2 {
        4_000_000
    } else {
        2_000_000
    }
}

/// Bring up the host link and the device link of a hub whose port 1 is powered by the method call (the device-side tests); `depth` is set the same way.
fn up(gen2: bool, depth: u8) -> HubBench {
    let mut b = HubBench::new(timing(gen2), 3);
    b.hub.set_port_feature(1, PORT_POWER).unwrap();
    b.hub.set_hub_depth(depth).unwrap();
    assert!(b.run_until(ticks(gen2), |b| b.host.mac.in_u0() && b.hub.up.in_u0() && b.hub.get_port_status(1).is_some_and(|(s, _)| s & PS_ENABLE != 0)), "link did not come up");
    b
}

#[test]
fn a_device_behind_a_gen2_hub_enumerates_and_loops_bulk_data_back() {
    let mut b = up(true, 1);
    b.host.mac.tx_route = 0x10;
    b.host.job_timeout = 4_000_000;
    b.host.enumerate_and_loopback(&[1, 64, 300, 1024], 5, 7);
    b.host.jobs.push_back(Job::GoUx(Ux::U1));
    b.host.jobs.push_back(Job::BulkOut(vec![7; 30]));
    b.host.jobs.push_back(Job::BulkIn { expect: vec![7; 30] });
    assert!(b.run_until(16_000_000, |b| b.host.stats.done), "{:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
    assert_eq!(b.host.stats.failed, None);
    assert!(b.host.mac.splus() && b.hub.up.splus() && b.dev.mac.splus());
    assert!(b.hub.stats.down_forwarded > 20 && b.hub.stats.up_forwarded > 20, "{:?}", b.hub.stats);
    assert!(b.hub.stats.itps > 0);
    assert_eq!(check(&b.down1, &b.up1, b.t, true).rule_set(), Vec::<&str>::new(), "host link");
    assert_eq!(check(&b.down2, &b.up2, b.t, true).rule_set(), Vec::<&str>::new(), "device link");
}

/// The hub is enumerated and operated by control transfers only: GET_DESCRIPTOR(device), SET_ADDRESS, SET_HUB_DEPTH, SET_CONFIGURATION, GET_DESCRIPTOR(hub),
/// SET_PORT_FEATURE(PORT_POWER), GET_PORT_STATUS, SET_PORT_FEATURE(PORT_RESET), GET_PORT_STATUS, CLEAR_PORT_FEATURE(C_PORT_RESET), then the device behind port 1 is enumerated
/// through the route string.
fn class_requests(gen2: bool) {
    let mut b = HubBench::new(timing(gen2), 3);
    b.host.job_timeout = ticks(gen2) * 2;
    b.host.mac.tx_route = 0;
    let ps = |st: u16, ch: u16| {
        let mut v = st.to_le_bytes().to_vec();
        v.extend_from_slice(&ch.to_le_bytes());
        v
    };
    let jobs = [
        setup(0x80, 6, 0x0100, 0, 18),
        Job::ExpectIn(hub_device_descriptor()),
        setup(0x00, 5, 9, 0, 0),
        setup(0x20, REQ_SET_HUB_DEPTH, 0, 0, 0),
        setup(0x00, 9, 1, 0, 0),
        setup(0xa0, REQ_GET_DESCRIPTOR, u16::from(DT_SS_HUB) << 8, 0, 12),
        Job::ExpectIn(hub_descriptor(3, 0)),
        // an unpowered port: no connection, Rx.Detect (PLS 5), no power
        setup(0xa3, REQ_GET_STATUS, 0, 1, 4),
        Job::ExpectIn(ps(5 << 5, 0)),
        setup(0x23, REQ_SET_FEATURE, u16::from(PORT_POWER), 1, 0),
    ];
    for j in jobs {
        b.host.jobs.push_back(j);
    }
    // the link of the device comes up while the host waits
    b.host.jobs.push_back(Job::Delay(ticks(gen2) / 2));
    for j in [
        setup(0xa3, REQ_GET_STATUS, 0, 1, 4),
        Job::ExpectIn(ps(PS_CONNECTION | PS_ENABLE | PS_POWER, PC_CONNECTION | PC_LINK_STATE)),
        setup(0x23, REQ_CLEAR_FEATURE, u16::from(C_PORT_CONNECTION), 1, 0),
        setup(0x23, REQ_SET_FEATURE, u16::from(PORT_RESET), 1, 0),
        Job::Delay(ticks(gen2) / 4),
        setup(0xa3, REQ_GET_STATUS, 0, 1, 4),
        Job::ExpectIn(ps(PS_CONNECTION | PS_ENABLE | PS_POWER, PC_RESET | PC_LINK_STATE)),
        setup(0x23, REQ_CLEAR_FEATURE, u16::from(C_PORT_RESET), 1, 0),
        setup(0x23, REQ_CLEAR_FEATURE, u16::from(C_PORT_LINK_STATE), 1, 0),
        setup(0xa3, REQ_GET_STATUS, 0, 1, 4),
        Job::ExpectIn(ps(PS_CONNECTION | PS_ENABLE | PS_POWER, 0)),
    ] {
        b.host.jobs.push_back(j);
    }
    assert!(b.run_until(ticks(gen2) * 8, |b| b.host.stats.done), "{:?} host {:?} jobs left {}", b.host.stats.failed, b.host.mac.st, b.host.jobs.len());
    assert_eq!(b.host.stats.failed, None);
    assert_eq!(b.host.stats.mismatches, 0);
    assert_eq!(b.hub.depth, Some(0));
    assert_eq!(b.hub.addr, 9);
    assert_eq!(b.hub.config, 1);
    assert!(b.hub.stats.class_requests >= 8, "{:?}", b.hub.stats);
    assert_eq!(b.hub.stats.dropped_unrouted, 0);
    // the device behind the powered, reset port is enumerated through the route string
    b.host.mac.tx_route = 1;
    b.host.addr = 0;
    b.host.stats.done = false;
    b.host.enumerate_and_loopback(&[64, 300], 5, 3);
    assert!(b.run_until(ticks(gen2) * 4, |b| b.host.stats.done), "{:?} host {:?}", b.host.stats.failed, b.host.mac.st);
    assert_eq!(b.host.stats.failed, None);
    assert_eq!(b.dev.stats.address, 5);
    assert_eq!(check(&b.down1, &b.up1, b.t, gen2).rule_set(), Vec::<&str>::new(), "host link");
    assert_eq!(check(&b.down2, &b.up2, b.t, gen2).rule_set(), Vec::<&str>::new(), "device link");
}

#[test]
fn hub_class_requests_are_control_transfers_gen1() {
    class_requests(false);
}

#[test]
fn hub_class_requests_are_control_transfers_gen2() {
    class_requests(true);
}

/// A stream request for a device whose link the hub keeps in U1: the hub wakes the link, marks the packet deferred (DF, its depth in the Hub Depth field), sends it on to the device
/// and a copy to the host; the device takes the ACK(Deferred) of its IN stream (Deferred Prime Pipe) and the stream completes.
fn deferred(gen2: bool, depth: u8) {
    let mut b = up(gen2, depth);
    b.host.mac.tx_route = 1 << (4 * depth);
    b.host.job_timeout = ticks(gen2) * 2;
    b.host.enumerate_and_loopback(&[], 5, 7);
    // the vendor request that names the one Active IN stream goes before the link is put to U1
    b.host.jobs.push_back(setup(0x40, 0x55, 4, 0, 0));
    assert!(b.run_until(ticks(gen2) * 4, |b| b.host.stats.done), "{:?} host {:?}", b.host.stats.failed, b.host.mac.st);
    // the hub directs the device link to U1 (SetPortFeature(PORT_LINK_STATE))
    b.hub.set_port_link_state(1, 1).unwrap();
    assert!(b.run_until(ticks(gen2), |b| b.hub.ports[0].mac.st == L::U1), "the device link did not enter U1: {:?}", b.hub.ports[0].mac.st);
    b.host.stats.done = false;
    b.host.jobs.push_back(Job::StreamsBurst { sid: 4, burst: 2, retry_at: None, retry_end: false, defer: false });
    assert!(b.run_until(ticks(gen2) * 4, |b| b.host.stats.done), "{:?} host {:?} hub {:?}", b.host.stats.failed, b.host.mac.st, b.hub.stats);
    assert_eq!(b.host.stats.failed, None);
    assert_eq!(b.hub.stats.deferred, 1, "one packet reached a port in U1: the ACK(Prime)");
    assert_eq!(b.dev.sp_deferred, 1, "the device took ACK(Deferred)");
    assert_eq!(b.host.stats.deferred_rx, 1, "the host got the copy");
    assert_eq!(b.host.stats.df_depth, depth, "with the hub's depth");
    assert_eq!(b.host.stats.sin_streams, 1);
    assert_eq!(check(&b.down1, &b.up1, b.t, gen2).rule_set(), Vec::<&str>::new(), "host link");
    assert_eq!(check(&b.down2, &b.up2, b.t, gen2).rule_set(), Vec::<&str>::new(), "device link");
}

#[test]
fn a_packet_for_a_port_in_u1_is_deferred_gen1() {
    deferred(false, 0);
    deferred(false, 2);
}

#[test]
fn a_packet_for_a_port_in_u1_is_deferred_gen2() {
    deferred(true, 1);
}

/// DL is never cleared by a hub (Table 8-2): a host header packet that was sent again after an LBAD (DL = 1) reaches the device with DL = 1 (the corrupted header is one of
/// the 8..40 the host sends; those the hub consumes itself, ITPs and LMPs, do not reach the device).
fn delayed(gen2: bool) {
    let mut clean = up(gen2, 0);
    clean.host.mac.tx_route = 1;
    clean.host.job_timeout = ticks(gen2) * 2;
    clean.host.enumerate_and_loopback(&[64], 5, 7);
    assert!(clean.run_until(ticks(gen2) * 4, |b| b.host.stats.done));
    let base = clean.dev.dl_rx;
    let mut hits = 0;
    for n in 8..40 {
        let mut b = up(gen2, 0);
        b.host.mac.tx_route = 1;
        b.host.job_timeout = ticks(gen2) * 2;
        b.host.mac.fault = Fault::BadCrc16(n);
        b.host.enumerate_and_loopback(&[64], 5, 7);
        assert!(b.run_until(ticks(gen2) * 4, |b| b.host.stats.done), "n {n}: {:?} host {:?}", b.host.stats.failed, b.host.mac.st);
        assert_eq!(b.host.stats.failed, None, "n {n}");
        if b.dev.dl_rx > base {
            hits += 1;
        }
    }
    assert!(hits > 10, "the resent packet kept DL on its way down in {hits} of 32 runs");
}

#[test]
fn dl_survives_the_hub_gen1() {
    delayed(false);
}

#[test]
fn dl_survives_the_hub_gen2() {
    delayed(true);
}
