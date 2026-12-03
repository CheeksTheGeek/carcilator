// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Transport / Router layer (`usb4`) over the Logical Layer (`usb4-ll`).
//!
//! * `LlEnd` is the adapter between the two interfaces: it drives one `usb4-ll` `Port` as a `usb4::iface::LogicalPort` and one Transport Layer end (`usb4::iface::TransportPort`,
//!   for a Router `usb4::iface::RouterPort`) through it. The Transport Layer is PULLED (the Port's byte queue is refilled with the next packet only when it runs low, so the Router's
//!   own scheduling and credit accounting decide what goes next; the Logical Layer sends Idle Packets when there is none), the receive side is a byte stream cut into packets by
//!   the header Length field after the Idle Packets of the Logical Layer were dropped.
//! * `LlCarrier` is a `usb4::net::Carrier`: it replaces the direct links of a `Domain` by pairs of `Port`s on a wire, with the Logical Layer checker (`usb4_ll::checker`) observing
//!   both directions of every Link. The Domain's wire log (`Wire`) is recorded when a packet leaves the Transport Layer, so the Transport Layer checker (`usb4::chk`) replays it
//!   exactly as it does for a direct Domain.
//! * `LlNet` builds such a Domain and gives the tests their handles. Nothing of the default behaviour of either layer changes: without a Carrier `Domain` is the direct one.
//!
//! Defined here: a Link end reports a lost Link (Unplug) to its Router only when the Port goes back to Lane Initialization (Phase 1 .. 4), never for a retrain inside Phase 5
//! or a CLx exit; the packet pull is rate limited to once per `POLL_PS` while the Router has nothing to send (an idle Router is asked 10 times per us instead of 150).

pub mod env;

#[path = "../../usb4-carc/src/traffic.rs"]
pub mod traffic;

/// A testbench topology as the traffic generators of `usb4-carc` index it: the local streams of the Protocol Adapters (name, Router index, Adapter Number).
pub struct Topo {
    pub locals: Vec<(&'static str, usize, u8)>,
    pub routers: usize,
    pub links: usize,
}

use std::sync::{Arc, Mutex};
use usb4::iface::{Clx, Gen as TGen, LinkEvent, LinkInfo, LinkState as TLinkState, LogicalPort, LowerRequest, RouterPort, Tsnos, TransportPort};
use usb4::net::{Carrier, CarryCtx, Dir, Domain, Wire};
use usb4::router::{Ps, RouterSpec};
use usb4_ll::checker::{CheckCfg, Checker as LlChecker};
use usb4_ll::line::{AdapterState, Gen, IDLE_PACKET, LinkState, LogicalLayer, Pins};
use usb4_ll::port::{Cfg, Phase, Port};

/// How often an idle Router is asked for a packet (ps).
pub const POLL_PS: u64 = 100_000;
/// The Port's byte queue is refilled when it holds fewer bytes than this.
pub const REFILL_BYTES: usize = 16;
const IDLE_DW: u32 = u32::from_le_bytes(IDLE_PACKET);

/// One Link of the Domain: what both Ports are configured as.
#[derive(Clone, Debug)]
pub struct LinkSpec {
    pub gen4: bool,
    pub rsfec: bool,
    pub lanes: usize,
    pub bonding: bool,
    pub tscale: u64,
    pub cl0s: bool,
    pub cl1: bool,
    pub cl2: bool,
    /// CL0 residency before the Port of either end requests a CLx state (None: never).
    pub clx_delay: Option<u64>,
    /// Time in a low power state after which a Port initiates the exit itself (None: only on a Transport Layer wake or in answer to the partner).
    pub clx_exit_delay: Option<u64>,
    /// `usb4_ll::port::fault` id of the DFP Port / UFP Port.
    pub fault: [u32; 2],
}

impl LinkSpec {
    pub fn gen3() -> LinkSpec {
        LinkSpec { gen4: false, rsfec: true, lanes: 2, bonding: true, tscale: 20, cl0s: false, cl1: false, cl2: false, clx_delay: None, clx_exit_delay: None, fault: [0; 2] }
    }

    pub fn gen4() -> LinkSpec {
        LinkSpec { gen4: true, ..LinkSpec::gen3() }
    }

