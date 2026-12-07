// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A Router model at the packet level (USB4 Chapters 5 and 6): adapters with their configuration spaces, routing tables built from the Path Configuration Space, per-Path credit
//! based flow control on both sides of a Link (5.3.2), the three-layer egress scheduler (5.3.3), Control Packet routing and processing (6.4.3), notifications with
//! acknowledgement and retry limit (6.5, 6.6, ECN "Notification Packet Retry Limit"), hot plug and hot unplug events (6.8), enumeration (6.7) and path teardown (5.4).
//! Time is explicit: every call takes `now` in ps. Router Operations are in `ops.rs`.

use crate::cfg::*;
use crate::codec;
use crate::ctrl::{self, Body, Cs, Ctrl, Route, ev};
use crate::tlp::{self, Class, GrantRec, HOP_CTRL, Tlp};
use std::collections::VecDeque;

pub type Ps = u64;
pub const US: Ps = 1_000_000;
pub const MS: Ps = 1_000_000_000;
pub const NS: Ps = 1_000;
/// tCredits, tSync, tCPResponse, tCPForward (Tables 5-16, 6-13).
pub const T_CREDITS: Ps = 200 * US;
pub const T_SYNC: Ps = 64 * MS;
pub const T_CP_RESPONSE: Ps = 2 * MS;
pub const T_CP_FORWARD: Ps = 500 * US;
/// How often this model sends Credit Grant Records and Credit Sync Packets: inside the limits above ("defined here").
pub const GRANT_PERIOD: Ps = 100 * US;
pub const SYNC_PERIOD: Ps = 32 * MS;
/// Bytes per weight unit of the Path Scheduler quantum ("defined here"): a quantum of `weight * QUANTUM` bytes per round, at least one maximal packet per round at weight 4.
pub const QUANTUM: i64 = 64;

/// Router state (6.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rstate {
    UninitUnplugged,
    UninitPlugged,
    Enumerated,
    Sleep,
}

/// What a Router is built from.
#[derive(Clone, Debug)]
pub struct RouterSpec {
    pub host: bool,
    /// Downstream Facing USB4 Ports.
    pub dfp: u8,
    pub pcie: bool,
    pub usb3: bool,
    pub dp_in: u8,
    pub dp_out: u8,
    pub vendor: u16,
    pub product: u16,
    pub uuid: u64,
    pub tmu: bool,
    pub max_in_hopid: u8,
    pub buffers: u16,
    pub drom: Vec<u8>,
    /// NVM size in DWs (0: NVM Router Operations answer "Operation Not Supported", ECN "Converting NVM Router Operation to Optional").
    pub nvm_dws: usize,
    pub counter_sets: u16,
}

impl RouterSpec {
    pub fn host(dfp: u8) -> RouterSpec {
        RouterSpec { host: true, dfp, pcie: true, usb3: true, dp_in: 1, dp_out: 0, vendor: 0x1d6b, product: 1, uuid: 0xa000_0000_0000_0000, tmu: true, max_in_hopid: 31, buffers: 64, drom: vec![], nvm_dws: 0, counter_sets: 4 }
    }

    pub fn device(dfp: u8) -> RouterSpec {
        RouterSpec { host: false, dfp, pcie: true, usb3: true, dp_in: 0, dp_out: 1, vendor: 0x1d6b, product: 2, uuid: 0xb000_0000_0000_0000, tmu: true, max_in_hopid: 31, buffers: 64, drom: vec![], nvm_dws: 64, counter_sets: 4 }
    }
}

/// One Adapter of a Router.
#[derive(Clone, Debug)]
pub struct Adapter {
    pub kind: Kind,
    pub number: u8,
    pub cs: Space,
    pub paths: PathSpace,
    pub counters: Counters,
    /// Lane Adapter: the Link is in CL0 (Active). Protocol Adapter: plugged / paired.
    pub link_up: bool,
    /// Lane Adapter: a Router is detected at the far end (Plugged); set by the environment.
    pub peer: bool,
    // ingress (this adapter receiving)
    inq: Vec<VecDeque<Tlp>>,
    pca: Vec<u8>,
    pcr: Vec<u8>,
    grant_due: Vec<bool>,
    last_grant: Vec<Ps>,
    shared_q: usize,
    sca: u8,
    scr: u8,
    shared_due: bool,
    // egress (this adapter transmitting)
    pcc: Vec<u8>,
    pcl: Vec<u8>,
    scc: u8,
    scl: u8,
    last_sync: Vec<Ps>,
    last_shared_sync: Ps,
    lm_q: VecDeque<Tlp>,
    ctrl_q: VecDeque<Tlp>,
    drr: Vec<i64>,
    rr: usize,
    /// Tunneled Packets delivered to a Protocol Adapter (or the Host Interface Adapter): `(arrival time, packet)`.
    pub delivered: Vec<(Ps, Tlp)>,
    /// Packets that failed on ingress and why (statistics for tests).
    pub dropped: Vec<&'static str>,
    /// Lane Adapter: the Link is in a Low Power state (Table 5-11): no periodic Credit Grant or Credit Sync Packets, a Credit Grant only after a dequeue.
    pub low_power: bool,
}

/// A pending event that needs an acknowledgement from the connection manager (6.6, 6.8).
#[derive(Clone, Debug)]
struct Pending {
    pkt: Ctrl,
    sent: Ps,
    retries: u32,
}

/// The Router.
#[derive(Clone, Debug)]
pub struct Router {
    pub spec: RouterSpec,
    pub state: Rstate,
    pub cs: Space,
    pub adapters: Vec<Adapter>,
    pub upstream: u8,
    pub drom: Vec<u8>,
    pub nvm: Vec<u32>,
    pub(crate) nvm_off: usize,
    pub(crate) op_idx_pcie: usize,
    pub(crate) op_idx_conn: usize,
    pub(crate) dp_alloc: Vec<u8>,
    pub(crate) dp_conn: Vec<(u8, u8)>,
    pub(crate) caps_enabled: [bool; 8],
    pub(crate) retry_limit: u8,
    pub(crate) block_sb: bool,
    events: VecDeque<(Ctrl, bool)>,
    pending_notif: Option<Pending>,
    pending_hp: Option<Pending>,
    notif_sq: bool,
    hp_last: Vec<Option<bool>>,
    pub now: Ps,
    /// Number of Control Packets this Router dropped because of a bad CRC (6.4.4).
    pub crc_drops: u32,
    /// Number of retransmissions of the pending Notification / Hot Plug packets, for tests.
    pub retx: u32,
    /// Fault injection: extra delay of every response (for the response timing rule).
    pub fault_response_delay: Ps,
    /// USB3 bandwidth negotiation (9.1.2): the time the Router takes to set the Host Controller Ack bit after the Connection Manager Request bit, per Adapter the time the Request was set.
    pub hca_delay: Ps,
    hca_req: Vec<Option<Ps>>,
    /// What the Internal USB3 Host Controller would consume (upstream, downstream) in units of the bandwidth fields.
    pub usb3_demand: (u32, u32),
    /// Time Posting (7.6.3): the LocalTime counter is the Router's time plus this offset in ns; `post_armed` after the write of Post Time High. Defect `post_early`: the Post Time is
    /// applied at once, whatever the Host Router Time.
    pub lt_off: i64,
    post_armed: bool,
    pub post_early: bool,
    /// Defect: the Router never applies a Post Time (U4-T10).
    pub post_never: bool,
    /// Host Router Reset also disconnects every Downstream Facing Port whose Link is up (6.10: SBTX low for tDisconnectTx): the Link is taken down and `pending_disconnect` names the Adapters
    /// whose Logical Layer is asked to disconnect (`LowerRequest::Disconnect`); off: the Links stay up and the Router detects the far end again at once (the direct Domain).
    pub disconnect_on_hrr: bool,
    pub pending_disconnect: Vec<u8>,
    pub wake_ignored: bool,
    pub wake_always: bool,
    pub dp_bw_silent: bool,
    pub dp_dr_early: bool,
    pub stats: Stats,
}

/// Counters for tests and the E2E summary.
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub forwarded: u64,
    pub ctrl_handled: u64,
    pub credit_grants: u64,
    pub credit_syncs: u64,
    pub hec_corrected: u64,
    pub hec_dropped: u64,
    pub hot_plug_events: u64,
}

fn mkvec<T: Clone>(v: T) -> Vec<T> {
    vec![v; 128]
}

