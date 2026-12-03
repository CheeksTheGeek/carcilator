// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The integration environment: a Domain of Routers whose Links are Logical Layer Ports (`LlNet`), the tunneled traffic generators / checkers of `usb4-carc`, the Transport Layer
//! checker (`usb4::Checker`) fed live from the Domain's logs, and the Connection Manager scenarios. The scenarios are generic over `Env` so they run inline (`IntEnv`, Rust tests)
//! and behind a channel (`usb4-int-carc`, the Carcilator foreign module) unchanged.

use crate::traffic::{self, Plan, Traffic};
use crate::{Handle, LinkSpec, LlNet, Topo};
use periph::Rng;
use std::collections::BTreeSet;
use usb4::chk::Checker;
use usb4::chk_ext::DptxEvent;
use usb4::cm::{Cm, CmIo, DpBwPolicy};
use usb4::ctrl::Ctrl;
use usb4::drom::Drom;
use usb4::net::Dir;
use usb4::router::{MS, Ps, RouterSpec, US};
use usb4::tlp::Tlp;

/// Host - Device 1 - Device 2 - Device 3 with two DP IN Adapters at the Host Router (the topology of `rtl/usb4_ref/tb_usb4_long.sv`; same Adapter Numbers).
/// The local streams of a Domain: every Protocol Adapter of every Router (the Routers' indices are the Domain's, which is the enumeration order of a chain).
pub fn topo_of(routers: &[usb4::router::Router]) -> Topo {
    let mut locals = vec![];
    for (ri, r) in routers.iter().enumerate() {
        for a in &r.adapters {
            if !matches!(a.kind, usb4::cfg::Kind::Lane { .. } | usb4::cfg::Kind::Control | usb4::cfg::Kind::HostInterface | usb4::cfg::Kind::Unsupported) {
                locals.push(("", ri, a.number));
            }
        }
    }
    Topo { locals, routers: routers.len(), links: routers.len().saturating_sub(1) }
}

pub fn host_spec() -> RouterSpec {
    let mut s = RouterSpec::host(1);
    s.buffers = 24;
    s.dp_in = 2;
    s
}

pub fn dev_spec(n: usize) -> RouterSpec {
    let mut s = RouterSpec::device(if n == 3 { 0 } else { 1 });
    s.buffers = 24;
    if n == 1 {
        s.dp_out = 0;
    }
    s.drom = Drom::sample().encode();
    s.nvm_dws = 0;
    s
}

/// What the Connection Manager scenario asks of the environment.
#[derive(Clone)]
pub enum Act {
    Dptx(usize, u8, DptxEvent),
    Wake(usize),
    Tmu(usize, u8),
    Traffic(Plan),
    PathRemoved(Vec<(usize, Dir, u8)>),
}

/// The Connection Manager's view of the environment: `CmIo` plus the events the checker has to be told about and the traffic.
pub trait Env: CmIo {
    fn topo(&self) -> &Topo;
    fn act(&mut self, a: Act);
    /// Wait until the traffic plan `id` is done; false on timeout.
    fn wait_traffic(&mut self, id: u32, timeout: Ps) -> bool;
}

/// Options of a run.
#[derive(Clone, Debug)]
pub struct Opts {
    pub seed: u64,
    pub pkts: u32,
    pub inflight: usize,
    pub traffic_ms: u64,
    pub gen4: bool,
    pub rsfec: bool,
    pub tscale: u64,
    pub clx: bool,
    /// `+U4I_LLFAULT=n`: a `usb4_ll::port::fault` id given to the DFP Port of Link 0.
    pub llfault: u32,
    /// Direct links (no Logical Layer): the reference run.
    pub direct: bool,
    /// `+USB4_TFAULT=n` as in `usb4-carc`.
    pub tfault: u32,
    /// Extra idle time between two tunneled packets of a direction (us).
    pub gap_us: u64,
    /// A defect of the Host Interface registers (`usb4::nhi_regs::NhiRegs::fault`).
    pub nfault: u32,
    /// A defect of a Router (1: it never applies a Post Time).
    pub rfault: u32,
}

