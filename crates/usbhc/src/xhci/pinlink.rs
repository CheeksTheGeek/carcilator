// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The pin-level USB side of the xHCI model: a root port whose bus is not a transfer-level model but a link that crosses real pins (a UTMI PHY in
//! front of an RTL device controller, or a PIPE PHY in front of an RTL USB 3 device). The xHC's USB backend ([`PinHub`]) hands each bus request
//! (reset, control transfer, bulk / interrupt / isochronous transaction) to the link through a mailbox ([`Mail`]); the foreign module that owns the pins
//! (`usbhc_carc::UtmiLink`, `usbhc_carc::PipeLink`) serves the mailbox from its host program, one clock at a time, so the request is a future that stays
//! pending while the packets travel over the pins. Rules reported by the checkers on the pins ([`pin_rules`]) are merged into the run's rule list.

use super::backend::{Kind, LinkPm, UsbBackend, UsbErr};
use std::collections::BTreeSet;
use std::future::poll_fn;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use usb::bus::Bus;
use usb::desc::{EpDesc, EpType, Setup};
use usb::host::Host as U2Host;
use usb::line::Speed;

/// One request of the xHC to the bus of a root port.
#[derive(Clone, Debug)]
pub enum Req {
    Reset { warm: bool },
    Control { addr: u8, mps0: u16, setup: [u8; 8], out: Vec<u8> },
    Out { addr: u8, ep: u8, kind: Kind, data: Vec<u8>, stall: bool },
    In { addr: u8, ep: u8, kind: Kind, max: usize },
    ClearToggle(u8),
    Configure(Vec<(u8, Kind, u16, u8)>),
    /// Link power management: LGO_Ux and the exit handshake on the pins of a SuperSpeed link.
    Pm(LinkPm),
}

/// The answer of the link.
#[derive(Clone, Debug)]
pub enum Resp {
    Speed(Option<u8>),
    Data(Vec<u8>),
    Unit,
    Err(UsbErr),
}

#[derive(Default)]
pub struct Mail {
    /// Requests in order (the endpoint list and the toggle reset are settings that are not answered; every other request is).
    pub reqs: std::collections::VecDeque<Req>,
    pub resp: Option<Resp>,
}

/// A mailbox shared by the xHC's backend and the link's host program.
pub type Link = Arc<Mutex<Mail>>;

static REGISTRY: Mutex<Vec<(u8, Link)>> = Mutex::new(Vec::new());
static RULES: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
/// Low power state transitions the SuperSpeed link has completed on its pins: [exits to U0, entries of U1, U2, U3].
static PM_DONE: [AtomicU32; 4] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];

/// The link completed a transition: `ux` 1, 2, 3 an entry of that state (LGO_Ux answered by LAU, the PHY in the state), 0 an exit to U0 (the LFPS handshake and Recovery).
pub fn note_pm(ux: u8) {
    PM_DONE[usize::from(ux.min(3))].fetch_add(1, Ordering::Relaxed);
}

/// `[exits, U1 entries, U2 entries, U3 entries]` completed on the pins of the links so far.
pub fn pm_done() -> [u32; 4] {
    [0, 1, 2, 3].map(|i| PM_DONE[i].load(Ordering::Relaxed))
}

/// The mailbox of root port `port` (created on first use; the xHCI foreign module and the link's foreign module find each other by port).
pub fn link(port: u8) -> Link {
    let mut r = REGISTRY.lock().unwrap();
    if let Some((_, l)) = r.iter().find(|(p, _)| *p == port) {
        return l.clone();
    }
    let l: Link = Arc::new(Mutex::new(Mail::default()));
    r.push((port, l.clone()));
    l
}

/// A rule the checkers on the pins of a link reported (merged into the run's rule line).
pub fn report_rule(id: &str) {
    RULES.lock().unwrap().insert(id.to_string());
}

/// The rule IDs reported so far by the checkers on the pins.
pub fn pin_rules() -> Vec<String> {
    RULES.lock().unwrap().iter().cloned().collect()
}