impl Adapter {
    fn new(kind: Kind, number: u8, spec: &RouterSpec) -> Adapter {
        let max_in = spec.max_in_hopid;
        let p = AdpParams { kind, number, max_in_hopid: max_in, max_out_hopid: max_in, total_buffers: spec.buffers, counter_sets: if kind.is_lane() { spec.counter_sets } else { 0 }, host: spec.host };
        let cs = adapter_space(&p);
        let mut paths = PathSpace::new(kind, max_in);
        if paths.has_path0 {
            paths.entries[0].credits = 4;
        }
        Adapter {
            kind,
            number,
            cs,
            paths,
            counters: Counters::new(p.counter_sets as usize),
            link_up: false,
            peer: false,
            inq: (0..128).map(|_| VecDeque::new()).collect(),
            pca: mkvec(0),
            pcr: mkvec(0),
            grant_due: mkvec(false),
            last_grant: mkvec(0),
            shared_q: 0,
            sca: 0,
            scr: 0,
            shared_due: false,
            pcc: mkvec(0),
            pcl: mkvec(0),
            scc: 0,
            scl: 0,
            last_sync: mkvec(0),
            last_shared_sync: 0,
            lm_q: VecDeque::new(),
            ctrl_q: VecDeque::new(),
            drr: vec![0; 64 * 128],
            rr: 0,
            delivered: vec![],
            dropped: vec![],
            low_power: false,
        }
    }

    pub fn is_lane0(&self) -> bool {
        matches!(self.kind, Kind::Lane { lane1: false, .. })
    }

    fn lane_cap(&self) -> usize {
        adp::CAPS
    }

    fn port_cap(&self) -> Option<usize> {
        if self.is_lane0() { Some(adp::CAPS + lane::LEN + tmua::LEN) } else { None }
    }

    pub fn locked(&self) -> bool {
        self.cs.peek(adp::CS_4) & adp::LOCK != 0
    }

    /// Adapter State field of a Lane Adapter (CLd while no Link).
    fn set_lane_state(&mut self, up: bool) {
        let c = self.lane_cap() + lane::CS_1;
        let v = self.cs.regs[c] & !(0xf << 26);
        self.cs.regs[c] = v | ((if up { lane::STATE_CL0 } else { lane::STATE_CLD }) << 26);
    }

}

impl Router {
    pub fn new(spec: RouterSpec) -> Router {
        let mut kinds: Vec<Kind> = vec![Kind::Control];
        let mut n_dfp = spec.dfp as usize;
        if spec.host {
            for _ in 0..n_dfp {
                kinds.push(Kind::Lane { upstream: false, lane1: false });
                kinds.push(Kind::Lane { upstream: false, lane1: true });
            }
            kinds.push(Kind::HostInterface);
        } else {
            kinds.push(Kind::Lane { upstream: true, lane1: false });
            kinds.push(Kind::Lane { upstream: true, lane1: true });
            for _ in 0..n_dfp {
                kinds.push(Kind::Lane { upstream: false, lane1: false });
                kinds.push(Kind::Lane { upstream: false, lane1: true });
            }
        }
        if spec.pcie {
            if !spec.host {
                kinds.push(Kind::PcieUp);
            }
            for _ in 0..n_dfp {
                kinds.push(Kind::PcieDown);
            }
        }
        if spec.usb3 {
            if !spec.host {
                kinds.push(Kind::Usb3GxUp);
            }
            for _ in 0..n_dfp {
                kinds.push(Kind::Usb3GxDown);
            }
        }
        for _ in 0..spec.dp_in {
            kinds.push(Kind::DpIn);
        }
        for _ in 0..spec.dp_out {
            kinds.push(Kind::DpOut);
            kinds.push(Kind::DpOutAux);
        }
        n_dfp = kinds.len();
        let adapters: Vec<Adapter> = kinds.iter().enumerate().map(|(i, k)| Adapter::new(*k, i as u8, &spec)).collect();
        let upstream = if spec.host { adapters.iter().position(|a| a.kind == Kind::HostInterface).unwrap() as u8 } else { 1 };
        let rp = RtrParams { vendor: spec.vendor, product: spec.product, revision: 1, upstream_adapter: upstream, max_adapter: (n_dfp - 1) as u8, uuid: spec.uuid, tmu_supported: spec.tmu, host: spec.host };
        let cs = router_space(&rp);
        let n_adp = adapters.len();
        let nvm = vec![0; spec.nvm_dws];
        let drom = spec.drom.clone();
        let dpin = spec.dp_in as usize;
        let is_host = spec.host;
        let mut r = Router {
            spec,
            state: if is_host { Rstate::UninitPlugged } else { Rstate::UninitUnplugged },
            cs,
            adapters,
            upstream,
            drom,
            nvm,
            nvm_off: 0,
            op_idx_pcie: 0,
            op_idx_conn: 0,
            dp_alloc: vec![0; n_adp.max(dpin)],
            dp_conn: vec![],
            caps_enabled: [false; 8],
            retry_limit: 0,
            block_sb: false,
            events: VecDeque::new(),
            pending_notif: None,
            pending_hp: None,
            notif_sq: false,
            hp_last: vec![None; n_adp],
            now: 0,
            crc_drops: 0,
            retx: 0,
            fault_response_delay: 0,
            hca_delay: 20 * US,
            hca_req: vec![None; n_adp],
            usb3_demand: (300, 500),
            lt_off: 0,
            post_armed: false,
            post_early: false,
            post_never: false,
            disconnect_on_hrr: false,
            pending_disconnect: Vec::new(),
            wake_ignored: false,
            wake_always: false,
            dp_bw_silent: false,
            dp_dr_early: false,
            stats: Stats::default(),
        };
        r.reset_cs_defaults();
        r
    }

    fn reset_cs_defaults(&mut self) {
        // every Downstream Facing Lane Adapter is locked until the Connection Manager unlocks it (6.7)
        for a in self.adapters.iter_mut().filter(|a| matches!(a.kind, Kind::Lane { upstream: false, .. })) {
            a.cs.regs[adp::CS_4] |= adp::LOCK;
        }
    }

    pub fn depth(&self) -> u8 {
        ((self.cs.peek(rtr::CS_1) >> 20) & 7) as u8
    }

    pub fn topo(&self) -> u64 {
        ((self.cs.peek(rtr::TOPO_HIGH) & 0x00ff_ffff) as u64) << 32 | self.cs.peek(rtr::TOPO_LOW) as u64
    }

    pub fn topo_valid(&self) -> bool {
        self.cs.peek(rtr::TOPO_HIGH) & rtr::TOPO_VALID != 0
    }

    pub fn notif_timeout_ps(&self) -> Ps {
        (self.cs.peek(rtr::CS_4) & 0xff) as Ps * MS
    }

    pub fn max_adapter(&self) -> u8 {
        ((self.cs.peek(rtr::CS_1) >> 14) & 0x3f) as u8
    }

    /// The adapter numbers of the Lane 0 Adapters of the Downstream Facing Ports.
    pub fn dfp_lane0(&self) -> Vec<u8> {
        self.adapters.iter().filter(|a| matches!(a.kind, Kind::Lane { upstream: false, lane1: false })).map(|a| a.number).collect()
    }

    pub fn adapter(&self, n: u8) -> Option<&Adapter> {
        self.adapters.get(n as usize)
    }

    /// The Lane 0 Adapter paired with the protocol Adapter `n` (5.2.5: USB4 Ports and PCIe / USB3 Adapters are paired in order of increasing Adapter Numbers).
    pub fn paired_lane0(&self, n: u8) -> Option<u8> {
        let a = self.adapter(n)?;
        let lanes: Vec<u8> = self.adapters.iter().filter(|x| matches!(x.kind, Kind::Lane { lane1: false, .. })).map(|x| x.number).collect();
        let same = |x: &Adapter| std::mem::discriminant(&x.kind) == std::mem::discriminant(&a.kind) || matches!((x.kind, a.kind), (Kind::PcieUp, Kind::PcieDown) | (Kind::PcieDown, Kind::PcieUp) | (Kind::Usb3GxUp, Kind::Usb3GxDown) | (Kind::Usb3GxDown, Kind::Usb3GxUp));
        let idx = self.adapters.iter().filter(|x| same(x)).position(|x| x.number == n)?;
        lanes.get(idx).copied()
    }

    // ---- environment events -----------------------------------------------------------------------------------------

