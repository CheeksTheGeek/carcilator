// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The hub model's Status Change endpoint (USB 3.2 10.13.1, 10.13.4): NRDY while no change bit is set, an ERDY when one is set after the NRDY, the bitmap while a change bit is set; the link
//! checker judges both links.

use usb3::checker::{CheckCfg, Checker};
use usb3::hub::*;
use usb3::mac::*;
use usb3::proto::*;

fn timing() -> Timing {
    Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() }
}

fn setup(rt: u8, req: u8, val: u16, idx: u16, len: u16) -> Job {
    let mut s = [rt, req, 0, 0, 0, 0, 0, 0];
    s[2..4].copy_from_slice(&val.to_le_bytes());
    s[4..6].copy_from_slice(&idx.to_le_bytes());
    s[6..8].copy_from_slice(&len.to_le_bytes());
    Job::Control { setup: s, out: Vec::new() }
}

#[test]
fn the_status_change_endpoint_reports_nrdy_erdy_and_the_bitmap() {
    let mut b = HubBench::new(timing(), 3);
    b.host.job_timeout = 8_000_000;
    b.host.mac.tx_route = 0;
    let jobs = [
        setup(0x80, 6, 0x0100, 0, 18),
        Job::ExpectIn(hub_device_descriptor()),
        setup(0x00, 5, 9, 0, 0),
        setup(0x20, REQ_SET_HUB_DEPTH, 0, 0, 0),
        setup(0x00, 9, 1, 0, 0),
        setup(0x23, REQ_SET_FEATURE, u16::from(PORT_POWER), 1, 0),
        Job::Delay(1_000_000),
        // C_PORT_CONNECTION and C_PORT_LINK_STATE of port 1: the bitmap names port 1, and keeps naming it until the bits are cleared
        Job::BulkIn { expect: vec![0b10] },
        Job::BulkIn { expect: vec![0b10] },
        setup(0x23, REQ_CLEAR_FEATURE, u16::from(C_PORT_CONNECTION), 1, 0),
        setup(0x23, REQ_CLEAR_FEATURE, u16::from(C_PORT_LINK_STATE), 1, 0),
        // nothing to report: NRDY; a reset that completes sets C_PORT_RESET and the hub sends the ERDY
        Job::InArm,
        Job::Delay(2000),
        setup(0x23, REQ_SET_FEATURE, u16::from(PORT_RESET), 1, 0),
        Job::WaitErdy,
        Job::BulkIn { expect: vec![0b10] },
        setup(0x23, REQ_CLEAR_FEATURE, u16::from(C_PORT_RESET), 1, 0),
        Job::InArm,
        Job::Delay(2000),
    ];
    for j in jobs {
        b.host.jobs.push_back(j);
    }
    assert!(b.run_until(16_000_000, |b| b.host.stats.done), "{:?} host {:?} jobs left {}", b.host.stats.failed, b.host.mac.st, b.host.jobs.len());
    assert_eq!(b.host.stats.failed, None);
    assert_eq!(b.host.stats.armed_nrdy, 2);
    assert_eq!(b.host.stats.armed_erdy, 1);
    let mut c = Checker::new(CheckCfg { tseq_sets: 40, hub: true, resp_extra_ns: 4000, ..CheckCfg::default() });
    c.feed_taps(&b.down1, &b.up1, b.t);
    for v in c.v.iter().take(8) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    assert_eq!(c.rule_set(), Vec::<&str>::new(), "host link");
    assert_eq!(b.hub.status_change_bitmap(), 0);
}
