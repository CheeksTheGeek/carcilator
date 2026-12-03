// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Behaviour of the Router model and the connection manager against the specification, one test per behaviour (the compliance test map of `docs/ref/usb4/cts-map.tsv` points here).

use usb4::cfg::{PathEntry, adp, port, rtr};
use usb4::cm::Cm;
use usb4::ctrl::{Body, Cs, Ctrl, Route, ev};
use usb4::drom::Drom;
use usb4::net::Domain;
use usb4::ops;
use usb4::router::{MS, RouterSpec};
use usb4::tlp::Tlp;

fn chain(dev_dfp: u8) -> Cm<Domain> {
    let mut d = Domain::new(RouterSpec::host(2));
    let mut s1 = RouterSpec::device(dev_dfp);
    s1.drom = Drom::sample().encode();
    let hd = d.routers[0].dfp_lane0();
    d.plug(0, hd[0], s1);
    d.run_for(2 * MS);
    Cm::new(d)
}

#[test]
fn default_router_and_adapter_configuration_spaces() {
    let r = usb4::router::Router::new(RouterSpec::device(2));
    assert_eq!(r.cs.peek(rtr::CS_4) & 0xff, 0x0a, "Notification Timeout default 0Ah");
    assert_eq!(r.cs.peek(rtr::CS_4) >> 24, 0x40, "USB4 Version 40h");
    assert_eq!(r.cs.peek(rtr::TOPO_HIGH) & rtr::TOPO_VALID, 0);
    assert_eq!(r.depth(), 0);
    for a in r.adapters.iter().skip(1) {
        assert_eq!(a.cs.peek(adp::CS_2) >> 24, 0x01, "ADP_CS_2 bits 31:24 are 01h");
        assert_eq!(a.cs.peek(adp::CS_5) & (adp::HEE | adp::FCEE | adp::DHP), 0);
    }
    assert!(r.adapters.iter().filter(|a| matches!(a.kind, usb4::cfg::Kind::Lane { upstream: false, .. })).all(|a| a.locked()), "DFP lanes default locked");
}

#[test]
fn usb3_bandwidth_negotiation_follows_figures_9_12_and_9_13() {
    use usb4::cfg::usb3;
    let mut cm = chain(1);
    cm.enumerate_domain().unwrap();
    // nothing is allocated: the Host Controller consumes nothing
    let (c1, c2) = cm.negotiate_usb3_bw(200, 400, 0).unwrap();
    assert_eq!(c1, (0, 0), "{:?}", cm.log);
    assert_eq!(c2, (200, 400), "the Host Controller consumes what it needs up to the allocation");
    let (c1, c2) = cm.negotiate_usb3_bw(1000, 1000, 1).unwrap();
    assert_eq!(c1, (200, 400), "Consumed Bandwidth is stable while the Ack bit is 1");
    assert_eq!(c2, (300, 500));
    // the Host Router's Adapter: Allocated Bandwidth and Scale stuck, the Ack bit cleared
    let a = *cm.routers[0].adapters_of(usb4::cfg::Kind::Usb3GxDown).first().unwrap();
    let r = &cm.io.routers[0].adapters[a as usize].cs;
    assert_eq!(r.peek(adp::CAPS + usb3::CS_1) & usb3::HCA, 0);
    assert_eq!(r.peek(adp::CAPS + usb3::CS_2) & usb3::BW_MASK, 1000 | (1000 << 12));
    assert_eq!(r.peek(adp::CAPS + usb3::CS_3) & 0x3f, 1);
    // a Device Router's bandwidth fields are hardwired to 0
    let dev = cm.io.routers[1].adapters.iter().find(|x| x.kind == usb4::cfg::Kind::Usb3GxUp).unwrap();
    assert_eq!(dev.cs.acc[adp::CAPS + usb3::CS_2].rw, 0);
    assert_eq!(dev.cs.acc[adp::CAPS + usb3::CS_3].rw, 0);
    let mut c = usb4::chk::Checker::new();
    cm.io.replay(&mut c);
    assert!(c.viol.is_empty(), "{:?}", c.viol.iter().map(|v| (v.rule.id(), v.msg.clone())).collect::<Vec<_>>());
}

