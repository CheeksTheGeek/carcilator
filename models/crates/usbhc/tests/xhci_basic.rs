// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The driver against the behavioural controller: initialisation, enumeration, transfers of every type, error recovery.

use usbhc::mem::{HostIf, block_on};
use usbhc::xhci::backend::Plug;
use usbhc::xhci::driver::XhciDriver;
use usbhc::xhci::regs::XhciCfg;
use usbhc::xhci::sim::Sim;
use usbhc::xhci::trb::cc;

fn pat(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(7).wrapping_add(seed)).collect()
}

fn up(plugs: &[(u8, Plug)]) -> (XhciDriver<Sim>, u8, u8) {
    let sim = Sim::new(XhciCfg::default(), plugs);
    let mut d = XhciDriver::new(sim, 0x10_0000);
    let (port, slot) = block_on(async {
        d.init().await.unwrap();
        let ports = d.connected_ports().await.unwrap();
        let p = ports[0];
        let (slot, _, _) = d.enumerate(p).await.unwrap();
        (p, slot)
    });
    (d, port, slot)
}

#[test]
fn init_enumerate_loopback_fs() {
    let (mut d, port, slot) = up(&[(1, Plug::Fs)]);
    assert_eq!(port, 1);
    block_on(async {
        let data = pat(300, 3);
        let r = d.bulk_out(slot, 1, &data).await.unwrap();
        assert_eq!(r.code, cc::SUCCESS);
        let r = d.bulk_in(slot, 1, 400).await.unwrap();
        assert_eq!(r.data, data);
    });
}

#[test]
fn interrupt_and_control_out() {
    let (mut d, _p, slot) = up(&[(1, Plug::Fs)]);
    block_on(async {
        let r = d.interrupt_in(slot, 2, 8).await.unwrap();
        assert_eq!(r.code, cc::SUCCESS);
        assert_eq!(r.data.len(), 8);
        // vendor control write and read back (control OUT data stage)
        d.control_out(slot, [0x40, 0x10, 0, 0, 0, 0, 5, 0], &[1, 2, 3, 4, 5]).await.unwrap();
        let v = d.control_in(slot, [0xc0, 0x11, 0, 0, 0, 0, 5, 0], 5).await.unwrap();
        assert_eq!(v, vec![1, 2, 3, 4, 5]);
    });
}

#[test]
fn multi_trb_td_across_a_64k_boundary() {
    let (mut d, _p, slot) = up(&[(1, Plug::Fs)]);
    block_on(async {
        let data = pat(900, 5);
        let buf = 0x20_0000 - 0x80; // crosses the 64 KB boundary: the driver splits it into two TRBs
        let r = d.bulk_out_at(slot, 1, buf, &data).await.unwrap();
        assert_eq!(r.code, cc::SUCCESS);
        let r = d.bulk_in(slot, 1, 1000).await.unwrap();
        assert_eq!(r.data, data);
        assert_eq!(r.code, cc::SUCCESS);
    });
}

#[test]
fn stall_halts_the_endpoint_and_recovery_works() {
    let (mut d, _port, slot) = up(&[(1, Plug::Fs)]);
    block_on(async {
        d.h.hook(0, 1).await.unwrap();
        let r = d.bulk_out(slot, 1, &pat(10, 1)).await.unwrap();
        assert_eq!(r.code, cc::STALL);
        d.h.hook(0, 0).await.unwrap();
        assert_eq!(d.h.x.borrow().ep_state(slot, 2), 2, "endpoint halted");
        // CLEAR_FEATURE(ENDPOINT_HALT) on the device, then Reset Endpoint and Set TR Dequeue Pointer
        d.control_nodata(slot, [0x02, 1, 0, 0, 1, 0, 0, 0]).await.unwrap();
        d.recover_endpoint(slot, 2).await.unwrap();
        assert_eq!(d.h.x.borrow().ep_state(slot, 2), 3, "Reset Endpoint leaves the endpoint Stopped (4.6.8)");
        let data = pat(20, 2);
        assert_eq!(d.bulk_out(slot, 1, &data).await.unwrap().code, cc::SUCCESS);
        assert_eq!(d.h.x.borrow().ep_state(slot, 2), 1, "the doorbell restarts it");
        assert_eq!(d.bulk_in(slot, 1, 64).await.unwrap().data, data);
    });
}

