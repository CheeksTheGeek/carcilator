// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Crossbar topologies (`topo.rs`, `net.rs`) against the survivors of `tools/mutate/logic.py`: independent oracles (every master's shadow memory equals the
//! slaves' contents in its windows, every request / response / probe the crossbar monitor sees is matched, each unmapped request is answered denied by the
//! crossbar and never reaches a slave, the rule of every injected crossbar fault fires) and pinned digests of the pins of every link over seeded runs
//! (`amba::trace`: a characterisation, not an independent oracle).

use tilelink::topo::*;
use tilelink::xbar::XbarFault;
use tilelink::*;

fn pins() -> std::collections::BTreeMap<&'static str, u64> {
    include!("tl_xbar_logic.pins").into_iter().collect()
}

fn pin(name: &str, got: u64) {
    if std::env::var("COH_PINS_PRINT").is_ok() {
        println!("PIN (\"{name}\", {got:#018x}),");
        return;
    }
    let want = pins().get(name).copied().unwrap_or_else(|| panic!("no pin for {name}: got {got:#018x}"));
    if got != want && std::env::var("COH_FAILFAST").is_ok() {
        eprintln!("digest of {name} is {got:#018x}, pinned {want:#018x}");
        std::process::exit(101);
    }
    assert!(got == want, "digest of {name} is {got:#018x}, pinned {want:#018x}");
}

fn cp(test: &str) {
    thread_local!(static N: std::cell::Cell<u32> = const { std::cell::Cell::new(0) });
    let n = N.with(|c| {
        c.set(c.get() + 1);
        c.get()
    });
    pin(&format!("{test}/{n}"), amba::trace::take());
}

fn note_x(s: &XbarSystem, r: &NetReport) {
    amba::trace::note(&(r.cycles, r.finished, &s.xbar.stats, &s.net.stats, s.masters.iter().map(|m| m.stats.clone()).collect::<Vec<_>>(), s.slaves.iter().map(|x| x.accepted).collect::<Vec<_>>()));
    amba::trace::note(&(r.violations.iter().map(|(n, v)| (n.clone(), v.rule)).collect::<Vec<_>>(), r.net.iter().map(|v| (v.rule, v.cycle)).collect::<Vec<_>>(), &r.scoreboard));
}

#[test]
fn clean_crossbar_systems_are_matched_end_to_end_and_pin_the_trace() {
    amba::trace::enable();
    for (i, &(level, w, nm, ns, unmapped)) in [(Level::Ul, 4usize, 2usize, 2usize, false), (Level::Uh, 8, 3, 2, false), (Level::Uh, 16, 4, 3, true), (Level::Ul, 8, 2, 4, true), (Level::Uh, 32, 3, 3, false), (Level::Uh, 4, 2, 2, true)].iter().enumerate() {
        let mut cfg = XbarSysCfg::new(level, w, nm, ns, 70 + i as u64);
        cfg.n_ops = 120;
        cfg.unmapped = unmapped;
        let mut s = XbarSystem::new(cfg);
        let r = s.run(3_000_000);
        assert!(r.clean(), "{level:?} {w}B {nm}x{ns}: {}", r.show());
        let ops: u64 = s.masters.iter().map(|m| m.stats.gets + m.stats.puts_full + m.stats.puts_partial + m.stats.arith + m.stats.logic + m.stats.intents).sum();
        assert_eq!(ops, 120 * nm as u64);
        // every request the monitor saw leave an inner link reached an outer link, or was answered denied by the crossbar
        let routed = s.net.stats.matched[0];
        assert_eq!(routed + s.xbar.stats.decode_errors, ops, "requests = forwarded + decode errors");
        assert_eq!(s.net.stats.matched[3] + s.net.stats.decode, ops, "responses = matched + decode errors");
        assert_eq!(s.net.stats.decode, s.xbar.stats.decode_errors);
        assert_eq!(u64::from(unmapped), u64::from(s.xbar.stats.decode_errors > 0));
        assert_eq!(s.slaves.iter().map(|x| x.accepted).sum::<u64>() as u64 >= routed, true, "every forwarded request was accepted by a slave");
        assert_eq!(s.xbar.stats.unmapped, 0);
        note_x(&s, &r);
        cp("xbar_clean");
    }
    pin("xbar_clean", amba::trace::take());
}