    /// The environment detects (or no longer detects) a Router at the far end of the Lane 0 Adapter `n` and the Link reaches CL0 (`up`) or is lost.
    pub fn link_event(&mut self, n: u8, up: bool, now: Ps) {
        self.now = now;
        let (lane0, upstream) = match self.adapters.get(n as usize).map(|a| (a.kind, a.link_up)) {
            Some((Kind::Lane { lane1: false, upstream, .. }, _)) => (true, upstream),
            Some((Kind::Lane { upstream, .. }, _)) => (false, upstream),
            _ => return,
        };
        let a = &mut self.adapters[n as usize];
        if a.link_up == up {
            return;
        }
        a.link_up = up;
        a.peer = up;
        a.set_lane_state(up);
        if lane0 {
            a.cs.regs[adp::CS_4] = (a.cs.regs[adp::CS_4] & !adp::PLUGGED) | if up { adp::PLUGGED } else { 0 };
            let pc = a.port_cap().unwrap();
            a.cs.regs[pc + port::CS_18] = (a.cs.regs[pc + port::CS_18] & !port::ROUTER_DETECTED) | if up { port::ROUTER_DETECTED } else { 0 };
        }
        if up {
            if lane0 {
                // 5.3.2.1.2: when a Link first becomes Active a Lane 0 Adapter sends a Credit Grant Record for HopID 0
                let c0 = a.paths.entries[0].credits;
                a.pca[0] = c0;
                a.pcr[0] = 0;
                a.pcc[0] = 0;
                a.pcl[0] = 0;
                a.grant_due[0] = true;
                a.last_grant[0] = now;
                a.last_sync[0] = now;
                if self.state == Rstate::UninitUnplugged && upstream {
                    self.state = Rstate::UninitPlugged;
                }
                if !upstream {
                    self.queue_hot_plug(n, false);
                }
            }
        } else if lane0 {
            let a = &mut self.adapters[n as usize];
            a.inq.iter_mut().for_each(|q| q.clear());
            a.lm_q.clear();
            a.ctrl_q.clear();
            if !upstream {
                a.cs.regs[adp::CS_4] |= adp::LOCK;
                self.queue_hot_plug(n, true);
            } else {
                self.disconnect_upstream();
            }
        }
    }

    /// The Link of Lane Adapter `n` entered (`on`) or left a Low Power state (Table 5-11).
    pub fn set_low_power(&mut self, n: u8, on: bool, now: Ps) {
        self.now = now;
        if let Some(a) = self.adapters.get_mut(n as usize) {
            a.low_power = on;
        }
    }

    /// Host Router Reset (6.10): the Host Router goes to the Uninitialized Plugged state, discards its packets, removes every Path and restores every Configuration Space to its
    /// defaults, except the Target Link Speed field and the Request RS-FEC Gen 2 / Gen 3 bits, which keep their value.
    pub fn host_router_reset(&mut self) {
        let keep: Vec<(usize, u32, u32)> = self
            .adapters
            .iter()
            .filter(|a| a.is_lane0())
            .map(|a| {
                let lc = a.lane_cap();
                let pc = a.port_cap();
                (a.number as usize, a.cs.peek(lc + lane::CS_1) & 0xf, pc.map_or(0, |p| a.cs.peek(p + port::CS_19) & (port::RS2 | port::RS3)))
            })
            .collect();
        let up_nums: Vec<(u8, bool, bool)> = self.adapters.iter().map(|a| (a.number, a.link_up, a.peer)).collect();
        let fresh = Router::new(self.spec.clone());
        let drom = std::mem::take(&mut self.drom);
        let nvm = std::mem::take(&mut self.nvm);
        let dis = self.disconnect_on_hrr;
        *self = Router { drom, nvm, now: self.now, disconnect_on_hrr: dis, ..fresh };
        let now = self.now;
        for (n, up, peer) in up_nums {
            self.adapters[n as usize].link_up = up;
            self.adapters[n as usize].peer = peer;
            if dis && up && self.adapters[n as usize].is_lane0() && !matches!(self.adapters[n as usize].kind, Kind::Lane { upstream: true, .. }) {
                // the Downstream Facing Port disconnects: the Link goes down (the Logical Layer reports the Unplug) and comes back when it trained again
                self.adapters[n as usize].link_up = false;
                self.adapters[n as usize].peer = false;
                self.adapters[n as usize].set_lane_state(false);
                self.pending_disconnect.push(n);
                continue;
            }
            // the Links stay up in this model: the Lane Adapters detect the Router at the far end again (Plugged), the first Credit Grant for HopID 0 follows (5.3.2.1.2). 6.10 also
            // disconnects each Downstream Facing Port (SBTX low for tDisconnectTx); the Logical Layer Port model has no reconnect, so `usb4-int` does not drive it (README usb4-int)
            if up && self.adapters[n as usize].is_lane0() {
                self.adapters[n as usize].link_up = false;
                self.link_event(n, true, now);
            }        }
        for (n, tls, fec) in keep {
            let a = &mut self.adapters[n];
            let lc = a.lane_cap();
            a.cs.regs[lc + lane::CS_1] = (a.cs.regs[lc + lane::CS_1] & !0xf) | tls;
            if let Some(p) = a.port_cap() {
                a.cs.regs[p + port::CS_19] = (a.cs.regs[p + port::CS_19] & !(port::RS2 | port::RS3)) | fec;
            }
        }
        self.state = Rstate::UninitPlugged;
    }

    /// The Upstream Facing Port is disconnected (6.3.1): remove all Paths, restore the configuration spaces.
    fn disconnect_upstream(&mut self) {
        let keep_spec = self.spec.clone();
        let up_nums: Vec<(u8, bool, bool)> = self.adapters.iter().map(|a| (a.number, a.link_up, a.peer)).collect();
        let fresh = Router::new(keep_spec);
        let drom = std::mem::take(&mut self.drom);
        let nvm = std::mem::take(&mut self.nvm);
        *self = Router { drom, nvm, now: self.now, ..fresh };
        for (n, up, peer) in up_nums {
            if n != self.upstream && up {
                self.adapters[n as usize].link_up = up;
                self.adapters[n as usize].peer = peer;
            }
        }
        self.state = Rstate::UninitUnplugged;
    }

    /// A Protocol Adapter becomes plugged / paired (DP: a monitor is connected; Hot Plug Event for DP adapters, 6.8, 10.3.3).
    pub fn adapter_plug(&mut self, n: u8, plugged: bool, now: Ps) {
        self.now = now;
        if let Some(a) = self.adapters.get_mut(n as usize) {
            a.link_up = plugged;
        }
    }

    fn queue_hot_plug(&mut self, n: u8, unplug: bool) {
        if self.state != Rstate::Enumerated {
            // 6.8.1.2: an Uninitialized Router sends no Hot Plug Event Packet until it is enumerated; the condition is re-evaluated at enumeration
            return;
        }
        if self.adapters[n as usize].cs.peek(adp::CS_5) & adp::DHP != 0 {
            return;
        }
        // 6.8: never two consecutive Hot Plug or Hot Unplug events for an Adapter
        if self.hp_last[n as usize] == Some(unplug) {
            return;
        }
        // an event that cancels the one still waiting needs no packets (6.8 implementation note)
        if let Some(pos) = self.events.iter().position(|(c, hp)| *hp && matches!(c.body, Body::HotPlug { adp, unplug: u } if adp == n && u != unplug)) {
            self.events.remove(pos);
            self.hp_last[n as usize] = Some(unplug);
            return;
        }
        self.hp_last[n as usize] = Some(unplug);
        let route = self.own_route(true);
        self.events.push_back((Ctrl { route, body: Body::HotPlug { adp: n, unplug } }, true));
    }

    fn own_route(&self, cm: bool) -> Route {
        Route { cm, rsvd: 0, topo: self.topo() }
    }

    // ---- receive ------------------------------------------------------------------------------------------------------

    /// A DW stream (one Transport Layer Packet) arrives on a Lane Adapter from its Link.
    pub fn rx_dws(&mut self, n: u8, dws: &[u32], now: Ps) {
        self.now = now;
        let Some(a) = self.adapters.get(n as usize) else { return };
        if !a.kind.is_lane() || !a.link_up {
            return;
        }
        match Tlp::from_dws(dws) {
            Ok((t, corrected)) => {
                if corrected {
                    self.stats.hec_corrected += 1;
                }
                self.rx(n, t, now);
            }
            Err(_) => self.hec_error(n),
        }
    }

    /// Uncorrectable HEC error (5.1.2.1.1): drop the packet, set the HEC Error bit, count, report if enabled; the Link retrains.
    fn hec_error(&mut self, n: u8) {
        self.stats.hec_dropped += 1;
        let a = &mut self.adapters[n as usize];
        a.dropped.push("hec");
        a.cs.regs[adp::CS_3] |= adp::HE;
        let c = a.cs.regs[adp::HEC_ERRORS];
        a.cs.regs[adp::HEC_ERRORS] = c.saturating_add(1);
        let (en, dfp) = (a.cs.regs[adp::CS_5] & adp::HEE != 0, matches!(a.kind, Kind::Lane { upstream: false, .. }));
        if en && dfp {
            self.notify(ev::ERR_HEC, n);
        }
    }

