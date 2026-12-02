// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Crossbar and hierarchical topologies (TL-UL / TL-UH masters -> crossbar -> slaves; caching clients and uncached masters -> crossbar -> coherent
//! hubs, one per coherence domain), the crossbar monitor's rules (`docs/ref/tilelink/net-rules.md`: negative per rule, catalogue gate) and fault runs.

#![allow(clippy::type_complexity)]

mod common;

use tilelink::cache::CacheFault;
use tilelink::hub::HubFault;
use tilelink::net::*;
use tilelink::topo::*;
use tilelink::xbar::*;
use tilelink::*;

fn xrun(cfg: XbarSysCfg) -> (NetReport, XbarSystem) {
    let mut s = XbarSystem::new(cfg);
    let r = s.run(3_000_000);
    (r, s)
}

#[test]
fn xbar_ul_uh_clean_over_widths_and_sizes() {
    amba::trace::enable();
    for (level, w, nm, ns, seed) in [(Level::Ul, 4usize, 2usize, 2usize, 1u64), (Level::Ul, 8, 3, 2, 2), (Level::Uh, 8, 4, 3, 3), (Level::Uh, 16, 2, 4, 4), (Level::Uh, 4, 3, 3, 5), (Level::Uh, 32, 4, 4, 6)] {
        let mut cfg = XbarSysCfg::new(level, w, nm, ns, seed);
        cfg.n_ops = 400;
        let (r, s) = xrun(cfg);
        assert!(r.clean(), "{level:?} {w}B {nm}x{ns}: {}", r.show());
        let ops: u64 = s.masters.iter().map(|m| m.stats.gets + m.stats.puts_full + m.stats.puts_partial + m.stats.arith + m.stats.logic + m.stats.intents).sum();
        assert_eq!(ops, 400 * nm as u64);
        // every slave served traffic, from several masters; the monitor matched every request and response
        assert!(s.slaves.iter().all(|sl| sl.accepted > 20), "{level:?}: a slave saw no traffic: {:?}", s.slaves.iter().map(|x| x.accepted).collect::<Vec<_>>());
        assert!(s.net.stats.matched[0] >= ops && s.net.stats.matched[3] >= ops, "matched {:?}", s.net.stats.matched);
        if level == Level::Uh {
            assert!(s.masters.iter().all(|m| m.stats.arith + m.stats.logic > 3 && m.stats.bursts > 0 || w >= 16), "{w}B: atomics / bursts");
        }
        amba::trace::note(&s.xbar.stats);
        assert_eq!(s.xbar.stats.unmapped, 0);
    }
    amba::trace::check(0xb9ac2dc428afc95c);
}

fn hrun(cfg: HierCfg) -> (NetReport, HierSystem) {
    let mut s = HierSystem::new(cfg);
    let r = s.run(4_000_000);
    (r, s)
}

#[test]
fn hierarchy_of_caches_xbar_and_hubs_is_coherent() {
    // TL-C: caching clients and uncached masters on one crossbar, two or three hubs (coherence domains) behind it
    for (w, nc, nu, nh, lines, fwd, seed) in [(8usize, 3usize, 1usize, 2usize, 2usize, 0u32, 1u64), (16, 2, 2, 2, 3, 60, 2), (32, 4, 0, 3, 2, 0, 3), (64, 3, 1, 2, 2, 70, 4), (8, 2, 2, 3, 2, 50, 5)] {
        let mut cfg = HierCfg::new(w, nc, nu, nh, lines, seed);
        cfg.fwd_pct = fwd;
        cfg.n_ops = 400;
        let (r, s) = hrun(cfg);
        assert!(r.clean(), "{w}B {nc}c+{nu}u x {nh} hubs: {}", r.show());
        let acquires: u64 = s.hubs.iter().map(|h| h.stats.acquires).sum();
        let probes: u64 = s.hubs.iter().map(|h| h.stats.probes).sum();
        assert!(s.hubs.iter().all(|h| h.stats.acquires > 10), "{w}B: a hub saw no Acquire");
        assert!(acquires > 30 && probes > 5, "{w}B: acquires {acquires} probes {probes}");
        assert!(s.net.stats.matched.iter().take(4).all(|&m| m > 0), "{:?}", s.net.stats.matched);
        if nu > 0 {
            let acc: u64 = s.hubs.iter().map(|h| h.stats.accesses).sum();
            assert!(acc > 50, "{w}B: uncached accesses {acc}");
        }
        if fwd > 0 {
            let f: u64 = s.hubs.iter().map(|h| h.stats.forwards).sum();
            assert!(f > 3, "{w}B: forwards {f}");
        }
        assert!(s.net.stats.matched[4] > 0, "no GrantAck crossed the crossbar");
    }
}

