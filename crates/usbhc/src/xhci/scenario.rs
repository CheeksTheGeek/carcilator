// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The driver session the tests and the Carcilator host program run: everything a driver does with a device, in the order a real
//! driver does it, exercising every command and every transfer type the controller supports.

use super::driver::{DrvFault, XhciDriver, alt_endpoints};
use super::trb::cc;
use crate::mem::HostIf;

/// What a session does.
#[derive(Clone, Copy, Debug)]
pub struct Opts {
    pub port: u8,
    /// Run the STALL / halted-endpoint recovery sequence (USB 2.0 devices).
    pub stall: bool,
    /// Seed of the transfer sizes and buffer positions.
    pub seed: u64,
    /// Wait for the controller's interrupt (MSI) instead of polling when waiting for events.
    pub irq: bool,
    /// Only the command / event ring / port subset: the SV reference controller (`rtl/usbhc_ref/xhci_ref.sv`) implements no contexts or
    /// transfers.
    pub cmd_only: bool,
    /// The extended session (`session_ext`): streams, hubs, link power management, BEI / ENT / Event Data, Stop Endpoint events, service intervals.
    pub ext: bool,
    /// With `ext`: the device on `port` is a hub (`Plug::Hub`) and the session enumerates the function behind it.
    pub hub: bool,
    /// With the basic session on a USB 3 device: run the U1 / U2 / U3 round trips (`ext_pm_usb3`) before the command ring stop.
    pub pm: bool,
}

/// Counters of what the session did (the PASS line prints them; the gate requires the ones that apply to be positive).
#[derive(Clone, Debug, Default)]
pub struct Counts {
    pub commands: u32,
    pub control: u32,
    pub bulk_out: u64,
    pub bulk_in: u64,
    pub interrupt: u32,
    pub iso_out: u32,
    pub iso_in: u32,
    pub stalls: u32,
    pub recoveries: u32,
    pub stops: u32,
    pub resets: u32,
    pub cmd_stops: u32,
    pub irqs: u32,
    pub streams: u32,
    pub flags: u32,
    pub stop_events: u32,
    pub intervals: u32,
    pub pm: u32,
    pub hubs: u32,
}

macro_rules! tr {
    ($($a:tt)*) => {
        if std::env::var_os("USBHC_TRACE").is_some() {
            eprintln!($($a)*);
        }
    };
}

fn rnd(s: &mut u64) -> u64 {
    // xorshift64*
    *s ^= *s >> 12;
    *s ^= *s << 25;
    *s ^= *s >> 27;
    s.wrapping_mul(0x2545_f491_4f6c_dd1d)
}

fn bytes(s: &mut u64, n: usize) -> Vec<u8> {
    (0..n).map(|_| (rnd(s) >> 32) as u8).collect()
}

/// The command subset: initialisation, No Op, the port reset, Enable / Disable Slot, the command ring stop (what `xhci_ref.sv` implements).
async fn session_cmd<H: HostIf>(d: &mut XhciDriver<H>, o: Opts) -> Result<Counts, String> {
    let mut c = Counts::default();
    d.init().await?;
    // more commands than the 64-TRB command ring holds: the Link TRB wraps and the cycle state toggles (4.9.3)
    for _ in 0..(70 + o.seed % 40) {
        d.noop().await?;
        c.commands += 1;
    }
    let ports = d.connected_ports().await?;
    if !ports.contains(&o.port) {
        return Err(format!("no device on port {} (connected: {ports:?})", o.port));
    }
    d.crcr_poke().await?;
    let sc = d.reset_port(o.port).await?;
    if XhciDriver::<H>::port_speed(sc) != 1 {
        return Err(format!("port speed {} after reset", XhciDriver::<H>::port_speed(sc)));
    }
    for _ in 0..3 {
        d.poll_events().await?;
        d.h.wait(8).await;
    }
    let slot = d.enable_slot().await?;
    let slot2 = d.enable_slot().await?;
    if slot2 == slot {
        return Err("two Enable Slot commands returned the same slot".into());
    }
    d.disable_slot(slot).await?;
    d.disable_slot(slot2).await?;
    c.commands += 4;
    d.command_ring_stop(false).await?;
    c.cmd_stops += 1;
    d.noop().await?;
    c.commands += 1;
    if o.irq {
        c.irqs = d.irqs;
    }
    Ok(c)
}