#[test]
fn time_posting_updates_the_local_time_immediately_or_when_the_host_router_time_arrives() {
    let mut cm = chain(1);
    cm.enumerate_domain().unwrap();
    let day15: u64 = 15 * 24 * 3600 * 1_000_000_000;
    // CTS Time Posting #1: Post Time 1 posts at once
    let lt = cm.post_time(1, day15, 1, 50 * MS).unwrap();
    assert!(lt >= day15 && lt < day15 + 1_000_000, "LocalTime {lt}");
    // CTS Time Posting #3 scaled: 3 ms ahead of the Host Router Time
    let hr = cm.read_local_time(0).unwrap();
    let t0 = cm.io.now;
    let lt = cm.post_time(1, 7 * day15, hr + 3_000_000, 50 * MS).unwrap();
    let took = cm.io.now - t0;
    assert!(took >= 2_900_000_000, "posting came {} ns after the request, before the Post Time", took / 1000);
    assert!(lt >= 7 * day15 && lt < 7 * day15 + 1_000_000, "LocalTime {lt}");
    // the Host Router itself can be posted
    let lt0 = cm.post_time(0, 3 * day15, 1, 50 * MS).unwrap();
    assert!(lt0 >= 3 * day15);
    let mut c = usb4::chk::Checker::new();
    cm.io.replay(&mut c);
    assert!(c.viol.is_empty(), "{:?}", c.viol.iter().map(|v| (v.rule.id(), v.msg.clone())).collect::<Vec<_>>());
    assert!(!c.rules().contains(&usb4::Rule::PostLate));
}

fn wake_session(enable: bool, wake_ignored: bool, wake_always: bool) -> Vec<usb4::Rule> {
    let mut cm = chain(1);
    cm.enumerate_domain().unwrap();
    let path = cm.routers[1].path.clone();
    let cs5 = cm.read(&path, Cs::Router, 0, rtr::CS_5 as u16, 1).unwrap()[0];
    cm.write(&path, Cs::Router, 0, rtr::CS_5 as u16, &[if enable { cs5 | 0x10 } else { cs5 & !0x10 }]).unwrap();
    cm.io.routers[1].wake_ignored = wake_ignored;
    cm.io.routers[1].wake_always = wake_always;
    cm.io.pcie_wake(1);
    cm.pump(4 * MS);
    let mut c = usb4::chk::Checker::new();
    cm.io.replay(&mut c);
    c.rules().into_iter().collect()
}

#[test]
fn pcie_wake_in_the_enumerated_state_sends_a_notification_when_enabled_and_awake() {
    assert_eq!(wake_session(true, false, false), vec![]);
    assert_eq!(wake_session(false, false, false), vec![], "the bit is 0: the wake is ignored");
    assert_eq!(wake_session(true, true, false), vec![usb4::Rule::WakeSent]);
    assert_eq!(wake_session(false, false, true), vec![usb4::Rule::WakeAllowed]);
}

fn dp_session(fault: u8, dr_early: bool, silent: bool) -> (Vec<(u8, u8, u32)>, Vec<usb4::Rule>) {
    let mut h = RouterSpec::host(1);
    h.dp_in = 2;
    let mut d = Domain::new(h);
    let mut s1 = RouterSpec::device(0);
    s1.dp_out = 2;
    s1.drom = Drom::sample().encode();
    let hd = d.routers[0].dfp_lane0();
    d.plug(0, hd[0], s1);
    d.run_for(2 * MS);
    let mut cm = Cm::new(d);
    cm.bw_fault = fault;
    cm.enumerate_domain().unwrap();
    let ins = cm.routers[0].adapters_of(usb4::cfg::Kind::DpIn);
    for a in &ins {
        cm.io.routers[0].adapters[*a as usize].link_up = true; // a DP source is plugged
    }
    cm.setup_dp_n(1, 0, 0).unwrap();
    cm.setup_dp_n(1, 1, 1).unwrap();
    let mut pol = usb4::cm::DpBwPolicy::new(30);
    cm.dp_bw_init(&mut pol).unwrap();
    cm.io.routers[0].dp_dr_early = dr_early;
    cm.io.routers[0].dp_bw_silent = silent;
    let mut got = vec![];
    for (i, units) in [(0usize, 0u8), (0, 18), (1, 0), (1, 20), (0, 10), (1, 20)] {
        if units == 0 {
            cm.io.dptx_enable(0, ins[i]);
        } else {
            cm.io.dptx_request(0, ins[i], units);
        }
        if let Some(r) = cm.dp_bw_serve(&mut pol, 5 * MS).unwrap() {
            got.push(r);
        }
    }
    let mut c = usb4::chk::Checker::new();
    c.dp_capacity(30);
    cm.io.replay(&mut c);
    (got, c.rules().into_iter().collect())
}

