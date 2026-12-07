// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A Domain of Router models wired by direct links (the "direct" implementation of the stream interface in `iface.rs`): fixed zero latency, packets delivered in the order
//! the transmitter sends them, the whole wire history recorded as `Wire` entries so the rule checker (`chk.rs`) can judge it exactly as it judges a Carcilator run.

use crate::ctrl::Ctrl;
use crate::router::{MS, Ps, Router, RouterSpec, US};
use crate::tlp::Tlp;

/// Direction of a packet on a Link: `Down` leaves the Downstream Facing Port (towards the Device Router), `Up` leaves the Upstream Facing Port.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dir {
    Down,
    Up,
}

/// One packet seen on a Link.
#[derive(Clone, Debug)]
pub struct Wire {
    pub t: Ps,
    pub link: usize,
    pub dir: Dir,
    pub dws: Vec<u32>,
}

/// A Link between two Lane 0 Adapters: `(router, adapter)` of the downstream facing end and of the upstream facing end.
#[derive(Clone, Copy, Debug)]
pub struct Link {
    pub down: (usize, u8),
    pub up: (usize, u8),
    pub connected: bool,
}

/// What a `Carrier` sees of the Domain when it moves packets: the Routers, the Links, the wire history and the Link up / down log.
pub struct CarryCtx<'a> {
    pub routers: &'a mut [Router],
    pub links: &'a [Link],
    pub wire: &'a mut Vec<Wire>,
    pub link_log: &'a mut Vec<(Ps, usize, bool)>,
    /// Transmitter of `(link, dir)` entered (true) or left (false) a Low Power state, for the checker's `low_power`.
    pub lp_log: &'a mut Vec<(Ps, usize, Dir, bool)>,
}

/// An alternative to the direct links of the Domain: something that moves the packets of every Link up to time `now`, for instance the Logical Layer (`usb4-int`). With a Carrier
/// installed (`Domain::carrier`) `Domain::tick` does not move packets itself; the Carrier pulls them from the Routers (`Router::poll_tx`), delivers them (`Router::rx_dws`), raises
/// the Link events and records every packet on `wire`. Without one nothing changes.
pub trait Carrier: Send {
    fn carry(&mut self, ctx: &mut CarryCtx<'_>, now: Ps);
}

/// The Domain: Router 0 is the Host Router.
pub struct Domain {
    pub routers: Vec<Router>,
    pub links: Vec<Link>,
    pub now: Ps,
    /// Every packet that crossed a Link, in order.
    pub wire: Vec<Wire>,
    /// Time of one simulation step.
    pub step: Ps,
    /// Control Packets that reached the Connection Manager through the Host Interface Adapter.
    pub cm_rx: Vec<(Ps, Tlp)>,
    /// Every Control Packet at the boundary to the Connection Manager (`Down`: from it, `Up`: to it) and Link up / down events, for the checker.
    pub hi_log: Vec<(Ps, Dir, Vec<u32>)>,
    pub link_log: Vec<(Ps, usize, bool)>,
    /// Low power transitions of the transmitters (`CarryCtx::lp_log`).
    pub lp_log: Vec<(Ps, usize, Dir, bool)>,
    /// PCIe Wake events injected at the Upstream PCIe Adapter of a Router: (time, TopologyID).
    pub wake_log: Vec<(Ps, u64)>,
    /// What the DPTX behind a DP IN Adapter did: (time, TopologyID, Adapter Number, event).
    pub dptx_log: Vec<(Ps, u64, u8, crate::chk_ext::DptxEvent)>,
    /// Fault injection: flip these header bits (mask) of the next `n` packets sent by `(router, adapter)`.
    pub corrupt: Option<(usize, u8, u32, u32)>,
    /// Drop the next `n` packets sent by `(router, adapter)` when the HopID is `hop` (a lost packet, to exercise credit sync).
    pub lose: Option<(usize, u8, u8, u32)>,
    /// Moves the packets instead of the direct links (see `Carrier`).
    pub carrier: Option<Box<dyn Carrier>>,
}

impl Domain {
    pub fn new(host: RouterSpec) -> Domain {
        let mut host = host;
        host.host = true;
        Domain { routers: vec![Router::new(host)], links: vec![], now: 0, wire: vec![], step: US, cm_rx: vec![], hi_log: vec![], link_log: vec![], lp_log: vec![], wake_log: vec![], dptx_log: vec![], corrupt: None, lose: None, carrier: None }
    }

