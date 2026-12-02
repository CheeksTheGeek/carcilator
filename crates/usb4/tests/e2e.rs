// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The connection manager flow against a Domain of Router models: enumeration of a chain, DROM, tunnels, data across them, hot unplug.

use usb4::cm::Cm;
use usb4::drom::Drom;
use usb4::net::Domain;
use usb4::router::{MS, RouterSpec};
use usb4::tlp::Tlp;

fn chain() -> Cm<Domain> {
    let mut d = Domain::new(RouterSpec::host(2));
    let mut s1 = RouterSpec::device(2);
    s1.drom = Drom::sample().encode();
    let mut s2 = RouterSpec::device(1);
    s2.drom = Drom::sample().encode();
    let host_dfp = d.routers[0].dfp_lane0();
    let r1 = d.plug(0, host_dfp[1], s1);
    let dfp1 = d.routers[r1].dfp_lane0();
    d.plug(r1, dfp1[0], s2);
    d.run_for(2 * MS);
    Cm::new(d)
}

#[test]
fn enumerates_a_chain() {
    let mut cm = chain();
    cm.enumerate_domain().unwrap();
    assert_eq!(cm.routers.len(), 3, "{:?}", cm.log);
    assert_eq!(cm.routers[2].depth, 2);
    assert_eq!(cm.routers[1].path.len(), 1);
    for r in &cm.routers[1..] {
        assert!(r.drom_defects.is_empty(), "{:?}", r.drom_defects);
        assert_eq!(r.drom.as_ref().unwrap().vendor, "CARC");
        assert!(r.pcie_on && r.usb3_on);
    }
}

#[test]
fn pcie_tunnel_carries_a_tlp_both_ways() {
    let mut cm = chain();
    cm.enumerate_domain().unwrap();
    let t = cm.setup_pcie(2).unwrap();
    let fwd = cm.tunnels[t].paths[0].clone();
    let rev = cm.tunnels[t].paths[1].clone();
    let (h0, hl) = (fwd[0], *fwd.last().unwrap());
    let payload: Vec<u8> = (0..100u8).collect();
    let now = cm.io.now;
    cm.io.routers[0].inject(h0.in_adp, Tlp::tunneled(3, h0.in_hop, &payload), now);
    cm.io.run_for(MS);
    let got = &cm.io.routers[2].adapters[hl.out_adp as usize].delivered;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].1.payload, payload);
    assert_eq!(got[0].1.hop, hl.out_hop);
    let (r0, rl) = (rev[0], *rev.last().unwrap());
    let now = cm.io.now;
    cm.io.routers[2].inject(r0.in_adp, Tlp::tunneled(3, r0.in_hop, &payload[..40]), now);
    cm.io.run_for(MS);
    assert_eq!(cm.io.routers[0].adapters[rl.out_adp as usize].delivered.len(), 1);
}

#[test]
fn hot_unplug_is_reported_and_acknowledged() {
    let mut cm = chain();
    cm.enumerate_domain().unwrap();
    let before = cm.accepted_hp;
    cm.io.unplug(1);
    cm.pump(30 * MS);
    assert!(cm.accepted_hp > before);
}