    /// A Transport Layer Packet (HEC verified) arrives on an Adapter. For a Lane Adapter this is the ingress of 5.2.4; a Protocol Adapter's own transmitter uses `inject`.
    pub fn rx(&mut self, n: u8, t: Tlp, now: Ps) {
        self.now = now;
        match t.class() {
            Class::Idle | Class::Dropped | Class::Undefined => {}
            Class::CreditGrant => self.rx_credit_grant(n, &t),
            Class::SharedSync => self.rx_shared_sync(n, &t),
            Class::PathSync => self.rx_path_sync(n, &t),
            Class::Tmu => {}
            Class::Control => self.rx_path(n, 0, t),
            Class::Tunneled => {
                let h = t.hop;
                self.rx_path(n, h, t)
            }
        }
    }

    /// A Protocol Adapter (or the Host Interface) hands a packet to its Transport Layer: it enters the Path with the packet's HopID.
    pub fn inject(&mut self, n: u8, t: Tlp, now: Ps) {
        self.now = now;
        if t.hop == HOP_CTRL {
            self.rx_path(n, 0, t);
        } else {
            let h = t.hop;
            self.rx_path(n, h, t)
        }
    }

    fn rx_path(&mut self, n: u8, hop: u8, t: Tlp) {
        let kind = self.adapters[n as usize].kind;
        if hop == 0 {
            // HopID 0 goes to the Control Adapter (5.2.4.1); Lane Adapters and the Host Interface Adapter only
            if !(kind.is_lane() || kind == Kind::HostInterface) {
                return;
            }
            let a = &mut self.adapters[n as usize];
            a.pcr[0] = a.pcr[0].wrapping_add(1);
            // dedicated buffer of Path 0: dequeued immediately by the Control Adapter, so the credit returns
            a.pca[0] = a.pca[0].wrapping_add(1);
            a.grant_due[0] = true;
            self.ctrl_in(n, t);
            return;
        }
        let max_in = self.adapters[n as usize].paths.max_in;
        let supp = t.supp;
        if supp {
            return;
        }
        let a = &mut self.adapters[n as usize];
        if hop > max_in || !a.paths.entries.get(hop as usize).is_some_and(|e| e.valid) || !(hop >= a.paths.first_hop) {
            // 5.2.4.3: Valid bit 0 or HopID greater than Max Input HopID: dropped, counted as an invalid HopID error (ADP_CS_7)
            let c = a.cs.regs[adp::INVALID_HOPID];
            a.cs.regs[adp::INVALID_HOPID] = c.saturating_add(1);
            a.dropped.push("hopid");
            return;
        }
        let e = a.paths.entries[hop as usize];
        let out_ok = (e.out_adapter as usize) < self.adapters.len() && e.out_adapter <= self.max_adapter() && self.adapters[e.out_adapter as usize].paths.max_out_ok(e.out_hopid, self.adapters[e.out_adapter as usize].cs.peek(adp::CS_5));
        let a = &mut self.adapters[n as usize];
        if !out_ok {
            a.dropped.push("egress");
            return;
        }
        let is_lane = a.kind.is_lane();
        if is_lane && (e.ifc || e.ise) {
            // flow controlled: a buffer must have space (5.3.2.1.2)
            let cap = if e.ifc {
                e.credits as usize
            } else {
                ((a.cs.regs[adp::CS_5] >> 22) & 0x7f) as usize
            };
            let used = if e.ise && !e.ifc { a.shared_q } else { a.inq[hop as usize].len() };
            let shared_full = e.ise && a.shared_q >= ((a.cs.regs[adp::CS_5] >> 22) & 0x7f) as usize;
            if used >= cap || shared_full {
                a.cs.regs[adp::CS_3] |= adp::FCE;
                a.dropped.push("fc");
                let id = e.counter_id as usize;
                if e.ce {
                    a.counters.dropped(id);
                }
                if a.cs.regs[adp::CS_5] & adp::FCEE != 0 {
                    self.notify(ev::ERR_FC, n);
                }
                return;
            }
            if e.ifc {
                a.pcr[hop as usize] = a.pcr[hop as usize].wrapping_add(1);
            }
            if e.ise {
                a.scr = a.scr.wrapping_add(1);
                a.shared_q += 1;
            }
        } else if is_lane {
            // Flow Control Disabled: dropped when the non-flow-controlled buffer is full
            let used: usize = a.paths.entries.iter().enumerate().filter(|(h, p)| *h >= 8 && p.valid && !p.ifc && !p.ise).map(|(h, _)| a.inq[h].len()).sum();
            if used >= (a.cs.regs[adp::CS_4] & 0x3ff) as usize {
                a.dropped.push("nfc");
                if e.ce {
                    a.counters.dropped(e.counter_id as usize);
                }
                return;
            }
        }
        if e.ce {
            let bytes = if a.cs.regs[adp::CS_1] & (1 << 21) != 0 { t.payload.len() as u64 } else { 1 };
            a.counters.count(e.counter_id as usize, bytes);
        }
        a.inq[hop as usize].push_back(t);
    }

    fn rx_credit_grant(&mut self, n: u8, t: &Tlp) {
        if !self.adapters[n as usize].kind.is_lane() || t.payload.len() > 256 {
            return;
        }
        for r in tlp::grant_records(t) {
            let Some((r, _corrected)) = r else {
                let a = &mut self.adapters[n as usize];
                let c = a.cs.regs[adp::ECC_ERRORS];
                a.cs.regs[adp::ECC_ERRORS] = c.saturating_add(1);
                continue;
            };
            if r.shared {
                self.adapters[n as usize].scl = r.credits;
                continue;
            }
            // dropped when the HopID does not match an enabled Path of the Egress Adapter (5.3.2.1.3)
            let enabled = r.hop == 0 || self.egress_enabled(n, r.hop);
            if enabled {
                self.adapters[n as usize].pcl[r.hop as usize] = r.credits;
            }
        }
    }

    fn egress_enabled(&self, e: u8, out_hop: u8) -> bool {
        self.adapters.iter().any(|a| a.paths.entries.iter().enumerate().any(|(h, p)| h != 0 && p.valid && p.out_adapter == e && p.out_hopid == out_hop && a.paths.has_hop(h as u8)))
    }

    fn egress_flow(&self, e: u8, out_hop: u8) -> (bool, bool) {
        let mut efc = false;
        let mut ese = false;
        for a in &self.adapters {
            for (h, p) in a.paths.entries.iter().enumerate() {
                if h != 0 && p.valid && p.out_adapter == e && p.out_hopid == out_hop {
                    efc |= p.efc;
                    ese |= p.ese;
                }
            }
        }
        (efc, ese)
    }

    fn rx_path_sync(&mut self, n: u8, t: &Tlp) {
        let hop = t.hop;
        let a = &mut self.adapters[n as usize];
        if !a.kind.is_lane() || !a.paths.entries.get(hop as usize).is_some_and(|e| e.valid) {
            return; // 5.4.2: discarded while the Valid bit is 0
        }
        match tlp::sync_count(t) {
            Some((pcc, _, _)) => {
                // 5.3.2.1.2: PCA = PCA + (PCC - PCR + 256) mod 256, then PCR = PCC
                let h = hop as usize;
                a.pca[h] = a.pca[h].wrapping_add(pcc.wrapping_sub(a.pcr[h]));
                a.pcr[h] = pcc;
                a.grant_due[h] = true;
            }
            None => {
                let c = a.cs.regs[adp::ECC_ERRORS];
                a.cs.regs[adp::ECC_ERRORS] = c.saturating_add(1);
            }
        }
    }

    fn rx_shared_sync(&mut self, n: u8, t: &Tlp) {
        let a = &mut self.adapters[n as usize];
        if !a.kind.is_lane() {
            return;
        }
        match tlp::sync_count(t) {
            Some((scc, _, _)) => {
                a.sca = a.sca.wrapping_add(scc.wrapping_sub(a.scr));
                a.scr = scc;
                a.shared_due = true;
            }
            None => {
                let c = a.cs.regs[adp::ECC_ERRORS];
                a.cs.regs[adp::ECC_ERRORS] = c.saturating_add(1);
            }
        }
    }

    // ---- the Control Adapter (6.4.3) ---------------------------------------------------------------------------------

