// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! First light: the Connection Manager enumerates a chain over real Logical Layer Ports.
use std::time::Instant;
use usb4::cm::Cm;
use usb4::drom::Drom;
use usb4::router::{MS, RouterSpec};
use usb4::tlp::Tlp;
use usb4_int::{Handle, LinkSpec, LlNet};

fn chain(link: LinkSpec) -> (Cm<usb4::net::Domain>, Handle) {
    let mut n = LlNet::new(RouterSpec::host(2));
    let mut s1 = RouterSpec::device(2);
    s1.drom = Drom::sample().encode();
    let mut s2 = RouterSpec::device(1);
    s2.drom = Drom::sample().encode();
    let host_dfp = n.d.routers[0].dfp_lane0();
    let r1 = n.plug(0, host_dfp[1], s1, link.clone());
    let dfp1 = n.d.routers[r1].dfp_lane0();
    n.plug(r1, dfp1[0], s2, link);
    let t0 = Instant::now();
    assert!(n.run_until_up(10 * MS), "links did not come up");
    eprintln!("up at {} us, wall {:?}", n.d.now / 1_000_000, t0.elapsed());
    (Cm::new(n.d), n.h)
}

#[test]
fn gen3_chain_enumerates_and_tunnels() {
    let (mut cm, h) = chain(LinkSpec::gen3());
    let t0 = Instant::now();
    cm.enumerate_domain().unwrap();
    eprintln!("enumerated at {} us, wall {:?}", cm.io.now / 1_000_000, t0.elapsed());
    assert_eq!(cm.routers.len(), 3, "{:?}", cm.log);
    let t = cm.setup_pcie(2).unwrap();
    let fwd = cm.tunnels[t].paths[0].clone();
    let (h0, hl) = (fwd[0], *fwd.last().unwrap());
    let payload: Vec<u8> = (0..100u8).collect();
    let now = cm.io.now;
    cm.io.routers[0].inject(h0.in_adp, Tlp::tunneled(3, h0.in_hop, &payload), now);
    cm.io.run_for(MS);
    let got = &cm.io.routers[2].adapters[hl.out_adp as usize].delivered;
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].1.payload, payload);
    h.finish(cm.io.now);
    eprintln!("ll rules {:?}", h.ll_rules());
    let hd = h.with(|s| s.links.iter().map(|l| (l.a.rx_packets, l.a.rx_idles, l.b.rx_packets, l.a.port.log.len())).collect::<Vec<_>>());
    eprintln!("{hd:?} hec {}", cm.io.routers[1].stats.hec_dropped);
}