pub async fn session<H: HostIf>(d: &mut XhciDriver<H>, o: Opts) -> Result<Counts, String> {
    if o.cmd_only {
        return session_cmd(d, o).await;
    }
    if o.ext {
        return session_ext(d, o).await;
    }
    let mut c = Counts::default();
    let mut s = o.seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    d.init().await?;
    d.noop().await?;
    c.commands += 1;
    let ports = d.connected_ports().await?;
    if !ports.contains(&o.port) {
        return Err(format!("no device on port {} (connected: {ports:?})", o.port));
    }
    let (slot, _dev, cfg) = d.enumerate(o.port).await?;
    c.commands += 7;
    tr!("enumerated slot {slot}");
    d.crcr_poke().await?;
    let has_bulk = d.slot(slot).eps.get(2).is_some_and(|e| e.is_some());
    if has_bulk {
        d.misuse(slot, 2).await?;
    }
    d.misuse(slot, 1).await?;
    // control: descriptor reads, a vendor write and read back
    let _ = d.control_in(slot, [0x80, 6, 0, 1, 0, 0, 18, 0], 18).await?;
    c.control += 1;
    if has_bulk && d.slot(slot).speed < 4 && alt_endpoints(&cfg, 0).iter().any(|e| e.0 == 0x82) {
        let n = 1 + (rnd(&mut s) % 30) as usize;
        let v = bytes(&mut s, n);
        d.control_out(slot, [0x40, 0x10, 0, 0, 0, 0, n as u8, 0], &v).await?;
        let back = d.control_in(slot, [0xc0, 0x11, 0, 0, 0, 0, n as u8, 0], n).await?;
        if back != v {
            return Err(format!("vendor control write / read back differ: {v:02x?} vs {back:02x?}"));
        }
        c.control += 2;
        // interrupt IN
        let r = d.interrupt_in(slot, 2, 8).await?;
        if r.code != cc::SUCCESS || r.data.len() != 8 {
            return Err(format!("interrupt IN: code {} length {}", r.code, r.data.len()));
        }
        c.interrupt += 1;
    }
    if has_bulk {
        tr!("control + interrupt done");
        // bulk loopback: one buffer that crosses a 64 KB boundary (split into two TRBs), one multi-TRB TD, a short transfer
        for (k, (len, back_off)) in [(200usize, 0x40u64), (900, 0x1c0), ((1 + (rnd(&mut s) % 700) as usize) | 1, 0x20 + (rnd(&mut s) % 0x80))].into_iter().enumerate() {
            let data = bytes(&mut s, len);
            let buf = 0x20_0000 + 0x10_0000 * k as u64 - back_off;
            let r = d.bulk_out_at(slot, 1, buf, &data).await?;
            if r.code != cc::SUCCESS {
                return Err(format!("bulk OUT {len} bytes: code {} ({})", r.code, cc::name(r.code)));
            }
            let r = d.bulk_in(slot, 1, 1000).await?;
            if r.code != cc::SUCCESS {
                return Err(format!("bulk IN: code {} ({})", r.code, cc::name(r.code)));
            }
            if r.data != data && d.fault == DrvFault::None {
                return Err(format!("bulk loopback of {len} bytes: data differs ({} bytes back)", r.data.len()));
            }
            tr!("bulk loopback {len} bytes done");
            c.bulk_out += len as u64;
            c.bulk_in += r.data.len() as u64;
        }
        // Stop Endpoint on an idle running endpoint, then the doorbell restarts it (4.6.9)
        let r = d.stop_endpoint(slot, 2).await?;
        if r.code != cc::SUCCESS {
            return Err(format!("Stop Endpoint: {}", cc::name(r.code)));
        }
        c.stops += 1;
        tr!("stop endpoint done");
        let v = bytes(&mut s, 33);
        d.bulk_out(slot, 1, &v).await?;
        let r = d.bulk_in(slot, 1, 64).await?;
        if r.data != v && d.fault == DrvFault::None {
            return Err("loopback after Stop Endpoint differs".into());
        }
    }
    // isochronous endpoints belong to alternate setting 1 (4.3.6)
    if !alt_endpoints(&cfg, 1).is_empty() {
        d.set_alt(slot, &cfg, 1).await?;
        c.commands += 1;
        let v = bytes(&mut s, 40);
        let r = d.isoch_out(slot, 3, &v).await?;
        if r.code != cc::SUCCESS {
            return Err(format!("isochronous OUT: {}", cc::name(r.code)));
        }
        let r = d.isoch_in(slot, 3, 64).await?;
        if r.code != cc::SUCCESS && r.code != cc::SHORT_PACKET || r.data != v && d.fault == DrvFault::None {
            return Err(format!("isochronous IN: code {} data {} bytes", r.code, r.data.len()));
        }
        c.iso_out += 1;
        c.iso_in += 1;
    }
    tr!("bulk part done");
    if o.stall && has_bulk {
        d.h.hook(0, 1).await?;
        let r = d.bulk_out(slot, 1, &[1, 2, 3]).await?;
        d.h.hook(0, 0).await?;
        if r.code != cc::STALL {
            return Err(format!("expected a STALL, got {}", cc::name(r.code)));
        }
        c.stalls += 1;
        tr!("stall seen");
        d.control_nodata(slot, [0x02, 1, 0, 0, 1, 0, 0, 0]).await?;
        d.recover_endpoint(slot, 2).await?;
        c.recoveries += 1;
        let r = d.bulk_out(slot, 1, &[4, 5, 6]).await?;
        if r.code != cc::SUCCESS {
            return Err("bulk OUT after recovery".into());
        }
        let r = d.bulk_in(slot, 1, 64).await?;
        if r.code != cc::SUCCESS || r.data != [4, 5, 6] && d.fault == DrvFault::None {
            return Err(format!("bulk IN after recovery: code {} data {:02x?}", r.code, r.data));
        }
        d.drop_endpoints(slot, &[5]).await?;
        c.commands += 1;
    }
    // link power management of a USB 3 port: U1 / U2 by the inactivity timers, U3 by request, each left again and proved by a transfer (4.19.4, 5.4.8)
    if o.pm && has_bulk && d.slot(slot).speed >= 4 {
        d.ext_pm_usb3(slot, o.port).await?;
        c.pm += 1;
    }
    // the command ring: Stop, restart, a command after it (4.6.1.1)
    d.command_ring_stop(false).await?;
    c.cmd_stops += 1;
    d.noop().await?;
    d.reset_device(slot).await?;
    c.resets += 1;
    d.disable_slot(slot).await?;
    c.commands += 3;
    if o.irq {
        c.irqs = d.irqs;
    }
    Ok(c)
}

