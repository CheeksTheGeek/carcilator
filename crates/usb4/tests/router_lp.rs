// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A Router whose Link is in a Low Power state (USB4 5.3.2.1.2, Table 5-11): no periodic Credit Grant Packets and no Credit Sync Packets; a Credit Grant for a packet that was
//! dequeued still goes out (and wakes the Link); the Router is back to its periodic grants when the Link is Active again.
use usb4::cm::Cm;
use usb4::drom::Drom;
use usb4::net::{Dir, Domain};
use usb4::router::{MS, RouterSpec};

fn domain() -> Cm<Domain> {
    let mut d = Domain::new(RouterSpec::host(1));
    let mut s1 = RouterSpec::device(0);
    s1.drom = Drom::sample().encode();
    let dfp = d.routers[0].dfp_lane0()[0];
    d.plug(0, dfp, s1);
    d.run_for(2 * MS);
    let mut cm = Cm::new(d);
    cm.enumerate_domain().unwrap();
    cm.setup_pcie(1).unwrap();
    cm
}

fn grants_down(d: &Domain, from: u64, to: u64) -> usize {
    d.wire.iter().filter(|w| w.dir == Dir::Down && w.t >= from && w.t < to && w.dws[0] >> 16 & 0x7f == 1 && w.dws[0] >> 28 == 1).count()
}

#[test]
fn no_periodic_credit_grants_in_a_low_power_state_and_they_resume_when_the_link_is_active() {
    let mut cm = domain();
    cm.io.run_for(MS);
    let host_dfp = cm.io.routers[0].dfp_lane0()[0];
    // Active: a grant at least every 100 us (the model's period) per Path
    let t0 = cm.io.now;
    cm.io.run_for(2 * MS);
    let active = grants_down(&cm.io, t0, cm.io.now);
    assert!(active >= 15, "{active} grants in 2 ms of CL0");
    // Low Power on the host's end
    let now = cm.io.now;
    cm.io.routers[0].set_low_power(host_dfp, true, now);
    let t1 = cm.io.now;
    cm.io.run_for(2 * MS);
    assert_eq!(grants_down(&cm.io, t1, cm.io.now), 0, "periodic Credit Grant Packets in a Low Power state");
    let now = cm.io.now;
    cm.io.routers[0].set_low_power(host_dfp, false, now);
    let t2 = cm.io.now;
    cm.io.run_for(2 * MS);
    assert!(grants_down(&cm.io, t2, cm.io.now) >= 15, "the periodic grants are back");
}
