// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The hub chapter rules (USB 3.2 10.3.1.6, 10.7, 10.9, Table 10-3, 10.16.2, 10.19): what a hub does between two links. A [`HubChecker`] watches one hub through the events of the link
//! checkers on both sides of it (`Checker::take_hub_events`): the upstream link (direction 0: the parent's downstream port, direction 1: the hub's upstream port) and the link of each
//! downstream port (direction 0: the hub's port, direction 1: what is behind it). Times are picoseconds.
//!
//! * `U3-H1` **HubDelay**: a header packet is forwarded within tHubDelay (400 ns, Table 10-19: from the last symbol received to the first symbol sent) unless the hub marks it delayed (DL).
//! * `U3-H2` **HubRoute**: a transaction packet goes to the downstream port its route string names (nibble of the hub's depth, 10.1.3.1) and to no other, a packet of a downstream port goes upstream,
//!   and a packet for a link in U0 is forwarded at all; nothing else appears on a port.
//! * `U3-H3` **DownLinkStateChange**: a header packet routed to a port whose link is in U1 or U2 makes the hub initiate U0 entry on that link within tDownLinkStateChange (400 ns, from the first symbol).
//! * `U3-H4` **DeferredHeader**: the same header packet (not an ITP, not a PING) is also sent upstream marked deferred with the hub's depth and queued downstream marked deferred without its payload (10.9.4.4.1).
//! * `U3-H5` **ItpRegen**: an ITP is regenerated for every downstream port in U0: Delta and Correction updated with the time it spent in the hub minus wHubDelay (8.4.8.7), marked delayed when it was
//!   slower than the fastest by more than tPropagationDelayJitterLimit (8 ns).
//! * `U3-H6` **PayloadAbort**: a data packet payload received in error (CRC-32 or EDB) is forwarded aborted (EDB), a good one is not (10.9.2.4, 10.9.4.2).
//! * `U3-H7` **PortReset**: SetPortFeature(PORT_RESET) makes the hub reset the downstream link (a Hot Reset, 10.3.1.6) and C_PORT_RESET is reported only after the link is back in U0.
//!
//! **Defined here** (the specification gives no value): a packet for a downstream link in U0 has to appear within 25 us (`FORWARD_WINDOW_PS`), a Hot Reset has to start within 200 us of the
//! SetPortFeature request (`RESET_START_PS`).

use crate::hdr::{TYPE_DP, TYPE_ITP, TYPE_TP};
use crate::rules::Rule;
use crate::Violation;
use std::collections::VecDeque;

/// tHubDelay (Table 10-19) and tDownLinkStateChange: 400 ns; tPropagationDelayJitterLimit: 8 ns; tIsochTimestampGranularity: 8 ns.
pub const T_HUB_DELAY_PS: u64 = 400_000;
pub const T_DOWN_LINK_STATE_CHANGE_PS: u64 = 400_000;
pub const T_JITTER_PS: u64 = 8_000;
pub const FORWARD_WINDOW_PS: u64 = 25_000_000;
/// A packet for a link that is in U1 / U2 waits for the link's exit (Ux_EXIT_TIMER, 6 ms, Table 7-8).
pub const UX_WINDOW_PS: u64 = 6_000_000_000;
pub const RESET_START_PS: u64 = 200_000_000;

/// Link states the hub chapter distinguishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    U0,
    U1,
    U2,
    U3,
    /// A Hot Reset began on the link (a TS2 with the Reset bit).
    HotReset,
}

/// An event of one link as its checker saw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubEv {
    /// A header packet: direction, first and last symbol time, the three header words, the link control word fields.
    Hp { dir: usize, t0: u64, t1: u64, dw: [u32; 3], df: bool, dl: bool, depth: u8 },
    /// A data packet payload: length, whether its CRC-32 and framing were good, whether it ended with EDB, its first bytes.
    Dpp { dir: usize, t0: u64, t1: u64, len: usize, good: bool, edb: bool, data: Vec<u8> },
    /// An LFPS burst.
    Lfps { dir: usize, t0: u64, t1: u64 },
    /// A change of the link state.
    Link { t: u64, kind: LinkKind },
}