/// The USB backend of the xHCI model with some root ports on pin-level links and the rest on `inner` (the transfer-level models).
pub struct PinHub<U: UsbBackend> {
    pub inner: U,
    /// The endpoint the device STALLs (the test hook of the xHC model).
    pub stall_ep: Option<u8>,
    /// Per root port (index = port - 1): the link and the speed ID of the device behind it.
    pub pins: Vec<Option<(Link, u8)>>,
}

async fn ask(l: &Link, r: Req) -> Resp {
    {
        let mut m = l.lock().unwrap();
        m.resp = None;
        m.reqs.push_back(r);
    }
    poll_fn(|_| match l.lock().unwrap().resp.take() {
        Some(r) => Poll::Ready(r),
        None => Poll::Pending,
    })
    .await
}

impl<U: UsbBackend> PinHub<U> {
    fn pin(&self, port: u8) -> Option<&Link> {
        self.pins.get(usize::from(port) - 1).and_then(|p| p.as_ref()).map(|p| &p.0)
    }
}

impl<U: UsbBackend> UsbBackend for PinHub<U> {
    fn attached(&self, port: u8) -> Option<u8> {
        match self.pins.get(usize::from(port) - 1).and_then(|p| p.as_ref()) {
            Some((_, s)) => Some(*s),
            None => self.inner.attached(port),
        }
    }

    async fn reset(&mut self, port: u8, warm: bool) -> Option<u8> {
        match self.pin(port).cloned() {
            Some(l) => match ask(&l, Req::Reset { warm }).await {
                Resp::Speed(s) => s,
                _ => None,
            },
            None => self.inner.reset(port, warm).await,
        }
    }

    async fn control(&mut self, port: u8, addr: u8, mps0: u16, setup: [u8; 8], out: &[u8]) -> Result<Vec<u8>, UsbErr> {
        match self.pin(port).cloned() {
            Some(l) => match ask(&l, Req::Control { addr, mps0, setup, out: out.to_vec() }).await {
                Resp::Data(d) => Ok(d),
                Resp::Unit => Ok(Vec::new()),
                Resp::Err(e) => Err(e),
                Resp::Speed(_) => Err(UsbErr::Protocol("bad answer".into())),
            },
            None => self.inner.control(port, addr, mps0, setup, out).await,
        }
    }

    fn configure(&mut self, port: u8, eps: &[(u8, Kind, u16, u8)]) {
        match self.pin(port).cloned() {
            Some(l) => {
                // the endpoint list is a plain setting of the link's host, applied in order before the next request
                l.lock().unwrap().reqs.push_back(Req::Configure(eps.to_vec()));
            }
            None => self.inner.configure(port, eps),
        }
    }

    async fn out(&mut self, port: u8, addr: u8, ep: u8, kind: Kind, data: &[u8]) -> Result<(), UsbErr> {
        let stall = self.stall_ep == Some(ep);
        match self.pin(port).cloned() {
            Some(l) => match ask(&l, Req::Out { addr, ep, kind, data: data.to_vec(), stall }).await {
                Resp::Err(e) => Err(e),
                _ => Ok(()),
            },
            None => self.inner.out(port, addr, ep, kind, data).await,
        }
    }

    async fn input(&mut self, port: u8, addr: u8, ep: u8, kind: Kind, max: usize) -> Result<Vec<u8>, UsbErr> {
        match self.pin(port).cloned() {
            Some(l) => match ask(&l, Req::In { addr, ep, kind, max }).await {
                Resp::Data(d) => Ok(d),
                Resp::Err(e) => Err(e),
                _ => Ok(Vec::new()),
            },
            None => self.inner.input(port, addr, ep, kind, max).await,
        }
    }

    fn clear_toggle(&mut self, port: u8, ep: u8) {
        match self.pin(port).cloned() {
            Some(l) => {
                l.lock().unwrap().reqs.push_back(Req::ClearToggle(ep));
            }
            None => self.inner.clear_toggle(port, ep),
        }
    }