    fn cfg(&self, dfp: bool) -> Cfg {
        let mut c = Cfg::default();
        c.dfp = dfp;
        c.tscale = self.tscale;
        c.lanes = self.lanes;
        c.gen4 = self.gen4;
        c.cable_gen4 = self.gen4;
        c.rsfec2 = self.rsfec;
        c.rsfec3 = self.rsfec;
        c.ll.lane_bonding = self.bonding;
        c.ll.cl0s_enable = self.cl0s;
        c.ll.cl1_enable = self.cl1;
        c.ll.cl2_enable = self.cl2;
        c.clx_delay = self.clx_delay;
        c.clx_exit_delay = self.clx_exit_delay;
        c.fault = self.fault[if dfp { 0 } else { 1 }];
        c
    }
}

/// One end of a Link: a `Port`, the receive byte stream, and what the Transport Layer was told.
pub struct LlEnd {
    pub port: Port,
    rx: Vec<u8>,
    /// The Transport Layer was told CL0.
    pub up: bool,
    /// Last low power state reported.
    lp: Option<Clx>,
    last_poll: u64,
    dirty: bool,
    /// Requests of the Transport Layer not applied yet (Wake while the Port is not in a low power state yet ...).
    pub requests: Vec<LowerRequest>,
    pub rx_packets: u64,
    pub rx_idles: u64,
    pub tx_packets: u64,
    pub retrain_requests: u32,
    pub wakes: u32,
    pub unplugs: u32,
    /// Entries into a low power state.
    pub lp_entries: u32,
}

impl LogicalPort for LlEnd {
    fn state(&self) -> TLinkState {
        match self.port.lane[0].st {
            AdapterState::Cl0 => TLinkState::Active,
            AdapterState::Cl0s => TLinkState::LowPower(Clx::Cl0s),
            AdapterState::Cl1 => TLinkState::LowPower(Clx::Cl1),
            AdapterState::Cl2 => TLinkState::LowPower(Clx::Cl2),
            _ => TLinkState::Inactive,
        }
    }

    fn info(&self) -> LinkInfo {
        LinkInfo {
            generation: match self.port.gn {
                Gen::G2 => TGen::Gen2,
                Gen::G3 => TGen::Gen3,
                Gen::G4 => TGen::Gen4,
            },
            lanes: self.port.n_lanes().min(3) as u8,
            rs_fec: self.port.rsfec || self.port.gn == Gen::G4,
        }
    }

    /// The Port sends no Time Sync Notification Ordered Set (README usb4-ll section 11): the Local Time stamp point is the time of the call.
    fn tsnos_tx(&mut self, now: Ps, _kind: Tsnos) -> u128 {
        usb4::tmu::ts_of_ps(now)
    }
}

impl LlEnd {
    pub fn new(cfg: Cfg) -> LlEnd {
        LlEnd { port: Port::new(cfg), rx: vec![], up: false, lp: None, last_poll: 0, dirty: true, requests: vec![], rx_packets: 0, rx_idles: 0, tx_packets: 0, retrain_requests: 0, wakes: 0, unplugs: 0, lp_entries: 0 }
    }

    /// The Link state the Port is in, as the Transport Layer sees it.
    pub fn tstate(&self) -> TLinkState {
        self.state()
    }

    fn bytes_of(dws: &[u32]) -> Vec<u8> {
        dws.iter().flat_map(|d| d.to_le_bytes()).collect()
    }

    /// Cut the receive byte stream into packets (Idle Packets dropped).
    fn packets(&mut self) -> Vec<Vec<u32>> {
        let mut out = vec![];
        let mut at = 0;
        loop {
            let rest = &self.rx[at..];
            if rest.len() < 4 {
                break;
            }
            let h = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
            if h == IDLE_DW {
                self.rx_idles += 1;
                at += 4;
                continue;
            }
            let n = 4 + usb4::tlp::Tlp::payload_bytes_of(h);
            if rest.len() < n {
                break;
            }
            out.push(rest[..n].chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect());
            at += n;
        }
        self.rx.drain(..at);
        out
    }

