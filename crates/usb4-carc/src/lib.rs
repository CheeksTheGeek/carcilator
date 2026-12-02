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
use usb4::cm::{Cm, CmIo};
use usb4::ctrl::{Body, Ctrl};
use usb4::net::Dir;
use usb4::nhi::{RxDesc, TxDesc};
use usb4::pcie;
use usb4::router::{MS, Ps, US};
use usb4::tlp::Tlp;

pub mod hostif;
pub mod traffic;

use hostif::HostIf;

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
    /// A PCIe Wake event behind the Router with this index (enumeration order) and TopologyID.
    Wake(usize, u64),
    /// Enhanced Uni-Directional time synchronization with this DirSwitchN is on for the Link.
    Tmu(usize, u8),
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
    /// Time Posting operations completed (7.6.3).
    pub posts: u32,
    /// USB3 bandwidth negotiations completed (9.1.2).
    pub bw_nego: u32,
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


/// What a run does (plusargs of the foreign module).
#[derive(Clone, Debug)]
pub struct Opts {
    pub seed: u64,
    pub pkts: u32,
    pub burst: bool,
    pub hold: Ps,
    pub scen: u32,
    pub router: bool,
    pub noack: bool,
    pub retry: Option<u8>,
    pub noseq: bool,
    pub tmo: u8,
    pub credits: u8,
    /// Tunnels to set up: bit 0 PCIe, bit 1 USB3, bit 2 DP.
    pub tun: u32,
    /// A defect of the traffic source (traffic.rs), 0: none.
    pub tfault: u32,
    /// How long the traffic of a tunnel may take in simulated ms (`+USB4_TRAFFIC_MS`).
    pub traffic_ms: u64,
    pub notmu: bool,
    /// A defect of the Connection Manager (`+USB4_CMFAULT=n`, `usb4::cm::Cm::bw_fault`).
    pub cmfault: u32,
    /// `+USB4_WAKE=n`: 1 the Connection Manager enables the Enumerated State PCIe Wake bit of Device 1 and a PCIe Wake event happens there, 2 the same without enabling the bit.
    pub wake: u32,
    /// Packets in flight per direction of a tunnel (`+USB4_INFLIGHT`): the Router's back pressure holds the sources, the credits bound the rest.
    pub inflight: usize,
}

fn plug_and_enumerate(cm: &mut Cm<ChanIo>, link: usize) -> Result<(), String> {
    cm.io.acts.push(Act::Link(link, true));
    cm.pump(3 * MS);
    cm.enumerate_domain().map_err(|e| format!("enumeration behind link {link}: {e:?} ({:?})", cm.log.iter().rev().take(4).collect::<Vec<_>>()))?;
    cm.pump(MS);
    Ok(())
}

fn run_tunnel(cm: &mut Cm<ChanIo>, o: &Opts, kind: traffic::Kind, dev: usize, id: u32, rng: &mut Rng, sum: &mut Summary) -> Result<(), String> {
    let (t, name) = match kind {
        traffic::Kind::Pcie => (cm.setup_pcie(dev), "PCIe"),
        traffic::Kind::Usb3 => (cm.setup_usb3(dev), "USB3"),
        traffic::Kind::Dp => (cm.setup_dp(dev), "DP"),
    };
    let t = t.map_err(|e| format!("{name} tunnel: {e:?}"))?;
    sum.tunnels += 1;
    if kind == traffic::Kind::Pcie && o.tfault == 18 {
        // the Time Disruption bit of the Host Router is set: a Parameter Generator must not answer a PTM Request (11.2.4.1)
        let off = (usb4::cfg::rtr::TMU_CAP + usb4::cfg::tmur::CS_0) as u16;
        let v = cm.read(&[], usb4::ctrl::Cs::Router, 0, off, 1).map_err(|e| format!("{e:?}"))?[0];
        cm.write(&[], usb4::ctrl::Cs::Router, 0, off, &[v | usb4::cfg::tmur::TD]).map_err(|e| format!("{e:?}"))?;
    }
    if kind == traffic::Kind::Usb3 {
        // the Internal USB3 Host Controller negotiates its bandwidth with the Connection Manager (Figures 9-12, 9-13): twice, growing the allocation
        for (up, down) in [(200, 400), (600, 800)] {
            cm.negotiate_usb3_bw(up, down, 0).map_err(|e| format!("USB3 bandwidth negotiation: {e:?} ({:?})", cm.log.iter().rev().take(2).collect::<Vec<_>>()))?;
            sum.bw_nego += 1;
        }
    }
    let fault = match (kind, o.tfault) {
        (traffic::Kind::Pcie, 1..=4 | 16..=18) | (traffic::Kind::Usb3, 5..=7 | 14 | 15) | (traffic::Kind::Dp, 9..=13) => o.tfault,
        _ => 0,
    };
    let count = if kind == traffic::Kind::Dp { o.pkts.max(12) } else { o.pkts };
    let plan = traffic::plan_of(&cm.tunnels[t], id, kind, count, o.seed ^ rng.next_u64(), fault);
    let plan_links: Vec<(usize, Dir, u8)> = plan.declares().iter().map(|(l, d, h, _)| (*l, *d, *h)).collect();
    cm.io.acts.push(Act::Traffic(plan));
    if !cm.io.wait_traffic(id, o.traffic_ms * MS) {
        return Err(format!("{name} traffic did not finish"));
    }
    if o.hold > 0 {
        cm.pump(o.hold);
    }
    cm.io.acts.push(Act::PathRemoved(plan_links));
    cm.io.hand_over(cm.io.now + 1);
    cm.teardown_tunnel(t).map_err(|e| format!("teardown: {e:?}"))?;
    cm.pump(MS);
    Ok(())
}