/// The extended session: what the basic session leaves out (xHCI 2.0 4.12 streams, 4.3.7 / 6.2.2 hubs, 4.15 / 4.19.4 / 4.23.5.1 power
/// management, 4.17.5 BEI, 4.12.3 ENT, 4.10.1.1.1 Event Data, 4.6.9 Stop Endpoint events, 4.14.3 service intervals). A USB 3 device gets
/// streams and U1 / U2 / U3, a USB 2 device L1 / U3, the interrupt endpoint's service interval and the spare Endpoint Context defects; a hub
/// (`Opts::hub`) the hub flow.
pub async fn session_ext<H: HostIf>(d: &mut XhciDriver<H>, o: Opts) -> Result<Counts, String> {
    let mut c = Counts::default();
    d.init().await?;
    d.noop().await?;
    let ports = d.connected_ports().await?;
    if !ports.contains(&o.port) {
        return Err(format!("no device on port {} (connected: {ports:?})", o.port));
    }
    if o.hub {
        let (hub_slot, slot) = d.ext_hub(o.port).await?;
        c.hubs += 1;
        let _ = (hub_slot, slot);
        d.disable_slot(slot).await?;
        d.disable_slot(hub_slot).await?;
        return Ok(c);
    }
    let (slot, _dev, cfg) = d.enumerate(o.port).await?;
    c.commands += 7;
    let sp = d.slot(slot).speed;
    d.ext_bad_endpoint(slot).await?;
    if sp >= 4 {
        let mps = d.slot(slot).eps[2].as_ref().map_or(1024, |e| e.mps);
        d.ext_streams(slot, o.seed).await?;
        // back to the plain endpoints
        d.configure_endpoints(slot, &[(0x01, 2, mps, 0), (0x81, 2, mps, 0)]).await?;
        c.streams += 1;
    }
    d.ext_flags(slot, 1, o.seed).await?;
    c.flags += 1;
    d.ext_stop_event(slot, 1).await?;
    c.stop_events += 1;
    if sp < 4 && alt_endpoints(&cfg, 0).iter().any(|e| e.0 == 0x82) {
        d.ext_interval(slot, 2).await?;
        c.intervals += 1;
    }
    if sp >= 4 {
        d.ext_pm_usb3(slot, o.port).await?;
    } else {
        d.ext_pm_usb2(slot, o.port).await?;
    }
    c.pm += 1;
    d.disable_slot(slot).await?;
    Ok(c)
}
