// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB side of a controller model: what a root hub port can do on the bus, at transfer granularity. [`RootHub`] puts the USB 2.0
//! host model of `crates/usb` (packet and line level, with the protocol checker on the line) and the USB 3.x protocol bench of
//! `crates/usb3` (host and device MACs joined by the line) behind it; the xHCI model drives them the way an xHC drives its ports.

use usb::desc::{EpDesc, EpType, Setup};
use usb::device::Device;
use usb::host::{Host as U2Host, HostCfg, XferError};
use usb::line::Speed;
use usb::link::{DevKind, LineBus};
use usb3::bench::Bench;
use usb3::mac::Timing;
use usb3::proto::Job;

/// Why a transfer on the bus failed (the xHC maps these to completion codes, xHCI 2.0 4.10.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsbErr {
    Stall,
    /// No response / corrupted response after the retries (USB Transaction Error).
    Timeout,
    /// The device kept answering NAK: not an error, the transfer stays pending.
    Nak,
    Protocol(String),
}

impl From<XferError> for UsbErr {
    fn from(e: XferError) -> UsbErr {
        match e {
            XferError::Stall => UsbErr::Stall,
            XferError::Timeout => UsbErr::Timeout,
            XferError::Nak => UsbErr::Nak,
            XferError::Protocol(s) => UsbErr::Protocol(s),
        }
    }
}

/// Endpoint transfer type as the xHC sees it from the endpoint context.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Control,
    Isoch,
    Bulk,
    Interrupt,
}

/// What is plugged into a root port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plug {
    /// A USB 2.0 bulk-loopback function at full speed.
    Fs,
    /// The same function, high-speed capable.
    Hs,
    /// The USB 3.x protocol-level device (bulk loopback on endpoint 1).
    Ss,
    /// A high-speed hub with two downstream ports; a full-speed bulk-loopback function sits on downstream port 1 (USB 2.0 chapter 11,
    /// transfer level: [`HubDev`] answers the hub class requests, the function behind it is the same model as [`Plug::Fs`]).
    Hub,
}

/// The bus as an xHC uses it.
#[allow(async_fn_in_trait)]
pub trait UsbBackend {
    /// The speed ID (xHCI 2.0 Table 7-13: 1 full, 2 low, 3 high, 4 super) of the device plugged into root port `port` (1-based).
    fn attached(&self, port: u8) -> Option<u8>;
    /// Reset the port's bus; returns the speed ID the bus runs at afterwards, `None` if nothing answered.
    async fn reset(&mut self, port: u8, warm: bool) -> Option<u8>;
    /// A control transfer on the default pipe of the device with address `addr` (`mps0` is the endpoint 0 maximum packet size).
    async fn control(&mut self, port: u8, addr: u8, mps0: u16, setup: [u8; 8], out: &[u8]) -> Result<Vec<u8>, UsbErr>;
    /// Tell the backend the endpoints of the configuration (Configure Endpoint): `(address with bit 7 = IN, kind, max packet, interval)`.
    fn configure(&mut self, port: u8, eps: &[(u8, Kind, u16, u8)]);
    async fn out(&mut self, port: u8, addr: u8, ep: u8, kind: Kind, data: &[u8]) -> Result<(), UsbErr>;
    /// Read up to `max` bytes (stops at a short packet).
    async fn input(&mut self, port: u8, addr: u8, ep: u8, kind: Kind, max: usize) -> Result<Vec<u8>, UsbErr>;
    /// Reset the data toggle of endpoint address `ep` (Reset Endpoint, xHCI 2.0 4.6.8).
    fn clear_toggle(&mut self, port: u8, ep: u8);
    /// Make the device STALL endpoint `ep` (a test hook; `None` clears it).
    fn set_stall(&mut self, _ep: Option<u8>) {}
    /// The Route String (xHCI 2.0 6.2.2) of the device the next operations on root port `port` address: 0 is the device on the port itself,
    /// otherwise 4 bits per hub tier name the downstream port the packets are routed to.
    fn set_route(&mut self, _port: u8, _route: u32) {}
    /// True when the link of root port `port` carries real link power management on pins (LGO_Ux / LAU and the LFPS exit handshakes): the controller then
    /// changes the Port Link State only after [`UsbBackend::link_pm`] completed (xHCI 2.0 5.4.8: "Transitions between different states are not reflected until
    /// the transition is complete"). Transfer-level backends answer false and the controller changes the state at once.
    fn pm_pins(&self, _port: u8) -> bool {
        false
    }
    /// Carry out a link power management request of the controller on the link of root port `port`; false when the link could not do it.
    async fn link_pm(&mut self, _port: u8, _req: LinkPm) -> bool {
        true
    }
}