#[derive(Clone, Debug)]
pub struct HubCfg {
    pub depth: u8,
    pub nports: usize,
    /// wHubDelay of the hub descriptor (ns).
    pub w_hub_delay_ns: u64,
    /// Link delay of the downstream links in PTM units (0: no LDM, defined here).
    pub link_delay_units: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ds {
    U0,
    U1,
    U2,
    U3,
    Other,
}

#[derive(Clone, Debug)]
struct Pend {
    key: [u32; 3],
    df: bool,
    depth: u8,
    t1: u64,
    port: usize,
    itp: bool,
    /// Header routed to a link in U1 / U2: the deferred copy is expected on the upstream link (and the wake-up).
    ux: bool,
    ping: bool,
    seen_down: bool,
    seen_up: bool,
    woke: bool,
}

#[derive(Clone, Debug, Default)]
struct Port {
    state: Option<Ds>,
    reset_req: Option<u64>,
    reset_started: bool,
    reset_done: bool,
    lfps: Vec<(u64, u64)>,
}

/// The hub chapter checker of one hub.
pub struct HubChecker {
    cfg: HubCfg,
    pub v: Vec<Violation<Rule>>,
    ports: Vec<Port>,
    down: Vec<Pend>,
    up: Vec<Pend>,
    flagged: [bool; 7],
    last_hp0: Option<([u32; 3], bool)>,
    status_port: Option<usize>,
    last_hp1_ctl: bool,
    /// Payloads received on their way through the hub, in order: (downstream port, good) for the downward direction, good for the upward one.
    src_down: VecDeque<(usize, bool)>,
    src_up: VecDeque<bool>,
    /// Packets routed to a link in U1 / U2: (port, first symbol time) whose U0 entry the hub has to initiate within tDownLinkStateChange.
    wakes: Vec<(usize, u64)>,
    itp_min: Option<u64>,
    pub forwarded: u64,
    pub deferred: u64,
    pub itps: u64,
    pub aborted: u64,
    pub resets: u64,
    pub max_delay_ps: u64,
}

/// The same packet: the three header words, except the Retry flag of a transaction packet (bit 6 of DW1: the protocol layer's, judged by `U3-S7`).
fn same(a: &[u32; 3], b: &[u32; 3]) -> bool {
    let m = if ty(a) == TYPE_TP { !0x40 } else { !0 };
    a[0] == b[0] && a[1] & m == b[1] & m && a[2] == b[2]
}

fn ty(dw: &[u32; 3]) -> u32 {
    dw[0] & 31
}

fn route_nibble(dw: &[u32; 3], depth: u8) -> usize {
    (((dw[0] >> 5) & 0xfffff) >> (4 * u32::from(depth)) & 0xf) as usize
}

fn is_ping(dw: &[u32; 3]) -> bool {
    ty(dw) == TYPE_TP && dw[1] & 15 == crate::hdr::SUB_PING as u32
}

impl HubChecker {
    pub fn new(cfg: HubCfg) -> HubChecker {
        let n = cfg.nports;
        HubChecker { cfg, v: Vec::new(), ports: vec![Port::default(); n], down: Vec::new(), up: Vec::new(), flagged: [false; 7], last_hp0: None, status_port: None, last_hp1_ctl: false, src_down: VecDeque::new(), src_up: VecDeque::new(), wakes: Vec::new(), itp_min: None, forwarded: 0, deferred: 0, itps: 0, aborted: 0, resets: 0, max_delay_ps: 0 }
    }

    fn flag(&mut self, r: Rule, t: u64, msg: String) {
        let i = match r {
            Rule::HubDelay => 0,
            Rule::HubRoute => 1,
            Rule::DownLinkStateChange => 2,
            Rule::DeferredHeader => 3,
            Rule::ItpRegen => 4,
            Rule::PayloadAbort => 5,
            _ => 6,
        };
        // one report per rule and hub: the first violation names the defect
        if !self.flagged[i] {
            self.flagged[i] = true;
            self.v.push(Violation { rule: r, t, msg: format!("hub at depth {}: {msg}", self.cfg.depth) });
        }
    }

