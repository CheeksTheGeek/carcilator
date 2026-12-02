// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The hub model as an LDM Requester (USB 3.2 8.4.8.3.1, 8.4.8.4): the hub measures the delay of its upstream link against the host's Responder and uses it in the ITPs of its downstream
//! ports (8.4.8.7); a hub's downstream port answers the TS Request of a hub below (8.4.8.3.2).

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
fn a_configured_hub_measures_its_link_delay_in_three_exchanges() {
    let mut b = HubBench::new(timing(), 2);
    b.hub.enable_ldm();
    b.hub.ldm_gap = 2000;
    b.host.job_timeout = 8_000_000;
    b.host.mac.tx_route = 0;
    for j in [
        setup(0x80, 6, 0x0100, 0, 18),
        Job::ExpectIn(hub_device_descriptor()),
        setup(0x00, 5, 9, 0, 0),
        setup(0x20, REQ_SET_HUB_DEPTH, 0, 0, 0),
        setup(0x00, 9, 1, 0, 0),
        Job::Delay(40_000),
    ] {
        b.host.jobs.push_back(j);
    }
    assert!(b.run_until(16_000_000, |b| b.host.stats.done), "{:?}", b.host.stats.failed);
    let rq = b.hub.ldm.as_ref().expect("requester");
    assert_eq!(rq.exchanges, 3);
    assert!(rq.ldm_valid);
    assert_eq!(b.host.ldm_resp.answered, 3);
    // the testbed wire is one tick; the measurement of the model (the Requester stamps the request when it is queued and the response when it has been received) includes the 40 ns of the
    // LMPs, a few PTM units (8 ns each) in all
    assert!((1..=10).contains(&b.hub.link_delay), "link delay {} units", b.hub.link_delay);
}
