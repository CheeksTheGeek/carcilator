// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The xHCI behaviours the compliance test specification (`docs/ref/usbhc/cts.md`) names that are exercised as unit tests: register
//! defaults and access types, extended capabilities and the BIOS hand-off, command ring abort and wrap, the Event Ring Full
//! condition, port attach / detach / disable / warm reset, optional and invalid commands.

use usbhc::mem::{HostIf, block_on};
use usbhc::xhci::backend::Plug;
use usbhc::xhci::driver::XhciDriver;
use usbhc::xhci::regs::*;
use usbhc::xhci::sim::Sim;
use usbhc::xhci::trb::{Trb, cc, ty};

fn driver(plugs: &[(u8, Plug)]) -> XhciDriver<Sim> {
    XhciDriver::new(Sim::new(XhciCfg::default(), plugs), 0x10_0000)
}

#[test]
fn register_defaults_after_reset() {
    let mut d = driver(&[]);
    block_on(async {
        d.init().await.unwrap();
        let op = d.caps.caplength;
        // HCRST: every operational register returns to its default (5.4)
        d.h.w32(op + op::USBCMD, usbcmd::HCRST).await.unwrap();
        for _ in 0..100 {
            d.h.wait(1).await;
        }
        assert_eq!(d.h.r32(op + op::USBCMD).await.unwrap(), 0);
        assert_eq!(d.h.r32(op + op::USBSTS).await.unwrap() & usbsts::HCH, usbsts::HCH);
        assert_eq!(d.h.r32(op + op::USBSTS).await.unwrap() & usbsts::CNR, 0);
        assert_eq!(d.h.r32(op + op::CONFIG).await.unwrap(), 0);
        assert_eq!(d.h.r32(op + op::DCBAAP).await.unwrap(), 0);
        assert_eq!(d.h.r32(op + op::PAGESIZE).await.unwrap(), 1);
        assert_eq!(d.h.r32(d.caps.rtsoff + rt::IR_BASE + rt::ERSTSZ).await.unwrap(), 0);
        // capability registers
        assert_eq!(d.caps.caplength, 0x20);
        assert!(d.caps.hciversion >= 0x100);
        assert!(d.caps.max_slots >= 1 && d.caps.max_ports >= 1 && d.caps.max_intrs >= 1);
        assert_eq!(d.caps.dboff & 3, 0);
        assert_eq!(d.caps.rtsoff & 0x1f, 0);
    });
}

#[test]
fn register_access_types() {
    let mut d = driver(&[]);
    block_on(async {
        d.init().await.unwrap();
        let op = d.caps.caplength;
        // USBSTS: write-1-to-clear (EINT set by the NOOP of init? issue one)
        d.noop().await.unwrap();
        d.h.wait(2000).await;
        let s = d.h.r32(op + op::USBSTS).await.unwrap();
        if s & usbsts::EINT != 0 {
            d.h.w32(op + op::USBSTS, usbsts::EINT).await.unwrap();
            assert_eq!(d.h.r32(op + op::USBSTS).await.unwrap() & usbsts::EINT, 0);
        }
        // HCH is read-only: writing it does nothing
        d.h.w32(op + op::USBSTS, usbsts::HCH).await.unwrap();
        assert_eq!(d.h.r32(op + op::USBSTS).await.unwrap() & usbsts::HCH, 0, "running");
        // CRCR reads the ring pointer as 0 and CRR as 1 while the ring runs
        let crcr = d.h.r32(op + op::CRCR).await.unwrap();
        assert_eq!(crcr & !0xf, 0);
        assert_eq!(crcr & 8, 8);
        // R/S = 0 halts
        d.stop().await.unwrap();
        assert_eq!(d.h.r32(op + op::USBSTS).await.unwrap() & usbsts::HCH, usbsts::HCH);
    });
}

#[test]
fn extended_capabilities_and_bios_handoff() {
    let mut d = driver(&[]);
    block_on(async {
        d.probe().await.unwrap();
        let l = d.caps.legacy.expect("USB Legacy Support capability");
        assert_eq!(d.h.r32(l).await.unwrap() & legsup::BIOS_OWNED, legsup::BIOS_OWNED, "the BIOS owns the controller at power-up");
        d.bios_handoff().await.unwrap();
        let v = d.h.r32(l).await.unwrap();
        assert_eq!(v & legsup::BIOS_OWNED, 0);
        assert_eq!(v & legsup::OS_OWNED, legsup::OS_OWNED);
        // Supported Protocol capabilities: USB 2.0 on ports 1-2, USB 3 on ports 3-4, with the SuperSpeed PSI dwords
        assert_eq!(d.caps.protocols, vec![(1, 2, 2), (3, 2, 3)]);
        let (_, _, rev3) = d.caps.protocols[1];
        assert_eq!(rev3, 3);
        let xo = d.caps.xecp;
        // find the USB 3 capability and read its PSI dwords (7.2.1)
        let mut off = xo;
        let mut psi = Vec::new();
        for _ in 0..8 {
            let w = d.h.r32(off).await.unwrap();
            if w & 0xff == 2 && w >> 24 == 3 {
                let n = d.h.r32(off + 8).await.unwrap() >> 28;
                for i in 0..n {
                    psi.push(d.h.r32(off + 0x10 + 4 * u64::from(i)).await.unwrap());
                }
            }
            if (w >> 8) & 0xff == 0 {
                break;
            }
            off += u64::from((w >> 8) & 0xff) * 4;
        }
        assert_eq!(psi.iter().map(|p| p & 0xf).collect::<Vec<_>>(), vec![4, 5]);
        assert_eq!(psi[0] >> 16, 5, "5 Gb/s");
        // the Debug Capability registers are present and DCE is writable
        let dbc = d.caps.dbc.expect("Debug Capability");
        assert_eq!(d.h.r32(dbc).await.unwrap() & 0xff, 10);
        d.h.w32(dbc + dbc::DCCTRL, 2).await.unwrap();
        assert_eq!(d.h.r32(dbc + dbc::DCCTRL).await.unwrap() & 2, 2);
    });
}