fn xfault(f: XbarFault, level: Level, seed: u64) -> (NetReport, XbarSystem) {
    let mut cfg = XbarSysCfg::new(level, 8, 3, 3, seed);
    cfg.fault = Some(f);
    cfg.n_ops = 500;
    cfg.warm = 600;
    let (r, s) = xrun(cfg);
    assert!(s.xbar.fault_done, "{f:?}: the fault was never exercised");
    (r, s)
}

/// Requests to an address no crossbar window covers get a denied response from the crossbar itself (TL 4.5), nothing reaches a slave, the monitor
/// (N-7) and the masters' scoreboards (denied / corrupt expected there) are clean.
#[test]
fn unmapped_requests_are_answered_denied_by_the_crossbar() {
    amba::trace::enable();
    for (level, w, nm, ns, seed) in [(Level::Ul, 4usize, 2usize, 2usize, 41u64), (Level::Uh, 8, 3, 3, 42), (Level::Uh, 16, 2, 2, 43)] {
        let mut cfg = XbarSysCfg::new(level, w, nm, ns, seed);
        cfg.unmapped = true;
        cfg.n_ops = 400;
        let (r, s) = xrun(cfg);
        assert!(r.clean(), "{level:?} {w}B: {}", r.show());
        assert!(s.xbar.stats.decode_errors > 20, "{level:?}: only {} decode errors", s.xbar.stats.decode_errors);
        assert_eq!(s.xbar.stats.unmapped, 0, "an unmapped request was forwarded");
        assert_eq!(s.net.stats.decode, s.xbar.stats.decode_errors, "the monitor matched {} of {} decode errors", s.net.stats.decode, s.xbar.stats.decode_errors);
        assert!(s.masters.iter().all(|m| m.stats.denied > 5), "{level:?}: denied responses seen: {:?}", s.masters.iter().map(|m| m.stats.denied).collect::<Vec<_>>());
    }
    amba::trace::check(0xc75a1b95dcb96959);
}

fn unmapped_fault(f: XbarFault, seed: u64) -> NetReport {
    let mut cfg = XbarSysCfg::new(Level::Uh, 8, 3, 3, seed);
    cfg.unmapped = true;
    cfg.fault = Some(f);
    cfg.n_ops = 500;
    cfg.warm = 600;
    let (r, s) = xrun(cfg);
    assert!(s.xbar.fault_done, "{f:?}: the fault was never exercised");
    r
}

#[test]
fn fault_unmapped_request_forwarded_is_rule_n7() {
    amba::trace::enable();
    let r = unmapped_fault(XbarFault::DecodeRouted, 44);
    assert!(r.net.iter().any(|v| v.rule == NetRule::DecodeError), "{}", r.show());
    amba::trace::check(0x7c25ac96d977ad6c);
}

#[test]
fn fault_decode_error_not_denied_is_rule_n7() {
    amba::trace::enable();
    let r = unmapped_fault(XbarFault::DecodeNotDenied, 45);
    assert!(r.net.iter().any(|v| v.rule == NetRule::DecodeError), "{}", r.show());
    amba::trace::check(0x3d401008d57009ac);
}

#[test]
fn fault_misroute_is_rule_n1() {
    amba::trace::enable();
    let (r, _) = xfault(XbarFault::Misroute, Level::Uh, 11);
    assert!(r.net.iter().any(|v| v.rule == NetRule::AddressRoute), "{}", r.show());
    amba::trace::check(0xef35b80f91fb3ae7);
}