impl Default for Opts {
    fn default() -> Opts {
        Opts { seed: 1, pkts: 24, inflight: 4, traffic_ms: 400, gen4: false, rsfec: true, tscale: 20, clx: false, llfault: 0, direct: false, tfault: 0, gap_us: 0, nfault: 0, rfault: 0 }
    }
}

impl Opts {
    pub fn link(&self) -> LinkSpec {
        let mut l = if self.gen4 { LinkSpec::gen4() } else { LinkSpec::gen3() };
        l.rsfec = self.rsfec;
        l.tscale = self.tscale;
        l.fault[0] = self.llfault;
        if self.clx {
            // CL0s at Gen 4 only: on a bonded RS-FEC Gen 2 / Gen 3 Link the Port model sends an undefined Ordered Set on Lane 1 in its CL0s ACK (the Carcilator CL0s runs are single lane; found
            // by this integration, recorded in docs/ref/usb4-int/README.md)
            l.cl0s = self.gen4;
            l.cl1 = true;
            l.cl2 = true;
            // a Port requests CLx after 20 us in CL0 and only on a Link with no Transport Layer packet for 40 us (defined here: the specification leaves the policy to the implementation)
            l.clx_delay = Some(20 * US);
            l.clx_idle_ps = 40 * US;
        }
        l
    }
}

/// What the Connection Manager reports at the end.
#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub routers: usize,
    pub drom_ok: usize,
    pub tunnels: usize,
    pub posts: u32,
    pub dp_bw: u32,
    pub log: Vec<String>,
}

/// The inline environment.
pub struct IntEnv {
    pub net: LlNet,
    pub chk: Checker,
    pub traffic: Traffic,
    topo: Topo,
    done: Vec<u32>,
    cur: [usize; 6],
    pub first_violation: Option<Ps>,
    /// Checkers of earlier epochs (a Host Router Reset starts a new one).
    old: Vec<Checker>,
    /// Inter-Domain runs: a second Host Router (Router 1, its own Connection Manager and checker) and what reached its Connection Manager.
    pub chk_b: Checker,
    host1_rx: Vec<(Ps, Tlp)>,
    pub log_b: bool,
    /// The Host Router's boundary packets are not fed to the checker (the Connection Manager is the responder of an exchange the checker would judge from the other side).
    pub hi_skip: bool,
}

impl IntEnv {
    /// A chain of `devs` Device Routers behind the Host Router, every Link of the kind `link`; the Links are plugged (they train on their own).
    pub fn chain(devs: usize, link: &LinkSpec, o: &Opts) -> IntEnv {
        let mut net = LlNet::new(host_spec());
        let mut parent = 0;
        if o.direct {
            // the reference of the same scenario: the direct links of `usb4::net::Domain`
            net.d.carrier = None;
        }
        for n in 1..=devs {
            let dfp = net.d.routers[parent].dfp_lane0()[0];
            parent = if o.direct { net.d.plug(parent, dfp, dev_spec(n)) } else { net.plug(parent, dfp, dev_spec(n), link.clone()) };
        }
        // a DP source is plugged at every DP IN Adapter of the Host Router
        let ins: Vec<u8> = net.d.routers[0].adapters.iter().filter(|a| a.kind == usb4::cfg::Kind::DpIn).map(|a| a.number).collect();
        for a in ins {
            net.d.routers[0].adapters[a as usize].link_up = true;
        }
        let topo = topo_of(&net.d.routers);
        IntEnv { net, chk: Checker::new(), traffic: { let mut t = Traffic::new(o.seed, false, o.inflight); t.extra_gap = o.gap_us * US; t }, topo, done: vec![], cur: [0; 6], first_violation: None, old: vec![], chk_b: Checker::new(), host1_rx: vec![], log_b: false, hi_skip: false }
    }

    pub fn handle(&self) -> Handle {
        self.net.h.clone()
    }

    /// Run until every Link is up.
    pub fn link_up(&mut self, max: Ps) -> bool {
        let end = self.net.d.now + max;
        while self.net.d.now < end {
            self.tick();
            if self.net.h.all_up() || self.net.d.carrier.is_none() {
                return true;
            }
        }
        false
    }

