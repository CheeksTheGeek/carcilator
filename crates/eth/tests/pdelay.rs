// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The IEEE 1588-2019 peer delay mechanism (11.4): message layout, one-step and two-step (Option A and B) responders, meanLinkDelay, the request interval at its limit, and a
//! negative for every `PdelayRule` that reports exactly that rule.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_is_multiple_of, clippy::unnecessary_to_owned, clippy::manual_memcpy)]
use eth::pdelay::*;
use eth::ptp::{PDELAY_REQ, PDELAY_RESP, PDELAY_RESP_FOLLOW_UP, PortId, Timestamp};
use eth::rules::PdelayRule;
use periph::{MS, Ps, US};

fn port(n: u8) -> PortId {
    PortId { clock: [2, 0, 0, 0xFF, 0xFE, 0, 0, n], port: 1 }
}

/// a time in ps as a correctionField value (ns x 2^16)
fn corr(ps: Ps) -> i64 {
    (ps as i64 * 65536 + 500) / 1000
}

const DELAY: Ps = 5_000; // one way, ps
const TURN: Ps = 640_000; // t3 - t2

fn cfg() -> PdelayCfg {
    PdelayCfg { link_delay: Some(DELAY), min_interval: 250 * US, tolerance: 2 }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    One,
    TwoA,
    TwoB,
}

/// One exchange starting at `t1`; returns the checker events. `tweak` may change the responder's messages.
fn exchange(c: &mut PdelayChecker, seq: u16, t1: Ps, mode: Mode, tweak: &dyn Fn(&mut Vec<u8>, &mut Vec<u8>)) {
    let (a, b) = (port(1), port(2));
    let t2 = t1 + DELAY;
    let t3 = t2 + TURN;
    let t4 = t3 + DELAY;
    c.req_sent(t1, &pdelay_req(a, seq, Timestamp::default()));
    c.req_received(t2);
    let req_corr = 0i64;
    let (mut resp, mut fu): (Vec<u8>, Vec<u8>);
    match mode {
        Mode::One => {
            resp = pdelay_resp(b, seq, Timestamp::default(), a, false, corr(TURN) + req_corr);
            fu = Vec::new();
        }
        Mode::TwoA => {
            resp = pdelay_resp(b, seq, Timestamp::default(), a, true, 0);
            fu = pdelay_follow_up(b, seq, Timestamp::default(), a, corr(TURN) + req_corr);
        }
        Mode::TwoB => {
            resp = pdelay_resp(b, seq, Timestamp::from_ps(t2), a, true, 0);
            fu = pdelay_follow_up(b, seq, Timestamp::from_ps(t3), a, 0);
        }
    }
    tweak(&mut resp, &mut fu);
    c.resp_sent(t3, &resp);
    if mode != Mode::One {
        c.resp_sent(t3 + 20_000, &fu);
    }
    // the requester computes the mean link delay from what it received (11.4.2 d)
    let turn = match mode {
        Mode::One => eth::ptp::correction_ps(eth::pdelay::parse(&resp).unwrap().h.correction),
        Mode::TwoA => eth::ptp::correction_ps(eth::pdelay::parse(&fu).unwrap().h.correction),
        Mode::TwoB => eth::pdelay::parse(&fu).unwrap().ts.to_ps() as i128 - eth::pdelay::parse(&resp).unwrap().ts.to_ps() as i128,
    };
    c.response_received(t4, turn);
}

fn run(modes: &[Mode], tweak: &dyn Fn(usize, &mut Vec<u8>, &mut Vec<u8>)) -> PdelayChecker {
    let mut c = PdelayChecker::new(cfg());
    for (i, &m) in modes.iter().enumerate() {
        exchange(&mut c, i as u16, 10 * MS + i as u64 * 300 * US, m, &|r, f| tweak(i, r, f));
    }
    c
}

#[test]
fn message_layout() {
    let r = pdelay_req(port(1), 7, Timestamp::default());
    assert_eq!((r.len(), r[0] & 0xF, r[2], r[3]), (54, PDELAY_REQ, 0, 54));
    let p = pdelay_resp(port(2), 7, Timestamp::from_ps(1_234_567_000), port(1), true, 0);
    assert_eq!((p.len(), p[0] & 0xF), (54, PDELAY_RESP));
    assert_eq!(p[6] & 2, 2, "twoStepFlag");
    assert_eq!(&p[44..54], &port(1).octets());
    let f = pdelay_follow_up(port(2), 7, Timestamp::from_ps(5), port(1), 0);
    assert_eq!((f.len(), f[0] & 0xF), (54, PDELAY_RESP_FOLLOW_UP));
    let m = parse(&f).unwrap();
    assert_eq!((m.h.seq, m.port), (7, port(1)));
}