/// A power management request of the xHC to the link of a USB 3 root port (xHCI 2.0 4.19.4, 5.4.8; USB 3.2 7.2.4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkPm {
    /// Enter U1, U2 or U3 (LGO_U1 / LGO_U2 / LGO_U3, answered by LAU; the argument is 1, 2 or 3).
    Enter(u8),
    /// Leave U1, U2 or U3 for U0 (the LFPS exit handshake, USB 3.2 6.9.2 and 7.5.8).
    Exit,
}

enum Slot {
    Empty,
    Hub { hub: Box<HubDev> },
    U2 { host: Box<U2Host<LineBus>>, started: bool },
    U3 { bench: Box<Bench>, fifo: Vec<u8> },
}

/// The root hub: one slot per root port.
pub struct RootHub {
    slots: Vec<Slot>,
    plug: Vec<Option<Plug>>,
    /// Device defects for the negative runs of the controller rules (set before the transfer).
    pub stall_ep: Option<u8>,
    /// Route String of the device the next operation addresses, per root port.
    routes: Vec<u32>,
}

impl RootHub {
    pub fn new(ports: usize) -> RootHub {
        RootHub { slots: (0..ports).map(|_| Slot::Empty).collect(), plug: vec![None; ports], stall_ep: None, routes: vec![0; ports] }
    }
    pub fn plug(&mut self, port: u8, what: Plug) {
        let i = usize::from(port - 1);
        self.plug[i] = Some(what);
        self.slots[i] = match what {
            Plug::Fs | Plug::Hs => {
                let kind = if what == Plug::Hs { DevKind::HsCapable } else { DevKind::Fs };
                let cfg = HostCfg { hs_capable: what == Plug::Hs, nak_limit: 6, ..HostCfg::default() };
                Slot::U2 { host: Box::new(U2Host::new(LineBus::new(Device::bulk_loopback(what == Plug::Hs), kind), cfg)), started: false }
            }
            Plug::Hub => Slot::Hub { hub: Box::new(HubDev::new()) },
            Plug::Ss => {
                let t = Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() };
                Slot::U3 { bench: Box::new(Bench::new(t.clone(), t)), fifo: Vec::new() }
            }
        };
    }
    pub fn unplug(&mut self, port: u8) {
        let i = usize::from(port - 1);
        self.plug[i] = None;
        self.slots[i] = Slot::Empty;
    }
    /// The device model of a USB 2.0 port (to make it misbehave in a test).
    pub fn usb2_host(&mut self, port: u8) -> Option<&mut U2Host<LineBus>> {
        match &mut self.slots[usize::from(port - 1)] {
            Slot::U2 { host, .. } => Some(host),
            _ => None,
        }
    }
}

fn usb3_run(b: &mut Bench, max: u64) -> bool {
    b.host.stats.done = false;
    b.host.stats.failed = None;
    b.run_to_done(max)
}

impl UsbBackend for RootHub {
    fn attached(&self, port: u8) -> Option<u8> {
        match self.plug.get(usize::from(port) - 1).copied().flatten()? {
            Plug::Fs => Some(1),
            Plug::Hs => Some(3),
            Plug::Ss => Some(4),
            Plug::Hub => Some(3),
        }
    }

    async fn reset(&mut self, port: u8, _warm: bool) -> Option<u8> {
        match &mut self.slots[usize::from(port) - 1] {
            Slot::Empty => None,
            Slot::Hub { hub } => {
                hub.addr = 0;
                hub.cfg = 0;
                Some(3)
            }
            Slot::U2 { host, started } => {
                let sp = host.reset().await;
                host.start_sof().await;
                *started = true;
                // reset recovery interval TRSTRCY 10 ms (USB 2.0 7.1.7.5): the host keeps the bus alive with SOFs
                host.run(10_100_000_000).await;
                host.addr = 0;
                host.mps0 = if sp == Speed::Hs { 64 } else { 8 };
                Some(if sp == Speed::Hs { 3 } else { 1 })
            }
            Slot::U3 { bench, .. } => {
                // link training to U0 (a hot / warm reset of an enabled link is a Hot Reset job)
                let up = bench.host.mac.in_u0();
                if up {
                    bench.host.jobs.push_back(Job::HotReset);
                    if !usb3_run(bench, 5_000_000) {
                        return None;
                    }
                    bench.host.addr = 0;
                } else {
                    let mut n = 0u64;
                    while !(bench.host.mac.in_u0() && bench.dev.mac.in_u0()) && n < 3_000_000 {
                        bench.tick();
                        n += 1;
                    }
                    if !bench.host.mac.in_u0() {
                        return None;
                    }
                }
                Some(4)
            }
        }
    }