    /// One Domain step: Routers, Links, traffic, checker.
    pub fn tick(&mut self) {
        self.net.d.tick();
        let now = self.net.d.now;
        let mut sends = vec![];
        for (i, (_, r, a)) in self.topo.locals.iter().enumerate() {
            if *r >= self.net.d.routers.len() {
                continue;
            }
            let got: Vec<(Ps, Tlp)> = self.net.d.routers[*r].adapters[*a as usize].delivered.drain(..).collect();
            for (_, t) in got {
                sends.extend(self.traffic.on_packet(now, i, &t.to_dws()));
            }
        }
        self.traffic.tick(now, &mut sends);
        for (stream, dws) in sends {
            let (_, r, a) = self.topo.locals[stream];
            if let Ok((t, _)) = Tlp::from_dws(&dws) {
                self.net.d.routers[r].inject(a, t, now);
            }
        }
        self.done.extend(self.traffic.take_done());
        if self.net.d.routers.len() > 1 && self.net.d.routers[1].spec.host {
            for t in self.net.d.routers[1].host_take() {
                if self.log_b {
                    self.chk_b.hi(now, Dir::Up, &t.to_dws());
                }
                self.host1_rx.push((now, t));
            }
        }
        self.feed();
    }

    /// Hand the Domain's new log entries to the checker in time order.
    fn feed(&mut self) {
        enum E {
            Link(usize, bool),
            Lp(usize, Dir, bool),
            Wire(usize),
            Hi(usize),
            Wake(u64),
            Dptx(u64, u8, DptxEvent),
        }
        let d = &self.net.d;
        let mut ev: Vec<(Ps, u8, E)> = vec![];
        for (t, l, up) in &d.link_log[self.cur[0]..] {
            ev.push((*t, 0, E::Link(*l, *up)));
        }
        for (t, l, dir, on) in &d.lp_log[self.cur[5]..] {
            ev.push((*t, 0, E::Lp(*l, *dir, *on)));
        }
        for (i, w) in d.wire[self.cur[1]..].iter().enumerate() {
            ev.push((w.t, 1, E::Wire(self.cur[1] + i)));
        }
        if !self.hi_skip {
            for (i, (t, _, _)) in d.hi_log[self.cur[2]..].iter().enumerate() {
                ev.push((*t, 2, E::Hi(self.cur[2] + i)));
            }
        }
        for (t, topo) in &d.wake_log[self.cur[3]..] {
            ev.push((*t, 3, E::Wake(*topo)));
        }
        for (t, topo, a, e) in &d.dptx_log[self.cur[4]..] {
            ev.push((*t, 3, E::Dptx(*topo, *a, *e)));
        }
        self.cur = [d.link_log.len(), d.wire.len(), d.hi_log.len(), d.wake_log.len(), d.dptx_log.len(), d.lp_log.len()];
        ev.sort_by_key(|e| (e.0, e.1));
        for (t, _, e) in ev {
            match e {
                E::Link(l, up) => self.chk.link_active(t, l, up),
                E::Lp(l, dir, on) => self.chk.low_power(t, l, dir, on),
                E::Wire(i) => {
                    let w = &d.wire[i];
                    self.chk.pkt(t, w.link, w.dir, &w.dws)
                }
                E::Hi(i) => {
                    let (_, dir, w) = &d.hi_log[i];
                    self.chk.hi(t, *dir, w)
                }
                E::Wake(topo) => self.chk.wake_event(t, topo),
                E::Dptx(topo, a, e) => self.chk.dptx_event(t, topo, a, e),
            }
        }
        if self.first_violation.is_none() && !self.chk.viol.is_empty() {
            self.first_violation = Some(self.net.d.now);
        }
    }

