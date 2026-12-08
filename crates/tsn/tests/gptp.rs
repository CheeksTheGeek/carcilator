// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! gPTP (IEEE 802.1AS-2025): every rule of `GptpRule` has a negative (a gross violation), an at-limit case (the boundary that is still legal) and an exact case (the boundary
//! plus one unit, a picosecond or a parts-per-trillion step, reporting exactly that rule). `coverage` fails when a rule lacks one of the three.
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::manual_is_multiple_of, clippy::useless_vec, clippy::identity_op, clippy::too_many_arguments, clippy::needless_range_loop, unused_mut)]
use eth::frame::Frame;
use eth::ptp::{PortId, Timestamp};
use periph::{MS, Ps};
use tsn::gptp::*;
use tsn::rules::GptpRule;

const MAC: [u8; 6] = [2, 0, 0, 0, 0, 0xAA];
const PEER_MAC: [u8; 6] = [2, 0, 0, 0, 0, 0xBB];

fn me() -> PortId {
    PortId { clock: [2, 0, 0, 0xFF, 0xFE, 0, 0, 0xAA], port: 1 }
}
fn peer() -> PortId {
    PortId { clock: [2, 0, 0, 0xFF, 0xFE, 0, 0, 0xBB], port: 1 }
}

fn cfg() -> GptpCfg {
    let mut c = GptpCfg::new(MAC);
    c.sends_sync = true;
    c.log_sync = -3;
    c.log_pdelay = 0;
    c.log_announce = 0;
    c
}

#[derive(Clone)]
enum Ev {
    Tx(Ps, Vec<u8>),
    Rx(Ps, Vec<u8>),
    Delay(Ps, i128),
    Nrr(Ps, i128),
    Err(Ps, i128),
    Fin(Ps),
}

fn run(c: GptpCfg, ev: &[Ev]) -> Vec<&'static str> {
    let mut k = GptpChecker::new(c);
    for e in ev {
        match e {
            Ev::Tx(t, b) => k.tx(*t, b),
            Ev::Rx(t, b) => k.rx(*t, b),
            Ev::Delay(t, d) => k.obs_mean_link_delay(*t, *d),
            Ev::Nrr(t, d) => k.obs_nrr(*t, *d),
            Ev::Err(t, d) => k.obs_time_error(*t, *d),
            Ev::Fin(t) => k.finish(*t),
        }
    }
    k.log.ids()
}

fn tx(t: Ps, m: &Msg) -> Ev {
    Ev::Tx(t, frame_of(m, MAC))
}
fn rx(t: Ps, m: &Msg) -> Ev {
    Ev::Rx(t, frame_of(m, PEER_MAC))
}

const SI: Ps = 125_000_000_000; // 2^-3 s
const PI: Ps = 1_000_000_000_000; // 2^0 s

/// n Sync + Follow_Up pairs `gap` apart.
fn syncs(n: u16, gap: Ps) -> Vec<Ev> {
    let mut v = Vec::new();
    for i in 0..n {
        let t = 1_000_000 + u64::from(i) * gap;
        v.push(tx(t, &sync(me(), i, 0, -3)));
        v.push(tx(t + 1_000_000, &follow_up(me(), i, 0, -3, Timestamp { sec: 0, ns: 1000 }, 0)));
    }
    v
}

