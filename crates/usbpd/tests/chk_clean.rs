// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The golden nodes talk compliantly: the checker reports nothing for any scenario of the node pair, seen from either side.
use usbpd::cc::{MS, Cable};
use usbpd::chk::{Checker, Class, Cfg};
use usbpd::ev::Side;
use usbpd::harness::PdSim;
use usbpd::node::{Act, NodeCfg};
use usbpd::typec::PortRole;

pub fn sim(ra: PortRole, rb: PortRole, sa: Vec<(u64, Act)>, sb: Vec<(u64, Act)>, seed: u64, epr: bool) -> PdSim {
    let mut a = NodeCfg::new(ra, seed);
    let mut b = NodeCfg::new(rb, seed + 100);
    a.script = sa;
    b.script = sb;
    a.epr = epr;
    b.epr = epr;
    if ra == PortRole::Drp && rb == PortRole::Drp {
        a.tc.timers.drp = 61 * MS;
        b.tc.timers.drp = 83 * MS;
    }
    PdSim::new(a, b)
}

pub fn check(s: &PdSim, class: Class) -> Checker {
    let mut c = Checker::new(Cfg { class, cable: Cable { a_pin: 0, b_pin: 1, plug_ra: true }, vconn_required: true, unchunked_ok: false, pd: true });
    c.run(&s.events, s.t);
    c
}

fn report(c: &Checker) -> String {
    c.viol.iter().map(|v| format!("{} {:?} t={} {}", v.rule.id(), v.rule, v.t / 1_000_000, v.msg)).collect::<Vec<_>>().join("\n")
}

fn clean(name: &str, mut s: PdSim, class: Class, until: u64) {
    s.run_to(until * MS);
    let c = check(&s, class);
    if !c.viol.is_empty() {
        for e in s.a.log.iter().chain(s.b.log.iter()).filter(|e| e.t < 700_000_000_000) {
            eprintln!("{:>10} {}", e.t / 1_000_000, e.what);
        }
    }
    assert!(c.viol.is_empty(), "{name}: a.pr_src={} b.pr_src={}\n{}", s.a.pr_src, s.b.pr_src, report(&c));
    let _ = Side::Dut;
}

#[test]
fn source_dut_negotiates() {
    clean("src", sim(PortRole::Source, PortRole::Sink, vec![], vec![], 1, false), Class::Source, 3000);
}

#[test]
fn sink_dut_negotiates() {
    clean("snk", sim(PortRole::Sink, PortRole::Source, vec![], vec![], 2, false), Class::Sink, 3000);
}

#[test]
fn swaps_and_resets() {
    for seed in 1..4 {
        let sb = vec![(100 * MS, Act::GetSourceCap), (500 * MS, Act::DrSwap), (900 * MS, Act::VconnSwap), (1300 * MS, Act::SoftReset), (2500 * MS, Act::DiscoverIdentity)];
        clean("src-swaps", sim(PortRole::Source, PortRole::Sink, vec![], sb.clone(), seed, false), Class::Source, 6000);
        clean("snk-swaps", sim(PortRole::Sink, PortRole::Source, sb, vec![], seed, false), Class::Sink, 6000);
    }
}

#[test]
fn hard_reset_both_ways() {
    clean("src-hr", sim(PortRole::Source, PortRole::Sink, vec![], vec![(100 * MS, Act::HardReset)], 3, false), Class::Source, 7000);
    clean("snk-hr", sim(PortRole::Sink, PortRole::Source, vec![(100 * MS, Act::HardReset)], vec![], 4, false), Class::Sink, 7000);
}

#[test]
fn power_role_swap_drp() {
    clean("prs", sim(PortRole::Drp, PortRole::Drp, vec![], vec![(100 * MS, Act::PrSwap)], 5, false), Class::Drp, 9000);
}

#[test]
fn epr_entry_flow() {
    clean("epr", sim(PortRole::Source, PortRole::Sink, vec![], vec![(100 * MS, Act::EnterEpr)], 6, true), Class::Source, 5000);
}