    /// Link states (a diagnostic).
    pub fn links_dbg(&self) -> String {
        let idle: Vec<bool> = self.net.d.routers.iter().map(|r| r.idle()).collect();
        let lpf: Vec<Vec<bool>> = self.net.d.routers.iter().map(|r| r.adapters.iter().filter(|a| a.kind.is_lane()).map(|a| a.low_power).collect()).collect();
        eprintln!("hec dropped {:?} rx buffered {:?}", self.net.d.routers.iter().map(|r| r.stats.hec_dropped).collect::<Vec<_>>(), self.net.h.with(|sh| sh.links.iter().map(|l| (l.a.rx_len(), l.b.rx_len())).collect::<Vec<_>>()));
        eprintln!("wire tail {:?}", self.net.d.wire.iter().rev().take(14).map(|w| (w.t / US, w.link, w.dir, format!("{:08x}", w.dws[0]), w.dws.len())).collect::<Vec<_>>());
        eprintln!("idle {idle:?} router low_power {lpf:?} queued {:?} credits r0a1 h8 {:?} r0a1 h9 {:?} r1a1 {:?}", self.net.d.routers.iter().map(|r| r.queued()).collect::<Vec<_>>(), self.net.d.routers[0].credit_dbg(1, 8), self.net.d.routers[0].credit_dbg(1, 9), self.net.d.routers[1].credit_dbg(1, 8));
        self.net.h.with(|sh| sh.links.iter().map(|l| format!("[{:?}/{:?} {:?}/{:?} lp {}/{} wakes {}/{} tx {}/{} rx {}/{} off {}/{} pulls {}/{} held {}/{} sx {:?}/{:?}]", l.a.port.lane[0].st, l.b.port.lane[0].st, l.a.port.clx.st, l.b.port.clx.st, l.a.lp_entries, l.b.lp_entries, l.a.wakes, l.b.wakes, l.a.tx_packets, l.b.tx_packets, l.a.rx_packets, l.b.rx_packets, l.a.tx_off, l.b.tx_off, l.a.lp_pulls, l.b.lp_pulls, l.a.held.is_some(), l.b.held.is_some(), l.a.saved_exit, l.b.saved_exit)).collect::<String>())
    }

    /// The second Host Router of an Inter-Domain run (Router 1); it has no Link yet.
    pub fn add_host_b(&mut self) {
        let mut spec = host_spec();
        spec.host = true;
        spec.dp_in = 0;
        spec.uuid = 0xc000_0000_0000_0000;
        self.net.d.routers.push(usb4::router::Router::new(spec));
        self.topo = topo_of(&self.net.d.routers[..1]);
    }

    /// The Inter-Domain Link: the Downstream Facing Lane 0 Adapter of Host Router A to that of Host Router B (the Ports train as a DFP / UFP pair).
    pub fn link_hosts(&mut self, link: LinkSpec) {
        let a = self.net.d.routers[0].dfp_lane0()[0];
        let b = self.net.d.routers[1].dfp_lane0()[0];
        self.net.d.links.push(usb4::net::Link { down: (0, a), up: (1, b), connected: true });
        self.net.h.with(|sh| sh.specs.push(link));
    }

    /// A Control Packet from the Connection Manager of Host Router `h` (0: A, 1: B).
    pub fn send_host(&mut self, h: usize, c: &Ctrl) {
        if h == 0 {
            self.net.d.cm_send(c);
        } else {
            let now = self.net.d.now;
            if self.log_b {
                self.chk_b.hi(now, Dir::Down, &c.to_tlp().to_dws());
            }
            let up = self.net.d.routers[1].upstream;
            self.net.d.routers[1].inject(up, c.to_tlp(), now);
        }
    }

    /// The next Control Packet that reaches the Connection Manager of Host Router `h` within `timeout`.
    pub fn recv_host(&mut self, h: usize, timeout: Ps) -> Option<Ctrl> {
        if h == 0 {
            return CmIo::recv(self, timeout);
        }
        let end = self.net.d.now + timeout;
        loop {
            while !self.host1_rx.is_empty() {
                let t = self.host1_rx.remove(0).1;
                let d = usb4::ctrl::decode(&t);
                if let (true, Some(c)) = (d.crc_ok, d.ctrl) {
                    return Some(c);
                }
            }
            if self.net.d.now >= end {
                return None;
            }
            self.tick();
        }
    }

    /// A Host Router Reset: the Router forgot everything the Transport Layer checker learned, so it starts again (the old one keeps its findings).
    pub fn new_epoch(&mut self) {
        self.feed();
        let now = self.net.d.now;
        self.chk.finish(now);
        let old = std::mem::replace(&mut self.chk, Checker::new());
        self.old.push(old);
        for (l, lk) in self.net.d.links.iter().enumerate() {
            if lk.connected {
                self.chk.link_active(now, l, true);
            }
        }
    }