    fn ctrl_in(&mut self, from: u8, t: Tlp) {
        let d = ctrl::decode(&t);
        if !d.crc_ok {
            self.crc_drops += 1; // 6.4.4: a packet that fails the CRC check is discarded
            return;
        }
        let Some(c) = d.ctrl else { return };
        self.stats.ctrl_handled += 1;
        if c.route.cm {
            // upstream-bound (6.4.3.1): an Uninitialized Router discards, an Enumerated Router forwards to its Upstream Adapter
            if self.state == Rstate::Enumerated || self.state == Rstate::Sleep {
                let up = self.upstream;
                self.adapters[up as usize].ctrl_q.push_back(t);
            }
            return;
        }
        if from == self.upstream {
            if !self.topo_valid() {
                if matches!(c.body, Body::ReadReq { cs: Cs::Router, .. } | Body::WriteReq { cs: Cs::Router, .. }) {
                    self.process_rw(from, c, d.len_ok);
                }
                return;
            }
            let level = self.depth() as usize;
            let eg = c.route.level(level);
            if eg == 0 {
                self.enumerated_flow(from, c, d.len_ok);
                return;
            }
            let Some(a) = self.adapters.get(eg as usize).filter(|_| eg <= self.max_adapter()) else {
                self.notify(ev::ERR_ADP, eg);
                return;
            };
            if !a.kind.is_lane() {
                self.notify(ev::ERR_ADP, eg);
            } else if !a.link_up {
                self.notify(ev::ERR_CONN, eg);
            } else if a.locked() {
                self.notify(ev::ERR_LOCK, eg);
            } else {
                self.adapters[eg as usize].ctrl_q.push_back(t);
            }
        } else if !self.topo_valid() {
            if matches!(c.body, Body::ReadReq { .. } | Body::WriteReq { .. }) {
                self.notify_on(from, ev::ERR_NUA, 0);
            }
        } else if matches!(c.body, Body::IdReq { .. } | Body::IdResp { .. }) {
            // 6.4.3.2: replace the Route String with the receiving Router's within its Domain plus the ingress Adapter Number, set CM, fix the CRC
            let mut r = self.own_route(true);
            r.topo = (r.topo & !(0xffu64 << (8 * self.depth()))) | ((from as u64 & 0x3f) << (8 * self.depth()));
            let nc = Ctrl { route: r, body: c.body };
            let up = self.upstream;
            self.adapters[up as usize].ctrl_q.push_back(nc.to_tlp());
        } else if matches!(c.body, Body::ReadReq { .. } | Body::WriteReq { .. }) {
            self.notify_on(from, ev::ERR_ENUM, 0);
        }
    }

    fn enumerated_flow(&mut self, from: u8, c: Ctrl, len_ok: bool) {
        match c.body {
            Body::ReadReq { .. } | Body::WriteReq { .. } => self.process_rw(from, c, len_ok),
            Body::Notif { code: ev::HP_ACK, info, pg, .. } => self.hot_plug_ack(info, pg),
            Body::NotifAck => self.notif_ack(None),
            Body::EnhNotifAck { sq } => self.notif_ack(Some(sq)),
            _ => {}
        }
    }

    fn hot_plug_ack(&mut self, info: u8, pg: u8) {
        if let Some(p) = &self.pending_hp
            && let Body::HotPlug { adp, unplug } = p.pkt.body
            && adp == info
            && unplug == (pg == 3)
        {
            self.pending_hp = None;
        }
        // an acknowledgement for an event that was already acknowledged is ignored (6.8)
    }

    fn notif_ack(&mut self, sq: Option<bool>) {
        let enh = self.caps_enabled[2];
        if let Some(p) = &self.pending_notif {
            let Body::Notif { sq: psq, .. } = p.pkt.body else { return };
            match (enh, sq) {
                (false, None) => self.pending_notif = None,
                (true, Some(s)) if s == psq => self.pending_notif = None,
                _ => {}
            }
        }
    }

    /// 6.4.3.3: process a Read Request or Write Request addressed to this Router.
    fn process_rw(&mut self, from: u8, c: Ctrl, len_ok: bool) {
        let (addr, size, adp_num, csel, sn, data, write) = match &c.body {
            Body::ReadReq { addr, size, adp, cs, sn } => (*addr as usize, *size as usize, *adp, *cs, *sn, vec![], false),
            Body::WriteReq { addr, size, adp, cs, sn, data } => (*addr as usize, *size as usize, *adp, *cs, *sn, data.clone(), true),
            _ => return,
        };
        let _ = from;
        let max_adp = self.max_adapter();
        if csel != Cs::Router && adp_num > max_adp {
            self.notify(ev::ERR_ADP, adp_num);
            return;
        }
        if write && size == 0 {
            self.respond(Ctrl { route: c.route.response(), body: Body::WriteResp { addr: addr as u16, size: 0, adp: adp_num, cs: csel, sn } });
            return;
        }
        let unused = csel != Cs::Router && self.adapters.get(adp_num as usize).is_some_and(|a| a.kind == Kind::Unsupported);
        if unused {
            self.notify(ev::ERR_ADDR, adp_num);
            return;
        }
        if write && !len_ok {
            self.notify(ev::ERR_LEN, adp_num);
            return;
        }
        if !write && size > ctrl::MAX_RW_DWS as usize {
            self.notify(ev::ERR_LEN, adp_num);
            return;
        }
        if write && size > ctrl::MAX_RW_DWS as usize {
            self.notify(ev::ERR_LEN, adp_num);
            return;
        }
        let space_len = self.space_len(csel, adp_num);
        let Some(space_len) = space_len else {
            self.notify(ev::ERR_ADDR, adp_num);
            return;
        };
        if write {
            let fits = space_len.saturating_sub(addr).min(size);
            self.write_space(csel, adp_num, addr, &data[..fits]);
            if fits < size {
                self.notify(ev::ERR_ADDR, adp_num);
                return;
            }
            self.respond(Ctrl { route: c.route.response(), body: Body::WriteResp { addr: addr as u16, size: size as u8, adp: adp_num, cs: csel, sn } });
        } else {
            if addr + size > space_len {
                let up_adp = self.upstream;
                self.notify_on(up_adp, ev::ERR_ADDR, adp_num);
                return;
            }
            let mut v = Vec::with_capacity(size);
            for i in 0..size {
                v.push(self.read_space(csel, adp_num, addr + i));
            }
            // a Read Response for the Router Configuration Space carries the Adapter on which the Request arrived (Table 6-3)
            let rsp_adp = if csel == Cs::Router { from } else { adp_num };
            self.respond(Ctrl { route: c.route.response(), body: Body::ReadResp { addr: addr as u16, size: size as u8, adp: rsp_adp, cs: csel, sn, data: v } });
        }
    }

    fn respond(&mut self, c: Ctrl) {
        let up = self.upstream;
        self.adapters[up as usize].ctrl_q.push_back(c.to_tlp());
    }

    fn space_len(&self, cs: Cs, adp_num: u8) -> Option<usize> {
        match cs {
            Cs::Router => Some(self.cs.len()),
            Cs::Adapter => self.adapters.get(adp_num as usize).filter(|a| a.kind != Kind::Control).map(|a| a.cs.len()),
            Cs::Path => self.adapters.get(adp_num as usize).filter(|a| a.kind != Kind::Control).map(|a| a.paths.len_dws()),
            Cs::Counters => self.adapters.get(adp_num as usize).filter(|a| a.counters.len_dws() > 0).map(|a| a.counters.len_dws()),
        }
    }

    /// LocalTime in ns with a 16 bit fraction (80 bits): the Router's clock is simulation time, shifted by Time Posting.
    fn local_time(&self) -> u128 {
        (((self.now as u128 * 65536) / 1000) as i128 + ((self.lt_off as i128) << 16)) as u128 & ((1u128 << 80) - 1)
    }

    /// The Host Router Time in ns: the Host Router's own LocalTime; a Device Router follows the Host Router's clock.
    fn hr_time_ns(&self) -> u64 {
        if self.spec.host { (self.local_time() >> 16) as u64 } else { self.now / 1000 }
    }

    pub fn read_space(&mut self, cs: Cs, adp_num: u8, dw: usize) -> u32 {
        match cs {
            Cs::Router => {
                if dw == rtr::TMU_CAP + tmur::LOCAL_LOW {
                    // Register Locking Mechanism (8.2.1.2.1): reading the Low DW latches the three DWs of the counter
                    let lt = self.local_time();
                    let h = rtr::TMU_CAP + tmur::LOCAL_HIGH_TSPI;
                    self.cs.regs[rtr::TMU_CAP + tmur::LOCAL_LOW] = lt as u32;
                    self.cs.regs[rtr::TMU_CAP + tmur::LOCAL_MID] = (lt >> 32) as u32;
                    self.cs.regs[h] = (self.cs.regs[h] & 0xffff_0000) | ((lt >> 64) as u32 & 0xffff);
                }
                self.cs.read(dw).unwrap_or(0)
            }
            Cs::Adapter => self.adapters[adp_num as usize].cs.read(dw).unwrap_or(0),
            Cs::Path => self.adapters[adp_num as usize].paths.read(dw).unwrap_or(0),
            Cs::Counters => self.adapters[adp_num as usize].counters.read(dw).unwrap_or(0),
        }
    }