#[test]
fn dp_bw_allocation_shares_the_bandwidth_of_two_tunnels_and_follows_the_handshake() {
    let (got, rules) = dp_session(0, false, false);
    // enable, 18 of 30 granted, enable, 20 asked with 12 left, 10 asked (released to 10), 20 asked with 20 left
    assert_eq!(got, vec![(6, 0, 0), (6, 18, 18), (7, 0, 0), (7, 20, 12), (6, 10, 10), (7, 20, 20)]);
    assert_eq!(rules, vec![]);
}

#[test]
fn dp_bw_defects_are_told_apart() {
    assert_eq!(dp_session(3, false, false).1, vec![usb4::Rule::DpBwAlloc], "an Estimated BW 4 too low: the Allocated BW is above it");
    assert_eq!(dp_session(4, false, false).1, vec![usb4::Rule::DpBwShared], "an Estimated BW that ignores the other tunnels");
    assert_eq!(dp_session(5, false, false).1, vec![usb4::Rule::DpBwHandshake], "CM Ack cleared without waiting for DPTX Req = 0");
    assert_eq!(dp_session(0, true, false).1, vec![usb4::Rule::DpBwHandshake], "DPTX Req cleared before CM Ack");
}

#[test]
fn a_dp_in_adapter_that_sends_no_notification_is_late() {
    let mut h = RouterSpec::host(1);
    h.dp_in = 1;
    let mut d = Domain::new(h);
    let mut s1 = RouterSpec::device(0);
    s1.drom = Drom::sample().encode();
    let hd = d.routers[0].dfp_lane0();
    d.plug(0, hd[0], s1);
    d.run_for(2 * MS);
    let mut cm = Cm::new(d);
    cm.enumerate_domain().unwrap();
    let ins = cm.routers[0].adapters_of(usb4::cfg::Kind::DpIn);
    cm.io.routers[0].dp_bw_silent = true;
    cm.io.dptx_request(0, ins[0], 5);
    cm.pump(4 * MS);
    let mut c = usb4::chk::Checker::new();
    cm.io.replay(&mut c);
    assert_eq!(c.rules().into_iter().collect::<Vec<_>>(), vec![usb4::Rule::DpBwNotify]);
}

#[test]
fn time_posting_10_seconds_ahead_completes_between_8_and_12_seconds_as_in_cts_time_posting_3() {
    use usb4::router::US;
    let mut cm = chain(1);
    cm.enumerate_domain().unwrap();
    cm.io.step = 100 * US;
    let day15: u64 = 15 * 24 * 3600 * 1_000_000_000;
    let hr = cm.read_local_time(0).unwrap();
    let t0 = cm.io.now;
    let lt = cm.post_time(1, day15, hr + 10_000_000_000, 12_000 * MS).unwrap();
    let took = cm.io.now - t0;
    assert!((8_000 * MS..=12_000 * MS).contains(&took), "posting took {} ms", took / MS);
    assert!(lt >= day15 && lt < day15 + 100_000_000, "LocalTime {lt}");
    // (the wire history is not replayed: with steps of 100 us a Response is seen up to 300 us after the Router latched the time, beyond the checker's observation skew)
}