    /// Like `plug`, for a Domain with a `Carrier`: the Link exists but reaches CL0 only when the Carrier says so (it raises the Link events itself).
    pub fn plug_carried(&mut self, parent: usize, dfp: u8, spec: RouterSpec) -> usize {
        let idx = self.routers.len();
        let mut spec = spec;
        spec.host = false;
        self.routers.push(Router::new(spec));
        let up = self.routers[idx].upstream;
        self.links.push(Link { down: (parent, dfp), up: (idx, up), connected: true });
        idx
    }

    /// Plug a Device Router into Lane 0 Adapter `dfp` (an Adapter Number) of Router `parent`; returns its index. The Link reaches CL0 in both Routers.
    pub fn plug(&mut self, parent: usize, dfp: u8, spec: RouterSpec) -> usize {
        let idx = self.routers.len();
        let mut spec = spec;
        spec.host = false;
        self.routers.push(Router::new(spec));
        let up = self.routers[idx].upstream;
        let lid = self.links.len();
        self.links.push(Link { down: (parent, dfp), up: (idx, up), connected: true });
        self.link_log.push((self.now, lid, true));
        let now = self.now;
        self.routers[idx].link_event(up, true, now);
        self.routers[parent].link_event(dfp, true, now);
        idx
    }

    /// Unplug the Router behind link `lid`.
    pub fn unplug(&mut self, lid: usize) {
        let l = self.links[lid];
        self.links[lid].connected = false;
        self.link_log.push((self.now, lid, false));
        let now = self.now;
        self.routers[l.up.0].link_event(l.up.1, false, now);
        self.routers[l.down.0].link_event(l.down.1, false, now);
    }

    /// The Link that has Lane 0 Adapter `adp` of `router` as its downstream end.
    pub fn link_of_dfp(&self, router: usize, adp: u8) -> Option<usize> {
        self.links.iter().position(|l| l.connected && l.down == (router, adp))
    }

    /// Run one step: tick every Router, move packets over the Links until nothing is left to send.
    pub fn tick(&mut self) {
        self.now += self.step;
        let now = self.now;
        for r in self.routers.iter_mut() {
            r.tick(now);
        }
        if let Some(mut c) = self.carrier.take() {
            c.carry(&mut CarryCtx { routers: &mut self.routers, links: &self.links, wire: &mut self.wire, link_log: &mut self.link_log, lp_log: &mut self.lp_log }, now);
            self.carrier = Some(c);
            for r in self.routers.iter_mut() {
                r.drain_local(now);
            }
        }
        for _ in 0..if self.carrier.is_some() { 0 } else { 2000 } {
            let mut moved = false;
            for li in 0..self.links.len() {
                if !self.links[li].connected {
                    continue;
                }
                let l = self.links[li];
                for dir in [Dir::Down, Dir::Up] {
                    let (src, dst) = if dir == Dir::Down { (l.down, l.up) } else { (l.up, l.down) };
                    if let Some(t) = self.routers[src.0].poll_tx(src.1, now) {
                        let mut dws = t.to_dws();
                        if let Some((r, a, mask, n)) = self.corrupt
                            && r == src.0
                            && a == src.1
                            && n > 0
                        {
                            dws[0] ^= mask;
                            self.corrupt = Some((r, a, mask, n - 1));
                        }
                        let lost = match self.lose {
                            Some((r, a, h, n)) if r == src.0 && a == src.1 && t.hop == h && n > 0 && !t.supp && t.hop >= 8 => {
                                self.lose = Some((r, a, h, n - 1));
                                true
                            }
                            _ => false,
                        };
                        self.wire.push(Wire { t: now, link: li, dir, dws: dws.clone() });
                        if !lost {
                            self.routers[dst.0].rx_dws(dst.1, &dws, now);
                        }
                        moved = true;
                    }
                }
            }
            for r in self.routers.iter_mut() {
                r.drain_local(now);
            }
            if !moved {
                break;
            }
        }
        // Control Packets for the Connection Manager
        let up = self.routers[0].upstream;
        let _ = up;
        for t in self.routers[0].host_take() {
            self.hi_log.push((now, Dir::Up, t.to_dws()));
            self.cm_rx.push((now, t));
        }
    }