    fn write_space(&mut self, cs: Cs, adp_num: u8, addr: usize, data: &[u32]) {
        match cs {
            Cs::Router => {
                let was_valid = self.topo_valid();
                for (i, d) in data.iter().enumerate() {
                    self.write_router_dw(addr + i, *d);
                }
                // the Router is enumerated when the whole Write Request is done (6.7: a single Write Request enumerates it)
                if !was_valid && self.topo_valid() {
                    self.enumerate();
                }
            }
            Cs::Adapter => {
                for (i, d) in data.iter().enumerate() {
                    self.write_adapter_dw(adp_num, addr + i, *d);
                }
            }
            Cs::Path => self.write_path(adp_num, addr, data),
            Cs::Counters => {
                for i in 0..data.len() {
                    self.adapters[adp_num as usize].counters.write(addr + i);
                }
            }
        }
    }

    fn write_router_dw(&mut self, dw: usize, v: u32) {
        let old = self.cs.write(dw, v);
        if old.is_none() {
            return;
        }
        match dw {
            rtr::CS_5 => {
                let o = old.unwrap();
                if v & rtr::SLP != 0 && o & rtr::SLP == 0 {
                    self.cs.regs[rtr::CS_6] |= rtr::SLPR;
                    self.notify_rop(0x03);
                }
                if self.cs.regs[rtr::CS_5] & rtr::CV != 0 && o & rtr::CV == 0 && !self.spec.host {
                    self.cs.regs[rtr::CS_6] |= rtr::CR;
                    self.notify_rop(0x02);
                }
            }
            rtr::OPCODE => {
                let o = old.unwrap();
                if o & rtr::OV == 0 && self.cs.regs[rtr::OPCODE] & rtr::OV != 0 {
                    self.exec_op();
                }
            }
            d if d == rtr::TMU_CAP + tmur::POST_TIME_LOW + 1 => self.post_armed = true,
            _ => {}
        }
    }

    /// The TopologyID Valid bit was set (6.7): the Router is enumerated.
    fn enumerate(&mut self) {
        self.state = Rstate::Enumerated;
        self.op_idx_pcie = 0;
        self.op_idx_conn = 0;
        self.cs.regs[rtr::CS_6] |= rtr::RR;
        // all Downstream Facing Ports are locked (6.7)
        for a in self.adapters.iter_mut().filter(|a| matches!(a.kind, Kind::Lane { upstream: false, .. })) {
            a.cs.regs[adp::CS_4] |= adp::LOCK;
        }
        self.notify_rop(0x01);
        // 6.8.1.2: Hot Plug Events for every connected Adapter of a Downstream Facing Port
        let ups: Vec<u8> = self.adapters.iter().filter(|a| matches!(a.kind, Kind::Lane { upstream: false, lane1: false }) && a.link_up).map(|a| a.number).collect();
        for n in ups {
            self.queue_hot_plug(n, false);
        }
    }

    /// DP BW Allocation Mode (10.7): the DPTX enabled the mode (DPCD DP_Display_Driver_BW_Allocation_Mode_Enable): ADP_DP_CS_8.DPME is set and a DP_BW Notification Packet follows (10.7.1).
    pub fn dptx_enable(&mut self, adp: u8) {
        let c = adp::CAPS + dpa::CS_8;
        self.adapters[adp as usize].cs.regs[c] |= dpa::DPME;
        self.notify(ev::DP_BW, adp);
    }

    /// The DPTX wrote the DPCD REQUESTED_BW register (10.7.3): the DP IN Adapter reflects it in ADP_DP_CS_8, sets DPTX Req and sends a DP_BW Notification Packet. Defects:
    /// `dp_bw_silent` sends no Notification, `dp_dr_early` clears DPTX Req before the Connection Manager acknowledged.
    pub fn dptx_request(&mut self, adp: u8, units: u8) {
        let c = adp::CAPS + dpa::CS_8;
        let r = &mut self.adapters[adp as usize].cs.regs[c];
        *r = (*r & dpa::DPME) | dpa::DR | units as u32;
        if !self.dp_bw_silent {
            self.notify(ev::DP_BW, adp);
        }
        if self.dp_dr_early {
            self.adapters[adp as usize].cs.regs[c] &= !dpa::DR;
        }
    }

    /// Bandwidth registers written by the Connection Manager: DP IN Adapter CM Ack (10.7.3), and the USB3 bandwidth negotiation (9.1.2, Figure 9-12) of a Host Router's USB3 Gen X
    /// Downstream Adapter: the Request bit starts the Router's Ack, clearing it clears the Ack and the Internal Host Controller consumes what the Allocated Bandwidth leaves it.
    fn bw_hook(&mut self, n: u8, dw: usize, old: u32) {
        if matches!(self.adapters[n as usize].kind, Kind::DpIn) && dw == adp::CAPS + dpa::CS_2 {
            // the Connection Manager acknowledged the bandwidth allocation: the DP IN Adapter clears DPTX Req (10.7.3 step 4)
            let new = self.adapters[n as usize].cs.regs[dw];
            if new & dpa::ACK != 0 && old & dpa::ACK == 0 {
                self.adapters[n as usize].cs.regs[adp::CAPS + dpa::CS_8] &= !dpa::DR;
            }
        }
        if !self.spec.host || !matches!(self.adapters[n as usize].kind, Kind::Usb3GxDown) || dw != adp::CAPS + usb3::CS_2 {
            return;
        }
        let new = self.adapters[n as usize].cs.regs[dw];
        if new & usb3::CMR != 0 && old & usb3::CMR == 0 {
            self.hca_req[n as usize] = Some(self.now);
        }
        if new & usb3::CMR == 0 && old & usb3::CMR != 0 {
            self.hca_req[n as usize] = None;
            self.adapters[n as usize].cs.regs[adp::CAPS + usb3::CS_1] &= !usb3::HCA;
            self.usb3_consume(n);
        }
    }

    /// The Internal USB3 Host Controller updates the Consumed Bandwidth fields while the Ack bit is 0: what it needs, at most what is allocated (9.1.2).
    fn usb3_consume(&mut self, n: u8) {
        let (du, dd) = self.usb3_demand;
        let a = &mut self.adapters[n as usize];
        let al = a.cs.regs[adp::CAPS + usb3::CS_2];
        let c = &mut a.cs.regs[adp::CAPS + usb3::CS_1];
        if *c & usb3::HCA == 0 {
            *c = (du.min(al & 0xfff)) | (dd.min((al >> 12) & 0xfff) << 12);
        }
    }

    fn write_adapter_dw(&mut self, n: u8, dw: usize, v: u32) {
        let old = self.adapters[n as usize].cs.write(dw, v);
        let Some(old) = old else { return };
        self.bw_hook(n, dw, old);
        let a = &mut self.adapters[n as usize];
        if a.kind.is_lane() && a.is_lane0() {
            let pc = a.port_cap().unwrap();
            if dw == pc + port::CS_19 && old & port::DPR == 0 && a.cs.regs[dw] & port::DPR != 0 {
                // Downstream Port Reset (6.9): disconnect the Port
                let up = matches!(a.kind, Kind::Lane { upstream: true, .. });
                if !up {
                    self.link_event(n, false, self.now);
                    self.adapters[n as usize].cs.regs[pc + port::CS_19] |= port::DPR;
                }
            }
            if dw == pc + port::CS_19 && old & port::DPR != 0 && self.adapters[n as usize].cs.regs[dw] & port::DPR == 0 {
                // the reset ends: the environment brings the Link up again
                self.adapters[n as usize].peer = true;
            }
        }
    }

    fn write_path(&mut self, n: u8, dw: usize, data: &[u32]) {
        let protocol = self.adapters[n as usize].kind.is_protocol();
        let res = self.adapters[n as usize].paths.write(dw, data, protocol);
        let Ok(changes) = res else { return };
        for (hop, old, new) in changes {
            if !old.valid && new.valid {
                self.path_setup(n, hop, new);
            } else if old.valid && !new.valid {
                self.path_teardown(n, hop, old);
            }
        }
    }