#[test]
fn fault_source_without_master_prefix_is_rule_n2() {
    amba::trace::enable();
    let (r, _) = xfault(XbarFault::SourceNoPrefix, Level::Uh, 12);
    assert!(r.net.iter().any(|v| v.rule == NetRule::SourceRemap), "{}", r.show());
    amba::trace::check(0x7a57d84ce1a78c93);
}

#[test]
fn fault_altered_address_is_rule_n3() {
    amba::trace::enable();
    let (r, _) = xfault(XbarFault::AddrAltered, Level::Uh, 13);
    assert!(r.net.iter().any(|v| v.rule == NetRule::ForwardAltered), "{}", r.show());
    amba::trace::check(0x8935c2714873ecf0);
}

#[test]
fn fault_response_to_the_wrong_master_is_rule_n4() {
    amba::trace::enable();
    let (r, _) = xfault(XbarFault::RespWrongMaster, Level::Uh, 14);
    assert!(r.net.iter().any(|v| v.rule == NetRule::ResponseRoute), "{}", r.show());
    amba::trace::check(0xf3558abc60af6165);
}

fn hfault(f: HierFault, nu: usize, fwd: u32, seed: u64) -> (NetReport, HierSystem) {
    let mut cfg = HierCfg::new(16, 3, nu, 2, 2, seed);
    cfg.fault = Some(f);
    cfg.fwd_pct = fwd;
    cfg.n_ops = 500;
    cfg.warm = 800;
    let (r, s) = hrun(cfg);
    assert!(s.fault_consumed(), "{f:?}: the fault was never exercised");
    (r, s)
}

#[test]
fn fault_grant_sink_without_slave_prefix_is_rule_n5() {
    amba::trace::enable();
    let (r, _) = hfault(HierFault::Xbar(XbarFault::SinkNoPrefix), 0, 0, 21);
    assert!(r.net.iter().any(|v| v.rule == NetRule::SinkRemap), "{}", r.show());
    amba::trace::check(0xf69cbe171517a32b);
}

#[test]
fn fault_probe_to_the_wrong_master_is_rule_n6() {
    amba::trace::enable();
    let (r, _) = hfault(HierFault::Xbar(XbarFault::ProbeWrongMaster), 0, 0, 22);
    assert!(r.net.iter().any(|v| v.rule == NetRule::ProbeRoute), "{}", r.show());
    amba::trace::check(0xce03553fb83cb497);
}

#[test]
fn faults_of_the_hubs_and_clients_are_caught_across_the_crossbar() {
    // the same defects as the direct coherent system, now behind a crossbar with several hubs
    let (r, _) = hfault(HierFault::Hub(HubFault::StaleData), 0, 0, 23);
    assert!(r.scoreboard.iter().any(|e| e.contains("golden")), "{}", r.show());
    let (r, _) = hfault(HierFault::Hub(HubFault::UncachedWriteNoProbe), 2, 0, 24);
    assert!(r.scoreboard.iter().any(|e| e.contains("golden")), "{}", r.show());
    let (r, _) = hfault(HierFault::Cache(CacheFault::BadProbeAckParam), 0, 0, 25);
    assert!(r.violations.iter().any(|(_, v)| v.rule == check::Rule::PermTransition), "{}", r.show());
    let (r, _) = hfault(HierFault::Cache(CacheFault::BadUpdateOpcode), 2, 90, 26);
    assert!(r.violations.iter().any(|(_, v)| v.rule == check::Rule::UpdateRespOpcode), "{}", r.show());
}

// ---------------------------------------------------------------------------------------------------------------------------------
// negative scenarios of the crossbar monitor: a legal exchange of two links' beats, and the same with one mutation

