// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The four Router scenario over the Logical Layer, Gen 3 (RS-FEC) and Gen 4 (PAM3): every Link is a pair of `usb4-ll` Ports.
use usb4::cm::Cm;
use usb4::router::MS;
use usb4_int::env::*;

fn run(o: &Opts) -> (Report, Result<Summary, String>) {
    let mut e = IntEnv::chain(3, &o.link(), o);
    assert!(e.link_up(20 * MS), "links did not train");
    let mut cm = Cm::new(e);
    let r = long_scenario(&mut cm, o);
    let rep = cm.io.report();
    eprintln!("{} us: {r:?}\n{rep:?}", rep.now / 1_000_000);
    (rep, r)
}

fn clean(rep: &Report, r: &Result<Summary, String>) {
    let sum = r.as_ref().unwrap();
    assert_eq!(sum.routers, 4);
    assert_eq!(sum.tunnels, 4);
    assert!(rep.t_rules.is_empty() && rep.ll_rules.is_empty() && rep.bad == 0, "{rep:?}");
    assert!(rep.tunneled > 100);
    for l in &rep.links {
        // packets crossed every Link in both directions and no Link was lost
        assert!(l.a_rx > 50 && l.b_rx > 50 && l.a_tx > 50 && l.b_tx > 50 && l.unplugs == 0, "{l:?}");
    }
}

#[test]
fn direct_reference_long_scenario() {
    let (rep, r) = run(&Opts { direct: true, ..Opts::default() });
    assert!(rep.t_rules.is_empty() && rep.bad == 0, "{rep:?}");
    assert_eq!(r.unwrap().routers, 4);
}

#[test]
fn gen3_rsfec_long_scenario() {
    let (rep, r) = run(&Opts::default());
    clean(&rep, &r);
    assert!(rep.links.iter().all(|l| !l.gen4 && l.rsfec && l.lanes == 2), "{:?}", rep.links);
}

#[test]
fn gen4_pam3_long_scenario() {
    let (rep, r) = run(&Opts { gen4: true, ..Opts::default() });
    clean(&rep, &r);
    assert!(rep.links.iter().all(|l| l.gen4 && l.rsfec), "{:?}", rep.links);
}