    async fn control(&mut self, port: u8, addr: u8, mps0: u16, setup: [u8; 8], out: &[u8]) -> Result<Vec<u8>, UsbErr> {
        let route = self.routes[usize::from(port) - 1];
        match &mut self.slots[usize::from(port) - 1] {
            Slot::Empty => Err(UsbErr::Timeout),
            Slot::Hub { hub } => hub.control(route, addr, mps0, setup, out).await,
            Slot::U2 { host, .. } => {
                host.addr = addr;
                host.mps0 = usize::from(mps0).max(8);
                let s = Setup::parse(&setup).ok_or(UsbErr::Protocol("setup".into()))?;
                let r = host.control(s, out).await.map_err(UsbErr::from);
                if r.is_ok() && setup[0] == 0 && setup[1] == 5 {
                    // SET_ADDRESS recovery interval (USB 2.0 9.2.6.3)
                    host.run(2_100_000_000).await;
                    host.addr = setup[2];
                }
                r
            }
            Slot::U3 { bench, .. } => {
                bench.host.addr = addr;
                bench.host.jobs.push_back(Job::Control { setup, out: out.to_vec() });
                bench.host.stats.got_descriptor.clear();
                if !usb3_run(bench, 8_000_000) {
                    return Err(UsbErr::Timeout);
                }
                if let Some(f) = &bench.host.stats.failed {
                    return Err(if f.contains("stall") || f.contains("STALL") { UsbErr::Stall } else { UsbErr::Protocol(f.clone()) });
                }
                if setup[0] & 0x80 != 0 { Ok(bench.host.stats.got_descriptor.clone()) } else { Ok(Vec::new()) }
            }
        }
    }

    fn configure(&mut self, port: u8, eps: &[(u8, Kind, u16, u8)]) {
        let route = self.routes[usize::from(port) - 1];
        let descs: Vec<EpDesc> = eps
            .iter()
            .filter_map(|&(a, k, m, i)| {
                let ty = match k {
                    Kind::Control => return None,
                    Kind::Isoch => EpType::Isochronous,
                    Kind::Bulk => EpType::Bulk,
                    Kind::Interrupt => EpType::Interrupt,
                };
                Some(EpDesc { address: a, ty, max_packet: m, interval: i })
            })
            .collect();
        match &mut self.slots[usize::from(port) - 1] {
            Slot::U2 { host, .. } => host.endpoints = descs,
            Slot::Hub { hub } => hub.configure(route, descs),
            _ => {}
        }
    }

    async fn out(&mut self, port: u8, addr: u8, ep: u8, kind: Kind, data: &[u8]) -> Result<(), UsbErr> {
        let stall = self.stall_ep == Some(ep);
        let route = self.routes[usize::from(port) - 1];
        match &mut self.slots[usize::from(port) - 1] {
            Slot::Empty => Err(UsbErr::Timeout),
            Slot::Hub { hub } => hub.out(route, addr, ep, kind, data, stall).await,
            Slot::U2 { host, .. } => {
                host.addr = addr;
                if stall {
                    host.set_halt(ep & 0x7f).await.map_err(UsbErr::from)?;
                }
                if kind == Kind::Isoch {
                    host.iso_out(ep, data).await;
                    return Ok(());
                }
                host.bulk_out(ep, data).await.map_err(UsbErr::from)
            }
            Slot::U3 { bench, fifo } => {
                bench.host.addr = addr;
                bench.host.jobs.push_back(Job::BulkOut(data.to_vec()));
                if !usb3_run(bench, 8_000_000) || bench.host.stats.failed.is_some() {
                    return Err(UsbErr::Timeout);
                }
                fifo.extend_from_slice(data);
                Ok(())
            }
        }
    }