/// The scenario the Connection Manager thread runs.
fn cm_main(io: ChanIo, o: Opts) -> Result<Summary, String> {
    let mut cm = Cm::new(io);
    cm.noack = o.noack;
    cm.seq_notif = !o.noseq;
    cm.retry_limit = o.retry;
    cm.notif_timeout_ms = o.tmo;
    cm.credits = o.credits;
    cm.bw_fault = o.cmfault as u8;
    let mut rng = Rng::new(o.seed);
    // the Host Router (no Link yet)
    cm.enumerate_domain().map_err(|e| format!("host enumeration: {e:?}"))?;
    if o.scen == 2 {
        router_battery(&mut cm)?;
    }
    plug_and_enumerate(&mut cm, 0)?;
    plug_and_enumerate(&mut cm, 1)?;
    let mut sum = Summary { routers: cm.routers.len(), ..Default::default() };
    if cm.routers.len() != 3 {
        return Err(format!("enumerated {} Routers, expected 3 ({:?})", cm.routers.len(), cm.log));
    }
    sum.drom_ok = cm.routers.iter().filter(|r| r.drom.is_some() && r.drom_defects.is_empty()).count();
    if o.scen != 2 {
        // Time Posting (7.6.3, CTS Time Posting #1 and #3): Device 1 immediately, Device 2 400 us ahead of the Host Router Time
        let day15: u64 = 15 * 24 * 3600 * 1_000_000_000;
        let lt = cm.post_time(1, day15, 1, 20 * MS).map_err(|e| format!("Time Posting: {e:?}"))?;
        if lt < day15 {
            return Err(format!("Time Posting: LocalTime {lt} below the Post Local Time"));
        }
        let hr = cm.read_local_time(0).map_err(|e| format!("Time Posting: {e:?}"))?;
        cm.post_time(2, 3_600_000_000_000, hr + 400_000, 20 * MS).map_err(|e| format!("Time Posting: {e:?}"))?;
        sum.posts += 2;
    }
    if o.wake != 0 && o.scen != 2 {
        // PCIe Wake in the Enumerated state (11.1.4.2): the Connection Manager enables it on Device 1 (not for `+USB4_WAKE=2`), the PCIe device behind Device 1 wakes
        let path = cm.routers[1].path.clone();
        if o.wake == 1 {
            let cs5 = cm.read(&path, usb4::ctrl::Cs::Router, 0, usb4::cfg::rtr::CS_5 as u16, 1).map_err(|e| format!("{e:?}"))?[0];
            cm.write(&path, usb4::ctrl::Cs::Router, 0, usb4::cfg::rtr::CS_5 as u16, &[cs5 | 0x10]).map_err(|e| format!("{e:?}"))?;
        }
        let topo = cm.routers[1].route().topo;
        cm.io.acts.push(Act::Wake(1, topo));
        cm.pump(6 * MS);
    }
    if o.scen != 2 && !o.notmu {
        for dev in 1..=2usize {
            // the Link is declared before the Follow-Up Packets can start (the DFP is enabled last), and withdrawn when the Router does not take part
            cm.io.acts.push(Act::Tmu(dev - 1, 4));
            if !cm.enable_tmu(dev, 4, 16).map_err(|e| format!("TMU: {e:?}"))? {
                cm.io.acts.push(Act::Tmu(dev - 1, 0));
            }
        }
    }
    if o.scen != 2 {
        let mut id = 1;
        for (bit, kind, dev) in [(1, traffic::Kind::Pcie, 2), (2, traffic::Kind::Usb3, 1), (4, traffic::Kind::Dp, 2)] {
            if o.tun & bit != 0 {
                run_tunnel(&mut cm, &o, kind, dev, id, &mut rng, &mut sum)?;
                id += 1;
            }
        }
    }
    if o.scen == 1 {
        // hot unplug of the last Router and plug again, then a tunnel through it
        cm.noack_hp = o.noack;
        cm.io.acts.push(Act::Link(1, false));
        cm.pump(40 * MS);
        let gone = cm.handle_hotplug();
        if gone != 1 {
            return Err(format!("hot unplug removed {gone} Routers"));
        }
        plug_and_enumerate(&mut cm, 1)?;
        if cm.routers.len() != 3 {
            return Err("the Router behind the Link was not enumerated again".into());
        }
        run_tunnel(&mut cm, &o, traffic::Kind::Pcie, 2, 9, &mut rng, &mut sum)?;
    }
    if o.scen == 3 {
        cm.pump(o.hold.max(60 * MS));
    }
    sum.hot_plugs = cm.accepted_hp;
    sum.log = cm.log.clone();
    cm.io.acts.push(Act::Done);
    cm.io.hand_over(cm.io.now + 1);
    Ok(sum)
}