    /// Every violation of every epoch, as text.
    pub fn all_violations(&self) -> Vec<String> {
        self.old.iter().chain([&self.chk, &self.chk_b]).flat_map(|c| c.viol.iter().map(|v| format!("{} {:?} t={} ps: {}", v.rule.id(), v.rule, v.t, v.msg))).collect()
    }

    /// Packets the Routers dropped and why (a diagnostic).
    pub fn dropped(&self) -> String {
        let mut s = String::new();
        for (ri, r) in self.net.d.routers.iter().enumerate() {
            for a in &r.adapters {
                if !a.dropped.is_empty() {
                    s += &format!("r{ri}a{}:{:?} ", a.number, a.dropped);
                }
            }
        }
        s
    }

    /// Everything the run found: the Transport Layer rules, the Logical Layer rules per Link, the traffic counters.
    pub fn report(&mut self) -> Report {
        self.feed();
        let now = self.net.d.now;
        self.chk.finish(now);
        self.chk_b.finish(now);
        self.net.h.finish(now);
        Report {
            t_rules: self.old.iter().chain([&self.chk, &self.chk_b]).flat_map(|c| c.rules().into_iter().map(|r| r.id().to_string())).collect(),
            ll_rules: self.net.h.ll_rules().into_iter().map(|(l, r)| (l, r.to_string())).collect(),
            links: self.net.h.with(|sh| sh.links.iter().map(|l| LinkReport { gen4: l.a.port.gn == usb4_ll::line::Gen::G4, rsfec: l.a.port.rsfec || l.a.port.gn == usb4_ll::line::Gen::G4, lanes: l.a.port.n_lanes(), a_rx: l.a.rx_packets, b_rx: l.b.rx_packets, a_tx: l.a.tx_packets, b_tx: l.b.tx_packets, unplugs: l.a.unplugs + l.b.unplugs, wakes: l.a.wakes + l.b.wakes, lp_a: l.a.lp_entries, lp_b: l.b.lp_entries }).collect()),
            stats: format!("{:?}", self.chk.stats),
            tunneled: self.chk.stats.tunneled,
            traffic: self.traffic.counters(),
            bad: self.traffic.bad(),
            now,
        }
    }
}

/// One Link of a run as the Logical Layer ended up.
#[derive(Clone, Debug)]
pub struct LinkReport {
    pub gen4: bool,
    pub rsfec: bool,
    pub lanes: usize,
    pub a_rx: u64,
    pub b_rx: u64,
    pub a_tx: u64,
    pub b_tx: u64,
    pub unplugs: u32,
    pub wakes: u32,
    /// Low power states the DFP end / UFP end entered.
    pub lp_a: u32,
    pub lp_b: u32,
}

#[derive(Clone, Debug)]
pub struct Report {
    pub links: Vec<LinkReport>,
    pub stats: String,
    pub tunneled: u64,
    pub t_rules: BTreeSet<String>,
    pub ll_rules: Vec<(usize, String)>,
    pub traffic: String,
    pub bad: u32,
    pub now: Ps,
}

impl CmIo for IntEnv {
    fn send(&mut self, c: &Ctrl) {
        self.net.d.cm_send(c)
    }

    fn recv(&mut self, timeout: Ps) -> Option<Ctrl> {
        let end = self.net.d.now + timeout;
        loop {
            while !self.net.d.cm_rx.is_empty() {
                let t = self.net.d.cm_rx.remove(0).1;
                let d = usb4::ctrl::decode(&t);
                if let (true, Some(c)) = (d.crc_ok, d.ctrl) {
                    return Some(c);
                }
            }
            if self.net.d.now >= end {
                return None;
            }
            self.tick();
        }
    }

    fn now(&self) -> Ps {
        self.net.d.now
    }

    fn wait(&mut self, d: Ps) {
        let end = self.net.d.now + d;
        while self.net.d.now < end {
            self.tick();
        }
    }
}

impl Env for IntEnv {
    fn topo(&self) -> &Topo {
        &self.topo
    }