#[test]
fn short_packet_and_ring_wrap() {
    let (mut d, _p, slot) = up(&[(1, Plug::Fs)]);
    block_on(async {
        // more transfers than the ring holds: the Link TRB toggles the cycle state
        for i in 0..150u8 {
            let data = pat(1 + usize::from(i % 50), i);
            assert_eq!(d.bulk_out(slot, 1, &data).await.unwrap().code, cc::SUCCESS);
            let r = d.bulk_in(slot, 1, 200).await.unwrap();
            assert_eq!(r.data, data);
            assert_eq!(r.residual as usize, 200 - data.len());
        }
        // the event ring (256 TRBs) wrapped
        assert!(d.events_seen > 256);
    });
}

#[test]
fn super_speed_enumerates_and_loops_back() {
    let (mut d, port, slot) = up(&[(3, Plug::Ss)]);
    assert_eq!(port, 3);
    block_on(async {
        let sc = d.portsc(3).await.unwrap();
        assert_eq!(XhciDriver::<Sim>::port_speed(sc), 4);
        let data = pat(700, 4);
        assert_eq!(d.bulk_out(slot, 1, &data).await.unwrap().code, cc::SUCCESS);
        let r = d.bulk_in(slot, 1, 2000).await.unwrap();
        assert_eq!(r.data, data);
    });
}

#[test]
fn two_devices_two_slots() {
    let sim = Sim::new(XhciCfg::default(), &[(1, Plug::Fs), (3, Plug::Ss)]);
    let mut d = XhciDriver::new(sim, 0x10_0000);
    block_on(async {
        d.init().await.unwrap();
        let ports = d.connected_ports().await.unwrap();
        assert_eq!(ports, vec![1, 3]);
        let (s1, _, _) = d.enumerate(1).await.unwrap();
        let (s3, _, _) = d.enumerate(3).await.unwrap();
        assert_ne!(s1, s3);
        for s in [s1, s3] {
            let data = pat(100, s);
            assert_eq!(d.bulk_out(s, 1, &data).await.unwrap().code, cc::SUCCESS);
            assert_eq!(d.bulk_in(s, 1, 128).await.unwrap().data, data);
        }
        d.disable_slot(s1).await.unwrap();
    });
}

/// A SuperSpeed port whose link has power management on pins (xHCI 2.0 5.4.8: "Transitions between different states are not reflected until the transition is
/// complete"): the U1 / U2 inactivity timers and the U3 request go to the link, U1 is left by the next transfer, U2 and U3 by a write of U0, in this order.
#[test]
fn usb3_power_management_goes_through_the_link() {
    use usbhc::xhci::backend::LinkPm;
    let sim = Sim::with_pm_log(XhciCfg::default(), &[(3, Plug::Ss)]);
    let log = sim.pm_log.clone().unwrap();
    let mut d = XhciDriver::new(sim, 0x10_0000);
    block_on(async {
        d.init().await.unwrap();
        let (slot, _, _) = d.enumerate(3).await.unwrap();
        d.ext_pm_usb3(slot, 3).await.unwrap();
    });
    let got: Vec<LinkPm> = log.borrow().iter().map(|&(p, r)| {
        assert_eq!(p, 3);
        r
    }).collect();
    assert_eq!(got, [LinkPm::Enter(1), LinkPm::Exit, LinkPm::Enter(2), LinkPm::Exit, LinkPm::Enter(3), LinkPm::Exit]);
}