    /// One line unit of the Transport side of this end at time `t`: report the Link state, hand over what the Port received, refill the Port's queue from the Transport Layer, apply
    /// its requests. Returns the packets that left the Transport Layer (for the wire log).
    pub fn pump<T: TransportPort>(&mut self, t: u64, tp: &mut T) -> Vec<Vec<u32>> {
        self.port_events(t, tp);
        let b = self.port.take_rx();
        if !b.is_empty() {
            self.rx.extend(b);
            for p in self.packets() {
                self.rx_packets += 1;
                self.dirty = true;
                tp.rx_push(t, &p);
            }
        }
        let mut sent = vec![];
        if self.up && self.port.link_state() == LinkState::Active {
            while self.port.tl_tx.len() < REFILL_BYTES && (self.dirty || t >= self.last_poll + POLL_PS) {
                match tp.tx_pull(t) {
                    Some(d) => {
                        self.port.tl_tx.extend(Self::bytes_of(&d));
                        self.tx_packets += 1;
                        sent.push(d);
                    }
                    None => {
                        self.last_poll = t;
                        self.dirty = false;
                        break;
                    }
                }
            }
        }
        while let Some(r) = tp.lower_request() {
            self.requests.push(r);
        }
        self.apply_requests();
        sent
    }

    fn port_events<T: TransportPort>(&mut self, t: u64, tp: &mut T) {
        let st = self.state();
        match st {
            TLinkState::Active => {
                if !self.up {
                    self.up = true;
                    self.lp = None;
                    tp.link_event(t, LinkEvent::Cl0(self.info()));
                } else if self.lp.take().is_some() {
                    tp.link_event(t, LinkEvent::State(TLinkState::Active));
                }
            }
            TLinkState::LowPower(k) => {
                if self.lp != Some(k) {
                    self.lp = Some(k);
                    self.lp_entries += 1;
                    tp.link_event(t, LinkEvent::State(st));
                }
            }
            TLinkState::Inactive => {
                // a lost Link: the Port left Phase 5 (Lane Initialization starts over, or a Disconnect)
                if self.up && !matches!(self.port.phase, Phase::Lanes) {
                    self.up = false;
                    self.lp = None;
                    self.unplugs += 1;
                    tp.link_event(t, LinkEvent::Unplug);
                }
            }
        }
        // the Logical Layer events that matter to the Transport Layer
        for e in self.port.drain_events() {
            if let usb4_ll::line::LlEvent::LinkRecovery = e {
                tp.link_event(t, LinkEvent::RecoveryDone);
            }
        }
    }

    fn apply_requests(&mut self) {
        for r in std::mem::take(&mut self.requests) {
            match r {
                LowerRequest::Retrain | LowerRequest::Gen4Recovery => self.retrain_requests += 1,
                LowerRequest::ObjectClx(b) => {
                    self.port.cfg.ll.object_cl1 = b;
                    self.port.cfg.ll.object_cl2 = b;
                }
                LowerRequest::Disconnect => self.port.disconnect(),
                LowerRequest::Wake => {
                    if self.port.link_state() == LinkState::LowPower {
                        self.wakes += 1;
                        self.port.cfg.clx_exit_delay = Some(0);
                    }
                }
            }
        }
    }
}

/// One Link: both ends, the line between them and the Logical Layer checker.
pub struct LlLink {
    pub a: LlEnd,
    pub b: LlEnd,
    t: u64,
    pa: Pins,
    pb: Pins,
    pub chk: LlChecker,
    pub spec: LinkSpec,
    /// `a` and `b` have both reported CL0 (the Link is up for the Transport Layer checker).
    pub up: bool,
    started: bool,
    pub ra: Vec<LowerRequest>,
    pub rb: Vec<LowerRequest>,
}

impl LlLink {
    fn new(spec: &LinkSpec) -> LlLink {
        let (ca, cb) = (spec.cfg(true), spec.cfg(false));
        let cc = CheckCfg { tscale: spec.tscale, a_is_dfp: true, cable_gen3: true, cable_gen4: spec.gen4, cable_asym: false, tol: 2 * 1094, tl_idle_only: false, ..CheckCfg::default() };
        LlLink { a: LlEnd::new(ca), b: LlEnd::new(cb), t: 0, pa: Pins::IDLE, pb: Pins::IDLE, chk: LlChecker::new(cc), spec: spec.clone(), up: false, started: false, ra: vec![], rb: vec![] }
    }