/// A Router test (`+USB4_SCEN=2`): the Connection Manager sends Requests no Router may accept and every answer is judged against 6.4.3.3 by the checker (`dut_is_router`).
fn router_battery(cm: &mut Cm<ChanIo>) -> Result<(), String> {
    use usb4::cfg::rtr;
    use usb4::ctrl::{Cs, Route, ev};
    let host = Route::to_router(&[]);
    // the Host Router's Downstream Facing Port is locked: a Request through it is refused
    cm.io.acts.push(Act::Link(0, true));
    cm.pump(3 * MS);
    let up = |code: u8, r: Result<Ctrl, usb4::cm::CmErr>| match r {
        Err(usb4::cm::CmErr::Notif(c, _)) if c == code => Ok(()),
        o => Err(format!("expected Notification {code}, got {o:?}")),
    };
    let req = |sn: u8, b: Body, route: Route| Ctrl { route, body: { let _ = sn; b } };
    let r = cm.xact(req(1, Body::ReadReq { addr: 0, size: 5, adp: 0, cs: Cs::Router, sn: 1 }, Route::to_router(&[1])));
    up(ev::ERR_LOCK, r)?;
    let r = cm.xact(req(2, Body::WriteReq { addr: 9, size: 3, adp: 0, cs: Cs::Router, sn: 2, data: vec![1, 2] }, host));
    up(ev::ERR_LEN, r)?;
    let r = cm.xact(req(3, Body::ReadReq { addr: 0, size: 61, adp: 0, cs: Cs::Router, sn: 3 }, host));
    up(ev::ERR_LEN, r)?;
    let r = cm.xact(req(0, Body::ReadReq { addr: 0, size: 2, adp: 60, cs: Cs::Adapter, sn: 0 }, host));
    up(ev::ERR_ADP, r)?;
    let r = cm.xact(req(1, Body::ReadReq { addr: 50, size: 10, adp: 0, cs: Cs::Router, sn: 1 }, host));
    up(ev::ERR_ADDR, r)?;
    let _ = rtr::LEN;
    Ok(())
}

/// A stream towards the Routers: DWs waiting to be driven one per clock.
#[derive(Default)]
struct OutQ {
    q: VecDeque<u64>,
}

