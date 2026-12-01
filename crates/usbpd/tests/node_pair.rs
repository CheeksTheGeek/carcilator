// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Two complete nodes against each other (the golden partner pair): every AMS the nodes implement completes and leaves both in the Ready state with the expected roles.
use usbpd::cc::{MS, US};
use usbpd::harness::PdSim;
use usbpd::node::{Act, NodeCfg};
use usbpd::typec::PortRole;

fn pair(role_a: PortRole, role_b: PortRole, script_a: Vec<(u64, Act)>, script_b: Vec<(u64, Act)>, epr: bool) -> PdSim {
    let mut a = NodeCfg::new(role_a, 1);
    let mut b = NodeCfg::new(role_b, 2);
    a.script = script_a;
    b.script = script_b;
    a.epr = epr;
    b.epr = epr;
    a.tc.timers = usbpd::typec::Timers::nominal();
    b.tc.timers = usbpd::typec::Timers::nominal();
    a.tc.timers.drp = 61 * MS;
    b.tc.timers.drp = 83 * MS;
    PdSim::new(a, b)
}

fn dump(s: &PdSim) {
    for (n, node) in [("a", &s.a), ("b", &s.b)] {
        for e in node.log.iter() {
            eprintln!("{n} {:>10} {}", e.t / US, e.what);
        }
    }
}

fn run(s: &mut PdSim, secs: u64, done: impl Fn(&PdSim) -> bool) {
    let ok = s.run_until(secs * 1000 * MS, |s| s.a.ready() && s.b.ready() && done(s));
    if !ok {
        dump(s);
    }
    assert!(ok, "a={} b={} t={}", s.a.state_name(), s.b.state_name(), s.t / MS);
}

#[test]
fn negotiate_9v() {
    let mut s = pair(PortRole::Source, PortRole::Sink, vec![], vec![], false);
    run(&mut s, 3, |s| s.b.contract.is_some());
    assert_eq!(s.vbus_mv, 9000);
}

#[test]
fn get_source_cap_and_renegotiate() {
    let mut s = pair(PortRole::Source, PortRole::Sink, vec![], vec![(100 * MS, Act::GetSourceCap), (1500 * MS, Act::Request(1, 90))], false);
    run(&mut s, 5, |s| s.t > 3000 * MS);
    assert_eq!(s.vbus_mv, 5000);
}

#[test]
fn data_role_swap() {
    let mut s = pair(PortRole::Source, PortRole::Sink, vec![], vec![(100 * MS, Act::DrSwap)], false);
    run(&mut s, 5, |s| s.t > 1500 * MS);
    assert!(!s.a.dfp && s.b.dfp);
}

#[test]
fn vconn_swap() {
    let mut s = pair(PortRole::Source, PortRole::Sink, vec![], vec![(100 * MS, Act::VconnSwap)], false);
    run(&mut s, 5, |s| s.t > 1500 * MS);
    assert!(!s.a.vconn_src && s.b.vconn_src);
    assert!(s.oa.vconn == [false, false] && s.ob.vconn.iter().any(|&v| v));
}

#[test]
fn power_role_swap() {
    let mut s = pair(PortRole::Drp, PortRole::Drp, vec![], vec![(100 * MS, Act::PrSwap)], false);
    run(&mut s, 12, |s| s.t > 6000 * MS && s.a.contract.is_some() && s.b.contract.is_some());
    assert!(s.a.pr_src != s.b.pr_src);
}

#[test]
fn soft_reset() {
    let mut s = pair(PortRole::Source, PortRole::Sink, vec![], vec![(100 * MS, Act::SoftReset)], false);
    run(&mut s, 8, |s| s.t > 3000 * MS && s.b.contract.is_some());
}

#[test]
fn hard_reset_from_sink() {
    let mut s = pair(PortRole::Source, PortRole::Sink, vec![], vec![(100 * MS, Act::HardReset)], false);
    run(&mut s, 12, |s| s.t > 6000 * MS && s.b.contract.is_some());
    assert_eq!(s.vbus_mv, 9000);
}

#[test]
fn discover_identity() {
    let mut s = pair(PortRole::Source, PortRole::Sink, vec![(100 * MS, Act::DiscoverIdentity), (400 * MS, Act::EnterMode)], vec![], false);
    run(&mut s, 5, |s| s.t > 1500 * MS);
}

#[test]
fn epr_entry() {
    let mut s = pair(PortRole::Source, PortRole::Sink, vec![], vec![(100 * MS, Act::EnterEpr)], true);
    run(&mut s, 8, |s| s.t > 3000 * MS && s.a.epr_mode && s.b.epr_mode);
}