    fn path_setup(&mut self, n: u8, hop: u8, e: PathEntry) {
        let now = self.now;
        let a = &mut self.adapters[n as usize];
        if hop == 0 {
            return;
        }
        if a.kind.is_lane() {
            a.pcr[hop as usize] = 0;
            a.pca[hop as usize] = e.credits;
            if e.ifc {
                a.grant_due[hop as usize] = true;
                a.last_grant[hop as usize] = now;
            }
            if e.ise {
                a.sca = (a.cs.regs[adp::CS_5] >> 22) as u8 & 0x7f;
                a.scr = 0;
                a.shared_due = true;
            }
        }
        // the Egress Adapter state of this Path restarts at zero (5.3.2.2.1)
        if e.out_adapter != 0 && (e.out_adapter as usize) < self.adapters.len() {
            let ea = &mut self.adapters[e.out_adapter as usize];
            ea.pcc[e.out_hopid as usize] = 0;
            ea.pcl[e.out_hopid as usize] = 0;
            ea.last_sync[e.out_hopid as usize] = now;
            ea.drr[n as usize * 128 + hop as usize] = 0;
        }
    }

    fn path_teardown(&mut self, n: u8, hop: u8, _old: PathEntry) {
        // 5.4: the Router responds to the Write Request first, then tears the Path down; queued packets of the Path are drained as a whole or discarded (never partial)
        let a = &mut self.adapters[n as usize];
        let q = std::mem::take(&mut a.inq[hop as usize]);
        if a.kind.is_lane() && _old.ise {
            a.shared_q = a.shared_q.saturating_sub(q.len());
            a.sca = a.sca.wrapping_add(q.len() as u8);
            a.shared_due = true;
        }
    }

    // ---- notifications and hot plug ---------------------------------------------------------------------------------

    /// A PCIe Wake event from the PCIe device behind the Upstream PCIe Adapter (11.1.4.2): a Router in the Enumerated state with the Enumerated State PCIe Wake bit set and Sleep Ready
    /// clear sends a PCIE_WAKE Notification Packet. Defects: `wake_ignored` never sends it, `wake_always` sends it whatever the bits say.
    pub fn pcie_wake(&mut self) {
        let en = self.cs.regs[rtr::CS_5] & 0x10 != 0;
        let ready = self.cs.regs[rtr::CS_6] & rtr::SLPR != 0;
        if self.state == Rstate::Enumerated && !self.spec.host && !self.wake_ignored && ((en && !ready) || self.wake_always) {
            self.notify(ev::PCIE_WAKE, 0);
        }
    }

    /// Send a Notification Packet upstream (6.5); events that need an acknowledgement wait for their turn (6.6).
    pub fn notify(&mut self, code: u8, info: u8) {
        let up = self.upstream;
        self.notify_on(up, code, info)
    }

    fn notify_on(&mut self, adp: u8, code: u8, info: u8) {
        let route = if self.topo_valid() { self.own_route(true) } else { Route { cm: true, rsvd: 0, topo: 0 } };
        // 6.4.2.7: Sq follows the capability; a new event flips it, retransmissions keep it
        let seq_cap = self.caps_enabled[2];
        let needs = ev::needs_ack(code);
        let sq = if seq_cap && needs { !self.notif_sq } else if seq_cap { self.notif_sq } else { false };
        if seq_cap && needs {
            self.notif_sq = sq;
        }
        let c = Ctrl { route, body: Body::Notif { code, info: info & 0x3f, sq, pg: 0 } };
        if needs {
            self.events.push_back((c, false));
            let _ = adp;
        } else {
            let tlp = c.to_tlp();
            self.adapters[adp as usize].ctrl_q.push_back(tlp);
        }
    }

    pub(crate) fn notify_rop(&mut self, info: u8) {
        let up = self.upstream;
        self.notify_on(up, ev::ROP_CMPLT, info);
    }

    /// Time-driven work: retransmission, credit grants, credit sync. Call regularly (the model is correct for any call rate up to the periods used).
    pub fn tick(&mut self, now: Ps) {
        self.now = now;
        if self.post_armed {
            // Time Posting (7.6.3): when Post Time > 0 and <= the Nanoseconds field of the Host Router Time, LocalTime takes the Post Local Time and Post Time clears
            let c = rtr::TMU_CAP + tmur::POST_TIME_LOW;
            let pt = ((self.cs.regs[c + 1] as u64) << 32) | self.cs.regs[c] as u64;
            if pt > 0 && !self.post_never && (pt <= self.hr_time_ns() || self.post_early) {
                let local = (((self.cs.regs[rtr::TMU_CAP + tmur::POST_LOCAL_LOW + 1] as u64) << 32) | self.cs.regs[rtr::TMU_CAP + tmur::POST_LOCAL_LOW] as u64) as i64;
                self.lt_off = local.wrapping_sub((now / 1000) as i64);
                self.cs.regs[c] = 0;
                self.cs.regs[c + 1] = 0;
                self.post_armed = false;
            }
        }
        if self.spec.host {
            for n in 1..self.adapters.len() {
                if !matches!(self.adapters[n].kind, Kind::Usb3GxDown) {
                    continue;
                }
                if let Some(t0) = self.hca_req[n]
                    && now >= t0 + self.hca_delay
                {
                    self.hca_req[n] = None;
                    self.adapters[n].cs.regs[adp::CAPS + usb3::CS_1] |= usb3::HCA;
                }
                self.usb3_consume(n as u8);
            }
        }
        let timeout = self.notif_timeout_ps().max(MS);
        let up = self.upstream as usize;
        // pending events (one Hot Plug and one acknowledged Notification at a time)
        for hp in [true, false] {
            let slot = if hp { self.pending_hp.clone() } else { self.pending_notif.clone() };
            match slot {
                Some(p) => {
                    if now >= p.sent + timeout {
                        let limited = self.caps_enabled[4];
                        if limited && p.retries >= self.retry_limit as u32 {
                            // Notification Retry Limit reached (ECN): stop
                            if hp {
                                self.pending_hp = None;
                            } else {
                                self.pending_notif = None;
                            }
                        } else {
                            self.retx += 1;
                            self.adapters[up].ctrl_q.push_back(p.pkt.to_tlp());
                            let np = Pending { sent: now, retries: p.retries + 1, ..p };
                            if hp {
                                self.pending_hp = Some(np);
                            } else {
                                self.pending_notif = Some(np);
                            }
                        }
                    }
                }
                None => {
                    if self.state != Rstate::Enumerated {
                        continue;
                    }
                    if let Some(pos) = self.events.iter().position(|(_, h)| *h == hp) {
                        let (c, _) = self.events.remove(pos).unwrap();
                        if hp {
                            self.stats.hot_plug_events += 1;
                        }
                        self.adapters[up].ctrl_q.push_back(c.to_tlp());
                        let p = Pending { pkt: c, sent: now, retries: 0 };
                        if hp {
                            self.pending_hp = Some(p);
                        } else {
                            self.pending_notif = Some(p);
                        }
                    }
                }
            }
        }
        // credits
        let n_adp = self.adapters.len();
        for ai in 0..n_adp {
            if !self.adapters[ai].kind.is_lane() || !self.adapters[ai].link_up {
                continue;
            }
            let a = &mut self.adapters[ai];
            let mut recs = vec![];
            for h in 0..128usize {
                let ifc = if h == 0 { a.is_lane0() } else { a.paths.entries.get(h).is_some_and(|p| p.valid && p.ifc) };
                if !ifc {
                    continue;
                }
                if a.grant_due[h] || (!a.low_power && now >= a.last_grant[h] + GRANT_PERIOD) {
                    recs.push(GrantRec::path(h as u8, a.pca[h]));
                    a.grant_due[h] = false;
                    a.last_grant[h] = now;
                }
            }
            if a.paths.entries.iter().any(|p| p.valid && p.ise) && (a.shared_due || (!a.low_power && now >= a.last_grant[127].max(a.last_shared_sync) + GRANT_PERIOD)) {
                recs.push(GrantRec::shared(a.sca));
                a.shared_due = false;
            }
            for ch in recs.chunks(64) {
                a.lm_q.push_back(tlp::credit_grant(ch));
                self.stats.credit_grants += 1;
            }
        }
        for ai in 0..n_adp {
            if !self.adapters[ai].kind.is_lane() || !self.adapters[ai].link_up || self.adapters[ai].low_power {
                continue;
            }
            let mut syncs = vec![];
            let mut shared_sync = false;
            for h in 8..128u8 {
                if !self.egress_enabled(ai as u8, h) {
                    continue;
                }
                let (efc, ese) = self.egress_flow(ai as u8, h);
                if efc && now >= self.adapters[ai].last_sync[h as usize] + SYNC_PERIOD {
                    syncs.push(h);
                }
                shared_sync |= ese;
            }
            let a = &mut self.adapters[ai];
            for h in syncs {
                a.lm_q.push_back(tlp::path_credit_sync(h, a.pcc[h as usize]));
                a.last_sync[h as usize] = now;
                self.stats.credit_syncs += 1;
            }
            if shared_sync && now >= a.last_shared_sync + SYNC_PERIOD {
                a.lm_q.push_back(tlp::shared_credit_sync(a.scc));
                a.last_shared_sync = now;
                self.stats.credit_syncs += 1;
            }
        }
    }