    pub fn run_for(&mut self, d: Ps) {
        let end = self.now + d;
        while self.now < end {
            self.tick();
        }
    }

    /// The DPTX behind DP IN Adapter `adp` of Router `router` enables DP BW Allocation Mode.
    pub fn dptx_enable(&mut self, router: usize, adp: u8) {
        let topo = self.routers[router].topo();
        self.dptx_log.push((self.now, topo, adp, crate::chk_ext::DptxEvent::Enable));
        self.routers[router].dptx_enable(adp);
    }

    /// The DPTX behind DP IN Adapter `adp` of Router `router` writes REQUESTED_BW.
    pub fn dptx_request(&mut self, router: usize, adp: u8, units: u8) {
        let topo = self.routers[router].topo();
        self.dptx_log.push((self.now, topo, adp, crate::chk_ext::DptxEvent::Request(units)));
        self.routers[router].dptx_request(adp, units);
    }

    /// A PCIe Wake event from the PCIe device behind Router `router`.
    pub fn pcie_wake(&mut self, router: usize) {
        let topo = self.routers[router].topo();
        self.wake_log.push((self.now, topo));
        self.routers[router].pcie_wake();
    }

    /// The Connection Manager sends a Control Packet into the Host Interface Adapter of the Host Router.
    pub fn cm_send(&mut self, c: &Ctrl) {
        let up = self.routers[0].upstream;
        let now = self.now;
        self.hi_log.push((now, Dir::Down, c.to_tlp().to_dws()));
        self.routers[0].inject(up, c.to_tlp(), now);
    }

    /// Run until a Control Packet reaches the Connection Manager or `timeout` passes.
    pub fn cm_wait(&mut self, timeout: Ps) -> Option<Tlp> {
        let end = self.now + timeout;
        loop {
            if !self.cm_rx.is_empty() {
                return Some(self.cm_rx.remove(0).1);
            }
            if self.now >= end {
                return None;
            }
            self.tick();
        }
    }
}

/// 10 ms: the Connection Manager timeout for a Control Packet within a Domain recommended by 6.4.4.
pub const CM_TIMEOUT: Ps = 10 * MS;

impl Domain {
    /// Feed everything this Domain did to a checker, in time order.
    pub fn replay(&self, chk: &mut crate::chk::Checker) {
        enum E<'a> {
            Link(usize, bool),
            Lp(usize, Dir, bool),
            Wire(&'a Wire),
            Hi(Dir, &'a [u32]),
            Wake(u64),
            Dptx(u64, u8, crate::chk_ext::DptxEvent),
        }
        let mut ev: Vec<(Ps, u8, E)> = vec![];
        for (t, l, up) in &self.link_log {
            ev.push((*t, 0, E::Link(*l, *up)));
        }
        for (t, l, d, on) in &self.lp_log {
            ev.push((*t, 0, E::Lp(*l, *d, *on)));
        }
        for w in &self.wire {
            ev.push((w.t, 1, E::Wire(w)));
        }
        for (t, d, w) in &self.hi_log {
            ev.push((*t, 2, E::Hi(*d, w)));
        }
        for (t, topo) in &self.wake_log {
            ev.push((*t, 3, E::Wake(*topo)));
        }
        for (t, topo, a, e) in &self.dptx_log {
            ev.push((*t, 3, E::Dptx(*topo, *a, *e)));
        }
        ev.sort_by_key(|e| (e.0, e.1));
        for (t, _, e) in ev {
            match e {
                E::Link(l, up) => chk.link_active(t, l, up),
                E::Lp(l, d, on) => chk.low_power(t, l, d, on),
                E::Wire(w) => chk.pkt(t, w.link, w.dir, &w.dws),
                E::Hi(d, w) => chk.hi(t, d, w),
                E::Wake(topo) => chk.wake_event(t, topo),
                E::Dptx(topo, a, e) => chk.dptx_event(t, topo, a, e),
            }
        }
        chk.finish(self.now);
    }
}
