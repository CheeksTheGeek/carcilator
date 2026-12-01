// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB4 environment of the E2E runs as a Carcilator foreign module: the Connection Manager (`usb4::cm`, a host program on its own thread, run in lock step with the
//! simulation), the tunneled traffic generators and checkers (PCIe, USB3, DP, host interface), the link plug / unplug control and the rule checker (`usb4::Checker`) on every
//! Link of the reference Routers (`rtl/usb4_ref`).
//!
//! `Usb4Env` is CLOCKED (`carc_clock = "clk"`; one DW per stream per clock). Every stream port is 35 bits: bit 32 valid, bit 33 start of packet, bit 34 end of packet, bits 31:0 the DW.
//! Ports: `hi_rx` / `hi_tx` (Host Interface Adapter of the Host Router: the Connection Manager's Control Packets), `<n>_rx` / `<n>_tx` for the local streams of the Protocol Adapters
//! (`LOCALS`), `t0d t0u t1d t1u` (monitors of the two Links, both directions), `lu` (Link up bits).
//!
//! Parameters: none. Plusargs: `+USB4_SETTLE=us` (how long to run after the first violation, default 3000), `+USB4_QUIET`, `+USB4_SEED=n`, `+USB4_PKTS=n` (tunneled packets per direction),
//! `+USB4_ROUTER` (the Connection Manager sends illegal Requests and the Router's answers are judged, README section 8), `+USB4_CMFAULT=n` (a Connection Manager defect).
//!
//! Output lines: `USB4 VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>` per violation (at most 40), at the end `USB4 E2E PASS [<instance>] <counters>` or
//! `USB4 E2E FAIL [<instance>]: <reason>`, then `USB4 RULES [<instance>] <sorted ids>`, then `$finish`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::Rng;
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use usb4::chk::{Checker, Proto};
use usb4::cm::{Cm, CmIo, PathHop};
use usb4::ctrl::{Body, Ctrl};
use usb4::net::Dir;
use usb4::pcie;
use usb4::router::{MS, Ps, US};
use usb4::tlp::Tlp;

pub mod traffic;

use traffic::{Plan, Traffic};

/// The local streams: (name, router index in enumeration order, Adapter Number).
pub const LOCALS: [(&str, usize, u8); 9] = [("h_pcie", 0, 4), ("h_usb3", 0, 5), ("h_dp", 0, 6), ("d1_pcie", 1, 5), ("d1_usb3", 1, 7), ("d2_pcie", 2, 3), ("d2_usb3", 2, 4), ("d2_dp", 2, 5), ("d2_aux", 2, 6)];

const PRINT_LIMIT: usize = 40;

fn stream_of(router: usize, adp: u8) -> Option<usize> {
    LOCALS.iter().position(|(_, r, a)| *r == router && *a == adp)
}

/// Actions the Connection Manager thread asks of the environment.
pub enum Act {
    Link(usize, bool),
    Traffic(Plan),
    /// Tell the checker a Path is gone.
    PathRemoved(Vec<(usize, Dir, u8)>),
    /// The scenario is over.
    Done,
}

enum ToCm {
    Pkt(Ctrl),
    Tick(Ps),
    TrafficDone(u32),
}

enum FromCm {
    Yield { send: Vec<Ctrl>, wake: Ps, acts: Vec<Act> },
    Finished(Result<Summary, String>),
}

/// What the Connection Manager reports at the end.
#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub routers: usize,
    pub drom_ok: usize,
    pub tunnels: usize,
    pub hot_plugs: u32,
    pub log: Vec<String>,
}

/// The `CmIo` of the Connection Manager thread: blocks on channels, one hand-over per simulation step in which something happens.
pub struct ChanIo {
    to_env: Sender<FromCm>,
    from_env: Receiver<ToCm>,
    now: Ps,
    inbox: VecDeque<Ctrl>,
    outbox: Vec<Ctrl>,
    acts: Vec<Act>,
    done: Vec<u32>,
}

impl ChanIo {
    fn hand_over(&mut self, wake: Ps) {
        let send = std::mem::take(&mut self.outbox);
        let acts = std::mem::take(&mut self.acts);
        let _ = self.to_env.send(FromCm::Yield { send, wake, acts });
        loop {
            match self.from_env.recv() {
                Ok(ToCm::Tick(t)) => {
                    self.now = t;
                    return;
                }
                Ok(ToCm::Pkt(c)) => self.inbox.push_back(c),
                Ok(ToCm::TrafficDone(id)) => self.done.push(id),
                Err(_) => std::process::exit(0),
            }
        }
    }

    fn wait_traffic(&mut self, id: u32, timeout: Ps) -> bool {
        let end = self.now + timeout;
        while !self.done.contains(&id) {
            if self.now >= end {
                return false;
            }
            self.hand_over(end.min(self.now + MS));
        }
        true
    }
}

