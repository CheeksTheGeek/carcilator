// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Bridge Port (`tsn::bridge`: ingress classification to queue, configuration rules of the whole port) and the end station Talker (`tsn::endstation`), each rule with a negative,
//! an at-limit and an exact case.
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::manual_is_multiple_of, clippy::useless_vec, clippy::identity_op, clippy::too_many_arguments, clippy::needless_range_loop, unused_mut)]
use periph::{Ps, US};
use tsn::bridge::*;
use tsn::cbs::CbsPortCfg;
use tsn::endstation::*;
use tsn::gcl::{GateList, GateMachine, GateOp, GclCaps};
use tsn::port::PortCfg;
use tsn::psfp::*;
use tsn::rules::{BridgeRule, EndRule, Log};

fn psfp() -> Psfp {
    let mut p = Psfp::default();
    p.filters.push(StreamFilter::new(Some(7), None, 0));
    p.filters.push(StreamFilter::new(None, None, 1));
    p.gates.push(StreamGate::new(0, 1_000_000, vec![SgOp { open: true, ipv: Some(6), interval_ns: 1000, octet_max: None }]));
    p.gates.push(StreamGate::new(0, 1_000_000, vec![SgOp { open: true, ipv: None, interval_ns: 1000, octet_max: None }]));
    p
}

fn bp() -> BridgePort {
    BridgePort::new(psfp(), PortCfg::xgmii())
}

fn ids(b: &BridgePort) -> Vec<&'static str> {
    b.log.ids()
}

#[test]
fn br1_ipv_selects_the_queue_br2_priority_is_kept() {
    // stream 7 has IPV 6 (identity Traffic Class Table): a frame of priority 2 is queued in class 6
    let mut b = bp();
    b.receive(1000, 1, 7, 2, 100, 122, Decision::Pass { ipv: Some(6), de: false }, Some(6), 2);
    assert!(ids(&b).is_empty(), "at limit");
    // the null IPV (stream 9 hits the wildcard filter): the priority decides
    b.receive(2000, 2, 9, 2, 100, 122, Decision::Pass { ipv: None, de: false }, Some(2), 2);
    assert!(ids(&b).is_empty());
    let mut b = bp();
    b.receive(1000, 1, 7, 2, 100, 122, Decision::Pass { ipv: Some(6), de: false }, Some(2), 2);
    assert_eq!(ids(&b), vec!["TSN-BR1"], "negative: the IPV was ignored");
    let mut b = bp();
    b.receive(1000, 1, 7, 2, 100, 122, Decision::Pass { ipv: Some(6), de: false }, Some(5), 2);
    assert_eq!(ids(&b), vec!["TSN-BR1"], "exact: one class off");
    let mut b = bp();
    b.receive(1000, 1, 7, 2, 100, 122, Decision::Pass { ipv: Some(6), de: false }, Some(6), 6);
    assert_eq!(ids(&b), vec!["TSN-BR2"], "the frame was re-tagged with the IPV");
    let mut b = bp();
    b.receive(1000, 1, 7, 2, 100, 122, Decision::Pass { ipv: Some(6), de: false }, Some(6), 3);
    assert_eq!(ids(&b), vec!["TSN-BR2"], "exact: one priority off");
}