    fn act(&mut self, a: Act) {
        self.feed();
        let now = self.net.d.now;
        match a {
            Act::Dptx(idx, adp, e) => {
                let _ = idx;
                match e {
                    DptxEvent::Enable => self.net.d.dptx_enable(0, adp),
                    DptxEvent::Request(u) => self.net.d.dptx_request(0, adp, u),
                }
            }
            Act::Wake(r) => self.net.d.pcie_wake(r),
            Act::Tmu(l, 0) => self.chk.tmu_off(l),
            Act::Tmu(l, n) => self.chk.tmu_mode(l, usb4::tmu::Mode::Enhanced { dir_switch_n: n }),
            Act::Traffic(plan) => {
                for (link, dir, hop, proto) in plan.declares() {
                    self.chk.declare_path(link, dir, hop, proto);
                }
                if plan.kind == traffic::Kind::Pcie
                    && let Some((l, d, h)) = plan.dirs[0].links.first().copied()
                {
                    self.chk.ptm_declare(l, d, h, usb4::chk_ext::PtmRole::Generator { router: 0 });
                }
                self.traffic.start(now, plan);
            }
            Act::PathRemoved(v) => {
                for (l, d, h) in v {
                    self.chk.path_removed(l, d, h);
                }
            }
        }
        self.feed();
    }

    fn wait_traffic(&mut self, id: u32, timeout: Ps) -> bool {
        let end = self.net.d.now + timeout;
        while !self.done.contains(&id) {
            if self.net.d.now >= end {
                return false;
            }
            self.tick();
            if std::env::var("U4I_TRACE").is_ok() && self.net.d.now.is_multiple_of(2 * MS) {
                eprintln!("[{} us] waiting for traffic {id}: {} viol {} {} dropped: {} {:?} {}", self.net.d.now / US, self.traffic.counters(), self.chk.viol.len(), self.traffic.status(), self.dropped(), self.chk.viol.iter().take(3).map(|v| format!("{} {}", v.rule.id(), v.msg)).collect::<Vec<_>>(), self.links_dbg());
            }
        }
        true
    }
}

/// The traffic defect (`+USB4_TFAULT` of `usb4-carc`) that applies to a tunnel of this kind, 0 for the other kinds.
pub fn fault_for(kind: traffic::Kind, tfault: u32) -> u32 {
    match (kind, tfault) {
        (traffic::Kind::Pcie, 1..=4 | 16..=18) | (traffic::Kind::Usb3, 5..=7 | 14 | 15) | (traffic::Kind::Dp, 9..=13) => tfault,
        _ => 0,
    }
}

/// The Connection Manager gives every Lane 0 Adapter `n` buffers for Paths with Flow Control disabled (ADP_CS_4 Non-Flow Controlled Buffers, bits 9:0): the DP main link Path
/// has none of its own, and the Router model drops such a packet when that many are queued ("defined here": the number; the reset value is 0).
pub fn set_nfc<E: Env>(cm: &mut Cm<E>, n: u32) -> Result<(), String> {
    for ri in 0..cm.routers.len() {
        let path = cm.routers[ri].path.clone();
        let lanes: Vec<u8> = cm.routers[ri].adapters.iter().filter(|a| matches!(a.kind, usb4::cfg::Kind::Lane { lane1: false, .. })).map(|a| a.number).collect();
        for a in lanes {
            let v = cm.read(&path, usb4::ctrl::Cs::Adapter, a, usb4::cfg::adp::CS_4 as u16, 1).map_err(|e| format!("{e:?}"))?[0];
            cm.write(&path, usb4::ctrl::Cs::Adapter, a, usb4::cfg::adp::CS_4 as u16, &[(v & !0x3ff) | n]).map_err(|e| format!("{e:?}"))?;
        }
    }
    Ok(())
}

