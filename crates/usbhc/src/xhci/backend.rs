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
}

enum Slot {
    Empty,
    U2 { host: Box<U2Host<LineBus>>, started: bool },
    U3 { bench: Box<Bench>, fifo: Vec<u8> },
}

/// The root hub: one slot per root port.
pub struct RootHub {
    slots: Vec<Slot>,
    plug: Vec<Option<Plug>>,
    /// Device defects for the negative runs of the controller rules (set before the transfer).
    pub stall_ep: Option<u8>,
}

impl RootHub {
    pub fn new(ports: usize) -> RootHub {
        RootHub { slots: (0..ports).map(|_| Slot::Empty).collect(), plug: vec![None; ports], stall_ep: None }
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
        }
    }

    async fn reset(&mut self, port: u8, _warm: bool) -> Option<u8> {
        match &mut self.slots[usize::from(port) - 1] {
            Slot::Empty => None,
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
        match &mut self.slots[usize::from(port) - 1] {
            Slot::Empty => Err(UsbErr::Timeout),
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
        if let Slot::U2 { host, .. } = &mut self.slots[usize::from(port) - 1] {
            host.endpoints = eps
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
        }
    }

    async fn out(&mut self, port: u8, addr: u8, ep: u8, kind: Kind, data: &[u8]) -> Result<(), UsbErr> {
        let stall = self.stall_ep == Some(ep);
        match &mut self.slots[usize::from(port) - 1] {
            Slot::Empty => Err(UsbErr::Timeout),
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
        match &mut self.slots[usize::from(port) - 1] {
            Slot::Empty => Err(UsbErr::Timeout),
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

    fn clear_toggle(&mut self, port: u8, ep: u8) {
        if let Slot::U2 { host, .. } = &mut self.slots[usize::from(port) - 1] {
            host.clear_toggle(ep);
        }
    }
}