#[test]
fn the_whole_port_configuration() {
    let caps = GclCaps { list_max: 4, interval_max: 5_000_000, tick: 1000 };
    let mut port = PortCfg::xgmii();
    port.gates = GateMachine::enable(0, GateList::new(0, 1_000_000, vec![GateOp::set(0x80, 400), GateOp::set(0x7F, 600)]));
    port.cbs = CbsPortCfg { rate_bps: 10_000_000_000, idle: [None, None, None, None, None, None, None, Some(1_000_000_000)], max_frame_bits: [0; 8], max_interf_bits: [0; 8], delta_pct: [0, 0, 0, 0, 0, 0, 0, 75], lock: [false; 8], send_slope: [None; 8] };
    port.prio_to_tc = [0, 0, 0, 0, 0, 0, 0, 7];
    let good = BridgeCfg { port: port.clone(), num_classes: 2, fqtss: None };
    // Table 8-5 for 2 classes maps priorities 4 .. 7 to class 1: this map differs (only priority 7): the Traffic Class Table is not the recommended one
    assert_eq!(good.check(&caps).ids(), vec!["TSN-V5"]);
    let mut port2 = port.clone();
    for p in 0..8u8 {
        port2.prio_to_tc[p as usize] = tsn::vlan::tc_table_8_5(2, p);
    }
    let ok = BridgeCfg { port: port2.clone(), num_classes: 2, fqtss: None };
    assert!(ok.check(&caps).ids().is_empty(), "{:?}", ok.check(&caps).ids());
    // the idle slope of 1 Gb/s for the 40 % of the cycle that the gate is open is 2.5 Gb/s: fine; open for 5 %: 20 Gb/s > 10 Gb/s portTransmitRate
    let mut bad = port2.clone();
    bad.gates = GateMachine::enable(0, GateList::new(0, 1_000_000, vec![GateOp::set(0x80, 50), GateOp::set(0x7F, 950)]));
    let r = BridgeCfg { port: bad, num_classes: 2, fqtss: None }.check(&caps);
    assert_eq!(r.ids(), vec!["TSN-C6"]);
    // everything at once
    let mut worst = port2;
    worst.gates = GateMachine::enable(0, GateList::new(0, 0, vec![GateOp::set(0x80, 401); 9]));
    worst.cbs.idle[7] = Some(20_000_000_000);
    let ids = BridgeCfg { port: worst, num_classes: 2, fqtss: Some(true) }.check(&GclCaps { tick: 6400, ..caps }).ids();
    for want in ["TSN-G6", "TSN-G7", "TSN-G9", "TSN-C2", "TSN-V5"] {
        assert!(ids.contains(&want), "{want} in {ids:?}");
    }
}

fn spec() -> StreamSpec {
    // SR class A: 125 us, two frames of up to 100 octets MSDU per interval, 42 octets of overhead
    StreamSpec { id: 1, prio: 3, max_frame_size: 100, max_interval_frames: 2, interval: 125 * US, overhead: 42 }
}

fn tk() -> TalkerChecker {
    TalkerChecker::new(&[spec()], &[3, 2])
}

fn eids(t: &TalkerChecker) -> Vec<&'static str> {
    t.log.ids()
}

#[test]
fn e0_bandwidth_equations() {
    // (42 + 100) octets x 2 frames per 125 us = 2272 bits / 125 us = 18.176 Mb/s
    assert_eq!(spec().bandwidth_bps(), 18_176_000);
}

#[test]
fn e1_sr_priorities_are_for_streams() {
    let mut t = tk();
    t.frame(0, Some(1), 3, 100);
    t.frame(0, None, 0, 100);
    assert!(eids(&t).is_empty(), "at limit");
    let mut t = tk();
    t.frame(0, None, 3, 100);
    assert_eq!(eids(&t), vec!["TSN-E1"], "negative: best effort traffic on the SR priority");
    let mut t = tk();
    t.frame(0, Some(1), 2, 100);
    assert_eq!(eids(&t), vec!["TSN-E1"], "exact: the stream on the other SR priority");
    let mut t = tk();
    t.frame(0, Some(1), 5, 100);
    assert_eq!(eids(&t), vec!["TSN-E1"]);
}

/// the time from the start of a frame of `msdu` octets until the per-stream shaper allows the next: the wire time, then the loss (rate - idle) x wire time regained at the idle slope
fn wait(msdu: u32) -> Ps {
    let idle = u128::from(spec().bandwidth_bps());
    let wire = u128::from(spec().overhead + msdu) * 800;
    (wire + ((10_000_000_000 - idle) * wire).div_ceil(idle)) as Ps
}

#[test]
fn e2_tspec() {
    let mut t = tk();
    t.frame(0, Some(1), 3, 100);
    assert!(eids(&t).is_empty(), "at limit: MaxFrameSize");
    let mut t = tk();
    t.frame(0, Some(1), 3, 101);
    assert_eq!(eids(&t), vec!["TSN-E2"], "exact: one octet over");
    let mut t = tk();
    t.frame(0, Some(1), 3, 1500);
    assert_eq!(eids(&t), vec!["TSN-E2"], "negative");
}

