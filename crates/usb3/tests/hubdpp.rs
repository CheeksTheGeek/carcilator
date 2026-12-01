// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A hub does not retransmit a data packet payload (USB 3.2 10.9.2.3, 7.2.4.1.12): after a link retry the data packet header is sent again with the DL bit and without its payload (SuperSpeed),
//! with a nullified payload (SuperSpeedPlus); the transfer completes through the protocol layer's retry. The link checker judges both links.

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

fn up(gen2: bool) -> HubBench {
    let mut b = HubBench::new(timing(gen2), 2);
    b.hub.set_port_feature(1, PORT_POWER).unwrap();
    b.hub.set_hub_depth(0).unwrap();
    let ticks = if gen2 { 4_000_000 } else { 2_000_000 };
    assert!(b.run_until(ticks, |b| b.host.mac.in_u0() && b.hub.up.in_u0() && b.hub.get_port_status(1).is_some_and(|(s, _)| s & PS_ENABLE != 0)), "link did not come up");
    b.host.mac.tx_route = 1;
    b.host.job_timeout = ticks * 2;
    b
}

fn check(tap_d: &usb3::sim::Tap, tap_u: &usb3::sim::Tap, t: u64, gen2: bool) -> Checker {
    let base = if gen2 { CheckCfg::gen2() } else { CheckCfg::default() };
    let mut c = Checker::new(CheckCfg { tseq_sets: 40, hub: true, hub_ports: [true, false], resp_extra_ns: 4000, ..base });
    c.feed_taps(tap_d, tap_u, t);
    for v in c.v.iter().take(8) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    c
}

/// A bad CRC-16 in the `k`th header packet the hub's downstream port sends after the enumeration makes the device send LBAD; the hub's resend goes without the payload when it carries one.
fn run(gen2: bool, defect: bool) -> (u32, bool) {
    let ticks = if gen2 { 4_000_000 } else { 2_000_000 };
    let mut dropped = 0;
    let mut checked_clean = true;
    for k in 1..14 {
        let mut b = up(gen2);
        b.host.enumerate_and_loopback(&[64], 5, 7);
        assert!(b.run_until(ticks * 4, |b| b.host.stats.done), "enumeration: {:?} host {:?}", b.host.stats.failed, b.host.mac.st);
        b.host.stats.done = false;
        b.hub.ports[0].mac.hub_dpp_retry = defect;
        let base = b.hub.ports[0].mac.stats.hp_tx;
        b.hub.ports[0].mac.fault = Fault::BadCrc16(base + k);
        let data: Vec<u8> = (0..1500u32).map(|i| (i * 7) as u8).collect();
        b.host.jobs.push_back(Job::BulkOut(data.clone()));
        b.host.jobs.push_back(Job::BulkIn { expect: data });
        assert!(b.run_until(ticks * 4, |b| b.host.stats.done), "k {k}: {:?} host {:?}", b.host.stats.failed, b.host.mac.st);
        assert_eq!(b.host.stats.failed, None, "k {k}");
        dropped += b.hub.ports[0].mac.stats.dpp_dropped;
        if b.hub.ports[0].mac.stats.dpp_dropped > 0 {
            checked_clean &= check(&b.down2, &b.up2, b.t, gen2).rule_set().iter().all(|r| *r == "U3-K1");
        }
    }
    (dropped, checked_clean)
}

#[test]
fn a_hub_port_that_resends_a_data_packet_header_drops_the_payload_gen1() {
    let (dropped, clean) = run(false, false);
    assert!(dropped > 0, "no re-sent data packet header had a payload to drop in 32 runs");
    assert!(clean);
    let (kept, _) = run(false, true);
    assert_eq!(kept, 0, "the defect keeps the payload on a re-sent header");
}

#[test]
fn a_hub_port_that_resends_a_data_packet_header_nullifies_the_payload_gen2() {
    let (dropped, clean) = run(true, false);
    assert!(dropped > 0);
    assert!(clean);
}