#[test]
fn a_host_router_reset_returns_the_router_to_uninitialized_plugged_and_keeps_the_link_speed_settings() {
    use usb4::cfg::{lane, port};
    let mut cm = chain(1);
    cm.enumerate_domain().unwrap();
    let dfp = cm.io.routers[0].dfp_lane0()[0] as usize;
    // the Connection Manager writes a Target Link Speed and clears Request RS-FEC Gen 2
    let path: Vec<u8> = vec![];
    let lane_cs1 = (adp::CAPS + lane::CS_1) as u16;
    let v = cm.read(&path, Cs::Adapter, dfp as u8, lane_cs1, 1).unwrap()[0];
    cm.write(&path, Cs::Adapter, dfp as u8, lane_cs1, &[(v & !0xf) | 0x2]).unwrap();
    let port_cs19 = (adp::CAPS + lane::LEN + usb4::cfg::tmua::LEN + port::CS_19) as u16;
    let p = cm.read(&path, Cs::Adapter, dfp as u8, port_cs19, 1).unwrap()[0];
    cm.write(&path, Cs::Adapter, dfp as u8, port_cs19, &[p & !port::RS2]).unwrap();
    let (tls, rs) = (cm.io.routers[0].adapters[dfp].cs.peek(adp::CAPS + lane::CS_1) & 0xf, cm.io.routers[0].adapters[dfp].cs.peek(port_cs19 as usize) & (port::RS2 | port::RS3));
    assert_eq!(tls, 2);
    cm.io.routers[0].host_router_reset();
    let r = &cm.io.routers[0];
    assert!(!r.topo_valid(), "the TopologyID Valid bit is 0 again (6.10#6)");
    assert_eq!(r.state, usb4::router::Rstate::UninitPlugged);
    assert_eq!(r.adapters[dfp].cs.peek(adp::CAPS + lane::CS_1) & 0xf, tls, "Target Link Speed is kept");
    assert_eq!(r.adapters[dfp].cs.peek(port_cs19 as usize) & (port::RS2 | port::RS3), rs, "Request RS-FEC Gen 2 / Gen 3 are kept");
    assert!(r.adapters[dfp].locked(), "a Downstream Facing Port is locked again");
}

#[test]
fn a_router_that_applies_time_posting_at_once_is_early() {
    let mut cm = chain(1);
    cm.enumerate_domain().unwrap();
    cm.io.routers[1].post_early = true;
    let hr = cm.read_local_time(0).unwrap();
    cm.post_time(1, 1_000_000, hr + 200_000_000, 50 * MS).unwrap();
    let mut c = usb4::chk::Checker::new();
    cm.io.replay(&mut c);
    assert_eq!(c.rules().into_iter().collect::<Vec<_>>(), vec![usb4::Rule::PostArm]);
}

#[test]
fn path_zero_only_takes_counter_fields() {
    let mut ps = usb4::cfg::PathSpace::new(usb4::cfg::Kind::Lane { upstream: true, lane1: false }, 31);
    let before = ps.read(0).unwrap();
    ps.write(0, &[0xffff_ffff, 0xffff_ffff], false).unwrap();
    assert_eq!(ps.read(0).unwrap(), before, "PATH_CS_0 of Path 0 is read-only");
    assert_eq!(ps.read(1).unwrap() & !((0x7ff << 12) | (1 << 23)), 0);
    assert!(ps.read(2 * 3).is_err(), "HopIDs 1..7 of a Lane Adapter are reserved");
}

#[test]
fn counters_count_packets_and_bytes_and_saturate() {
    let mut c = usb4::cfg::Counters::new(2);
    c.count(0, 1);
    c.count(0, 255);
    c.count(1, u64::MAX);
    c.count(1, 5);
    assert_eq!(c.read(0), Some(256));
    assert_eq!(c.read(4), Some(u32::MAX));
    assert_eq!(c.read(3), Some(u32::MAX));
    c.write(0);
    assert_eq!(c.read(0), Some(0));
    c.dropped(0);
    assert_eq!(c.read(2), Some(1));
}