fn xcfg() -> XbarCfg {
    // two 8-byte masters (source width 4), two slaves of 0x1000 bytes; the inner sink is 4 bits (the slave number in bit 3)
    let mut inner = TlCfg::new(Level::C, 8);
    inner.source_bits = 4;
    inner.sink_bits = 4;
    XbarCfg::new(inner, 2, 2, vec![AddrRange { lo: 0, hi: 0x1000, out: 0 }, AddrRange { lo: 0x1000, hi: 0x2000, out: 1 }])
}

fn fire(b: Beat) -> Ch {
    Ch { valid: true, ready: true, beat: b }
}

fn links(n: usize) -> Vec<Link> {
    vec![Link::default(); n]
}

fn get(source: u32, address: u64) -> Beat {
    Beat { opcode: A_GET, size: 3, source, address, mask: 0xff, data: vec![0; 8], ..Default::default() }
}

fn ack_data(source: u32) -> Beat {
    Beat { opcode: D_ACCESS_ACK_DATA, size: 3, source, data: vec![0; 8], ..Default::default() }
}

type Scenario = fn(bool) -> NetMon;

fn scenarios() -> Vec<(NetRule, Scenario)> {
    let mut v: Vec<(NetRule, Scenario)> = Vec::new();
    v.push((NetRule::AddressRoute, |m| {
        let mut n = NetMon::new(xcfg());
        let mut ins = links(2);
        ins[1].a = fire(get(3, 0x1008));
        n.sample(false, &ins, &links(2));
        let mut outs = links(2);
        // master 1 source 3 -> outer source 19; the address 0x1008 belongs to slave 1
        outs[if m { 0 } else { 1 }].a = fire(get(19, 0x1008));
        n.sample(false, &links(2), &outs);
        n
    }));
    v.push((NetRule::SourceRemap, |m| {
        let mut n = NetMon::new(xcfg());
        let mut ins = links(2);
        ins[1].a = fire(get(3, 0x08));
        n.sample(false, &ins, &links(2));
        let mut outs = links(2);
        outs[0].a = fire(get(if m { 3 } else { 19 }, 0x08));
        n.sample(false, &links(2), &outs);
        n
    }));
    v.push((NetRule::ForwardAltered, |m| {
        let mut n = NetMon::new(xcfg());
        let mut ins = links(2);
        ins[0].a = fire(get(5, 0x10));
        n.sample(false, &ins, &links(2));
        let mut outs = links(2);
        outs[0].a = fire(get(5, if m { 0x18 } else { 0x10 }));
        n.sample(false, &links(2), &outs);
        n
    }));
    v.push((NetRule::ResponseRoute, |m| {
        let mut n = NetMon::new(xcfg());
        let mut outs = links(2);
        outs[0].d = fire(ack_data(16 + 2));
        n.sample(false, &links(2), &outs);
        let mut ins = links(2);
        // the response of outer source 18 belongs to master 1 source 2
        ins[if m { 0 } else { 1 }].d = fire(ack_data(2));
        n.sample(false, &ins, &links(2));
        n
    }));
    v.push((NetRule::SinkRemap, |m| {
        let mut n = NetMon::new(xcfg());
        let mut outs = links(2);
        outs[1].d = fire(Beat { opcode: D_GRANT_DATA, param: CAP_TOT, size: 6, source: 2, sink: 5, data: vec![0; 8], ..Default::default() });
        n.sample(false, &links(2), &outs);
        let mut ins = links(2);
        // the inner sink is (slave 1 << 3) | 5 = 13
        ins[0].d = fire(Beat { opcode: D_GRANT_DATA, param: CAP_TOT, size: 6, source: 2, sink: if m { 5 } else { 13 }, data: vec![0; 8], ..Default::default() });
        n.sample(false, &ins, &links(2));
        n
    }));
    v.push((NetRule::ProbeRoute, |m| {
        let mut n = NetMon::new(xcfg());
        let probe = |s: u32| Beat { opcode: B_PROBE_BLOCK, param: CAP_TON, size: 6, source: s, address: 0x40, mask: 0xff, data: vec![0; 8], ..Default::default() };
        let mut outs = links(2);
        outs[0].b = fire(probe(16));
        n.sample(false, &links(2), &outs);
        let mut ins = links(2);
        // outer source 16 is master 1 source 0
        ins[if m { 0 } else { 1 }].b = fire(probe(0));
        n.sample(false, &ins, &links(2));
        n
    }));
    v.push((NetRule::DecodeError, |m| {
        let mut n = NetMon::new(xcfg());
        let mut ins = links(2);
        // a Get at 0x5000: no window covers it (slaves own 0 .. 0x2000)
        ins[0].a = fire(get(4, 0x5000));
        n.sample(false, &ins, &links(2));
        let mut ins = links(2);
        ins[0].d = fire(Beat { opcode: D_ACCESS_ACK_DATA, size: 3, source: 4, denied: !m, corrupt: true, data: vec![0; 8], ..Default::default() });
        n.sample(false, &ins, &links(2));
        n
    }));
    v
}