    fn state(&self, p: usize) -> Ds {
        self.ports[p].state.unwrap_or(Ds::Other)
    }

    /// An event of the upstream link.
    pub fn up_event(&mut self, e: &HubEv) {
        match e {
            HubEv::Hp { dir: 0, t0, t1, dw, df, .. } => {
                self.last_hp0 = Some((*dw, *df));
                match ty(dw) {
                    TYPE_ITP => {
                        for p in 0..self.cfg.nports {
                            if self.state(p) == Ds::U0 {
                                self.down.push(Pend { key: *dw, df: false, depth: 0, t1: *t1, port: p, itp: true, ux: false, ping: false, seen_down: false, seen_up: false, woke: true });
                            }
                        }
                    }
                    TYPE_TP | TYPE_DP => {
                        let n = route_nibble(dw, self.cfg.depth);
                        if n >= 1 && n <= self.cfg.nports {
                            let p = n - 1;
                            match self.state(p) {
                                Ds::U0 => self.down.push(Pend { key: *dw, df: false, depth: 0, t1: *t1, port: p, itp: false, ux: false, ping: false, seen_down: false, seen_up: false, woke: true }),
                                Ds::U1 | Ds::U2 => {
                                    let ping = is_ping(dw);
                                    self.wakes.push((p, *t0));
                                    self.down.push(Pend { key: *dw, df: false, depth: 0, t1: *t1, port: p, itp: false, ux: !ping, ping, seen_down: false, seen_up: ping, woke: false });
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            HubEv::Hp { dir: 1, t0, dw, df, dl, depth, .. } => {
                self.last_hp1_ctl = false;
                // a packet the hub sends upstream: a forward of a downstream port's packet, the deferred copy of a packet for a sleeping port, or the hub controller's own
                if let Some(i) = self.up.iter().position(|q| same(&q.key, dw) && !q.seen_up) {
                    let q = self.up.remove(i);
                    let d = t0.saturating_sub(q.t1);
                    if !*dl && !*df {
                        self.max_delay_ps = self.max_delay_ps.max(d);
                    }
                    self.forwarded += 1;
                    if q.df != *df || (q.df && q.depth != *depth) {
                        let (qd, qh, nd, nh) = (q.df, q.depth, *df, *depth);
                        self.flag(Rule::DeferredHeader, *t0, format!("a packet received from a downstream port with DF {} / Hub Depth {qh} was forwarded upstream with DF {} / Hub Depth {nh} (DF and Hub Depth are kept by a subsequent hub)", u8::from(qd), u8::from(nd)));
                    }
                    if d > T_HUB_DELAY_PS && !*dl {
                        self.flag(Rule::HubDelay, *t0, format!("a header packet of a downstream port went upstream {} ns after its last symbol, tHubDelay is 400 ns, and it is not marked delayed", d / 1000));
                    }
                } else if let Some(i) = self.down.iter().position(|q| same(&q.key, dw) && q.ux && !q.seen_up && *df) {
                    self.deferred += 1;
                    if *depth != self.cfg.depth {
                        let dpt = *depth;
                        self.flag(Rule::DeferredHeader, *t0, format!("the deferred copy of a header packet carries hub depth {dpt}, this hub's is {}", self.cfg.depth));
                    }
                    self.down[i].seen_up = true;
                } else if ty(dw) == TYPE_TP || ty(dw) == TYPE_DP {
                    // the hub controller's own packet (ACK, data of a control transfer): the ones that answer a GET_PORT_STATUS are looked at in `up_dpp`
                    self.last_hp1_ctl = true;
                }
            }
            HubEv::Dpp { dir: 0, data, len, good, edb, .. } => {
                if let Some((dw, df)) = self.last_hp0 {
                    let n = route_nibble(&dw, self.cfg.depth);
                    if ty(&dw) == TYPE_DP && !df && n >= 1 && n <= self.cfg.nports && self.state(n - 1) == Ds::U0 {
                        self.src_down.push_back((n - 1, *good && !*edb));
                    }
                }
                // a control transfer to the hub controller: SetPortFeature(PORT_RESET), GetPortStatus
                if let Some((dw, _)) = self.last_hp0 {
                    if ty(&dw) == TYPE_DP && route_nibble(&dw, self.cfg.depth) == 0 && *len == 8 && data.len() >= 8 {
                        let (bm, req, wv, wi) = (data[0], data[1], u16::from_le_bytes([data[2], data[3]]), u16::from_le_bytes([data[4], data[5]]));
                        let port = usize::from(wi as u8).wrapping_sub(1);
                        if bm == 0x23 && req == 3 && wv == 4 && port < self.cfg.nports {
                            let t = e_t(e);
                            let p = &mut self.ports[port];
                            p.reset_req = Some(t);
                            p.reset_started = false;
                            p.reset_done = false;
                        } else if bm == 0xa3 && req == 0 && port < self.cfg.nports {
                            self.status_port = Some(port);
                        }
                    }
                }
            }
            HubEv::Dpp { dir: 1, data, len, t0, edb, .. } => {
                if !self.last_hp1_ctl {
                    if let Some(good) = self.src_up.pop_front() {
                        if !good && *edb {
                            self.aborted += 1;
                        }
                        if good && *edb {
                            self.flag(Rule::PayloadAbort, *t0, "a payload that was received good was forwarded upstream aborted (EDB)".into());
                        } else if !good && !*edb {
                            self.flag(Rule::PayloadAbort, *t0, "a payload that was received in error was forwarded upstream as a good one".into());
                        }
                    }
                }
                if self.last_hp1_ctl && *len == 4 && data.len() >= 4 {
                    if let Some(p) = self.status_port.take() {
                        let change = u16::from_le_bytes([data[2], data[3]]);
                        if change & (1 << 4) != 0 && self.ports[p].reset_req.is_some() && !self.ports[p].reset_done {
                            self.flag(Rule::PortReset, *t0, format!("C_PORT_RESET is reported for port {} while its link has not completed a Hot Reset since SetPortFeature(PORT_RESET)", p + 1));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// An event of the link of downstream port `p` (0-based).
    pub fn down_event(&mut self, p: usize, e: &HubEv) {
        match e {
            HubEv::Link { t, kind } => {
                let port = &mut self.ports[p];
                match kind {
                    LinkKind::U0 => {
                        port.state = Some(Ds::U0);
                        if port.reset_req.is_some() && port.reset_started {
                            port.reset_done = true;
                            self.resets += 1;
                        }
                    }
                    LinkKind::U1 => port.state = Some(Ds::U1),
                    LinkKind::U2 => port.state = Some(Ds::U2),
                    LinkKind::U3 => port.state = Some(Ds::U3),
                    LinkKind::HotReset => {
                        port.state = Some(Ds::Other);
                        if port.reset_req.is_some() {
                            port.reset_started = true;
                        }
                    }
                }
                let _ = t;
                if *kind != LinkKind::U0 {
                    self.down.retain(|q| !(q.itp && q.port == p));
                }
            }
            HubEv::Lfps { dir: 0, t0, t1 } => {
                self.ports[p].lfps.push((*t0, *t1));
            }
            HubEv::Hp { dir: 0, t0, dw, df, dl, .. } if ty(dw) == TYPE_ITP => {
                if let Some(i) = self.down.iter().position(|q| q.itp && q.port == p && !q.seen_down) {
                    let q = self.down.remove(i);
                    self.itps += 1;
                    let w = t0.saturating_sub(q.t1);
                    let min = *self.itp_min.get_or_insert(w);
                    if w < min {
                        self.itp_min = Some(w);
                    }
                    let min = self.itp_min.unwrap_or(w);
                    if w > T_HUB_DELAY_PS && !*dl {
                        self.flag(Rule::HubDelay, *t0, format!("an ITP was regenerated {} ns after its last symbol, tHubDelay is 400 ns", w / 1000));
                    }
                    // Delta (TxITP) = link delay + Delta (RxITP) + (ITP Delay - wHubDelay) - Correction (RxITP), in units of 8 ns (8.4.8.7)
                    let rx = itp_fields(&q.key);
                    let tx = itp_fields(dw);
                    let units = |ps: u64| (ps / 8000) as i64;
                    let want = crate::ptm::hub_regenerate(self.cfg.link_delay_units, rx.0, units(w), (self.cfg.w_hub_delay_ns / 8) as i64, rx.1);
                    if (tx.0 - want.0).abs() > 1 || (tx.1 - want.1).abs() > 1 {
                        self.flag(Rule::ItpRegen, *t0, format!("the regenerated ITP has Delta {} / Correction {}, from Delta {} / Correction {} received and {} ns in the hub the specification gives {} / {}", tx.0, tx.1, rx.0, rx.1, w / 1000, want.0, want.1));
                    }
                    let late = w > min + T_JITTER_PS;
                    if late && !*dl {
                        self.flag(Rule::ItpRegen, *t0, format!("an ITP that spent {} ns in the hub, {} ns more than the fastest, is not marked delayed", w / 1000, (w - min) / 1000));
                    }
                }
                let _ = df;
            }
            HubEv::Hp { dir: 0, t0, dw, df, dl, .. } => {
                // the hub sends a packet down port p: it has to be one that was routed there
                if let Some(i) = self.down.iter().position(|q| same(&q.key, dw) && q.port == p && !q.itp && !q.seen_down) {
                    let (t1, ux, ping, woke) = {
                        let q = &self.down[i];
                        (q.t1, q.ux, q.ping, q.woke)
                    };
                    let d = t0.saturating_sub(t1);
                    if !ux && !*dl && !*df && woke {
                        self.max_delay_ps = self.max_delay_ps.max(d);
                    }
                    self.forwarded += 1;
                    if !ux && woke && d > T_HUB_DELAY_PS && !*dl && !*df {
                        self.flag(Rule::HubDelay, *t0, format!("a header packet was sent down port {} {} ns after its last symbol was received, tHubDelay is 400 ns, and it is not marked delayed", p + 1, d / 1000));
                    }
                    if ux && !*df {
                        self.flag(Rule::DeferredHeader, *t0, format!("the header packet for port {} (link in U1 / U2) was queued downstream without the Deferred bit", p + 1));
                    }
                    let _ = ping;
                    self.down[i].seen_down = true;
                    if self.down[i].seen_up || !self.down[i].ux {
                        self.down.remove(i);
                    }
                } else if let Some(i) = self.down.iter().position(|q| same(&q.key, dw) && q.port != p && !q.itp) {
                    let (q_port, _) = (self.down[i].port, ());
                    self.flag(Rule::HubRoute, *t0, format!("a packet routed to port {} was sent down port {}", q_port + 1, p + 1));
                    self.down.remove(i);
                } else if (ty(dw) == TYPE_TP || ty(dw) == TYPE_DP) && !*df {
                    self.flag(Rule::HubRoute, *t0, format!("a transaction packet {dw:08x?} appeared on port {} that was not routed there", p + 1));
                }
            }
            HubEv::Hp { dir: 1, t0, t1, dw, df, depth, .. } if ty(dw) == TYPE_TP || ty(dw) == TYPE_DP => {
                self.up.push(Pend { key: *dw, df: *df, depth: *depth, t1: *t1, port: p, itp: false, ux: false, ping: false, seen_down: false, seen_up: false, woke: true });
            }
            HubEv::Dpp { dir: 1, good, edb, .. } => {
                // a payload received from below: remember whether it was good, the upstream copy has to say the same
                self.src_up.push_back(*good && !*edb);
            }
            HubEv::Dpp { dir: 0, edb, t0, .. } => {
                // the payload the hub sends down port p: the one received for it
                if let Some(i) = self.src_down.iter().position(|(q, _)| *q == p) {
                    let (_, good) = self.src_down.remove(i).unwrap_or((p, true));
                    if !good && *edb {
                        self.aborted += 1;
                    }
                    if good && *edb {
                        self.flag(Rule::PayloadAbort, *t0, format!("a payload that was received good was forwarded down port {} aborted (EDB)", p + 1));
                    } else if !good && !*edb {
                        self.flag(Rule::PayloadAbort, *t0, format!("a payload that was received in error was forwarded down port {} as a good one", p + 1));
                    }
                }
            }
            _ => {}
        }
    }

    /// The deferred header's wake-up and the packets that never came: called with the current time.
    pub fn advance(&mut self, now: u64) {
        let mut i = 0;
        while i < self.down.len() {
            let q = self.down[i].clone();
            let win = if q.ux { UX_WINDOW_PS } else { FORWARD_WINDOW_PS };
            if now > q.t1 + win && !q.seen_down && !q.itp && (!q.ux || q.seen_up) {
                if !q.ux {
                    self.flag(Rule::HubRoute, now, format!("a packet routed to port {} (link in U0) was not forwarded within 25 us", q.port + 1));
                } else {
                    self.flag(Rule::DeferredHeader, now, format!("the deferred header packet for port {} was not queued downstream", q.port + 1));
                }
                self.down.remove(i);
                continue;
            }
            if q.ux && !q.seen_up && now > q.t1 + FORWARD_WINDOW_PS {
                self.flag(Rule::DeferredHeader, now, format!("no deferred copy of the header packet for port {} (link in U1 / U2) went upstream", q.port + 1));
                self.down.remove(i);
                continue;
            }
            if q.itp && now > q.t1 + FORWARD_WINDOW_PS {
                self.flag(Rule::ItpRegen, now, format!("an ITP was not regenerated for port {} (link in U0)", q.port + 1));
                self.down.remove(i);
                continue;
            }
            i += 1;
        }
        let mut i = 0;
        while i < self.wakes.len() {
            let (p, t0) = self.wakes[i];
            if self.ports[p].lfps.iter().any(|(s, _)| *s >= t0 && *s <= t0 + T_DOWN_LINK_STATE_CHANGE_PS) {
                self.wakes.remove(i);
            } else if now > t0 + T_DOWN_LINK_STATE_CHANGE_PS + 2_000 {
                self.flag(Rule::DownLinkStateChange, now, format!("a header packet for port {} (link in U1 / U2) did not make the hub initiate U0 entry within 400 ns", p + 1));
                self.wakes.remove(i);
            } else {
                i += 1;
            }
        }
        let mut i = 0;
        while i < self.up.len() {
            if now > self.up[i].t1 + FORWARD_WINDOW_PS {
                let p = self.up[i].port;
                self.flag(Rule::HubRoute, now, format!("a packet of port {} was not forwarded upstream within 25 us", p + 1));
                self.up.remove(i);
            } else {
                i += 1;
            }
        }
        for p in 0..self.cfg.nports {
            if let Some(t) = self.ports[p].reset_req {
                if !self.ports[p].reset_started && now > t + RESET_START_PS {
                    self.flag(Rule::PortReset, now, format!("SetPortFeature(PORT_RESET) on port {} did not start a Hot Reset on its link within 200 us", p + 1));
                    self.ports[p].reset_req = None;
                }
            }
        }
    }
}

fn e_t(e: &HubEv) -> u64 {
    match e {
        HubEv::Hp { t1, .. } | HubEv::Dpp { t1, .. } | HubEv::Lfps { t1, .. } => *t1,
        HubEv::Link { t, .. } => *t,
    }
}

/// (Delta, Correction) of an ITP in PTM units.
fn itp_fields(dw: &[u32; 3]) -> (i64, i64) {
    let ts = (dw[0] >> 5) & 0x7ff_ffff;
    (i64::from((ts >> 14) & 0x1fff), i64::from((dw[1] >> 7) & 0x3fff))
}