#[test]
fn max_length_read_and_read_write_errors() {
    let mut cm = chain(0);
    cm.enumerate_domain().unwrap();
    let r = cm.read(&[], Cs::Router, 0, 0, 52).unwrap();
    assert_eq!(r.len(), 52);
    // the whole Adapter Configuration Space of a Lane 0 Adapter
    let a = cm.read(&[], Cs::Adapter, 1, 0, 42).unwrap();
    assert_eq!(a.len(), 42);
    assert_eq!(cm.read(&[], Cs::Router, 0, 0, 61), Err(usb4::cm::CmErr::Notif(ev::ERR_LEN, 0)));
    assert_eq!(cm.read(&[], Cs::Adapter, 60, 0, 1), Err(usb4::cm::CmErr::Notif(ev::ERR_ADP, 60)));
    assert_eq!(cm.read(&[], Cs::Router, 0, 50, 10), Err(usb4::cm::CmErr::Notif(ev::ERR_ADDR, 0)));
}

#[test]
fn a_router_that_is_not_enumerated_answers_only_router_space_requests() {
    let mut d = Domain::new(RouterSpec::host(1));
    let mut s = RouterSpec::device(0);
    s.drom = Drom::sample().encode();
    let hd = d.routers[0].dfp_lane0();
    d.plug(0, hd[0], s);
    d.run_for(2 * MS);
    let mut cm = Cm::new(d);
    cm.enumerate_router(&[], 0).unwrap();
    let v = cm.read(&[hd[0]], Cs::Adapter, 1, 0, 2);
    assert!(v.is_err(), "the Downstream Facing Port is locked: {v:?}");
    let lock = cm.read(&[], Cs::Adapter, hd[0], adp::CS_4 as u16, 1).unwrap()[0];
    cm.write(&[], Cs::Adapter, hd[0], adp::CS_4 as u16, &[lock & !adp::LOCK]).unwrap();
    // an Uninitialized Router answers a Router Configuration Space read, and sends no Response to anything else
    assert_eq!(cm.read(&[hd[0]], Cs::Router, 0, 0, 5).unwrap().len(), 5);
    assert_eq!(cm.read(&[hd[0]], Cs::Adapter, 1, 0, 2), Err(usb4::cm::CmErr::Timeout));
}

#[test]
fn hot_plug_events_wait_for_enumeration() {
    let mut d = Domain::new(RouterSpec::host(1));
    let hd = d.routers[0].dfp_lane0();
    // a Link comes up before the Host Router is enumerated: no Hot Plug Event Packet
    let mut s = RouterSpec::device(0);
    s.drom = Drom::sample().encode();
    d.plug(0, hd[0], s);
    d.run_for(20 * MS);
    assert!(d.cm_rx.is_empty() || d.cm_rx.iter().all(|(_, t)| t.pdf != 5));
    let mut cm = Cm::new(d);
    cm.enumerate_domain().unwrap();
    cm.pump(15 * MS);
    assert!(cm.accepted_hp >= 1, "the event follows the enumeration");
}

#[test]
fn downstream_port_reset_disconnects_the_link() {
    let mut cm = chain(0);
    cm.enumerate_domain().unwrap();
    let dfp = cm.routers[0].lane0_dfps()[0];
    let pc = (adp::CAPS + usb4::cfg::lane::LEN + usb4::cfg::tmua::LEN + port::CS_19) as u16;
    let v = cm.read(&[], Cs::Adapter, dfp, pc, 1).unwrap()[0];
    cm.write(&[], Cs::Adapter, dfp, pc, &[v | port::DPR]).unwrap();
    cm.pump(15 * MS);
    assert!(!cm.io.routers[0].adapters[dfp as usize].link_up, "the Link goes down while the Downstream Port Reset bit is set");
    assert!(cm.accepted_hp >= 2, "Hot Unplug Event acknowledged");
}

