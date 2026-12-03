// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Low power across the layers: the Links enter CL0s / CL1 / CL2 between the packets of the tunnels and leave them when the Transport Layer has a packet (Wake), the tunnels
//! deliver every packet, and both checkers (Transport Layer, Logical Layer) stay quiet.
use usb4::cm::Cm;
use usb4::router::MS;
use usb4_int::env::*;

/// Returns the report, the scenario result, and how often a Port answered a CLx request with an objection (CL_NACK or CL0s_ACK) or met crossing requests.
fn run(o: &Opts, devs: usize) -> (Report, Result<Summary, String>, usize) {
    let mut e = IntEnv::chain(devs, &o.link(), o);
    assert!(e.link_up(20 * MS), "links did not train");
    let mut cm = Cm::new(e);
    let r = short_scenario(&mut cm, o, devs);
    let rep = cm.io.report();
    eprintln!("{} us: {r:?}\n{rep:?}", rep.now / 1_000_000);
    if std::env::var("U4I_LOG").is_ok() {
        let env_ps = |k: &str, d: u64| std::env::var(k).ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(d);
        let (t0, t1, lk) = (env_ps("U4I_T0", 1_820_000_000), env_ps("U4I_T1", 1_860_000_000), env_ps("U4I_LINK", 1) as usize);
        cm.io.net.h.with(|sh| {
            for (n, e) in [("A", &sh.links[lk].a), ("B", &sh.links[lk].b)] {
                for (t, m) in e.port.log.iter().chain(e.port.clx.log.iter()).filter(|(t, _)| *t > t0 && *t < t1) {
                    eprintln!("L1{n} {} {m}", t / 1000);
                }
            }
        });
    }
    for v in cm.io.chk.viol.iter().take(3) {
        eprintln!("T {} t={} {}", v.rule.id(), v.t, v.msg);
    }
    if let Some(v) = cm.io.chk.viol.first() {
        for w in cm.io.net.d.wire.iter().filter(|w| w.link == 0 && w.t + 40_000_000 > v.t && w.t < v.t + 2_000_000) {
            let (pdf, supp, hop, _, _) = usb4::tlp::Tlp::parse_header(w.dws[0]);
            eprintln!("W {} {:?} pdf {pdf} supp {supp} hop {hop} dws {:08x?}", w.t / 1000, w.dir, &w.dws[..w.dws.len().min(4)]);
        }
    }
    for m in cm.io.net.h.ll_msgs(4) {
        eprintln!("{m}");
    }
    let objections = cm.io.net.h.with(|sh| sh.links.iter().flat_map(|l| [&l.a, &l.b]).map(|e| e.port.log.iter().filter(|(_, m)| m.contains("-> CL_NACK") || m.contains("-> CL0s_ACK") || m.contains("PM primary rejects") || m.contains("PM secondary answers")).count()).sum::<usize>());
    eprintln!("objections / crossings: {objections}");
    (rep, r, objections)
}

fn check(rep: &Report, r: &Result<Summary, String>) {
    r.as_ref().unwrap();
    assert!(rep.t_rules.is_empty() && rep.ll_rules.is_empty() && rep.bad == 0, "{rep:?}");
    for l in &rep.links {
        assert!(l.lp_a + l.lp_b > 0 && l.wakes > 0 && l.unplugs == 0, "{l:?}");
    }
}

#[test]
fn gen3_links_sleep_between_packets_and_wake_for_them() {
    let o = Opts { clx: true, gap_us: 100, pkts: 4, traffic_ms: 60, ..Opts::default() };
    let (rep, r, objections) = run(&o, 2);
    check(&rep, &r);
    // the Routers' objections reach the Ports: requests are answered with CL_NACK / CL0s_ACK or cross, and the tunnels still deliver everything
    assert!(objections > 0, "no objection or crossing request in the run");
}

#[test]
fn gen4_links_sleep_between_packets_and_wake_for_them() {
    let o = Opts { clx: true, gen4: true, gap_us: 100, pkts: 4, traffic_ms: 60, ..Opts::default() };
    let (rep, r, _) = run(&o, 2);
    check(&rep, &r);
}

#[test]
fn short_scenario_without_clx_is_clean() {
    let o = Opts { traffic_ms: 20, pkts: 10, ..Opts::default() };
    let (rep, r, _) = run(&o, 2);
    r.as_ref().unwrap();
    assert!(rep.t_rules.is_empty() && rep.ll_rules.is_empty() && rep.bad == 0, "{rep:?}");
}