/// The scenario of the four Router testbench over the Logical Layer (docs/ref/usb4/README.md section 12, here every Link is a pair of `usb4-ll` Ports): enumerate a 3-deep chain,
/// Time Posting and time synchronization on every Device Router, a PCIe tunnel to Device 3 and two DP tunnels (Host DP IN 0 to Device 2, DP IN 1 to Device 3) and a USB3 tunnel to
/// Device 1 carrying traffic over the shared Links, DP BW Allocation Mode with the same sequence of requests.
pub fn long_scenario<E: Env>(cm: &mut Cm<E>, o: &Opts) -> Result<Summary, String> {
    let mut rng = Rng::new(o.seed);
    let tr = |cm: &Cm<E>, s: &str| {
        if std::env::var("U4I_TRACE").is_ok() {
            eprintln!("[{} us] {s}", cm.io.now() / US);
        }
    };
    cm.enumerate_domain().map_err(|e| format!("enumeration: {e:?} ({:?})", cm.log.iter().rev().take(4).collect::<Vec<_>>()))?;
    tr(cm, "enumerated");
    let mut sum = Summary { routers: cm.routers.len(), ..Default::default() };
    if cm.routers.len() != 4 {
        return Err(format!("enumerated {} Routers, expected 4 ({:?})", cm.routers.len(), cm.log));
    }
    sum.drom_ok = cm.routers.iter().filter(|r| r.drom.is_some() && r.drom_defects.is_empty()).count();
    let day: u64 = 24 * 3600 * 1_000_000_000;
    for dev in 1..=3usize {
        let hr = cm.read_local_time(0).map_err(|e| format!("Time Posting: {e:?}"))?;
        let post = if dev == 3 { hr + 300_000 } else { 1 };
        cm.post_time(dev, dev as u64 * day, post, 20 * MS).map_err(|e| format!("Time Posting of Device {dev}: {e:?}"))?;
        sum.posts += 1;
    }
    tr(cm, "time posted");
    set_nfc(cm, 4)?;
    for dev in 1..=3usize {
        cm.io.act(Act::Tmu(dev - 1, 4));
        if !cm.enable_tmu(dev, 4, 16).map_err(|e| format!("TMU: {e:?}"))? {
            cm.io.act(Act::Tmu(dev - 1, 0));
        }
    }
    let setups: [(traffic::Kind, usize, usize, usize); 4] = [(traffic::Kind::Pcie, 3, 0, 0), (traffic::Kind::Dp, 2, 0, 0), (traffic::Kind::Dp, 3, 1, 0), (traffic::Kind::Usb3, 1, 0, 0)];
    let dp_ins = cm.routers[0].adapters_of(usb4::cfg::Kind::DpIn);
    let mut ids = vec![];
    let mut links = vec![];
    for (i, (kind, dev, n_in, n_out)) in setups.iter().enumerate() {
        let t = match kind {
            traffic::Kind::Pcie => cm.setup_pcie(*dev),
            traffic::Kind::Usb3 => cm.setup_usb3(*dev),
            _ => cm.setup_dp_n(*dev, *n_in, *n_out),
        }
        .map_err(|e| format!("tunnel {i}: {e:?}"))?;
        sum.tunnels += 1;
        if *kind == traffic::Kind::Usb3 {
            // the Internal USB3 Host Controller negotiates its bandwidth with the Connection Manager (Figures 9-12, 9-13): twice, growing the allocation
            for (up, down) in [(200, 400), (600, 800)] {
                cm.negotiate_usb3_bw(up, down, 0).map_err(|e| format!("USB3 bandwidth negotiation: {e:?}"))?;
            }
        }
        let id = i as u32 + 1;
        let count = if *kind == traffic::Kind::Dp { o.pkts.max(12) } else { o.pkts };
        let plan = traffic::plan_of(&cm.tunnels[t], id, *kind, count, o.seed ^ rng.next_u64(), fault_for(*kind, o.tfault), cm.io.topo());
        links.extend(plan.declares().iter().map(|(l, d, h, _)| (*l, *d, *h)));
        cm.io.act(Act::Traffic(plan));
        ids.push(id);
    }
    tr(cm, "tunnels set up");
    let mut pol = DpBwPolicy::new(30);
    cm.dp_bw_init(&mut pol).map_err(|e| format!("DP BW init: {e:?}"))?;
    let steps: [(usize, Option<u8>); 6] = [(0, None), (0, Some(18)), (1, None), (1, Some(20)), (0, Some(10)), (1, Some(20))];
    let mut got = vec![];
    for (i, req) in steps {
        let a = dp_ins[i];
        let e = match req {
            None => DptxEvent::Enable,
            Some(u) => DptxEvent::Request(u),
        };
        cm.io.act(Act::Dptx(i, a, e));
        match cm.dp_bw_serve(&mut pol, 5 * MS).map_err(|e| format!("DP BW: {e:?}"))? {
            Some(r) => {
                got.push(r);
                sum.dp_bw += 1;
            }
            None => return Err(format!("no DP_BW Notification Packet after the DPTX of DP IN {i} acted ({:?})", cm.log.iter().rev().take(2).collect::<Vec<_>>())),
        }
    }
    let want = vec![(dp_ins[0], 0u8, 0u32), (dp_ins[0], 18, 18), (dp_ins[1], 0, 0), (dp_ins[1], 20, 12), (dp_ins[0], 10, 10), (dp_ins[1], 20, 20)];
    if got != want {
        return Err(format!("DP bandwidth allocations {got:?}, expected {want:?}"));
    }
    tr(cm, "DP BW done");
    for id in &ids {
        if !cm.io.wait_traffic(*id, o.traffic_ms * MS) {
            return Err(format!("traffic {id} did not finish"));
        }
    }
    cm.io.act(Act::PathRemoved(links));
    for t in 0..cm.tunnels.len() {
        cm.teardown_tunnel(t).map_err(|e| format!("teardown: {e:?}"))?;
    }
    cm.pump(MS);
    sum.log = cm.log.clone();
    let _ = US;
    Ok(sum)
}