    fn pm_pins(&self, port: u8) -> bool {
        self.pin(port).is_some() || self.inner.pm_pins(port)
    }

    async fn link_pm(&mut self, port: u8, req: LinkPm) -> bool {
        match self.pin(port).cloned() {
            Some(l) => !matches!(ask(&l, Req::Pm(req)).await, Resp::Err(_)),
            None => self.inner.link_pm(port, req).await,
        }
    }

    fn set_stall(&mut self, ep: Option<u8>) {
        self.stall_ep = ep;
        self.inner.set_stall(ep);
    }

    fn set_route(&mut self, port: u8, route: u32) {
        self.inner.set_route(port, route);
    }
}

/// The host program of a UTMI link: serves the mailbox with the USB 2.0 host model over the PHY's pins.
pub async fn serve_u2<B: Bus>(host: &mut U2Host<B>, link: &Link) -> ! {
    let mut awake = false;
    loop {
        let next = link.lock().unwrap().reqs.pop_front();
        let Some(req) = next else {
            if awake {
                // between requests the host keeps the bus alive: SOFs at the frame / microframe rate (USB 2.0 8.4.3.1), polled a quarter of a microframe at a time
                host.run(31_250_000).await;
            } else {
                let mut first = true;
                poll_fn(|_| if std::mem::replace(&mut first, false) { Poll::Pending } else { Poll::Ready(()) }).await;
            }
            continue;
        };
        let resp = match req {
            Req::Reset { .. } => {
                let sp = host.reset().await;
                host.start_sof().await;
                // reset recovery interval TRSTRCY 10 ms (USB 2.0 7.1.7.5)
                host.run(10_100_000_000).await;
                awake = true;
                host.addr = 0;
                host.mps0 = if sp == Speed::Hs { 64 } else { 8 };
                Resp::Speed(Some(if sp == Speed::Hs { 3 } else { 1 }))
            }
            Req::Control { addr, mps0, setup, out } => {
                host.addr = addr;
                host.mps0 = usize::from(mps0).max(8);
                match Setup::parse(&setup) {
                    None => Resp::Err(UsbErr::Protocol("setup".into())),
                    Some(s) => match host.control(s, &out).await {
                        Ok(d) => {
                            if setup[0] == 0 && setup[1] == 5 {
                                // SET_ADDRESS recovery interval (USB 2.0 9.2.6.3)
                                host.run(2_100_000_000).await;
                                host.addr = setup[2];
                            }
                            Resp::Data(d)
                        }
                        Err(e) => Resp::Err(UsbErr::from(e)),
                    },
                }
            }
            Req::Out { addr, ep, kind, data, stall } => {
                host.addr = addr;
                let r = async {
                    if stall {
                        host.set_halt(ep & 0x7f).await?;
                    }
                    if kind == Kind::Isoch {
                        host.iso_out(ep, &data).await;
                        return Ok(());
                    }
                    host.bulk_out(ep, &data).await
                }
                .await;
                match r {
                    Ok(()) => Resp::Unit,
                    Err(e) => Resp::Err(UsbErr::from(e)),
                }
            }
            Req::In { addr, ep, kind, max } => {
                host.addr = addr;
                let r = match kind {
                    Kind::Interrupt => host.interrupt_in(ep).await.map_err(UsbErr::from),
                    Kind::Isoch => host.iso_in(ep).await.ok_or(UsbErr::Timeout),
                    _ => host.bulk_in(ep, max).await.map_err(UsbErr::from),
                };
                match r {
                    Ok(d) => Resp::Data(d),
                    Err(e) => Resp::Err(e),
                }
            }
            Req::ClearToggle(ep) => {
                host.clear_toggle(ep);
                Resp::Unit
            }
            // power management is a SuperSpeed link's business (a USB 2 port's L1 and suspend stay at the transfer level)
            Req::Pm(_) => Resp::Unit,
            Req::Configure(eps) => {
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
                // no answer: the xHC does not wait for one
                continue;
            }
        };
        link.lock().unwrap().resp = Some(resp);
    }
}