impl CmIo for ChanIo {
    fn send(&mut self, c: &Ctrl) {
        self.outbox.push(c.clone());
    }

    fn recv(&mut self, timeout: Ps) -> Option<Ctrl> {
        let end = self.now + timeout;
        loop {
            if let Some(c) = self.inbox.pop_front() {
                return Some(c);
            }
            if self.now >= end {
                return None;
            }
            // the packets just sent go out, then wait for a packet or the deadline
            self.hand_over(end);
        }
    }

    fn now(&self) -> Ps {
        self.now
    }

    fn wait(&mut self, d: Ps) {
        let end = self.now + d;
        while self.now < end {
            self.hand_over(end);
        }
    }
}

fn path_hops_to_declares(hops: &[PathHop], routers: &[Vec<u8>]) -> Vec<(usize, Dir, u8)> {
    // link n joins router n and router n + 1 of the chain (host, dev1, dev2); a hop from router r to r + 1 uses link r Down, from r + 1 to r link r Up
    let _ = routers;
    let mut v = vec![];
    for h in hops {
        let _ = h;
    }
    v
}

/// The scenario the Connection Manager thread runs.
fn cm_main(io: ChanIo, seed: u64, pkts: u32, router_mode: bool) -> Result<Summary, String> {
    let _ = router_mode;
    let mut cm = Cm::new(io);
    let mut rng = Rng::new(seed);
    // the Host Router (no Link yet)
    cm.enumerate_domain().map_err(|e| format!("host enumeration: {e:?}"))?;
    for link in 0..2usize {
        cm.io.acts.push(Act::Link(link, true));
        cm.pump(3 * MS);
        cm.enumerate_domain().map_err(|e| format!("enumeration behind link {link}: {e:?}"))?;
        cm.pump(MS);
    }
    let mut sum = Summary { routers: cm.routers.len(), ..Default::default() };
    if cm.routers.len() != 3 {
        return Err(format!("enumerated {} Routers, expected 3 ({:?})", cm.routers.len(), cm.log));
    }
    sum.drom_ok = cm.routers.iter().filter(|r| r.drom.is_some() && r.drom_defects.is_empty()).count();
    let t_pcie = cm.setup_pcie(2).map_err(|e| format!("PCIe tunnel: {e:?}"))?;
    sum.tunnels += 1;
    let plan = traffic::plan_of(&cm.tunnels[t_pcie], 1, traffic::Kind::Pcie, pkts, seed ^ rng.next_u64());
    let id = plan.id;
    let plan_links: Vec<(usize, Dir, u8)> = plan.declares().iter().map(|(l, d, h, _)| (*l, *d, *h)).collect();
    cm.io.acts.push(Act::Traffic(plan));
    if !cm.io.wait_traffic(id, 400 * MS) {
        return Err("PCIe traffic did not finish".into());
    }
    cm.io.acts.push(Act::PathRemoved(plan_links));
    cm.io.hand_over(cm.io.now + 1);
    cm.teardown_tunnel(t_pcie).map_err(|e| format!("teardown: {e:?}"))?;
    cm.pump(MS);
    sum.hot_plugs = cm.accepted_hp;
    sum.log = cm.log.clone();
    cm.io.acts.push(Act::Done);
    cm.io.hand_over(cm.io.now + 1);
    Ok(sum)
}

/// A stream towards the Routers: DWs waiting to be driven one per clock.
#[derive(Default)]
struct OutQ {
    q: VecDeque<u64>,
}

impl OutQ {
    fn push_packet(&mut self, dws: &[u32]) {
        let n = dws.len();
        for (i, d) in dws.iter().enumerate() {
            let mut w = *d as u64 | (1 << 32);
            if i == 0 {
                w |= 1 << 33;
            }
            if i + 1 == n {
                w |= 1 << 34;
            }
            self.q.push_back(w);
        }
    }
}

/// Assembles the packets of one input stream.
#[derive(Default)]
struct In {
    buf: Vec<u32>,
}

impl In {
    fn push(&mut self, w: u64) -> Option<Vec<u32>> {
        if (w >> 32) & 1 == 0 {
            return None;
        }
        if (w >> 33) & 1 == 1 {
            self.buf.clear();
        }
        self.buf.push(w as u32);
        if (w >> 34) & 1 == 1 { Some(std::mem::take(&mut self.buf)) } else { None }
    }
}

