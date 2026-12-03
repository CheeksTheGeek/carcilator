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

#[test]
fn a_credit_grant_after_a_dequeue_still_goes_out_in_a_low_power_state() {
    // Table 5-11: in a Low Power state a Credit Grant Packet is sent as a result of a packet dequeue (and wakes the Link); a packet reaches the host over the PCIe Path while its
    // end of the Link is in a Low Power state and the host's Adapter returns the credit at once, within 20 us, although no periodic grant is due
    let mut cm = domain();
    cm.io.run_for(MS);
    let host_dfp = cm.io.routers[0].dfp_lane0()[0];
    let rev = cm.tunnels[0].paths[1].clone();
    let (r0, rl) = (rev[0], *rev.last().unwrap());
    cm.io.run_for(200 * usb4::router::US);
    let now = cm.io.now;
    cm.io.routers[0].set_low_power(host_dfp, true, now);
    let t0 = cm.io.now;
    cm.io.run_for(2 * usb4::router::US);
    let (dev, hostadp) = (r0.router, rl.out_adp);
    let now = cm.io.now;
    cm.io.routers[dev].inject(r0.in_adp, usb4::tlp::Tlp::tunneled(3, r0.in_hop, &[1, 2, 3, 4]), now);
    cm.io.run_for(20 * usb4::router::US);
    assert_eq!(cm.io.routers[0].adapters[hostadp as usize].delivered.len(), 1);
    assert!(grants_down(&cm.io, t0, cm.io.now) >= 1, "no Credit Grant after the dequeue");
}

#[test]
fn no_credit_sync_packets_in_a_low_power_state() {
    // Table 5-11: Credit Sync Packets shall not be sent in a Low Power state; in the Active state a Path Credit Sync follows every 32 ms
    fn syncs(d: &Domain, from: u64, to: u64) -> usize {
        d.wire.iter().filter(|w| w.t >= from && w.t < to && (w.dws[0] >> 27) & 1 == 1 && w.dws[0] >> 28 == 0 && (w.dws[0] >> 16) & 0x7f >= 8).count()
    }
    let mut cm = domain();
    let host_dfp = cm.io.routers[0].dfp_lane0()[0];
    let t0 = cm.io.now;
    cm.io.run_for(70 * MS);
    assert!(syncs(&cm.io, t0, cm.io.now) >= 2, "{} Credit Syncs in 70 ms of CL0", syncs(&cm.io, t0, cm.io.now));
    let now = cm.io.now;
    cm.io.routers[0].set_low_power(host_dfp, true, now);
    let dev_up = cm.io.routers[1].upstream;
    cm.io.routers[1].set_low_power(dev_up, true, now);
    let t1 = cm.io.now;
    cm.io.run_for(70 * MS);
    assert_eq!(syncs(&cm.io, t1, cm.io.now), 0, "Credit Sync Packets in a Low Power state");
}