impl OutQ {
    /// The word to drive this clock: a packet is started only while the Router's back pressure bit `rdy` is 1 (a packet already started is driven whole).
    fn pop(&mut self, rdy: bool) -> u64 {
        match self.q.front() {
            Some(w) if (w >> 33) & 1 == 1 && !rdy => 0,
            Some(_) => self.q.pop_front().unwrap_or(0),
            None => 0,
        }
    }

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
    hif: HostIf,
    nhi_n: u64,
    name: String,
    p_hi_rx: usize,
    p_hi_tx: usize,
    p_loc_rx: Vec<usize>,
    p_loc_tx: Vec<usize>,
    p_hi_rdy: usize,
    p_loc_rdy: Vec<usize>,
    p_tap: [usize; 4],
    p_lu: usize,
    p_wake: usize,
    wake_out: u64,
    wake_clk: u32,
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
        let num = |n: &str, d: u64| init.plusarg(n).and_then(|v| v.parse::<u64>().ok()).unwrap_or(d);
        let scen = num("USB4_SCEN=", 0) as u32;
        let router_mode = scen == 2;
        let o = Opts {
            seed,
            pkts: num("USB4_PKTS=", 40) as u32,
            burst: init.test_plusarg("USB4_BURST"),
            hold: num("USB4_HOLD=", 0) * MS,
            scen,
            router: router_mode,
            noack: init.test_plusarg("USB4_NOACK"),
            retry: init.plusarg("USB4_RETRY=").and_then(|v| v.parse::<u8>().ok()),
            noseq: init.test_plusarg("USB4_NOSEQ"),
            tmo: num("USB4_TMO=", 10) as u8,
            credits: num("USB4_CREDITS=", 8) as u8,
            tun: init.plusarg("USB4_TUN=").map_or(1, |v| v.split(',').fold(0, |a, t| a | match t { "pcie" => 1, "usb3" => 2, "dp" => 4, "all" => 7, _ => 0 })),
            tfault: num("USB4_TFAULT=", 0) as u32,
            traffic_ms: num("USB4_TRAFFIC_MS=", 600),
            notmu: init.test_plusarg("USB4_NOTMU"),
            cmfault: num("USB4_CMFAULT=", 0) as u32,
            wake: num("USB4_WAKE=", 0) as u32,
            inflight: num("USB4_INFLIGHT=", 64) as usize,
        };
        let burst = o.burst;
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
            let r = cm_main(io, o);
            let _ = fin.send(FromCm::Finished(r));
        });
        let mut chk = Checker::new();
        chk.dut_is_router = router_mode;
        chk.strict_paths = true;
        // the driver programs the Host Interface through its Memory BAR (hostif.rs); the Connection Manager's Control Packets use ring 0
        let hif = HostIf::new(num("USB4_NFAULT=", 0) as u32, &mut chk);
        Usb4Env {
            hif,
            nhi_n: 0,
            name: init.instance.to_string(),
            p_hi_rx: idx_out(init, "hi_rx"),
            p_hi_tx: idx_in(init, "hi_tx"),
            p_loc_rx: LOCALS.iter().map(|(n, _, _)| idx_out(init, &format!("{n}_rx"))).collect(),
            p_loc_tx: LOCALS.iter().map(|(n, _, _)| idx_in(init, &format!("{n}_tx"))).collect(),
            p_hi_rdy: idx_in(init, "hi_rdy"),
            p_loc_rdy: LOCALS.iter().map(|(n, _, _)| idx_in(init, &format!("{n}_rdy"))).collect(),
            p_tap: [idx_in(init, "t0d"), idx_in(init, "t0u"), idx_in(init, "t1d"), idx_in(init, "t1u")],
            p_lu: idx_out(init, "lu"),
            p_wake: idx_out(init, "wake"),
            wake_out: 0,
            wake_clk: 0,
            hi_out: OutQ::default(),
            loc_out: (0..LOCALS.len()).map(|_| OutQ::default()).collect(),
            hi_in: In::default(),
            loc_in: (0..LOCALS.len()).map(|_| In::default()).collect(),
            tap_in: Default::default(),
            chk,
            traffic: Traffic::new(seed, burst, num("USB4_INFLIGHT=", 64) as usize),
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
        io.set_output(self.p_wake, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = io.time();
        self.last_t = t;
        let rd = |io: &Io<'_>, p: usize| -> u64 { if io.input_has_x(p) { 0 } else { io.input_u64(p) } };
        // ---- what the Routers send
        if let Some(d) = self.hi_in.push(rd(io, self.p_hi_tx)) {
            self.chk.hi(t, Dir::Up, &d);
            if let Ok((p, _)) = Tlp::from_dws(&d)
                && self.hif.rx_packet(t, &mut self.chk, &p)
            {
                // Receive Ring 0 (Raw Mode): the Host reads the Data Buffer of the descriptor that was completed and gives the descriptor back
                let ring = &self.hif.hi.nhi.rx[0];
                let idx = (ring.cons + ring.size - 1) % ring.size;
                let a = ring.base + 16 * idx as u64;
                let (lo, hi, w2) = (self.hif.hi.nhi.mem.read_dw(a), self.hif.hi.nhi.mem.read_dw(a + 4), self.hif.hi.nhi.mem.read_dw(a + 8));
                let (addr, len, pdf) = (lo as u64 | ((hi as u64) << 32), if w2 & 0xfff == 0 { 4096 } else { (w2 & 0xfff) as usize }, ((w2 >> 12) & 0xf) as u8);
                let data = self.hif.hi.nhi.mem.read(addr, len);
                self.hif.host_post_rx(t, &mut self.chk, 0, RxDesc::posted(addr, 0));
                let dec = usb4::ctrl::decode(&Tlp::tunneled(pdf, 0, &data));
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
                for (st, dws) in self.traffic.on_packet(t, s, &d) {
                    self.loc_out[st].push_packet(&dws);
                }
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
        self.hif.tick(t, &mut self.chk);
        self.chk.advance(t);
        // ---- drive
        // an input that is X (before the Router's first clock) is read as ready
        let ready = |io: &Io<'_>, p: usize| io.input_has_x(p) || io.input_u64(p) & 1 == 1;
        let w = self.hi_out.pop(ready(io, self.p_hi_rdy));
        io.set_output(self.p_hi_rx, w);
        for s in 0..LOCALS.len() {
            let w = self.loc_out[s].pop(ready(io, self.p_loc_rdy[s]));
            io.set_output(self.p_loc_rx[s], w);
        }
        io.set_output(self.p_lu, self.lu);
        if self.wake_clk > 0 {
            self.wake_clk -= 1;
            if self.wake_clk == 0 {
                self.wake_out = 0;
            }
        }
        io.set_output(self.p_wake, self.wake_out);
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
                    // Transmit Ring 0 (Raw Mode): the Connection Manager writes the Control Packet into a Data Buffer and posts a descriptor with the PDF of the packet
                    let buf = 0x10000 + (self.nhi_n % 16) * 0x100;
                    self.nhi_n += 1;
                    self.hif.hi.nhi.mem.write(buf, &tlp.payload);
                    self.hif.host_post_tx(t, &mut self.chk, 0, TxDesc { addr: buf, len: tlp.payload.len() as u16, eof_pdf: tlp.pdf, rs: true, ie: true, ..Default::default() });
                    for p in self.hif.tx_run(t, &mut self.chk, 0) {
                        self.hi_out.push_packet(&p.to_dws());
                    }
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
                        Act::Tmu(l, 0) => self.chk.tmu_off(l),
                        Act::Tmu(l, n) => self.chk.tmu_mode(l, usb4::tmu::Mode::Enhanced { dir_switch_n: n }),
                        Act::Traffic(plan) => {
                            for (link, dir, hop, proto) in plan.declares() {
                                self.chk.declare_path(link, dir, hop, proto);
                            }
                            if plan.kind == traffic::Kind::Pcie
                                && let Some((l, d, h)) = plan.dirs[0].links.first().copied()
                            {
                                // the Host Router's PTM function is the Parameter Generator of the PCIe tunnel
                                self.chk.ptm_declare(l, d, h, usb4::chk_ext::PtmRole::Generator { router: 0 });
                            }
                            self.traffic.start(t, plan);
                        }
                        Act::PathRemoved(v) => {
                            for (l, d, h) in v {
                                self.chk.path_removed(l, d, h);
                            }
                        }
                        Act::Wake(idx, topo) => {
                            self.wake_out |= 1 << idx;
                            self.wake_clk = 8;
                            self.chk.wake_event(t, topo);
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
                    let st = &self.chk.stats;
                    io.print(&format!(
                        "USB4 E2E PASS [{}] routers={} drom_ok={} tunnels={} hot_plugs={} posts={} bw_nego={} wakes={} {} grants={} syncs={} notif_retx={} hp_retx={} acks={} tunneled={} followups={} itps={} nhi_bar={} nhi_irqs={} max_inflight={}\n",
                        self.name,
                        s.routers,
                        s.drom_ok,
                        s.tunnels,
                        s.hot_plugs,
                        s.posts,
                        s.bw_nego,
                        self.chk.ext.wakes(),
                        self.traffic.counters(),
                        st.grants,
                        st.syncs,
                        st.notif_retx,
                        st.hp_retx,
                        st.acks,
                        st.tunneled,
                        st.followups,
                        self.chk.proto.itps,
                        self.chk.nhi.accesses,
                        self.chk.nhi.irqs,
                        self.traffic.max_inflight
                    ));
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
    let _ = stream_of(0, 0);
}