    async fn input(&mut self, port: u8, addr: u8, ep: u8, kind: Kind, max: usize) -> Result<Vec<u8>, UsbErr> {
        let route = self.routes[usize::from(port) - 1];
        match &mut self.slots[usize::from(port) - 1] {
            Slot::Empty => Err(UsbErr::Timeout),
            Slot::Hub { hub } => hub.input(route, addr, ep, kind, max).await,
            Slot::U2 { host, .. } => {
                host.addr = addr;
                match kind {
                    Kind::Interrupt => host.interrupt_in(ep).await.map_err(UsbErr::from),
                    Kind::Isoch => host.iso_in(ep).await.ok_or(UsbErr::Timeout),
                    _ => host.bulk_in(ep, max).await.map_err(UsbErr::from),
                }
            }
            Slot::U3 { bench, fifo } => {
                if fifo.is_empty() {
                    return Err(UsbErr::Nak);
                }
                bench.host.addr = addr;
                let expect: Vec<u8> = std::mem::take(fifo);
                bench.host.jobs.push_back(Job::BulkIn { expect: expect.clone() });
                if !usb3_run(bench, 8_000_000) || bench.host.stats.failed.is_some() {
                    return Err(UsbErr::Timeout);
                }
                Ok(expect)
            }
        }
    }

    fn set_stall(&mut self, ep: Option<u8>) {
        self.stall_ep = ep;
    }

    fn set_route(&mut self, port: u8, route: u32) {
        self.routes[usize::from(port) - 1] = route;
    }

    fn clear_toggle(&mut self, port: u8, ep: u8) {
        let route = self.routes[usize::from(port) - 1];
        match &mut self.slots[usize::from(port) - 1] {
            Slot::U2 { host, .. } => host.clear_toggle(ep),
            Slot::Hub { hub } => hub.clear_toggle(route, ep),
            _ => {}
        }
    }
}

/// A high-speed hub (USB 2.0 chapter 11) at transfer level: it answers its own standard and hub class requests, and routes everything
/// whose Route String names a downstream port to the function behind that port. Defined here: two downstream ports, a full-speed
/// bulk-loopback function on port 1, single TT (bDeviceProtocol 1), port reset completes at once.
pub struct HubDev {
    addr: u8,
    cfg: u8,
    ports: Vec<HubPort>,
}

struct HubPort {
    dev: Option<Box<U2Host<LineBus>>>,
    powered: bool,
    enabled: bool,
    reset_done: bool,
    conn_changed: bool,
}

impl HubDev {
    const DESC_DEV: [u8; 18] = [18, 1, 0, 2, 9, 0, 1, 64, 0x6b, 0x1d, 0x02, 0x00, 0x00, 0x01, 1, 2, 0, 1];
    const DESC_CFG: [u8; 25] = [9, 2, 25, 0, 1, 1, 0, 0xe0, 1, 9, 4, 0, 0, 1, 9, 0, 0, 0, 7, 5, 0x81, 3, 1, 0, 12];
    const DESC_HUB: [u8; 9] = [9, 0x29, 2, 0, 0, 1, 0, 0, 0xff];

    pub fn new() -> HubDev {
        let mut ports = vec![HubPort { dev: None, powered: false, enabled: false, reset_done: false, conn_changed: false }, HubPort { dev: None, powered: false, enabled: false, reset_done: false, conn_changed: false }];
        let cfg = HostCfg { hs_capable: false, nak_limit: 6, ..HostCfg::default() };
        ports[0].dev = Some(Box::new(U2Host::new(LineBus::new(Device::bulk_loopback(false), DevKind::Fs), cfg)));
        HubDev { addr: 0, cfg: 0, ports }
    }

    fn port_of(route: u32) -> Option<usize> {
        let n = (route & 0xf) as usize;
        (1..=2).contains(&n).then(|| n - 1)
    }