    /// One line unit: both Ports step on the pins of the previous unit, the checker observes what they drive.
    fn step(&mut self) {
        let (pa_prev, pb_prev) = (self.pa, self.pb);
        let na = self.a.port.step(self.t, &pb_prev);
        let nb = self.b.port.step(self.t, &pa_prev);
        self.chk.feed(self.t, &na, &nb);
        self.pa = na;
        self.pb = nb;
        self.chk.feed_arrival(self.t, &self.pb, &self.pa);
        self.t += self.a.port.tick_ps().min(self.b.port.tick_ps());
    }
}

/// The state the carrier shares with the tests (the Domain owns the carrier, so the tests reach the Links through this).
pub struct Shared {
    pub links: Vec<LlLink>,
    pub specs: Vec<LinkSpec>,
}

/// Handle to the carrier's links.
#[derive(Clone)]
pub struct Handle(pub Arc<Mutex<Shared>>);

impl Handle {
    pub fn with<R>(&self, f: impl FnOnce(&mut Shared) -> R) -> R {
        f(&mut self.0.lock().unwrap())
    }

    /// The Logical Layer rule ids reported on any Link (after `finish`).
    pub fn ll_rules(&self) -> Vec<(usize, &'static str)> {
        self.with(|s| s.links.iter().enumerate().flat_map(|(i, l)| l.chk.rule_ids().into_iter().map(move |r| (i, r))).collect())
    }

    pub fn finish(&self, t: Ps) {
        self.with(|s| s.links.iter_mut().for_each(|l| l.chk.finish(t)));
    }

    /// Both ends of every Link reported CL0.
    pub fn all_up(&self) -> bool {
        self.with(|s| !s.links.is_empty() && s.links.iter().all(|l| l.up))
    }
}

pub struct LlCarrier {
    sh: Arc<Mutex<Shared>>,
}

impl Carrier for LlCarrier {
    fn carry(&mut self, ctx: &mut CarryCtx<'_>, now: Ps) {
        let mut sh = self.sh.lock().unwrap();
        let Shared { links, specs } = &mut *sh;
        while links.len() < ctx.links.len() {
            links.push(LlLink::new(&specs[links.len()]));
        }
        for li in 0..ctx.links.len() {
            let l = ctx.links[li];
            if !l.connected {
                continue;
            }
            let lk = &mut links[li];
            if !lk.started {
                lk.started = true;
                lk.t = now.saturating_sub(1_000_000).max(lk.t);
                lk.a.port.start(lk.t);
                lk.b.port.start(lk.t);
            }
            while lk.t < now {
                lk.step();
                let t = lk.t;
                for (dir, e) in [(Dir::Down, 0usize), (Dir::Up, 1usize)] {
                    let (rid, adp) = if e == 0 { l.down } else { l.up };
                    let (end, other) = if e == 0 { (&mut lk.a, &mut lk.b) } else { (&mut lk.b, &mut lk.a) };
                    let _ = other;
                    let reqs = if e == 0 { &mut lk.ra } else { &mut lk.rb };
                    let mut rp = RouterPort { router: &mut ctx.routers[rid], adapter: adp, requests: std::mem::take(reqs) };
                    let was_up = end.up;
                    let sent = end.pump(t, &mut rp);
                    *reqs = rp.requests;
                    for d in sent {
                        ctx.wire.push(Wire { t, link: li, dir, dws: d });
                    }
                    let _ = was_up;
                }
                let now_up = lk.a.up && lk.b.up;
                if now_up != lk.up {
                    lk.up = now_up;
                    ctx.link_log.push((lk.t, li, now_up));
                }
            }
        }
    }
}

/// A Domain whose Links are Logical Layer Ports.
pub struct LlNet {
    pub d: Domain,
    pub h: Handle,
}

impl LlNet {
    pub fn new(host: RouterSpec) -> LlNet {
        let sh = Arc::new(Mutex::new(Shared { links: vec![], specs: vec![] }));
        let mut d = Domain::new(host);
        d.carrier = Some(Box::new(LlCarrier { sh: sh.clone() }));
        LlNet { d, h: Handle(sh) }
    }

    /// Plug a Device Router into Lane 0 Adapter `dfp` of Router `parent` over a Link of this kind; returns the Router's index.
    pub fn plug(&mut self, parent: usize, dfp: u8, dev: RouterSpec, link: LinkSpec) -> usize {
        self.h.with(|s| s.specs.push(link));
        self.d.plug_carried(parent, dfp, dev)
    }

    /// Run until every Link is up for both Routers (or `max` of simulated time passed); true when they are.
    pub fn run_until_up(&mut self, max: Ps) -> bool {
        let end = self.d.now + max;
        while self.d.now < end {
            self.d.tick();
            if self.h.all_up() {
                return true;
            }
        }
        false
    }
}
