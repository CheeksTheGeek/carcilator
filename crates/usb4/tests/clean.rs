// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule checker is silent on what the Router models do: a whole connection manager session replayed through it reports nothing.

use usb4::chk::Checker;
use usb4::cm::Cm;
use usb4::drom::Drom;
use usb4::net::Domain;
use usb4::router::{MS, RouterSpec};
use usb4::tlp::Tlp;

fn session(extra_ms: u64) -> Cm<Domain> {
    let mut d = Domain::new(RouterSpec::host(2));
    let mut s1 = RouterSpec::device(2);
    s1.drom = Drom::sample().encode();
    let mut s2 = RouterSpec::device(1);
    s2.drom = Drom::sample().encode();
    let hd = d.routers[0].dfp_lane0();
    let r1 = d.plug(0, hd[0], s1);
    let dfp1 = d.routers[r1].dfp_lane0();
    d.plug(r1, dfp1[0], s2);
    d.run_for(2 * MS);
    let mut cm = Cm::new(d);
    cm.enumerate_domain().unwrap();
    let t = cm.setup_pcie(2).unwrap();
    let u = cm.setup_usb3(1).unwrap();
    let p = cm.tunnels[t].paths[0][0];
    let q = cm.tunnels[u].paths[0][0];
    for i in 0..20u8 {
        let now = cm.io.now;
        let payload = vec![i; 8 + 10 * i as usize];
        cm.io.routers[0].inject(p.in_adp, Tlp::tunneled(3, p.in_hop, &payload), now);
        cm.io.routers[0].inject(q.in_adp, Tlp::tunneled(4, q.in_hop, &payload), now);
        cm.io.run_for(100 * 1_000_000);
    }
    cm.pump(extra_ms * MS);
    cm
}

fn replay(cm: &Cm<Domain>) -> Checker {
    let mut c = Checker::new();
    cm.io.replay(&mut c);
    c
}

#[test]
fn a_session_is_clean() {
    let cm = session(40);
    let c = replay(&cm);
    for v in &c.viol {
        eprintln!("{} {:?} t={} {}", v.rule.id(), v.rule, v.t, v.msg);
    }
    assert!(c.viol.is_empty());
}

#[test]
fn a_long_session_sends_credit_syncs_in_time() {
    let cm = session(150);
    let c = replay(&cm);
    for v in &c.viol {
        eprintln!("{} {:?} t={} {}", v.rule.id(), v.rule, v.t, v.msg);
    }
    assert!(c.viol.is_empty());
    assert!(cm.io.routers.iter().any(|r| r.stats.credit_syncs > 0));
}