#[test]
fn every_net_rule_has_a_clean_trace_and_a_triggering_mutation() {
    amba::trace::enable();
    for (rule, f) in scenarios() {
        let clean = f(false);
        assert!(clean.violations.is_empty(), "{rule:?}: the unmutated trace is not clean: {:?}", clean.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
        let dirty = f(true);
        assert!(dirty.fired(rule), "{rule:?} ({}): mutation did not trigger it; got {:?}", rule.id(), dirty.violations.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    }
    amba::trace::check(0x30a3e6442278dff1);
}

/// N-7, the forwarding site: a request at an unmapped address that reaches an outer link (the scenario above reaches the response site).
#[test]
fn unmapped_request_forwarded_to_an_outer_link_is_a_decode_error() {
    amba::trace::enable();
    for (addr, bad) in [(0x08u64, false), (0x5000, true)] {
        let mut n = NetMon::new(xcfg());
        let mut ins = links(2);
        ins[0].a = fire(get(4, addr));
        n.sample(false, &ins, &links(2));
        let mut outs = links(2);
        outs[0].a = fire(get(4, addr));
        n.sample(false, &links(2), &outs);
        assert_eq!(n.fired(NetRule::DecodeError), bad, "address {addr:#x}: {:?}", n.violations);
    }
    amba::trace::check(0x8d366a9604fe7951);
}

/// N-5, the GrantAck site: an outer GrantAck needs an inner GrantAck whose sink maps to it.
#[test]
fn outer_grant_ack_without_an_inner_one_is_a_sink_remap_violation() {
    amba::trace::enable();
    let mut n = NetMon::new(xcfg());
    let mut outs = links(2);
    outs[1].e = fire(Beat { sink: 5, ..Default::default() });
    n.sample(false, &links(2), &outs);
    assert!(n.fired(NetRule::SinkRemap), "{:?}", n.violations);
    amba::trace::check(0xfeb8c04fffab3310);
}

#[test]
fn net_scenario_table_covers_every_rule_exactly_once() {
    amba::trace::enable();
    let sc = scenarios();
    let mut seen = std::collections::HashSet::new();
    for (r, _) in &sc {
        assert!(seen.insert(*r), "{r:?} has two scenarios");
    }
    assert_eq!(seen.len(), NetRule::all().count());
    for r in NetRule::all() {
        assert!(seen.contains(&r) && r.id() != "?" && !r.cite().is_empty());
    }
    amba::trace::check(0xcbf29ce484222325);
}

#[test]
fn net_catalogue_matches_monitor() {
    amba::trace::enable();
    let (rows, nc) = common::parse_catalogue(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/tilelink/net-rules.md"));
    let mut a = rows.clone();
    let mut b: Vec<(String, String)> = NetRule::all().map(|r| (r.id().to_string(), format!("{r:?}"))).collect();
    a.sort();
    b.sort();
    assert_eq!(a, b, "docs/ref/tilelink/net-rules.md and the net::NetRule enum disagree (id, name)");
    eprintln!("tilelink net catalogue: {} checked rules matched against {} NetRule variants, {} not-checkable rows", rows.len(), NetRule::all().count(), nc.len());
    amba::trace::check(0xcbf29ce484222325);
}