/// A short chain (`devs` Device Routers): enumerate, Time Posting and time synchronization on every Link, a PCIe tunnel to the last Router carrying traffic with idle gaps long enough
/// for the Links to enter CLx, and a USB3 tunnel to Device 1. Used with `Opts::clx` for the low power runs.
pub fn short_scenario<E: Env>(cm: &mut Cm<E>, o: &Opts, devs: usize) -> Result<Summary, String> {
    let mut rng = Rng::new(o.seed);
    let tr = |cm: &Cm<E>, s: &str| {
        if std::env::var("U4I_TRACE").is_ok() {
            eprintln!("[{} us] {s}", cm.io.now() / US);
        }
    };
    cm.enumerate_domain().map_err(|e| format!("enumeration: {e:?} ({:?})", cm.log.iter().rev().take(4).collect::<Vec<_>>()))?;
    let mut sum = Summary { routers: cm.routers.len(), ..Default::default() };
    if cm.routers.len() != devs + 1 {
        return Err(format!("enumerated {} Routers, expected {}", cm.routers.len(), devs + 1));
    }
    tr(cm, "enumerated");
    sum.drom_ok = cm.routers.iter().filter(|r| r.drom.is_some() && r.drom_defects.is_empty()).count();
    for dev in 1..=devs {
        cm.io.act(Act::Tmu(dev - 1, 4));
        if !cm.enable_tmu(dev, 4, 16).map_err(|e| format!("TMU: {e:?}"))? {
            cm.io.act(Act::Tmu(dev - 1, 0));
        }
    }
    tr(cm, "tmu enabled");
    let mut ids = vec![];
    let mut links = vec![];
    for (i, (kind, dev)) in [(traffic::Kind::Pcie, devs), (traffic::Kind::Usb3, 1)].into_iter().enumerate() {
        let t = match kind {
            traffic::Kind::Pcie => cm.setup_pcie(dev),
            _ => cm.setup_usb3(dev),
        }
        .map_err(|e| format!("tunnel {i}: {e:?}"))?;
        sum.tunnels += 1;
        if kind == traffic::Kind::Usb3 {
            for (up, down) in [(200, 400), (600, 800)] {
                cm.negotiate_usb3_bw(up, down, 0).map_err(|e| format!("USB3 bandwidth negotiation: {e:?}"))?;
            }
        }
        let id = i as u32 + 1;
        let plan = traffic::plan_of(&cm.tunnels[t], id, kind, o.pkts, o.seed ^ rng.next_u64(), fault_for(kind, o.tfault), cm.io.topo());
        links.extend(plan.declares().iter().map(|(l, d, h, _)| (*l, *d, *h)));
        tr(cm, "traffic starts");
        cm.io.act(Act::Traffic(plan));
        ids.push(id);
    }
    for id in &ids {
        if !cm.io.wait_traffic(*id, o.traffic_ms * MS) {
            return Err(format!("traffic {id} did not finish"));
        }
    }
    cm.io.act(Act::PathRemoved(links));
    for t in 0..cm.tunnels.len() {
        cm.teardown_tunnel(t).map_err(|e| format!("teardown: {e:?}"))?;
    }
    cm.pump(MS);
    sum.log = cm.log.clone();
    Ok(sum)
}