    // ---- transmit -----------------------------------------------------------------------------------------------------

    fn path_credit_ok(&self, e: u8, out_hop: u8) -> bool {
        let a = &self.adapters[e as usize];
        if !a.kind.is_lane() {
            return true;
        }
        let (efc, ese) = self.egress_flow(e, out_hop);
        (!efc || tlp::credit_window_open(a.pcl[out_hop as usize], a.pcc[out_hop as usize])) && (!ese || tlp::credit_window_open(a.scl, a.scc))
    }

    /// The next packet the Lane Adapter `e` sends on its Link (`None`: an Idle Packet goes out). Link Scheduler: flow control packets, then Control Packets (Priority Group 0),
    /// then the Priority Group Scheduler over Priority Groups 1..=7 with a weighted round robin inside a group (5.3.3.1).
    pub fn poll_tx(&mut self, e: u8, now: Ps) -> Option<Tlp> {
        self.now = now;
        let a = self.adapters.get(e as usize)?;
        if a.kind.is_lane() && !a.link_up {
            return None;
        }
        if let Some(p) = self.adapters[e as usize].lm_q.pop_front() {
            return Some(p);
        }
        // Priority Group 0: Control Packets, dedicated flow control, 2 initial credits at least
        if self.adapters[e as usize].kind.is_lane() && !self.adapters[e as usize].ctrl_q.is_empty() && self.path_credit_ok_ctrl(e) {
            let a = &mut self.adapters[e as usize];
            a.pcc[0] = a.pcc[0].wrapping_add(1);
            return a.ctrl_q.pop_front();
        }
        // tunneled paths: collect the candidates
        let mut best: Option<(u8, u8, u8, u8)> = None; // (priority, ingress adapter, hop, weight)
        let mut cands: Vec<(u8, u8, u8, u8)> = vec![];
        for a in &self.adapters {
            for (h, p) in a.paths.entries.iter().enumerate() {
                if h == 0 || !p.valid || p.out_adapter != e || a.inq[h].is_empty() {
                    continue;
                }
                if !self.path_credit_ok(e, p.out_hopid) {
                    continue;
                }
                cands.push((p.priority.max(1), a.number, h as u8, p.weight.max(1)));
            }
        }
        if let Some(minp) = cands.iter().map(|c| c.0).min() {
            let group: Vec<_> = cands.iter().filter(|c| c.0 == minp).copied().collect();
            // deficit round robin: a path can send when its deficit covers the packet
            let rr = self.adapters[e as usize].rr;
            let mut order: Vec<usize> = (0..group.len()).collect();
            order.rotate_left(rr % group.len());
            loop {
                for &i in &order {
                    let (_, ia, h, w) = group[i];
                    let sz = self.adapters[ia as usize].inq[h as usize].front().map(|t| (t.payload.len() + 4) as i64).unwrap_or(0);
                    if self.adapters[e as usize].drr[ia as usize * 128 + h as usize] >= sz && sz > 0 {
                        best = Some((minp, ia, h, w));
                        break;
                    }
                }
                if best.is_some() {
                    break;
                }
                for &(_, ia, h, w) in &group {
                    self.adapters[e as usize].drr[ia as usize * 128 + h as usize] += w as i64 * QUANTUM;
                }
            }
        }
        let (_, ia, h, _) = best?;
        let p = self.adapters[ia as usize].paths.entries[h as usize];
        let mut t = self.adapters[ia as usize].inq[h as usize].pop_front()?;
        let sz = (t.payload.len() + 4) as i64;
        {
            let ea = &mut self.adapters[e as usize];
            ea.drr[ia as usize * 128 + h as usize] -= sz;
            ea.rr = ea.rr.wrapping_add(1);
        }
        // dequeue at the ingress: credit returns (PCA++), shared credit (SCA++)
        {
            let ina = &mut self.adapters[ia as usize];
            if ina.kind.is_lane() {
                if p.ifc {
                    ina.pca[h as usize] = ina.pca[h as usize].wrapping_add(1);
                    ina.grant_due[h as usize] = true;
                }
                if p.ise {
                    ina.sca = ina.sca.wrapping_add(1);
                    ina.shared_q = ina.shared_q.saturating_sub(1);
                    ina.shared_due = true;
                }
            }
        }
        // egress: remap the HopID, count credits
        t.hop = p.out_hopid;
        self.stats.forwarded += 1;
        let ea = &mut self.adapters[e as usize];
        if ea.kind.is_lane() {
            let (efc, ese) = {
                let (a, b) = (p.efc, p.ese);
                (a, b)
            };
            if efc {
                ea.pcc[p.out_hopid as usize] = ea.pcc[p.out_hopid as usize].wrapping_add(1);
            } else if !ese {
                // flow control disabled: still counted so that a Credit Sync could be computed if it were enabled
                ea.pcc[p.out_hopid as usize] = ea.pcc[p.out_hopid as usize].wrapping_add(1);
            }
            if ese {
                ea.scc = ea.scc.wrapping_add(1);
            }
            Some(t)
        } else {
            ea.delivered.push((now, t));
            None
        }
    }

    fn path_credit_ok_ctrl(&self, e: u8) -> bool {
        let a = &self.adapters[e as usize];
        if a.kind == Kind::HostInterface {
            return true;
        }
        tlp::credit_window_open(a.pcl[0], a.pcc[0])
    }

    /// Run forwarding to protocol adapters (their egress has no Link): call after packets were injected; returns after all queues for non-lane adapters drained.
    pub fn drain_local(&mut self, now: Ps) {
        let locals: Vec<u8> = self.adapters.iter().filter(|a| !a.kind.is_lane() && a.kind != Kind::Control).map(|a| a.number).collect();
        for e in locals {
            while self.adapters[e as usize].kind != Kind::HostInterface || true {
                let before = self.adapters[e as usize].delivered.len();
                let _ = self.poll_tx(e, now);
                if self.adapters[e as usize].delivered.len() == before {
                    break;
                }
            }
        }
    }

    /// Egress credit state of Lane Adapter `e` for the Path with egress HopID `h` (a diagnostic): (limit, count, window open, flow control on).
    pub fn credit_dbg(&self, e: u8, h: u8) -> (u8, u8, bool, bool) {
        let a = &self.adapters[e as usize];
        let (efc, _) = self.egress_flow(e, h);
        (a.pcl[h as usize], a.pcc[h as usize], tlp::credit_window_open(a.pcl[h as usize], a.pcc[h as usize]), efc)
    }

    /// What is queued where (a diagnostic): (adapter, queue name, HopID, packets).
    pub fn queued(&self) -> Vec<(u8, &'static str, usize, usize)> {
        let mut v = vec![];
        for a in &self.adapters {
            if !a.lm_q.is_empty() {
                v.push((a.number, "lm", 0, a.lm_q.len()));
            }
            if !a.ctrl_q.is_empty() {
                v.push((a.number, "ctrl", 0, a.ctrl_q.len()));
            }
            for (h, q) in a.inq.iter().enumerate() {
                if !q.is_empty() {
                    v.push((a.number, "in", h, q.len()));
                }
            }
        }
        v
    }

    /// Does any Adapter still hold packets for transmission?
    pub fn idle(&self) -> bool {
        self.adapters.iter().all(|a| a.lm_q.is_empty() && a.ctrl_q.is_empty() && a.inq.iter().all(|q| q.is_empty()))
    }

    /// Take the Control Packets that reached the Host Interface Adapter of a Host Router (they are what the Connection Manager reads).
    pub fn host_take(&mut self) -> Vec<Tlp> {
        let up = self.upstream as usize;
        self.adapters[up].ctrl_q.drain(..).collect()
    }

    pub fn crc32(&self, dws: &[u32]) -> u32 {
        codec::ctrl_crc(dws)
    }
}

impl PathSpace {
    pub fn has_hop(&self, h: u8) -> bool {
        h >= self.first_hop && h <= self.max_in
    }

    /// 5.2.2: an Egress HopID must not exceed Max Output HopID of the Egress Adapter (ADP_CS_5 bits 17:11).
    pub fn max_out_ok(&self, out_hop: u8, cs5: u32) -> bool {
        out_hop <= ((cs5 >> 11) & 0x7f) as u8
    }
}