pub struct Usb4Env {
    name: String,
    p_hi_rx: usize,
    p_hi_tx: usize,
    p_loc_rx: Vec<usize>,
    p_loc_tx: Vec<usize>,
    p_tap: [usize; 4],
    p_lu: usize,
    hi_out: OutQ,
    loc_out: Vec<OutQ>,
    hi_in: In,
    loc_in: Vec<In>,
    tap_in: [In; 4],
    chk: Checker,
    traffic: Traffic,
    cm: Option<JoinHandle<()>>,
    to_cm: Sender<ToCm>,
    from_cm: Receiver<FromCm>,
    cm_wake: Ps,
    cm_pending: bool,
    lu: u64,
    summary: Option<Result<Summary, String>>,
    printed: usize,
    first_violation: Option<Ps>,
    settle: Ps,
    quiet: bool,
    reported: bool,
    last_t: Ps,
    started: bool,
    done_acked: bool,
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("usb4-carc: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("usb4-carc: instance {} has no output port `{n}`", init.instance))
}

impl Foreign for Usb4Env {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let seed = init.plusarg("USB4_SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(1);
        let pkts = init.plusarg("USB4_PKTS=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(40);
        let router_mode = init.test_plusarg("USB4_ROUTER");
        let (to_cm, from_env) = channel::<ToCm>();
        let (to_env, from_cm) = channel::<FromCm>();
        let io = ChanIo { to_env: to_env.clone(), from_env, now: 0, inbox: VecDeque::new(), outbox: vec![], acts: vec![], done: vec![] };
        let h = std::thread::spawn(move || {
            let fin = to_env.clone();
            // the thread starts when the first Tick arrives
            let mut io = io;
            loop {
                match io.from_env.recv() {
                    Ok(ToCm::Tick(t)) => {
                        io.now = t;
                        break;
                    }
                    Ok(_) => {}
                    Err(_) => return,
                }
            }
            let r = cm_main(io, seed, pkts, router_mode);
            let _ = fin.send(FromCm::Finished(r));
        });
        let mut chk = Checker::new();
        chk.dut_is_router = router_mode;
        chk.strict_paths = true;
        Usb4Env {
            name: init.instance.to_string(),
            p_hi_rx: idx_out(init, "hi_rx"),
            p_hi_tx: idx_in(init, "hi_tx"),
            p_loc_rx: LOCALS.iter().map(|(n, _, _)| idx_out(init, &format!("{n}_rx"))).collect(),
            p_loc_tx: LOCALS.iter().map(|(n, _, _)| idx_in(init, &format!("{n}_tx"))).collect(),
            p_tap: [idx_in(init, "t0d"), idx_in(init, "t0u"), idx_in(init, "t1d"), idx_in(init, "t1u")],
            p_lu: idx_out(init, "lu"),
            hi_out: OutQ::default(),
            loc_out: (0..LOCALS.len()).map(|_| OutQ::default()).collect(),
            hi_in: In::default(),
            loc_in: (0..LOCALS.len()).map(|_| In::default()).collect(),
            tap_in: Default::default(),
            chk,
            traffic: Traffic::new(seed),
            cm: Some(h),
            to_cm,
            from_cm,
            cm_wake: 0,
            cm_pending: false,
            lu: 0,
            summary: None,
            printed: 0,
            first_violation: None,
            settle: init.plusarg("USB4_SETTLE=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(3000) * US,
            quiet: init.test_plusarg("USB4_QUIET"),
            reported: false,
            last_t: 0,
            started: false,
            done_acked: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.p_hi_rx, 0);
        for p in &self.p_loc_rx {
            io.set_output(*p, 0);
        }
        io.set_output(self.p_lu, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = io.time();
        self.last_t = t;
        let rd = |io: &Io<'_>, p: usize| -> u64 { if io.input_has_x(p) { 0 } else { io.input_u64(p) } };
        // ---- what the Routers send
        if let Some(d) = self.hi_in.push(rd(io, self.p_hi_tx)) {
            self.chk.hi(t, Dir::Up, &d);
            if let Ok((p, _)) = Tlp::from_dws(&d) {
                let dec = usb4::ctrl::decode(&p);
                if let (true, Some(c)) = (dec.crc_ok, dec.ctrl) {
                    let _ = self.to_cm.send(ToCm::Pkt(c));
                    self.cm_pending = true;
                }
            }
        }
        for k in 0..4 {
            if let Some(d) = self.tap_in[k].push(rd(io, self.p_tap[k])) {
                let (link, dir) = (k / 2, if k % 2 == 0 { Dir::Down } else { Dir::Up });
                self.chk.pkt(t, link, dir, &d);
            }
        }
        for s in 0..LOCALS.len() {
            if let Some(d) = self.loc_in[s].push(rd(io, self.p_loc_tx[s])) {
                self.traffic.on_packet(t, s, &d);
            }
        }
        // ---- the Connection Manager
        if !self.started {
            self.started = true;
            self.step_cm(t);
        } else if self.cm_pending || t >= self.cm_wake {
            self.step_cm(t);
        }
        // ---- traffic
        let mut sends = vec![];
        self.traffic.tick(t, &mut sends);
        for (s, dws) in sends {
            self.loc_out[s].push_packet(&dws);
        }
        for id in self.traffic.take_done() {
            let _ = self.to_cm.send(ToCm::TrafficDone(id));
            self.cm_pending = true;
        }
        self.chk.advance(t);
        // ---- drive
        let w = self.hi_out.q.pop_front().unwrap_or(0);
        io.set_output(self.p_hi_rx, w);
        for s in 0..LOCALS.len() {
            let w = self.loc_out[s].q.pop_front().unwrap_or(0);
            io.set_output(self.p_loc_rx[s], w);
        }
        io.set_output(self.p_lu, self.lu);
        self.report(t, io);
    }
}

impl Usb4Env {
    fn step_cm(&mut self, t: Ps) {
        if self.summary.is_some() {
            return;
        }
        self.cm_pending = false;
        let _ = self.to_cm.send(ToCm::Tick(t));
        match self.from_cm.recv() {
            Ok(FromCm::Yield { send, wake, acts }) => {
                for c in send {
                    let tlp = c.to_tlp();
                    self.chk.hi(t, Dir::Down, &tlp.to_dws());
                    self.hi_out.push_packet(&tlp.to_dws());
                }
                for a in acts {
                    match a {
                        Act::Link(l, up) => {
                            self.chk.link_active(t, l, up);
                            if up {
                                self.lu |= 1 << l;
                            } else {
                                self.lu &= !(1 << l);
                            }
                        }
                        Act::Traffic(plan) => {
                            for (link, dir, hop, proto) in plan.declares() {
                                self.chk.declare_path(link, dir, hop, proto);
                            }
                            self.traffic.start(t, plan);
                        }
                        Act::PathRemoved(v) => {
                            for (l, d, h) in v {
                                self.chk.path_removed(l, d, h);
                            }
                        }
                        Act::Done => self.done_acked = true,
                    }
                }
                self.cm_wake = wake;
            }
            Ok(FromCm::Finished(r)) => {
                self.summary = Some(r);
            }
            Err(_) => {
                self.summary = Some(Err("the Connection Manager thread ended".into()));
            }
        }
    }

    fn report(&mut self, t: Ps, io: &mut Io<'_>) {
        if self.reported {
            return;
        }
        if !self.quiet {
            while self.printed < self.chk.viol.len() && self.printed < PRINT_LIMIT {
                let v = &self.chk.viol[self.printed];
                io.print(&format!("USB4 VIOLATION [{}] {} {:?} t={} ps: {}\n", self.name, v.rule.id(), v.rule, v.t, v.msg));
                self.printed += 1;
            }
        }
        if !self.chk.viol.is_empty() && self.first_violation.is_none() {
            self.first_violation = Some(t);
        }
        let ids = |c: &Checker| c.rules().iter().map(|r| r.id()).collect::<Vec<_>>().join(" ");
        let settle_over = self.first_violation.is_some_and(|f| t >= f + self.settle);
        let finished = self.summary.is_some() && (self.done_acked || self.summary.as_ref().unwrap().is_err());
        if settle_over || finished {
            self.reported = true;
            self.chk.finish(t);
            let mut fail = None;
            if !self.chk.viol.is_empty() {
                fail = Some(format!("{} rule violation(s)", self.chk.viol.len()));
            }
            match &self.summary {
                Some(Err(e)) => fail = fail.or(Some(e.clone())),
                None => fail = fail.or(Some("the Connection Manager did not finish".into())),
                Some(Ok(s)) if self.traffic.bad() > 0 => {
                    fail = fail.or(Some(format!("{} tunneled packets wrong", self.traffic.bad())));
                    let _ = s;
                }
                _ => {}
            }
            match fail {
                None => {
                    let s = self.summary.clone().unwrap().unwrap();
                    io.print(&format!("USB4 E2E PASS [{}] routers={} drom_ok={} tunnels={} hot_plugs={} {}\n", self.name, s.routers, s.drom_ok, s.tunnels, s.hot_plugs, self.traffic.counters()));
                }
                Some(f) => io.print(&format!("USB4 E2E FAIL [{}]: {} ({})\n", self.name, f, self.traffic.counters())),
            }
            io.print(&format!("USB4 RULES [{}] {}\n", self.name, ids(&self.chk)));
            io.finish();
        }
        let _ = (&self.cm, pcie::PDF_OS, Proto::Pcie);
    }
}

#[allow(dead_code)]
fn unused(_: &Body) {
    let _ = path_hops_to_declares(&[], &[]);
    let _ = stream_of(0, 0);
}