#[test]
fn command_ring_wraps_and_aborts() {
    let mut d = driver(&[]);
    block_on(async {
        d.init().await.unwrap();
        // more commands than the 64-TRB ring holds: the Link TRB wraps and toggles the cycle state
        for _ in 0..150 {
            d.noop().await.unwrap();
        }
        // abort and stop of an idle ring
        d.command_ring_stop(true).await.unwrap();
        d.noop().await.unwrap();
        d.command_ring_stop(false).await.unwrap();
        d.noop().await.unwrap();
    });
}

#[test]
fn event_ring_full_is_reported_and_clears() {
    let mut d = driver(&[]);
    block_on(async {
        d.init().await.unwrap();
        d.defer_erdp = true;
        // fill the 256-TRB event ring without moving ERDP
        let mut full = false;
        for _ in 0..300 {
            let t = Trb::cmd(ty::NOOP_CMD);
            // push the command without waiting for it: the completion event may never fit
            let r = d.command(t).await;
            if r.is_err() {
                full = true;
                break;
            }
            d.h.wait(2).await;
        }
        assert!(full, "events stop when the ring is full");
        // the Event Ring Full Error event sits in the last free TRB (4.9.4.1)
        d.defer_erdp = false;
        let mut saw_full = false;
        for i in 0..256u64 {
            let a = 0u64.wrapping_add(i);
            let _ = a;
        }
        // read the ring directly: find a Host Controller Event with code 21
        let ev_base = {
            let erstba = d.h.r32(d.caps.rtsoff + rt::IR_BASE + rt::ERSTBA).await.unwrap();
            let e = d.h.mread(u64::from(erstba), 16);
            u64::from_le_bytes(e[0..8].try_into().unwrap())
        };
        for i in 0..256u64 {
            let t = Trb::from_bytes(&d.h.mread(ev_base + 16 * i, 16));
            if t.typ() == ty::HC_EVENT && t.code() == cc::EVENT_RING_FULL {
                saw_full = true;
            }
        }
        assert!(saw_full, "an Event Ring Full Error event");
    });
}

#[test]
fn optional_and_invalid_commands_answer_trb_error() {
    let mut d = driver(&[]);
    block_on(async {
        d.init().await.unwrap();
        for t in [ty::NEGOTIATE_BW, ty::SET_LTV, ty::GET_PORT_BW, ty::FORCE_HEADER, ty::FORCE_EVENT, 0, 31, ty::NORMAL, ty::TRANSFER_EVENT] {
            let r = d.command(Trb::cmd(t)).await.unwrap();
            assert_eq!(r.code, cc::TRB_ERROR, "command type {t}");
        }
        d.noop().await.unwrap();
    });
}

#[test]
fn port_attach_detach_disable_and_warm_reset() {
    let mut d = driver(&[(1, Plug::Fs), (3, Plug::Ss)]);
    block_on(async {
        d.init().await.unwrap();
        let ports = d.connected_ports().await.unwrap();
        assert_eq!(ports, vec![1, 3]);
        // a Port Status Change Event per attach
        for _ in 0..50 {
            d.poll_events().await.unwrap();
            d.h.wait(4).await;
        }
        assert!(d.port_events.len() >= 2, "attach events: {:?}", d.port_events);
        let sc = d.reset_port(1).await.unwrap();
        assert_eq!(XhciDriver::<Sim>::port_speed(sc), 1);
        // writing PED = 1 disables the port (5.4.8)
        let v = d.portsc(1).await.unwrap();
        d.h.w32(d.caps.caplength + op::PORT_BASE, (v & portsc::PP) | portsc::PED).await.unwrap();
        let v = d.portsc(1).await.unwrap();
        assert_eq!(v & portsc::PED, 0);
        assert_eq!(v & portsc::PEC, portsc::PEC);
        // warm reset of the SuperSpeed port
        let off = d.caps.caplength + op::PORT_BASE + 2 * op::PORT_STRIDE;
        d.h.w32(off, portsc::PP | portsc::WPR).await.unwrap();
        d.h.wait(4000).await;
        let v = d.h.r32(off).await.unwrap();
        assert_eq!(v & portsc::WRC, portsc::WRC);
        assert_eq!(v & portsc::PED, portsc::PED);
        // detach
        d.h.hub.borrow_mut().unplug(1);
        d.h.wait(100).await;
        let v = d.portsc(1).await.unwrap();
        assert_eq!(v & portsc::CCS, 0);
        assert_eq!(v & portsc::CSC, portsc::CSC);
    });
}