#[test]
fn e3_per_stream_shaper() {
    let mut t = tk();
    t.frame(0, Some(1), 3, 100);
    t.frame(wait(100), Some(1), 3, 100);
    assert!(eids(&t).is_empty(), "at limit: credit exactly back to zero");
    let mut t = tk();
    t.frame(0, Some(1), 3, 100);
    t.frame(wait(100) - 1, Some(1), 3, 100);
    assert_eq!(eids(&t), vec!["TSN-E3"], "exact: one ps early");
    let mut t = tk();
    t.frame(0, Some(1), 3, 100);
    t.frame(1_000_000, Some(1), 3, 100);
    assert_eq!(eids(&t), vec!["TSN-E3"], "negative: back to back");
}

#[test]
fn e4_class_slope_is_the_sum() {
    let s2 = StreamSpec { id: 2, ..spec() };
    let sum = 2 * spec().bandwidth_bps();
    let chk = |v: u64| {
        let mut l: Log<EndRule> = Log::default();
        check_class_slope(&[spec(), s2], 3, v, &mut l);
        l.ids()
    };
    assert!(chk(sum).is_empty());
    assert_eq!(chk(sum + 1), vec!["TSN-E4"]);
    assert_eq!(chk(sum - 1), vec!["TSN-E4"]);
    assert_eq!(chk(spec().bandwidth_bps()), vec!["TSN-E4"]);
}

/// (rule id, kind, ids reported) for BR1, BR2 and E1 .. E4: `neg` a gross violation, `limit` the last conforming case, `exact` one unit (a class, a priority, an octet, a ps, an
/// idleSlope unit) beyond it.
fn cases() -> Vec<(&'static str, &'static str, Vec<&'static str>)> {
    let recv = |ipv: Option<u8>, q: usize, txp: u8| {
        let mut b = bp();
        b.receive(1000, 1, 7, 2, 100, 122, Decision::Pass { ipv, de: false }, Some(q), txp);
        ids(&b)
    };
    let tf = |stream: Option<u32>, prio: u8, msdu: u32| {
        let mut t = tk();
        t.frame(0, stream, prio, msdu);
        eids(&t)
    };
    let two = |gap: Ps| {
        let mut t = tk();
        t.frame(0, Some(1), 3, 100);
        t.frame(gap, Some(1), 3, 100);
        eids(&t)
    };
    let slope = |v: u64| {
        let mut l: Log<EndRule> = Log::default();
        check_class_slope(&[spec(), StreamSpec { id: 2, ..spec() }], 3, v, &mut l);
        l.ids()
    };
    let sum = 2 * spec().bandwidth_bps();
    vec![
        ("TSN-BR1", "neg", recv(Some(6), 2, 2)),
        ("TSN-BR1", "limit", recv(Some(6), 6, 2)),
        ("TSN-BR1", "exact", recv(Some(6), 5, 2)),
        ("TSN-BR2", "neg", recv(Some(6), 6, 6)),
        ("TSN-BR2", "limit", recv(Some(6), 6, 2)),
        ("TSN-BR2", "exact", recv(Some(6), 6, 3)),
        ("TSN-E1", "neg", tf(None, 3, 100)),
        ("TSN-E1", "limit", tf(Some(1), 3, 100)),
        ("TSN-E1", "exact", tf(Some(1), 2, 100)),
        ("TSN-E2", "neg", tf(Some(1), 3, 1500)),
        ("TSN-E2", "limit", tf(Some(1), 3, 100)),
        ("TSN-E2", "exact", tf(Some(1), 3, 101)),
        ("TSN-E3", "neg", two(1_000_000)),
        ("TSN-E3", "limit", two(wait(100))),
        ("TSN-E3", "exact", two(wait(100) - 1)),
        ("TSN-E4", "neg", slope(spec().bandwidth_bps())),
        ("TSN-E4", "limit", slope(sum)),
        ("TSN-E4", "exact", slope(sum + 1)),
    ]
}

#[test]
fn coverage() {
    let cs = cases();
    let all: Vec<&str> = BridgeRule::ALL.iter().map(|r| r.id()).chain(EndRule::ALL.iter().map(|r| r.id())).collect();
    for id in &all {
        for kind in ["neg", "limit", "exact"] {
            let hits: Vec<_> = cs.iter().filter(|c| c.0 == *id && c.1 == kind).collect();
            assert_eq!(hits.len(), 1, "{id} has {} {kind} cases", hits.len());
            let want: Vec<&str> = if kind == "limit" { vec![] } else { vec![id] };
            assert_eq!(hits[0].2, want, "{id} {kind}");
        }
    }
    assert_eq!(cs.len(), 3 * all.len(), "a case for a rule that is not in the catalogue");
}