#[test]
fn nvm_operations_are_optional_and_work_when_present() {
    let mut cm = chain(0);
    cm.enumerate_domain().unwrap();
    let dev = vec![cm.routers[1].path[0]];
    // the Device Router of `RouterSpec::device` has NVM: Set Offset, Write, Read round trip
    cm.router_op(&dev, ops::OP_NVM_SET_OFFSET, 0, &[]).unwrap();
    let data: Vec<u32> = (0..16).map(|i| 0x1000 + i).collect();
    cm.router_op(&dev, ops::OP_NVM_WRITE, 0, &data).unwrap();
    let (_, rd) = cm.router_op(&dev, ops::OP_NVM_READ, 0, &[]).unwrap();
    assert_eq!(rd, data);
    assert_eq!(cm.router_op(&[], ops::OP_NVM_READ, 0, &[]), Err(usb4::cm::CmErr::NotSupported), "a Host Router without NVM answers Operation Not Supported (ECN)");
}

#[test]
fn buffer_allocation_container_id_and_block_operations() {
    let mut cm = chain(0);
    cm.enumerate_domain().unwrap();
    let dev = vec![cm.routers[1].path[0]];
    let (m, d) = cm.router_op(&dev, ops::OP_BUF_ALLOC, 0, &[]).unwrap();
    let n = (m & 0xff) as usize;
    assert!(n >= 3);
    assert!(d[..n].iter().all(|w| (w & 0xffff) != 0 && (w >> 16) != 0));
    let (_, c) = cm.router_op(&dev, ops::OP_CONTAINER_ID, 0, &[]).unwrap();
    assert_ne!(c[0] | c[1], 0);
    assert_eq!(cm.router_op(&[], ops::OP_CONTAINER_ID, 0, &[]), Err(usb4::cm::CmErr::NotSupported), "not applicable to a Host Router");
    cm.router_op(&dev, ops::OP_BLOCK_SB, 0, &[]).unwrap();
    cm.router_op(&dev, ops::OP_UNBLOCK_SB, 0, &[]).unwrap();
}

#[test]
fn dp_tunnel_resource_operations_and_paths() {
    let mut d = Domain::new(RouterSpec::host(1));
    let mut s = RouterSpec::device(0);
    s.drom = Drom::sample().encode();
    let hd = d.routers[0].dfp_lane0();
    d.plug(0, hd[0], s);
    d.run_for(2 * MS);
    let dp_in = d.routers[0].adapters.iter().find(|a| a.kind == usb4::cfg::Kind::DpIn).unwrap().number;
    d.routers[0].adapter_plug(dp_in, true, 0);
    let mut cm = Cm::new(d);
    cm.enumerate_domain().unwrap();
    let t = cm.setup_dp(1).unwrap();
    assert_eq!(cm.tunnels[t].paths.len(), 3, "main link, AUX forward, AUX reverse");
    cm.teardown_tunnel(t).unwrap();
}

fn weighted_shares(w1: u8, w2: u8, prio: (u8, u8)) -> (usize, usize) {
    use usb4::router::Router;
    // a Device Router alone: two Paths from its Upstream Lane Adapter to the Upstream PCIe Adapter (different output HopIDs), saturated; the order in which the egress takes
    // packets is the arbitration
    let mut r = Router::new(RouterSpec::device(0));
    r.link_event(1, true, 0);
    let route = Route::to_router(&[]);
    let mut sn = 0u8;
    let mut send = |r: &mut Router, body: Body| {
        sn = (sn + 1) & 3;
        let _ = sn;
        r.rx(1, Ctrl { route, body }.to_tlp(), 0);
    };
    send(&mut r, Body::WriteReq { addr: 1, size: 4, adp: 0, cs: Cs::Router, sn: 1, data: vec![(1 << 8) | (7 << 14), 0, rtr::TOPO_VALID, 0x2000_000a] });
    let pcie_up = r.adapters.iter().find(|a| a.kind == usb4::cfg::Kind::PcieUp).unwrap().number;
    send(&mut r, Body::WriteReq { addr: adp::CS_4 as u16, size: 1, adp: 1, cs: Cs::Adapter, sn: 2, data: vec![1000] });
    for (hop, w, pr) in [(8u8, w1, prio.0), (9, w2, prio.1)] {
        let e = PathEntry { out_hopid: hop, out_adapter: pcie_up, valid: true, weight: w, priority: pr, ..Default::default() };
        send(&mut r, Body::WriteReq { addr: 2 * hop as u16, size: 2, adp: 1, cs: Cs::Path, sn: 3, data: e.dws().to_vec() });
    }
    for _ in 0..200 {
        r.rx(1, Tlp::tunneled(3, 8, &[1; 64]), 0);
        r.rx(1, Tlp::tunneled(3, 9, &[2; 64]), 0);
    }
    for _ in 0..200 {
        let _ = r.poll_tx(pcie_up, 0);
    }
    let d = &r.adapters[pcie_up as usize].delivered;
    (d.iter().filter(|(_, t)| t.hop == 8).count(), d.iter().filter(|(_, t)| t.hop == 9).count())
}

