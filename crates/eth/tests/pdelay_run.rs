// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The pieces of the peer delay Carcilator run (ETH-T9 .. T12 with a requester that reports its meanLinkDelay): the header rules on peer delay messages (ETH-T1, T4), the turnaround the
//! response messages tell in the three responder modes, and the judge of the reported meanLinkDelay.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_is_multiple_of)]
use eth::pdelay::*;
use eth::ptp::{PortId, Timestamp};
use periph::{Ps, US};

fn port(n: u8) -> PortId {
    PortId { clock: [2, 0, 0, 0xFF, 0xFE, 0, 0, n], port: 1 }
}

/// a time in ps as a correctionField value (ns x 2^16)
fn corr(ps: Ps) -> i64 {
    (ps as i64 * 65536 + 500) / 1000
}

const DELAY: Ps = 5_000;
const TURN: Ps = 640_000;

fn cfg() -> PdelayCfg {
    PdelayCfg { link_delay: None, min_interval: 250 * US, tolerance: 2 }
}

fn wire(payload: Vec<u8>, t_ts: Ps, da: [u8; 6]) -> eth::mac::WireFrame {
    let f = eth::frame::Frame::new(da, [2, 0, 0, 0, 0, 0x0B], eth::ptp::ETHERTYPE, payload);
    eth::mac::WireFrame::from_frame(&f, t_ts - 8 * 800, 800)
}

#[test]
fn peer_delay_messages_pass_the_header_rules_and_t4_checks_the_interval() {
    let (a, b) = (port(1), port(2));
    let msgs = [
        pdelay_req(a, 1, Timestamp::default()),
        pdelay_resp(b, 1, Timestamp::default(), a, false, 0),
        pdelay_resp(b, 1, Timestamp::from_ps(1_000_000), a, true, 0),
        pdelay_follow_up(b, 1, Timestamp::from_ps(2_000_000), a, 0),
    ];
    for m in &msgs {
        let mut c = eth::ptp::PtpChecker::new(eth::ptp::PtpCfg::default());
        c.frame(&wire(m.clone(), 1_000_000, eth::ptp::DA_PDELAY));
        c.finish(u64::MAX / 2);
        assert!(c.log.is_empty(), "type {:x}: {:?}", m[0] & 15, c.log.v);
    }
    // Table 42: logMessageInterval of Pdelay_Resp and Pdelay_Resp_Follow_Up is 0x7F
    for m in &msgs[1..] {
        let mut bad = m.clone();
        bad[33] = 0;
        let mut c = eth::ptp::PtpChecker::new(eth::ptp::PtpCfg::default());
        c.frame(&wire(bad, 1_000_000, eth::ptp::DA_PDELAY));
        assert_eq!(c.log.ids(), vec!["ETH-T4"], "{:?}", c.log.v);
    }
    // 13.9 .. 13.11: the peer delay messages are 54 octets long
    for m in &msgs {
        let mut bad = m.clone();
        bad[3] = 55;
        let mut c = eth::ptp::PtpChecker::new(eth::ptp::PtpCfg::default());
        c.frame(&wire(bad, 1_000_000, eth::ptp::DA_PDELAY));
        assert_eq!(c.log.ids(), vec!["ETH-T3"], "{:?}", c.log.v);
    }
    // T1: a peer delay message to the multicast address of the other messages
    let mut c = eth::ptp::PtpChecker::new(eth::ptp::PtpCfg::default());
    c.frame(&wire(msgs[1].clone(), 1_000_000, eth::ptp::DA_PTP));
    assert_eq!(c.log.ids(), vec!["ETH-T1"]);
}

#[test]
fn the_turnaround_the_messages_tell_is_the_same_in_all_three_modes() {
    let (a, b) = (port(1), port(2));
    let (t2, t3) = (123_456_789_012u64, 123_456_789_012 + TURN + 321);
    let pd = |m: Vec<u8>| parse(&m).unwrap();
    let one = pd(pdelay_resp(b, 1, Timestamp::default(), a, false, corr(t3 - t2)));
    assert!((turnaround(0, &one, None) - (t3 - t2) as i128).abs() <= 1);
    let (ra, fa) = (pd(pdelay_resp(b, 1, Timestamp::default(), a, true, 0)), pd(pdelay_follow_up(b, 1, Timestamp::default(), a, corr(t3 - t2))));
    assert!((turnaround(0, &ra, Some(&fa)) - (t3 - t2) as i128).abs() <= 1);
    // Option B: the whole nanoseconds in the timestamps, the fractions in the correction fields (rec = ts - correction, org = ts + correction)
    let frac = |t: u64| t % 1000;
    let rb = pd(pdelay_resp(b, 1, Timestamp::from_ps(t2 - t2 % 1000), a, true, -corr(frac(t2))));
    let fb = pd(pdelay_follow_up(b, 1, Timestamp::from_ps(t3 - t3 % 1000), a, corr(frac(t3))));
    assert!((turnaround(0, &rb, Some(&fb)) - (t3 - t2) as i128).abs() <= 2, "{}", turnaround(0, &rb, Some(&fb)));
    // the request's own correctionField is subtracted
    assert!((turnaround(corr(40), &one, None) - (t3 - t2) as i128 + 40).abs() <= 1);
}

#[test]
fn the_reported_mean_link_delay_is_judged_against_the_messages_to_the_tolerance() {
    for (off, ok) in [(2i128, true), (-2, true), (3, false), (-3, false)] {
        let mut c = PdelayChecker::new(cfg());
        c.req_sent(0, &pdelay_req(port(1), 0, Timestamp::default()));
        c.response_reported(2 * DELAY + TURN, TURN as i128, DELAY as i128 + off);
        assert_eq!(c.log.is_empty(), ok, "reported {off} ps off: {:?}", c.log.v);
        if !ok {
            assert_eq!(c.log.ids(), vec!["ETH-T11"]);
        }
    }
    // a responder that lies in its messages is not T11 for this judge: the report agrees with the (wrong) messages
    let mut c = PdelayChecker::new(cfg());
    c.req_sent(0, &pdelay_req(port(1), 0, Timestamp::default()));
    c.response_reported(2 * DELAY + TURN, TURN as i128 - 400, DELAY as i128 + 200);
    assert!(c.log.is_empty());
}