/// A complete peer delay exchange started by the Port at t1: the peer's clock reads t + off_ps + ppt x ... ; returns the events and (t1, t2, t3, t4) in the units of the clocks.
fn exchange(seq: u16, t1: Ps, delay: Ps, turn: Ps, peer_ppt: i128, peer_off: i128) -> Vec<Ev> {
    let t2_true = t1 + delay;
    let t3_true = t2_true + turn;
    let t4 = t3_true + delay;
    let pc = |t: Ps| -> u128 { (t as i128 + peer_off + (t as i128) * peer_ppt / 1_000_000_000_000) as u128 };
    let (t2s, c2) = ts_of(pc(t2_true));
    let (t3s, c3) = ts_of(pc(t3_true));
    vec![
        tx(t1, &pdelay_req(me(), seq, 0)),
        // the peer's requests are answered by the Port too (peer_req state): not used here
        rx(t4, &pdelay_resp(peer(), seq, t2s, me(), c2)),
        rx(t4 + 50_000_000, &pdelay_resp_fu(peer(), seq, t3s, me(), c3)),
    ]
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum K {
    Neg,
    AtLimit,
    Over,
}
struct Case {
    rule: &'static str,
    kind: K,
    cfg: GptpCfg,
    ev: Vec<Ev>,
}

fn fr(mut m: Msg, f: impl Fn(&mut Msg)) -> Msg {
    f(&mut m);
    m
}

fn cases() -> Vec<Case> {
    let mut v = Vec::new();
    let mut add = |rule: &'static str, kind: K, ev: Vec<Ev>| v.push(Case { rule, kind, cfg: cfg(), ev });
    let s0 = sync(me(), 0, 0, -3);
    let t = 1_000_000;
    // A1 header
    add("TSN-A1", K::Neg, vec![tx(t, &fr(s0.clone(), |m| m.h.major_sdo = 0))]);
    add("TSN-A1", K::AtLimit, vec![tx(t, &s0)]);
    add("TSN-A1", K::Over, vec![tx(t, &fr(s0.clone(), |m| m.h.minor_ver = 0))]);
    // A2 transport
    let good = frame_of(&s0, MAC);
    add("TSN-A2", K::Neg, vec![Ev::Tx(t, Frame::new([1, 0x80, 0xC2, 0, 0, 0], MAC, ETHERTYPE, s0.octets()).octets())]);
    add("TSN-A2", K::AtLimit, vec![Ev::Tx(t, good.clone())]);
    add("TSN-A2", K::Over, vec![Ev::Tx(t, Frame::new(DA, MAC, ETHERTYPE, s0.octets()).octets().into_iter().enumerate().map(|(i, b)| if i == 0 { b ^ 0x01 } else { b }).collect())]);
    // (the last one has a wrong first DA octet and a broken FCS: parse still gives the DA; the FCS is the MAC layer's concern)
    // A3 length
    add("TSN-A3", K::Neg, vec![tx(t, &fr(s0.clone(), |m| m.h.len = 100))]);
    add("TSN-A3", K::AtLimit, vec![tx(t, &s0)]);
    add("TSN-A3", K::Over, vec![tx(t, &fr(s0.clone(), |m| m.h.len = 45))]);
    // A4 flags
    add("TSN-A4", K::Neg, vec![tx(t, &fr(s0.clone(), |m| m.h.flags = [0xFF, 0xFF]))]);
    add("TSN-A4", K::AtLimit, vec![tx(t, &s0)]);
    add("TSN-A4", K::Over, vec![tx(t, &fr(s0.clone(), |m| m.h.flags[0] = 0x00))]);
    // A5 domain
    add("TSN-A5", K::Neg, vec![tx(t, &fr(pdelay_req(me(), 0, 0), |m| m.h.domain = 5))]);
    add("TSN-A5", K::AtLimit, vec![tx(t, &fr(s0.clone(), |m| m.h.domain = 127))]);
    add("TSN-A5", K::Over, vec![tx(t, &fr(s0.clone(), |m| m.h.domain = 128))]);
    // A6 sequence
    add("TSN-A6", K::Neg, vec![tx(t, &sync(me(), 0, 0, -3)), tx(t + 1000, &follow_up(me(), 0, 0, -3, Timestamp::default(), 0)), tx(t + SI, &sync(me(), 9, 0, -3)), tx(t + SI + 1000, &follow_up(me(), 9, 0, -3, Timestamp::default(), 0))]);
    add("TSN-A6", K::AtLimit, vec![tx(t, &sync(me(), 65535, 0, -3)), tx(t + 1000, &follow_up(me(), 65535, 0, -3, Timestamp::default(), 0)), tx(t + SI, &sync(me(), 0, 0, -3)), tx(t + SI + 1000, &follow_up(me(), 0, 0, -3, Timestamp::default(), 0))]);
    add("TSN-A6", K::Over, vec![tx(t, &sync(me(), 7, 0, -3)), tx(t + 1000, &follow_up(me(), 8, 0, -3, Timestamp::default(), 0))]);
    // A7 logMessageInterval
    add("TSN-A7", K::Neg, vec![tx(t, &sync(me(), 0, 0, 5))]);
    add("TSN-A7", K::AtLimit, vec![tx(t, &pdelay_req(me(), 0, 0))]);
    add("TSN-A7", K::Over, vec![rx(t - 1000, &pdelay_req(peer(), 0, 0)), tx(t, &fr(pdelay_resp(me(), 0, Timestamp::default(), peer(), 0), |m| m.h.log_interval = 0x7E))]);
    // A8 Sync rate: 12 intervals
    add("TSN-A8", K::Neg, [syncs(14, SI * 2), vec![Ev::Fin(10 * SI * 8)]].concat());
    add("TSN-A8", K::AtLimit, [syncs(14, SI * 13 / 10), vec![Ev::Fin(10 * SI * 8)]].concat());
    add("TSN-A8", K::AtLimit, [syncs(14, SI * 7 / 10), vec![Ev::Fin(10 * SI * 8)]].concat());
    add("TSN-A8", K::Over, [syncs(14, SI * 13 / 10 + 1), vec![Ev::Fin(10 * SI * 8)]].concat());
    add("TSN-A8", K::Over, [syncs(14, SI * 7 / 10 - 1), vec![Ev::Fin(10 * SI * 8)]].concat());
    // the mean can be over the limit while 90% of the intervals are within it: nine intervals of the nominal and one of 4 x nominal have the mean 1.3 exactly (at the limit),
    // one picosecond more is over
    let uneven = |last: Ps| -> Vec<Ev> {
        let mut ev = Vec::new();
        let mut at = 1_000_000;
        for i in 0..11u16 {
            ev.push(tx(at, &sync(me(), i, 0, -3)));
            ev.push(tx(at + 1000, &follow_up(me(), i, 0, -3, Timestamp::default(), 0)));
            at += if i == 9 { last } else { SI };
        }
        ev.push(Ev::Fin(100 * PI));
        ev
    };
    add("TSN-A8", K::AtLimit, uneven(4 * SI));
    add("TSN-A8", K::Over, uneven(4 * SI + 1));
    let uneven_a = |last: Ps| -> Vec<Ev> {
        let mut ev = Vec::new();
        let mut at = 1_000_000;
        for i in 0..11u16 {
            let mut m = sync(me(), i, 0, 0);
            m.h.msg_type = ANNOUNCE;
            m.h.flags = [0, 0];
            ev.push(tx(at, &m));
            at += if i == 9 { last } else { PI };
        }
        ev.push(Ev::Fin(100 * PI));
        ev
    };
    add("TSN-A18", K::AtLimit, uneven_a(4 * PI));
    add("TSN-A18", K::Over, uneven_a(4 * PI + 1));
    // A9 Pdelay_Req interval: not shorter than 2^0 s
    let reqs = |gap: Ps| vec![tx(t, &pdelay_req(me(), 0, 0)), tx(t + gap, &pdelay_req(me(), 1, 0))];
    add("TSN-A9", K::Neg, reqs(PI / 2));
    add("TSN-A9", K::AtLimit, reqs(PI));
    add("TSN-A9", K::Over, reqs(PI - 1));
    // A10 Follow_Up pairing
    add("TSN-A10", K::Neg, vec![tx(t, &sync(me(), 0, 0, -3)), tx(t + SI, &sync(me(), 1, 0, -3))]);
    add("TSN-A10", K::AtLimit, vec![tx(t, &sync(me(), 0, 0, -3)), tx(t + 1, &follow_up(me(), 0, 0, -3, Timestamp::default(), 0)), tx(t + SI, &sync(me(), 1, 0, -3)), tx(t + SI + 1, &follow_up(me(), 1, 0, -3, Timestamp::default(), 0))]);
    add("TSN-A10", K::Over, vec![tx(t, &follow_up(me(), 0, 0, -3, Timestamp::default(), 0))]);
    // A11 response pairing (the Port is the responder)
    let req = rx(t, &pdelay_req(peer(), 5, 0));
    let resp = |seq: u16, to: PortId| tx(t + 1_000_000, &pdelay_resp(me(), seq, Timestamp::default(), to, 0));
    add("TSN-A11", K::Neg, vec![req.clone(), resp(77, peer())]);
    add("TSN-A11", K::AtLimit, vec![req.clone(), resp(5, peer())]);
    add("TSN-A11", K::Over, vec![req.clone(), resp(5, me())]);
    // A12 turnaround
    let turn = |d: Ps| vec![req.clone(), tx(t + d, &pdelay_resp(me(), 5, Timestamp::default(), peer(), 0))];
    add("TSN-A12", K::Neg, turn(50 * MS));
    add("TSN-A12", K::AtLimit, turn(10 * MS));
    add("TSN-A12", K::Over, turn(10 * MS + 1));
    // A13 Follow_Up TLV
    add("TSN-A13", K::Neg, vec![tx(t, &sync(me(), 0, 0, -3)), tx(t + 1, &fr(follow_up(me(), 0, 0, -3, Timestamp::default(), 0), |m| m.body[10] = 0x7F))]);
    add("TSN-A13", K::AtLimit, vec![tx(t, &sync(me(), 0, 0, -3)), tx(t + 1, &follow_up(me(), 0, 0, -3, Timestamp::default(), 0))]);
    add("TSN-A13", K::Over, vec![tx(t, &sync(me(), 0, 0, -3)), tx(t + 1, &fr(follow_up(me(), 0, 0, -3, Timestamp::default(), 0), |m| m.body[15] = 2))]);
    // A14 meanLinkDelay: link delay 5 us, turnaround 100 us; the Port reports D from Equation (11-5)
    let two = [exchange(0, 1_000_000_000, 5_000_000, 100_000_000, 0, 123_456_789), exchange(1, 1_000_000_000_000 + 1_000_000_000, 5_000_000, 100_000_000, 0, 123_456_789)].concat();
    let rep = |d: i128| [two.clone(), vec![Ev::Delay(2_100_000_000_000, d)]].concat();
    add("TSN-A14", K::Neg, rep(100_000_000));
    add("TSN-A14", K::AtLimit, rep(5_000_000));
    add("TSN-A14", K::Over, rep(5_000_000 + 1001));
    add("TSN-A14", K::Over, rep(5_000_000 + 1));
    // A15 neighborRateRatio: the peer runs 25 ppm fast = 25 000 000 ppt
    let fast = [exchange(0, 1_000_000_000, 5_000_000, 100_000_000, 25_000_000, 0), exchange(1, 1_000_000_000_000 + 1_000_000_000, 5_000_000, 100_000_000, 25_000_000, 0)].concat();
    let nrr = |r: i128| [fast.clone(), vec![Ev::Nrr(2_100_000_000_000, r)]].concat();
    add("TSN-A15", K::Neg, nrr(0));
    add("TSN-A15", K::AtLimit, nrr(25_000_000 + 100_000));
    add("TSN-A15", K::Over, nrr(25_000_000 + 100_001));
    // A16 a Sync is sent while asCapable is FALSE: the peer delay exceeds meanLinkDelayThresh (800 ns) by one ps; two exchanges, then a Sync
    let slow = |d: Ps| [exchange(0, 1_000_000_000, d, 100_000_000, 0, 0), exchange(1, 1_000_000_000_000 + 1_000_000_000, d, 100_000_000, 0, 0), vec![tx(2_500_000_000_000, &sync(me(), 0, 0, -3))]].concat();
    // the one-way delay d gives meanLinkDelay d
    add("TSN-A16", K::Neg, slow(5_000_000));
    add("TSN-A16", K::AtLimit, slow(800_000));
    add("TSN-A16", K::Over, slow(800_001));
    // A17 time error
    add("TSN-A17", K::Neg, vec![Ev::Err(t, 5_000_000)]);
    add("TSN-A17", K::AtLimit, vec![Ev::Err(t, 1_000_000), Ev::Err(t, -1_000_000)]);
    add("TSN-A17", K::Over, vec![Ev::Err(t, -1_000_001)]);
    // A18 Announce rate
    let ann = |gap: Ps| -> Vec<Ev> {
        (0..14u16)
            .map(|i| {
                let mut m = sync(me(), i, 0, 0);
                m.h.msg_type = ANNOUNCE;
                m.h.flags = [0, 0];
                m.h.len = 44;
                tx(t + u64::from(i) * gap, &m)
            })
            .chain(vec![Ev::Fin(100 * PI)])
            .collect()
    };
    add("TSN-A18", K::Neg, ann(PI * 3));
    add("TSN-A18", K::AtLimit, ann(PI * 13 / 10));
    add("TSN-A18", K::Over, ann(PI * 13 / 10 + 1));
    v
}

#[test]
fn every_case_reports_exactly_its_rule() {
    let mut n = 0;
    for (i, c) in cases().iter().enumerate() {
        let ids = run(c.cfg.clone(), &c.ev);
        let want: Vec<&str> = match c.kind {
            K::AtLimit => vec![],
            _ => vec![c.rule],
        };
        assert_eq!(ids, want, "case {i}: {} {:?}", c.rule, c.kind);
        n += 1;
    }
    println!("gptp cases: {n}");
}

#[test]
fn coverage() {
    let cs = cases();
    for r in GptpRule::ALL {
        for k in [K::Neg, K::AtLimit, K::Over] {
            assert!(cs.iter().any(|c| c.rule == r.id() && c.kind == k), "{} has no {k:?} case", r.id());
        }
    }
}

#[test]
fn message_lengths_and_timestamps() {
    // the lengths of Table 11-8 .. 11-11: Sync 44, Follow_Up 76 (34 + 10 + 32), peer delay messages 54
    assert_eq!(sync(me(), 0, 0, -3).octets().len(), 44);
    assert_eq!(follow_up(me(), 0, 0, -3, Timestamp::default(), 0).octets().len(), 76);
    assert_eq!(pdelay_req(me(), 0, 0).octets().len(), 54);
    assert_eq!(pdelay_resp(me(), 0, Timestamp::default(), peer(), 0).octets().len(), 54);
    assert_eq!(pdelay_resp_fu(me(), 0, Timestamp::default(), peer(), 0).octets().len(), 54);
    assert_eq!(follow_up_tlv(0, 0, [0; 12], 0).len(), 32);
    // 2.5 ns is 0x28000 in the correctionField (11.4.2.6); a time in ps round trips exactly to the ps
    let (t, c) = ts_of(1_234_567_892_500);
    assert_eq!((t.sec, t.ns, c), (1, 234_567_892, 0x8000));
    assert_eq!(ps_of(t, c), 1_234_567_892_500);
    assert_eq!(interval_ps(-3), 125_000_000_000);
    assert_eq!(interval_ps(0), 1_000_000_000_000);
    assert_eq!(interval_ps(-10), 976_562_500);
}

#[test]
fn equation_11_5_and_the_rate_ratio() {
    // t1 = 0, the peer is 40 ppm fast with an offset: delay 5 us each way, turnaround 100 us
    let (r, d, turn) = (40_000_000i128, 5_000_000i128, 100_000_000i128);
    let pc = |t: i128| t + 777_000 + t * r / 1_000_000_000_000;
    let (t1, t4) = (0, 2 * d + turn);
    let (t2, t3) = (pc(d), pc(d + turn));
    // with the exact ratio the delay is exact to the ps; with ratio 1 (ignoring the 40 ppm) it is off by a few ps of the turnaround
    let exact = mean_link_delay(r, t1, t2, t3, t4);
    // D is relative to the time base of the peer (11.2.19.3.4 NOTE 1): d x (1 + r)
    assert!((exact - d * (1_000_000_000_000 + r) / 1_000_000_000_000).abs() <= 1, "{exact}");
    let off = mean_link_delay(0, t1, t2, t3, t4);
    assert!((off - exact).abs() > 1000);
    // the rate ratio from two exchanges one second apart is exact to a few ppt
    let one_s = 1_000_000_000_000i128;
    let n = neighbor_rate_ratio_ppt(t3, t4, pc(d + turn + one_s), t4 + one_s).unwrap();
    assert!((n - r).abs() < 10, "{n}");
    assert_eq!(neighbor_rate_ratio_ppt(0, 0, 5, 0), None);
}

/// Sync + Follow_Up pairs separated by the given gaps (the first at 1 us).
fn syncs_gaps(gaps: &[Ps]) -> Vec<Ev> {
    let mut v = Vec::new();
    let mut at = 1_000_000;
    for (i, g) in std::iter::once(&0).chain(gaps.iter()).enumerate() {
        at += g;
        v.push(tx(at, &sync(me(), i as u16, 0, -3)));
        v.push(tx(at + 1000, &follow_up(me(), i as u16, 0, -3, Timestamp::default(), 0)));
    }
    v.push(Ev::Fin(100 * PI));
    v
}

/// Announce messages separated by the given gaps (the first at 1 us).
fn announce_gaps(gaps: &[Ps]) -> Vec<Ev> {
    let mut v = Vec::new();
    let mut at = 1_000_000;
    for (i, g) in std::iter::once(&0).chain(gaps.iter()).enumerate() {
        at += g;
        let mut m = sync(me(), i as u16, 0, 0);
        m.h.msg_type = ANNOUNCE;
        m.h.flags = [0, 0];
        m.h.len = 44;
        v.push(tx(at, &m));
    }
    v.push(Ev::Fin(100 * PI));
    v
}

#[test]
fn a8_and_a18_the_lower_mean_edge_and_the_ninety_percent_fraction() {
    // ten intervals, nine of 0.75 nominal (within 30 %), the last chosen so the mean is exactly 0.7 nominal: at the limit; one ps less: the mean is under 0.7 (10 sum < 7 n nom)
    for (nom, rule, ev) in [(SI, "TSN-A8", syncs_gaps as fn(&[Ps]) -> Vec<Ev>), (PI, "TSN-A18", announce_gaps as fn(&[Ps]) -> Vec<Ev>)] {
        let nine = nom * 75 / 100;
        let last = 7 * nom - 9 * nine;
        let mk = |l: Ps| ev(&[vec![nine; 9], vec![l]].concat());
        assert!(run(cfg(), &mk(last)).is_empty(), "{rule}: mean exactly 0.7 nominal is at the limit");
        assert_eq!(run(cfg(), &mk(last - 1)), vec![rule], "{rule}: one ps under the lower mean limit");
    }
    // A18 fraction: nine of ten within 30 % (the tenth at 1.4 nominal, mean 1.04) is at the limit, eight of ten is over
    let c = |gaps: Vec<Ps>| run(cfg(), &announce_gaps(&gaps));
    assert!(c([vec![PI; 9], vec![PI * 14 / 10]].concat()).is_empty());
    assert_eq!(c([vec![PI; 8], vec![PI * 14 / 10; 2]].concat()), vec!["TSN-A18"]);
}

#[test]
fn a8_the_ninety_percent_and_the_thirty_percent_edges() {
    let nom = SI;
    let mut c = |gaps: Vec<Ps>| run(cfg(), &syncs_gaps(&gaps));
    // nine of ten intervals within 30 %: at the limit; eight of ten: over
    assert!(c([vec![nom; 9], vec![nom * 135 / 100]].concat()).is_empty());
    assert_eq!(c([vec![nom; 8], vec![nom * 135 / 100; 2]].concat()), vec!["TSN-A8"]);
    assert_eq!(c([vec![nom; 8], vec![nom * 65 / 100; 2]].concat()), vec!["TSN-A8"]);
    // an interval of exactly 0.7 and of exactly 1.3 nominal counts as within
    assert!(c([vec![nom; 8], vec![nom * 7 / 10, nom * 13 / 10]].concat()).is_empty());
    assert_eq!(c([vec![nom; 8], vec![nom * 7 / 10 - 1, nom * 13 / 10 + 1]].concat()), vec!["TSN-A8"]);
}

#[test]
fn a16_allowed_lost_responses_and_allowed_faults() {
    let good = |k: u16| exchange(k, 1_000_000_000 + u64::from(k) * 1_000_000_000_000, 500_000, 100_000_000, 0, 0);
    let slow = |k: u16| exchange(k, 1_000_000_000 + u64::from(k) * 1_000_000_000_000, 900_000, 100_000_000, 0, 0); // meanLinkDelay 900 ns > 800 ns
    let sync_at = |k: u64| tx(1_000_000_000 + k * 1_000_000_000_000 + 500_000_000_000, &sync(me(), 0, 0, -3));
    // capable after two good exchanges; then n faulty exchanges: allowedFaults = 9: up to 10 faults still capable, the 11th makes the port not capable
    let faults = |n: u16| {
        let mut ev = [good(0), good(1)].concat();
        for k in 0..n {
            ev.extend(slow(2 + k));
        }
        ev.push(sync_at(u64::from(2 + n)));
        run(cfg(), &ev)
    };
    assert_eq!(faults(1), Vec::<&str>::new());
    assert!(faults(10).is_empty(), "at limit: ten faults");
    assert_eq!(faults(11), vec!["TSN-A16"], "exact: the eleventh");
    // lost responses: requests without a response; allowedLostResponses = 9
    let lost = |n: u16| {
        let mut ev = [good(0), good(1)].concat();
        for k in 0..n {
            ev.push(tx(10_000_000_000_000 + u64::from(k) * 1_000_000_000_000, &pdelay_req(me(), 2 + k, 0)));
        }
        ev.push(tx(10_000_000_000_000 + u64::from(n) * 1_000_000_000_000, &sync(me(), 0, 0, -3)));
        run(cfg(), &ev)
    };
    assert!(lost(5).is_empty());
    assert!(lost(11).is_empty(), "at limit: ten requests lost (the eleventh Pdelay_Req finds ten missing)");
    assert_eq!(lost(12), vec!["TSN-A16"], "exact: one more");
}