    async fn control(&mut self, route: u32, addr: u8, mps0: u16, setup: [u8; 8], out: &[u8]) -> Result<Vec<u8>, UsbErr> {
        if route != 0 {
            let i = Self::port_of(route).ok_or(UsbErr::Timeout)?;
            let p = &mut self.ports[i];
            if !p.enabled {
                return Err(UsbErr::Timeout);
            }
            let host = p.dev.as_mut().ok_or(UsbErr::Timeout)?;
            host.addr = addr;
            host.mps0 = usize::from(mps0).max(8);
            let s = Setup::parse(&setup).ok_or(UsbErr::Protocol("setup".into()))?;
            let r = host.control(s, out).await.map_err(UsbErr::from);
            if r.is_ok() && setup[0] == 0 && setup[1] == 5 {
                host.run(2_100_000_000).await;
                host.addr = setup[2];
            }
            return r;
        }
        let (bm, rq, wv, wi) = (setup[0], setup[1], u16::from_le_bytes([setup[2], setup[3]]), usize::from(u16::from_le_bytes([setup[4], setup[5]])));
        let wl = usize::from(u16::from_le_bytes([setup[6], setup[7]]));
        let cut = |d: &[u8]| d[..d.len().min(wl)].to_vec();
        match (bm, rq) {
            (0x80, 6) => match wv >> 8 {
                1 => Ok(cut(&Self::DESC_DEV)),
                2 => Ok(cut(&Self::DESC_CFG)),
                _ => Err(UsbErr::Stall),
            },
            (0xa0, 6) if wv >> 8 == 0x29 => Ok(cut(&Self::DESC_HUB)),
            (0x00, 5) => {
                self.addr = setup[2];
                Ok(Vec::new())
            }
            (0x00, 9) => {
                self.cfg = setup[2];
                Ok(Vec::new())
            }
            (0x01, 11) => Ok(Vec::new()),
            (0xa0, 0) => Ok(cut(&[0; 4])),
            (0xa3, 0) => {
                let p = self.ports.get(wi.wrapping_sub(1)).ok_or(UsbErr::Stall)?;
                let st: u16 = u16::from(p.dev.is_some() && p.powered) | u16::from(p.enabled) << 1 | u16::from(p.powered) << 8;
                let ch: u16 = u16::from(p.conn_changed) | u16::from(p.reset_done) << 4;
                let mut v = st.to_le_bytes().to_vec();
                v.extend_from_slice(&ch.to_le_bytes());
                Ok(cut(&v))
            }
            (0x23, 3) | (0x23, 1) => {
                let set = rq == 3;
                let n = wi.wrapping_sub(1);
                if n >= self.ports.len() {
                    return Err(UsbErr::Stall);
                }
                match (wv, set) {
                    (8, true) => {
                        self.ports[n].powered = true;
                        self.ports[n].conn_changed = self.ports[n].dev.is_some();
                    }
                    (8, false) => self.ports[n].powered = false,
                    (4, true) => {
                        let p = &mut self.ports[n];
                        if let Some(h) = p.dev.as_mut() {
                            let _ = h.reset().await;
                            h.start_sof().await;
                            h.run(10_100_000_000).await;
                            h.addr = 0;
                            h.mps0 = 8;
                            p.enabled = true;
                        }
                        p.reset_done = true;
                    }
                    (1, false) => self.ports[n].enabled = false,
                    (16, false) => self.ports[n].conn_changed = false,
                    (20, false) => self.ports[n].reset_done = false,
                    _ => return Err(UsbErr::Stall),
                }
                Ok(Vec::new())
            }
            _ => Err(UsbErr::Stall),
        }
    }

    async fn out(&mut self, route: u32, addr: u8, ep: u8, kind: Kind, data: &[u8], stall: bool) -> Result<(), UsbErr> {
        let i = Self::port_of(route).ok_or(UsbErr::Timeout)?;
        let host = self.ports[i].dev.as_mut().ok_or(UsbErr::Timeout)?;
        host.addr = addr;
        if stall {
            host.set_halt(ep & 0x7f).await.map_err(UsbErr::from)?;
        }
        if kind == Kind::Isoch {
            host.iso_out(ep, data).await;
            return Ok(());
        }
        host.bulk_out(ep, data).await.map_err(UsbErr::from)
    }

    async fn input(&mut self, route: u32, addr: u8, ep: u8, kind: Kind, max: usize) -> Result<Vec<u8>, UsbErr> {
        let Some(i) = Self::port_of(route) else {
            // the hub's own status change endpoint: nothing changed
            return Err(UsbErr::Nak);
        };
        let host = self.ports[i].dev.as_mut().ok_or(UsbErr::Timeout)?;
        host.addr = addr;
        match kind {
            Kind::Interrupt => host.interrupt_in(ep).await.map_err(UsbErr::from),
            Kind::Isoch => host.iso_in(ep).await.ok_or(UsbErr::Timeout),
            _ => host.bulk_in(ep, max).await.map_err(UsbErr::from),
        }
    }

    fn configure(&mut self, route: u32, eps: Vec<EpDesc>) {
        if let Some(i) = Self::port_of(route) {
            if let Some(h) = self.ports[i].dev.as_mut() {
                h.endpoints = eps;
            }
        }
    }

    fn clear_toggle(&mut self, route: u32, ep: u8) {
        if let Some(i) = Self::port_of(route) {
            if let Some(h) = self.ports[i].dev.as_mut() {
                h.clear_toggle(ep);
            }
        }
    }
}

impl Default for HubDev {
    fn default() -> HubDev {
        HubDev::new()
    }
}