#[test]
fn all_three_responders_give_the_link_delay() {
    let c = run(&[Mode::One, Mode::TwoA, Mode::TwoB, Mode::One], &|_, _, _| {});
    assert!(c.log.is_empty(), "{:?}", c.log.v);
    assert_eq!(c.completed, 4);
    // 11.4.2: meanLinkDelay = ((t4 - t1) - (t3 - t2)) / 2
    assert!(c.mean_link_delays.iter().all(|&d| (d - DELAY as i128).abs() <= 2), "{:?}", c.mean_link_delays);
}

#[test]
fn every_rule_has_a_negative() {
    for &rule in PdelayRule::ALL {
        match rule {
            PdelayRule::Sequence => {
                // wrong sequenceId, wrong requestingPortIdentity, a follow up after a one-step response
                let c = run(&[Mode::One], &|_, r, _| r[30] ^= 1);
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                let c = run(&[Mode::One], &|_, r, _| r[53] ^= 1);
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                let mut c = PdelayChecker::new(cfg());
                c.resp_sent(1, &pdelay_follow_up(port(2), 0, Timestamp::default(), port(1), 0));
                assert_eq!(c.log.ids(), vec![rule.id()]);
            }
            PdelayRule::ResponseTimestamps => {
                // one-step: a non-zero requestReceiptTimestamp; a wrong correctionField; two-step A: a wrong turnaround; B: a wrong t2
                let c = run(&[Mode::One], &|_, r, _| r[34 + 5] = 1);
                assert_eq!(c.log.ids(), vec![rule.id()], "{:?}", c.log.v);
                let c = run(&[Mode::One], &|_, r, _| r[8 + 5] ^= 0x01);
                assert!(c.log.ids().contains(&rule.id()), "{:?}", c.log.v);
                let c = run(&[Mode::TwoA], &|_, _, f| f[8 + 5] ^= 0x01);
                assert!(c.log.ids().contains(&rule.id()), "{:?}", c.log.v);
                let c = run(&[Mode::TwoB], &|_, r, _| r[34 + 5] ^= 0x01);
                assert!(c.log.ids().contains(&rule.id()), "{:?}", c.log.v);
            }
            PdelayRule::PathDelay => {
                // a responder that reports a turnaround 8 ps too small: the requester computes a link delay 4 ps off (the tolerance is 2 ps)
                let c = run(&[Mode::One], &|_, r, _| {
                    let h = eth::pdelay::parse(r).unwrap().h;
                    let want = h.correction + corr(8);
                    r[8..16].copy_from_slice(&want.to_be_bytes());
                });
                assert!(c.log.ids().contains(&rule.id()), "{:?}", c.log.v);
            }
            PdelayRule::Interval => {
                let mut c = PdelayChecker::new(cfg());
                c.req_sent(0, &pdelay_req(port(1), 0, Timestamp::default()));
                c.req_sent(250 * US, &pdelay_req(port(1), 1, Timestamp::default()));
                assert!(c.log.is_empty(), "250 us is the minimum");
                c.req_sent(250 * US + 250 * US - 1, &pdelay_req(port(1), 2, Timestamp::default()));
                assert_eq!(c.log.ids(), vec![rule.id()]);
            }
        }
    }
}

#[test]
fn tolerances_at_their_limits() {
    // T10 (one-step correctionField): the turnaround is judged to within 2 ps
    for (off, ok) in [(2u64, true), (3, false)] {
        let mut c = PdelayChecker::new(cfg());
        c.req_sent(0, &pdelay_req(port(1), 0, Timestamp::default()));
        c.req_received(DELAY);
        c.resp_sent(DELAY + TURN, &pdelay_resp(port(2), 0, Timestamp::default(), port(1), false, corr(TURN + off)));
        assert_eq!(c.log.is_empty(), ok, "correctionField {off} ps off: {:?}", c.log.v);
        if !ok {
            assert_eq!(c.log.ids(), vec![PdelayRule::ResponseTimestamps.id()]);
        }
    }
    // T11: the mean link delay of the requester within 2 ps of the link delay: a turnaround off by 4 ps is 2 ps off in the mean
    for (off, ok) in [(4i128, true), (6, false)] {
        let mut c = PdelayChecker::new(cfg());
        c.req_sent(0, &pdelay_req(port(1), 0, Timestamp::default()));
        c.response_received(2 * DELAY + TURN, TURN as i128 + off);
        assert_eq!(c.log.is_empty(), ok, "turnaround {off} ps off: {:?}", c.log.v);
        if !ok {
            assert_eq!(c.log.ids(), vec![PdelayRule::PathDelay.id()]);
        }
    }
}