#[test]
fn weighted_round_robin_shares_follow_the_weights() {
    // within a Priority Group the bytes follow the weights within the 10 % of 5.3.3.1
    let (a, b) = weighted_shares(9, 3, (2, 2));
    let ratio = a as f64 / b as f64;
    assert!((2.7..=3.3).contains(&ratio), "shares {a}:{b}");
    let (a, b) = weighted_shares(4, 4, (2, 2));
    assert!((a as i64 - b as i64).abs() <= 2, "{a}:{b}");
}

#[test]
fn a_lower_priority_group_waits_for_a_higher_one() {
    // strict priority between Priority Groups (5.3.3.1): Priority 1 drains before Priority 5 gets anything
    let (a, b) = weighted_shares(4, 4, (1, 5));
    assert!(a >= 200 - 2 && b <= 2, "{a}:{b}");
}

#[test]
fn path_entry_fields_survive_a_round_trip_through_the_adapter() {
    let mut cm = chain(0);
    cm.enumerate_domain().unwrap();
    let e = PathEntry { out_hopid: 9, out_adapter: 3, credits: 4, valid: false, weight: 5, priority: 3, ..Default::default() };
    cm.write(&[], Cs::Path, 4, 2 * 8, &e.dws()).unwrap();
    let r = cm.read(&[], Cs::Path, 4, 2 * 8, 2).unwrap();
    let got = PathEntry::from_dws([r[0], r[1]]);
    assert_eq!((got.out_hopid, got.out_adapter, got.weight, got.priority), (9, 3, 5, 3));
    let _ = (Route::to_router(&[]), Body::NotifAck, Ctrl { route: Route::default(), body: Body::NotifAck });
}

#[test]
fn an_inter_domain_request_is_rewritten_and_goes_to_the_connection_manager() {
    use usb4::ids;
    let mut cm = chain(0);
    cm.enumerate_domain().unwrap();
    cm.pump(15 * MS);
    let dfp = cm.routers[0].lane0_dfps()[0];
    // the neighbouring Domain's Host Router sends an Inter-Domain UUID Request into the Downstream Facing Port of this Domain's Host Router
    let req = ids::IdPacket::new(false, Route::to_router(&[]), 2, ids::ty::UUID_REQ, vec![]).to_ctrl();
    let now = cm.io.now;
    cm.io.routers[0].rx(dfp, req.to_tlp(), now);
    let got = cm.io.cm_wait(5 * MS).expect("the Request reaches the Connection Manager");
    let d = usb4::ctrl::decode(&got);
    let c = d.ctrl.unwrap();
    assert!(d.crc_ok && c.route.cm, "CM bit set and the CRC fixed");
    assert_eq!(c.route.level(0), dfp, "the Route String names the ingress Adapter");
    let ip = ids::IdPacket::from_ctrl(&c).unwrap();
    assert_eq!((ip.ptype, ip.sn), (ids::ty::UUID_REQ, 2));
    // a Read Request into an enumerated Router's Downstream Facing Port is answered with ERR_ENUM
    let rd = Ctrl { route: Route::to_router(&[]), body: Body::ReadReq { addr: 0, size: 1, adp: 0, cs: Cs::Router, sn: 1 } };
    let now = cm.io.now;
    cm.io.routers[0].rx(dfp, rd.to_tlp(), now);
    let n = cm.io.cm_wait(5 * MS).expect("ERR_ENUM");
    assert!(matches!(usb4::ctrl::decode(&n).ctrl.unwrap().body, Body::Notif { code: ev::ERR_ENUM, .. }));
}
