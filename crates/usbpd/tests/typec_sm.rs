// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Type-C state machines against each other.
use usbpd::cc::MS;
use usbpd::harness::TcSim;
use usbpd::typec::{Cfg, PortRole, St};

#[test]
fn source_sink_attach() {
    let mut s = TcSim::new(Cfg::new(PortRole::Source), Cfg::new(PortRole::Sink));
    s.run_to(900 * MS);
    for e in &s.log {
        eprintln!("{e:?}");
    }
    assert_eq!(s.a.st, St::AttachedSrc);
    assert_eq!(s.b.st, St::AttachedSnk);
    assert!(s.out_a.vbus);
    assert!(s.out_a.vconn[1]);
}