#[test]
fn every_crossbar_fault_is_caught_by_its_rule_and_pins_the_trace() {
    amba::trace::enable();
    for (i, (f, rule, unmapped)) in [
        (XbarFault::Misroute, net::NetRule::AddressRoute, false),
        (XbarFault::SourceNoPrefix, net::NetRule::SourceRemap, false),
        (XbarFault::AddrAltered, net::NetRule::ForwardAltered, false),
        (XbarFault::RespWrongMaster, net::NetRule::ResponseRoute, false),
        (XbarFault::DecodeRouted, net::NetRule::DecodeError, true),
        (XbarFault::DecodeNotDenied, net::NetRule::DecodeError, true),
    ]
    .into_iter()
    .enumerate()
    {
        let mut cfg = XbarSysCfg::new(Level::Uh, 8, 3, 3, 90 + i as u64);
        cfg.fault = Some(f);
        cfg.unmapped = unmapped;
        cfg.n_ops = 300;
        cfg.warm = 300;
        let mut s = XbarSystem::new(cfg);
        let r = s.run(3_000_000);
        assert!(s.xbar.fault_done, "{f:?}");
        assert!(r.net.iter().any(|v| v.rule == rule), "{f:?}: {}", r.show());
        note_x(&s, &r);
        cp("xbar_faults");
    }
    pin("xbar_faults", amba::trace::take());
}

#[test]
fn hierarchies_behind_a_crossbar_pin_the_trace_and_catch_the_sink_and_probe_faults() {
    amba::trace::enable();
    for (i, f) in [HierFault::Xbar(XbarFault::SinkNoPrefix), HierFault::Xbar(XbarFault::ProbeWrongMaster)].into_iter().enumerate() {
        let mut cfg = HierCfg::new(16, 3, 0, 2, 2, 110 + i as u64);
        cfg.fault = Some(f);
        cfg.n_ops = 300;
        cfg.warm = 300;
        let mut s = HierSystem::new(cfg);
        let r = s.run(4_000_000);
        assert!(s.fault_consumed(), "{f:?}");
        let want = if i == 0 { net::NetRule::SinkRemap } else { net::NetRule::ProbeRoute };
        assert!(r.net.iter().any(|v| v.rule == want), "{f:?}: {}", r.show());
        amba::trace::note(&(r.cycles, &s.xbar.stats, &s.net.stats, r.net.iter().map(|v| (v.rule, v.cycle)).collect::<Vec<_>>()));
        cp("hier_faults");
    }
    for (i, &(w, nc, nu, nh, lines, fwd)) in [(8usize, 3usize, 1usize, 2usize, 2usize, 0u32), (16, 2, 2, 3, 2, 60), (32, 4, 0, 2, 3, 0)].iter().enumerate() {
        let mut cfg = HierCfg::new(w, nc, nu, nh, lines, 130 + i as u64);
        cfg.fwd_pct = fwd;
        cfg.n_ops = 120;
        let mut s = HierSystem::new(cfg);
        let r = s.run(4_000_000);
        assert!(r.clean(), "{}", r.show());
        // every crossbar message was matched: requests, responses, probes, GrantAcks
        assert!(s.net.stats.matched.iter().take(4).all(|&m| m > 0), "{:?}", s.net.stats.matched);
        amba::trace::note(&(r.cycles, &s.xbar.stats, &s.net.stats));
        cp("hier_faults");
    }
    pin("hier_faults", amba::trace::take());
}
