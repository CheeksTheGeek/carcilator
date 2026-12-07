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
//! * `U3-H7` **PortReset**: SetPortFeature(PORT_RESET) makes the hub reset the downstream link (a Hot Reset, 10.3.1.6) and C_PORT_RESET is reported only after the link is back in U0;
//!   SetPortFeature(BH_PORT_RESET) a Warm Reset (LFPS of tReset) and C_BH_PORT_RESET (bit 5 of wPortChange) only after the link is back in U0.
//! * `U3-H10` **StatusChange**: the hub's Status Change endpoint (10.13): NRDY while no change bit is set, ERDY when one is set after an NRDY, and a bitmap (10.13.4) with the bit of every port that
//!   has a change bit the host saw and did not clear and no bit for a port the hub does not have.
//! * `U3-H11` **RemoteWake**: wake-up signaling of a device behind a hub (10.10): answered by the hub within 1 us when its upstream link is awake, propagated to the upstream port within 1 ms when
//!   that link is in U3, and the downstream wake-up completed within 400 us of the upstream link's return to U0.
//! * `U3-H13` **HeaderBuffer**: the header packet buffers of 10.7.4: with `HubCfg::q_probe` set the hub holds at least that many (8) header packets for a downstream port whose link cannot take
//!   them yet before the first is sent on, and a header packet for a port that is free is routed at once (within 1 us, defined here) although packets for another port wait.
//! * `U3-H14` **SspArbitration**: with `HubCfg::port_mbps` set (a SuperSpeedPlus hub, 10.8.6) the packet the hub sends on its upstream port is the one the arbitration of 10.8.6.2 / 10.8.6.4
//!   names among those buffered (a header received at least 60 ns before): a TP before any DP, a periodic DP before an asynchronous one, the weighted round robin of `selectPacket()` by the
//!   weights of the ports for asynchronous DPs.
//! * `U3-H9` **ResetPropagation**: a Hot Reset / Warm Reset of the hub's upstream link makes every downstream port that is enabled start a Hot / Warm Reset on its link before the upstream link
//!   goes to U0 (10.3.1.6, 10.11).
//!
//! * `U3-H8` **PmTimer**: SetPortFeature(PORT_U1_TIMEOUT / PORT_U2_TIMEOUT) arms the downstream port's inactivity timers (10.4.1, 10.4.2.1): with a timeout set and the link in U0 the port initiates U1 (LGO_U1)
//!   after X us (U2: Y x 256 us) without any packet but ITPs, never earlier and within the timer's accuracy (+1 us, +500 us), an entry that no timeout and no PORT_LINK_STATE request explains is a
//!   defect, and PORT_U2_TIMEOUT sends the U2 Inactivity Timeout LMP with the value (8.4.3).
//!
//! **Defined here** (the specification gives no value): a packet for a downstream link in U0 has to appear within 25 us (`FORWARD_WINDOW_PS`), a Hot Reset has to start within 200 us of the
//! SetPortFeature request (`RESET_START_PS`).

use crate::hdr::{TYPE_DP, TYPE_ITP, TYPE_LMP, TYPE_TP};
use crate::rules::Rule;
use crate::Violation;
use std::collections::VecDeque;

/// tHubDelay (Table 10-19) and tDownLinkStateChange: 400 ns; tPropagationDelayJitterLimit: 8 ns; tIsochTimestampGranularity: 8 ns.
pub const T_HUB_DELAY_PS: u64 = 400_000;
pub const T_DOWN_LINK_STATE_CHANGE_PS: u64 = 400_000;
pub const T_JITTER_PS: u64 = 8_000;
pub const FORWARD_WINDOW_PS: u64 = 25_000_000;
/// A header packet for a free port is routed within 1 us (2.5 x tHubDelay) although packets for a blocked port wait (10.7.4, defined here).
pub const HOL_WINDOW_PS: u64 = 1_000_000;
/// tHubDriveRemoteWakeDownstream 1 us, tHubPropRemoteWakeUpstream 1 ms, tHubDriveResume 400 us (Table 10-19); a burst is seen when it ends: 300 us (defined here).
pub const T_DRIVE_REMOTE_WAKE_PS: u64 = 1_000_000;
pub const T_PROP_REMOTE_WAKE_PS: u64 = 1_000_000_000;
pub const T_DRIVE_RESUME_PS: u64 = 400_000_000;
pub const WAKE_SEE_PS: u64 = 300_000_000;
/// A packet for a link that is in U1 / U2 waits for the link's exit (Ux_EXIT_TIMER, 6 ms, Table 7-8).
pub const UX_WINDOW_PS: u64 = 6_000_000_000;
pub const RESET_START_PS: u64 = 200_000_000;
/// U1 inactivity timer accuracy (+1 us, 10.4.1) and U2 (+500 us), plus 1 us for the link's own entry conditions (the credits of the last packet come back first, defined here); an entry may
/// come 100 ns before the timeout in the checker's view (the line is a few PIPE cycles behind the port's counter, defined here).
pub const U1_SLACK_PS: u64 = 2_000_000;
pub const U2_SLACK_PS: u64 = 501_000_000;
pub const PM_EARLY_TOL_PS: u64 = 100_000;
/// The U2 Inactivity Timeout LMP follows PORT_U2_TIMEOUT once the link is in U0 (a link in U2 first has to be woken; defined here: 2 ms).
pub const LMP_WINDOW_PS: u64 = 2_000_000_000;

/// Link states the hub chapter distinguishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    U0,
    U1,
    U2,
    U3,
    /// A Hot Reset began on the link (a TS2 with the Reset bit).
    HotReset,
    /// A Warm Reset began on the link (the LFPS of the downstream port that is tReset long; the time is its start).
    WarmReset,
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
    /// An LGO_Ux link command (`ux` 1, 2, 3) sent by direction `dir` (0: the hub's downstream port).
    Lgo { dir: usize, t: u64, ux: u8 },
}

#[derive(Clone, Debug)]
pub struct HubCfg {
    pub depth: u8,
    pub nports: usize,
    /// wHubDelay of the hub descriptor (ns).
    pub w_hub_delay_ns: u64,
    /// Link delay of the downstream links in PTM units (0: no LDM, defined here).
    pub link_delay_units: i64,
    /// The one-way flight time of the hub's upstream link (ps): the checker taps each direction where it is transmitted, so the time a TS Response needs to reach the hub is added to its tap time
    /// when the hub's LDM Link Delay is derived from the line (8.4.8.4.1).
    pub ldm_flight_ps: u64,
    /// The link speeds of the downstream ports (Mb/s) of a SuperSpeedPlus hub: the arbitration of 10.8.6 is judged when this is not empty.
    pub port_mbps: Vec<u32>,
    /// The header packets a hub must hold for one downstream port that cannot take them (10.7.4: eight); 0: the run does not probe it.
    pub q_probe: usize,
    /// The longest Warm Reset LFPS the links use (tReset upper limit, ps): a BH_PORT_RESET is seen when the LFPS ends.
    pub warm_ps: u64,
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
    /// Arrived while a packet for another port had been waiting for more than 1 us: it must not wait behind it (U3-H13).
    hol: bool,
}

#[derive(Clone, Debug, Default)]
struct Port {
    /// PORT_U1_TIMEOUT / PORT_U2_TIMEOUT set by the host, the time of the last packet but an ITP, the time of a PORT_LINK_STATE request, an LGO the timers already answered, a U2 Inactivity Timeout LMP due.
    u1_to: u8,
    u2_to: u8,
    last_act: u64,
    go_req: Option<u64>,
    pm_fired: bool,
    u2_lmp_due: Option<(u64, u8)>,
    /// The change bits of the last GetPortStatus of this port that no ClearPortFeature cleared since.
    change_seen: u16,
    /// The most header packets routed to this port that were waiting at once, and whether the first one sent on was judged.
    peak: usize,
    probe_done: bool,
    /// When the link last entered U0.
    u0_t: u64,
    /// When the link entered U1 / U2 (the hub's wake-up burst that started after it also answers a packet that arrives while it goes on).
    ux_t: u64,
    /// A wake-up burst of the partner while the link is in U3: its start, whether the hub's upstream link was in U3 then, whether the hub has answered.
    wake: Option<(u64, bool, bool)>,
    state: Option<Ds>,
    reset_req: Option<u64>,
    /// The reset requested is a BH_PORT_RESET (a Warm Reset, C_BH_PORT_RESET).
    reset_bh: bool,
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
    flagged: [bool; 16],
    last_hp0: Option<([u32; 3], bool)>,
    status_port: Option<usize>,
    last_hp1_ctl: bool,
    /// Payloads received on their way through the hub, in order: (downstream port, good) for the downward direction, good for the upward one.
    src_down: VecDeque<(usize, bool)>,
    src_up: VecDeque<bool>,
    /// Packets routed to a link in U1 / U2: (port, first symbol time) whose U0 entry the hub has to initiate within tDownLinkStateChange.
    wakes: Vec<(usize, u64)>,
    /// A reset of the upstream link is going on: the downstream ports that have to start the same kind of reset before the upstream link is back in U0.
    prop: Vec<(usize, LinkKind)>,
    up_reset: bool,
    /// The last header packet the hub sent upstream was a data packet of the Status Change endpoint; the time of its NRDY (no ERDY since) and of the first change after it.
    sc_dp: bool,
    nrdy_t: Option<u64>,
    change_t: Option<u64>,
    /// The upstream link is in U3; when it came back to U0; the start of the hub's wake-up burst on it.
    up_u3: bool,
    /// LDM TS Responses the upstream link carried so far and the time of the last one: the hub's LDM Link Delay is the nominal one after the first exchange and the measured one after the next.
    ldm_resp: u32,
    ldm_t: u64,
    /// The reference arbiter (10.8.6.4.2) and the number of upstream selections it judged.
    arb: crate::ssp::UpArbiter,
    pub arbitrations: u64,
    /// The last LDM TS Request of the hub (end of its last symbol), the Link Delay (units) the exchanges of the line give: the value now and the one before the last response.
    ldm_req_t: Option<u64>,
    ldm_cur: i64,
    ldm_prev: i64,
    up_u0_t: Option<u64>,
    up_wake_t: Option<u64>,
    itp_min: Option<u64>,
    pub forwarded: u64,
    pub deferred: u64,
    pub itps: u64,
    pub aborted: u64,
    pub resets: u64,
    pub max_delay_ps: u64,
    /// U1 / U2 entries the inactivity timers made (counted when they are judged right).
    pub pm_entries: u64,
    /// Downstream resets that answered a reset of the upstream link, bitmaps of the Status Change endpoint judged.
    pub props: u64,
    pub status_maps: u64,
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
        let cfg_weights: Vec<u32> = cfg.port_mbps.iter().map(|m| crate::ssp::arbitration_weight(*m)).collect();
        HubChecker { cfg, v: Vec::new(), ports: vec![Port::default(); n], down: Vec::new(), up: Vec::new(), flagged: [false; 16], last_hp0: None, status_port: None, last_hp1_ctl: false, src_down: VecDeque::new(), src_up: VecDeque::new(), wakes: Vec::new(), prop: Vec::new(), up_reset: false, sc_dp: false, nrdy_t: None, change_t: None, up_u3: false, ldm_resp: 0, ldm_t: 0, arb: crate::ssp::UpArbiter::new(cfg_weights), arbitrations: 0, ldm_req_t: None, ldm_cur: 0, ldm_prev: 0, up_u0_t: None, up_wake_t: None, itp_min: None, forwarded: 0, deferred: 0, itps: 0, aborted: 0, resets: 0, max_delay_ps: 0, pm_entries: 0, props: 0, status_maps: 0 }
    }

    fn flag(&mut self, r: Rule, t: u64, msg: String) {
        let i = match r {
            Rule::HubDelay => 0,
            Rule::HubRoute => 1,
            Rule::DownLinkStateChange => 2,
            Rule::DeferredHeader => 3,
            Rule::ItpRegen => 4,
            Rule::PayloadAbort => 5,
            Rule::PortReset => 6,
            Rule::PmTimer => 7,
            Rule::ResetProp => 8,
            Rule::StatusChange => 9,
            Rule::RemoteWake => 10,
            Rule::HeaderBuffer => 11,
            Rule::SspArbitration => 12,
            _ => 15,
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
        // the first header packet on the upstream link after its reset: the link is in U0 again (the link checker's U0 entry is the first idle symbol of Recovery.Idle, before a Hot Reset is
        // known); every port that was enabled has started its reset by then
        if let HubEv::Hp { t0, .. } = e {
            if self.up_reset {
                self.up_reset = false;
                if let Some((p, k)) = self.prop.first().copied() {
                    self.flag(Rule::ResetProp, *t0, format!("a header packet crossed the upstream link after a {} while port {} had not started one", if k == LinkKind::HotReset { "Hot Reset" } else { "Warm Reset" }, p + 1));
                    self.prop.clear();
                } else {
                    self.props += 1;
                }
            }
        }
        match e {
            HubEv::Link { kind: LinkKind::U3, .. } => {
                self.up_u3 = true;
                self.up_u0_t = None;
                self.up_wake_t = None;
            }
            HubEv::Link { kind: LinkKind::U0, t } if self.up_u3 => {
                self.up_u3 = false;
                self.up_u0_t = Some(*t);
            }
            HubEv::Lfps { dir: 1, t0, .. } if self.up_u3 && self.up_wake_t.is_none() => {
                // the hub's wake-up signaling on its upstream port: within tHubPropRemoteWakeUpstream of the downstream port's
                self.up_wake_t = Some(*t0);
                let late = self.ports.iter().filter_map(|p| p.wake).find(|(w0, was_u3, _)| *was_u3 && t0.saturating_sub(*w0) > T_PROP_REMOTE_WAKE_PS);
                if let Some((w0, _, _)) = late {
                    self.flag(Rule::RemoteWake, *t0, format!("the hub drove wake-up signaling on its upstream port {} us after the downstream port's, tHubPropRemoteWakeUpstream is 1 ms", (t0 - w0) / 1_000_000));
                }
            }
            _ => {}
        }
        // LDM TS Response of the upstream link's partner (Table 8-11, DW0 bits 11:9 = 1): the hub's Link Delay is the measured one from the second exchange on (8.4.8.4.1)
        if let HubEv::Hp { dir, t1, dw, .. } = e {
            if ty(dw) == TYPE_LMP && (dw[0] >> 5) & 0xf == u32::from(crate::hdr::LMP_PTM) {
                let kind = (dw[0] >> 9) & 7;
                if *dir == 1 && kind == u32::from(crate::ptm::LDM_TS_REQUEST) {
                    self.ldm_req_t = Some(*t1);
                } else if *dir == 0 && kind == u32::from(crate::ptm::LDM_TS_RESPONSE) {
                    self.ldm_resp += 1;
                    self.ldm_t = *t1;
                    // ((t4 - t1) - Response Delay) / 2 + LMP Transmission Time - tLMPTransmissionDelay (the last two cancel at Gen 1): t1 the end of the request, t4 the end of the response at the hub
                    self.ldm_prev = self.ldm_cur;
                    if let Some(r) = self.ldm_req_t.take() {
                        let rt = (*t1 + self.cfg.ldm_flight_ps).saturating_sub(r) as i64 - i64::from(dw[1] & 0x3fff) * 8000;
                        self.ldm_cur = if self.ldm_resp >= 2 { crate::ptm::units(rt / 2) } else { 0 };
                    }
                }
            }
        }
        match e {
            HubEv::Link { kind: k @ (LinkKind::HotReset | LinkKind::WarmReset), .. } => {
                // the upstream link is reset: every downstream port that is enabled (U0 .. U3) has to start the same kind of reset before the upstream link goes to U0 again (10.3.1.6)
                self.up_reset = true;
                self.prop.clear();
                for p in 0..self.cfg.nports {
                    if matches!(self.state(p), Ds::U0 | Ds::U1 | Ds::U2 | Ds::U3) {
                        self.prop.push((p, *k));
                    }
                }
            }

            HubEv::Hp { dir: 0, t0, t1, dw, df, .. } => {
                // the checker taps the host's direction where it is sent: the hub receives it one flight time later
                let fl = self.cfg.ldm_flight_ps;
                self.last_hp0 = Some((*dw, *df));
                match ty(dw) {
                    TYPE_ITP => {
                        for p in 0..self.cfg.nports {
                            // the downstream port regenerates an ITP once its link has been in U0 for 5 us (it has exchanged its first credits by then, defined here)
                            if self.state(p) == Ds::U0 && (self.ports[p].u0_t == 0 || *t1 + fl > self.ports[p].u0_t + 5_000_000) {
                                self.down.push(Pend { key: *dw, df: false, depth: 0, t1: *t1 + fl, port: p, itp: true, ux: false, ping: false, seen_down: false, seen_up: false, woke: true, hol: false });
                            }
                        }
                    }
                    TYPE_TP | TYPE_DP => {
                        let n = route_nibble(dw, self.cfg.depth);
                        if n >= 1 && n <= self.cfg.nports {
                            let p = n - 1;
                            let hol = self.down.iter().any(|q| !q.itp && !q.seen_down && q.port != p && q.t1 + 1_000_000 < *t1 + fl);
                            match self.state(p) {
                                Ds::U0 => self.down.push(Pend { key: *dw, df: false, depth: 0, t1: *t1 + fl, port: p, itp: false, ux: false, ping: false, seen_down: false, seen_up: false, woke: true, hol }),
                                Ds::U1 | Ds::U2 => {
                                    let ping = is_ping(dw);
                                    self.wakes.push((p, *t0 + fl));
                                    self.down.push(Pend { key: *dw, df: false, depth: 0, t1: *t1 + fl, port: p, itp: false, ux: !ping, ping, seen_down: false, seen_up: ping, woke: false, hol: false });
                                }
                                _ => {}
                            }
                            let cnt = self.down.iter().filter(|q| q.port == p && !q.itp && !q.seen_down).count();
                            if cnt > self.ports[p].peak {
                                self.ports[p].peak = cnt;
                            }
                        }
                    }
                    _ => {}
                }
            }
            HubEv::Hp { dir: 1, t0, dw, df, dl, depth, .. } => {
                self.last_hp1_ctl = false;
                // the Status Change endpoint (endpoint 1, IN, of the hub controller): NRDY, ERDY, the data packet with the bitmap
                self.sc_dp = false;
                if (ty(dw) == TYPE_TP || ty(dw) == TYPE_DP) && (dw[1] >> 8) & 0xf == 1 && (dw[1] >> 7) & 1 == 1 && route_nibble(dw, self.cfg.depth) == 0 {
                    if ty(dw) == TYPE_DP {
                        self.sc_dp = true;
                    } else if dw[1] & 0xf == u32::from(crate::hdr::SUB_NRDY) {
                        self.nrdy_t = Some(*t0);
                        self.change_t = None;
                    } else if dw[1] & 0xf == u32::from(crate::hdr::SUB_ERDY) {
                        self.nrdy_t = None;
                        self.change_t = None;
                    }
                }
                // a packet the hub sends upstream: a forward of a downstream port's packet, the deferred copy of a packet for a sleeping port, or the hub controller's own
                if let Some(i) = self.up.iter().position(|q| same(&q.key, dw) && !q.seen_up) {
                    if !self.cfg.port_mbps.is_empty() && !*df {
                        self.judge_arbitration(i, *t0);
                    }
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
                        if bm == 0x23 && req == 3 && (wv == 4 || wv == 28) && port < self.cfg.nports {
                            let t = e_t(e);
                            let p = &mut self.ports[port];
                            p.reset_req = Some(t);
                            p.reset_bh = wv == 28;
                            p.reset_started = false;
                            p.reset_done = false;
                        } else if bm == 0xa3 && req == 0 && port < self.cfg.nports {
                            self.status_port = Some(port);
                        } else if bm == 0x23 && req == 1 && port < self.cfg.nports && matches!(wv, 16 | 20 | 25 | 29) {
                            // ClearPortFeature(C_PORT_CONNECTION / C_PORT_RESET / C_PORT_LINK_STATE / C_BH_PORT_RESET)
                            let bit = match wv {
                                16 => 0,
                                20 => 4,
                                29 => 5,
                                _ => 6,
                            };
                            self.ports[port].change_seen &= !(1u16 << bit);
                        } else if bm == 0x23 && req == 3 && port < self.cfg.nports && matches!(wv, 5 | 23 | 24) {
                            // PORT_LINK_STATE (a requested entry), PORT_U1_TIMEOUT / PORT_U2_TIMEOUT: the most significant byte of wIndex is the timeout (10.16.2.10); every timeout request restarts the timers
                            let (t, to) = (e_t(e), (wi >> 8) as u8);
                            let p = &mut self.ports[port];
                            match wv {
                                5 => p.go_req = Some(t),
                                23 => {
                                    p.u1_to = to;
                                    p.last_act = t;
                                    p.pm_fired = false;
                                }
                                _ => {
                                    p.u2_to = to;
                                    p.last_act = t;
                                    p.pm_fired = false;
                                    p.u2_lmp_due = Some((t, to));
                                }
                            }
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
                if self.sc_dp && *len == 1 && !data.is_empty() {
                    // Hub and Port Status Change Bitmap (10.13.4): one byte for up to seven ports, bit 0 the hub, bit n port n
                    self.sc_dp = false;
                    self.status_maps += 1;
                    let map = data[0];
                    let n = self.cfg.nports.min(7);
                    if map & !(((1u16 << (n + 1)) - 1) as u8) != 0 {
                        self.flag(Rule::StatusChange, *t0, format!("the status change bitmap {map:#04x} has bits for ports the hub does not have ({n} ports)"));
                    }
                    for p in 0..n {
                        if self.ports[p].change_seen != 0 && map & (1 << (p + 1)) == 0 {
                            let seen = self.ports[p].change_seen;
                            self.flag(Rule::StatusChange, *t0, format!("the status change bitmap {map:#04x} lacks port {} whose change bits {seen:#06x} were reported by GetPortStatus and not cleared", p + 1));
                        }
                    }
                }
                if self.last_hp1_ctl && *len == 4 && data.len() >= 4 {
                    if let Some(p) = self.status_port.take() {
                        let change = u16::from_le_bytes([data[2], data[3]]);
                        self.ports[p].change_seen = change;
                        let (bit, name, kind) = if self.ports[p].reset_bh { (5, "C_BH_PORT_RESET", "Warm Reset since SetPortFeature(BH_PORT_RESET)") } else { (4, "C_PORT_RESET", "Hot Reset since SetPortFeature(PORT_RESET)") };
                        if change & (1 << bit) != 0 && self.ports[p].reset_req.is_some() && !self.ports[p].reset_done {
                            self.flag(Rule::PortReset, *t0, format!("{name} is reported for port {} while its link has not completed a {kind}", p + 1));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// 10.8.6: the packet at `self.up[i]` is sent upstream at `t0`: is it the one the arbitration picks among the ports' buffered packets?
    fn judge_arbitration(&mut self, i: usize, t0: u64) {
        let n = self.cfg.nports.min(self.cfg.port_mbps.len());
        let periodic = |k: &[u32; 3]| ty(k) == TYPE_DP && matches!((k[1] >> 12) & 7, 0b101 | 0b111);
        let cands = |f: &dyn Fn(&[u32; 3]) -> bool| -> Vec<bool> { (0..n).map(|p| self.up.iter().any(|q| q.port == p && !q.seen_up && q.t1 + 60_000 <= t0 && f(&q.key))).collect() };
        let tp = cands(&|k| ty(k) == TYPE_TP);
        let per = cands(&|k| periodic(k));
        let asy = cands(&|k| ty(k) == TYPE_DP && !periodic(k));
        let ports = (0..n).filter(|&p| tp[p] || per[p] || asy[p]).count();
        if ports < 2 {
            return;
        }
        self.arbitrations += 1;
        if let Some((want, class)) = self.arb.select(&tp, &per, &asy) {
            let got = self.up[i].port;
            let key = self.up[i].key;
            let got_class = if ty(&key) == TYPE_TP { crate::ssp::Class::Tp } else if periodic(&key) { crate::ssp::Class::Periodic } else { crate::ssp::Class::Async };
            // 10.8.6.2: "there is no specific ordering requirement for TPs buffered from different downstream ports": any port's TP will do; the arbiter's state follows the packet that was sent
            let port_matters = class != crate::ssp::Class::Tp;
            if (port_matters && got != want) || got_class != class {
                self.flag(Rule::SspArbitration, t0, format!("the hub sent a {got_class:?} packet of port {} upstream, the arbitration of 10.8.6 names the {class:?} packet of port {}", got + 1, want + 1));
            }
        }
    }

    /// An event of the link of downstream port `p` (0-based).
    pub fn down_event(&mut self, p: usize, e: &HubEv) {
        // wake-up signaling through the hub (10.10): the partner's burst on a link in U3, the hub's burst on that link
        match e {
            HubEv::Lfps { dir: 1, t0, .. } if self.state(p) == Ds::U3 => {
                let up_u3 = self.up_u3;
                self.ports[p].wake = Some((*t0, up_u3, false));
            }
            HubEv::Lfps { dir: 0, t0, .. } => {
                if let Some((w0, was_u3, false)) = self.ports[p].wake {
                    self.ports[p].wake = Some((w0, was_u3, true));
                    if !was_u3 {
                        if t0.saturating_sub(w0) > T_DRIVE_REMOTE_WAKE_PS {
                            self.flag(Rule::RemoteWake, *t0, format!("port {} answered the wake-up signaling of its link partner {} ns after its start, tHubDriveRemoteWakeDownstream is 1000 ns", p + 1, t0.saturating_sub(w0) / 1000));
                        }
                    } else if let Some(u0) = self.up_u0_t {
                        if t0.saturating_sub(u0) > T_DRIVE_RESUME_PS {
                            self.flag(Rule::RemoteWake, *t0, format!("port {} completed the wake-up {} us after the upstream link returned to U0, tHubDriveResume is 400 us", p + 1, t0.saturating_sub(u0) / 1_000_000));
                        }
                    }
                }
            }
            _ => {}
        }
        // the inactivity timers (10.4.1): every packet but an ITP, sent or received, restarts them; the U2 Inactivity Timeout LMP of PORT_U2_TIMEOUT
        match e {
            HubEv::Hp { t1, dw, dir, .. } if ty(dw) != TYPE_ITP => {
                let port = &mut self.ports[p];
                port.last_act = port.last_act.max(*t1);
                port.pm_fired = false;
                if *dir == 0 && ty(dw) == TYPE_LMP && (dw[0] >> 5) & 0xf == 2 {
                    let v = ((dw[0] >> 9) & 0xff) as u8;
                    match port.u2_lmp_due.take() {
                        Some((_, want)) if want != v => self.flag(Rule::PmTimer, *t1, format!("the U2 Inactivity Timeout LMP of port {} carries {v:#x}, PORT_U2_TIMEOUT set {want:#x}", p + 1)),
                        _ => {}
                    }
                }
            }
            HubEv::Dpp { t1, .. } => {
                let port = &mut self.ports[p];
                port.last_act = port.last_act.max(*t1);
                port.pm_fired = false;
            }
            HubEv::Lgo { dir: 0, t, ux } if *ux == 1 || *ux == 2 => {
                let port = &mut self.ports[p];
                let requested = match port.go_req {
                    Some(r) if *t >= r && *t - r <= FORWARD_WINDOW_PS => {
                        port.go_req = None;
                        true
                    }
                    _ => false,
                };
                if !requested {
                    let (to, unit, lo, hi) = if *ux == 1 { (port.u1_to, 1_000_000u64, 1u8, 127u8) } else { (port.u2_to, 256_000_000u64, 1u8, 254u8) };
                    let idle = t.saturating_sub(port.last_act);
                    port.pm_fired = true;
                    if to < lo || to > hi {
                        self.flag(Rule::PmTimer, *t, format!("port {} initiated U{ux} entry (LGO_U{ux}) with PORT_U{ux}_TIMEOUT {to:#x} and no PORT_LINK_STATE request", p + 1));
                    } else if idle + PM_EARLY_TOL_PS < u64::from(to) * unit {
                        self.flag(Rule::PmTimer, *t, format!("port {} initiated U{ux} entry after {} ns of inactivity, the timeout is {} ns", p + 1, idle / 1000, u64::from(to) * unit / 1000));
                    } else if idle > u64::from(to) * unit + if *ux == 1 { U1_SLACK_PS } else { U2_SLACK_PS } {
                        self.flag(Rule::PmTimer, *t, format!("port {} initiated U{ux} entry after {} ns of inactivity, the timeout is {} ns (the timer is accurate to +{} us)", p + 1, idle / 1000, u64::from(to) * unit / 1000, if *ux == 1 { 1 } else { 500 }));
                    } else {
                        self.pm_entries += 1;
                    }
                }
            }
            _ => {}
        }
        match e {
            HubEv::Link { t, kind } => {
                let port = &mut self.ports[p];
                match kind {
                    LinkKind::U0 => {
                        port.state = Some(Ds::U0);
                        port.u0_t = *t;
                        port.last_act = port.last_act.max(*t);
                        port.pm_fired = false;
                        if port.reset_req.is_some() && port.reset_started {
                            port.reset_done = true;
                            self.resets += 1;
                            // a change bit is set (C_PORT_RESET / C_BH_PORT_RESET): after an NRDY of the Status Change endpoint the hub sends an ERDY
                            if self.nrdy_t.is_some() {
                                self.change_t = Some(*t);
                            }
                        }
                    }
                    LinkKind::U1 => {
                        port.state = Some(Ds::U1);
                        port.ux_t = *t;
                    }
                    LinkKind::U2 => {
                        port.state = Some(Ds::U2);
                        port.ux_t = *t;
                    }
                    LinkKind::U3 => port.state = Some(Ds::U3),
                    LinkKind::HotReset => {
                        port.state = Some(Ds::Other);
                        if port.reset_req.is_some() && !port.reset_bh {
                            port.reset_started = true;
                        }
                        if let Some(i) = self.prop.iter().position(|(q, k)| *q == p && *k == LinkKind::HotReset) {
                            self.prop.remove(i);
                        } else if let Some(i) = self.prop.iter().position(|(q, k)| *q == p && *k == LinkKind::WarmReset) {
                            self.prop.remove(i);
                            self.flag(Rule::ResetProp, *t, format!("a Warm Reset of the upstream link was propagated to port {} as a Hot Reset", p + 1));
                        }
                    }
                    LinkKind::WarmReset => {
                        port.state = Some(Ds::Other);
                        if port.reset_req.is_some() && port.reset_bh {
                            port.reset_started = true;
                        }
                        if let Some(i) = self.prop.iter().position(|(q, k)| *q == p && *k == LinkKind::WarmReset) {
                            self.prop.remove(i);
                        } else if let Some(i) = self.prop.iter().position(|(q, k)| *q == p && *k == LinkKind::HotReset) {
                            self.prop.remove(i);
                            self.flag(Rule::ResetProp, *t, format!("a Hot Reset of the upstream link was propagated to port {} as a Warm Reset", p + 1));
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
                    // the link delay in effect when the ITP was received: nominal (0 at Gen 1) after the first LDM exchange, measured after the second; within 3 us of a response either value
                    let (cur, prev) = if self.ldm_resp == 0 { (self.cfg.link_delay_units, self.cfg.link_delay_units) } else { (self.ldm_cur, self.ldm_prev) };
                    let near = q.t1.abs_diff(self.ldm_t) < 3_000_000;
                    let cands: Vec<i64> = if near { vec![cur, prev] } else { vec![cur] };
                    let wants: Vec<(i64, i64)> = cands.iter().map(|ld| crate::ptm::hub_regenerate(*ld, rx.0, units(w), (self.cfg.w_hub_delay_ns / 8) as i64, rx.1)).collect();
                    let want = wants[0];
                    if wants.iter().all(|want| (tx.0 - want.0).abs() > 1 || (tx.1 - want.1).abs() > 1) {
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
                    // the first PING that comes out after a burst waited for the link (10.7.4): the hub held at least `q_probe` header packets for the port by then
                    if self.cfg.q_probe > 0 && p == 0 && self.down[i].ping && !self.ports[p].probe_done && self.ports[p].peak > 1 {
                        self.ports[p].probe_done = true;
                        let peak = self.ports[p].peak;
                        if peak < self.cfg.q_probe {
                            self.flag(Rule::HeaderBuffer, *t0, format!("the hub held {peak} header packets for port {} while its link could not take them, 10.7.4 asks for {}", p + 1, self.cfg.q_probe));
                        }
                    }
                    let (t1, ux, ping, woke) = {
                        let q = &self.down[i];
                        (q.t1, q.ux, q.ping, q.woke)
                    };
                    let d = t0.saturating_sub(t1);
                    if self.down[i].hol && d > HOL_WINDOW_PS {
                        // a packet for a port whose link is up waited behind the packets of a blocked port (10.7.4: a separate queue for each port): late, whether marked delayed or not
                        self.flag(Rule::HeaderBuffer, *t0, format!("a header packet for port {} (link in U0) was routed {} ns after it was received although a packet for another port had been waiting: the packets for the blocked port hold it up", p + 1, d / 1000));
                    } else if !ux && !*dl && !*df && woke {
                        self.max_delay_ps = self.max_delay_ps.max(d);
                    }
                    self.forwarded += 1;
                    if !self.down[i].hol && !ux && woke && d > T_HUB_DELAY_PS && !*dl && !*df {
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
                self.up.push(Pend { key: *dw, df: *df, depth: *depth, t1: *t1, port: p, itp: false, ux: false, ping: false, seen_down: false, seen_up: false, woke: true, hol: false });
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
            if q.hol && !q.seen_down && now > q.t1 + HOL_WINDOW_PS {
                self.flag(Rule::HeaderBuffer, now, format!("a header packet for port {} (link in U0) was not routed within 1 us although a packet for another port had been waiting: the packets for the blocked port hold it up", q.port + 1));
                // judged once: the packet may still come out later, and then it is neither late again nor unrouted
                self.down[i].hol = false;
                self.down[i].woke = false;
                i += 1;
                continue;
            }
            let win = if q.ux || q.hol || !q.woke { UX_WINDOW_PS } else { FORWARD_WINDOW_PS };
            if now > q.t1 + win && !q.seen_down && !q.itp && (!q.ux || q.seen_up) {
                if !q.ux {
                    self.flag(Rule::HubRoute, now, format!("a packet routed to port {} (link in U0) was not forwarded within 25 us (header {:08x?})", q.port + 1, q.key));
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
            let ux_t = self.ports[p].ux_t;
            if self.ports[p].lfps.iter().any(|(s, _)| (*s >= t0 && *s <= t0 + T_DOWN_LINK_STATE_CHANGE_PS) || (*s >= ux_t && *s < t0)) {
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
            if let Some((w0, was_u3, responded)) = self.ports[p].wake {
                let why = if !responded && !was_u3 && now > w0 + WAKE_SEE_PS {
                    Some(format!("port {} did not answer the wake-up signaling of its link partner within 1 us (no burst of the hub within 300 us)", p + 1))
                } else if was_u3 && self.up_wake_t.is_none() && now > w0 + T_PROP_REMOTE_WAKE_PS + WAKE_SEE_PS {
                    Some("the hub did not drive wake-up signaling on its upstream port within 1 ms of the downstream port's".to_string())
                } else if was_u3 && !responded && self.up_u0_t.is_some_and(|u0| now > u0 + T_DRIVE_RESUME_PS + WAKE_SEE_PS) {
                    Some(format!("port {} did not complete the wake-up of its link within 400 us of the upstream link's return to U0", p + 1))
                } else {
                    None
                };
                if let Some(m) = why {
                    self.flag(Rule::RemoteWake, now, m);
                    self.ports[p].wake = None;
                }
            }
        }
        if let (Some(_), Some(ct)) = (self.nrdy_t, self.change_t) {
            if now > ct + FORWARD_WINDOW_PS {
                self.flag(Rule::StatusChange, now, "a change bit was set after the NRDY of the Status Change endpoint but no ERDY followed within 25 us".into());
                self.change_t = None;
            }
        }
        for p in 0..self.cfg.nports {
            let port = &self.ports[p];
            if port.state == Some(Ds::U0) && !port.pm_fired {
                let u1 = (1..=127).contains(&port.u1_to).then(|| (u64::from(port.u1_to) * 1_000_000, U1_SLACK_PS, 1));
                let u2 = (1..=254).contains(&port.u2_to).then(|| (u64::from(port.u2_to) * 256_000_000, U2_SLACK_PS, 2));
                if let Some((thr, slack, ux)) = [u1, u2].into_iter().flatten().min_by_key(|x| x.0) {
                    if now > port.last_act + thr + slack {
                        let (la, port_no) = (port.last_act, p + 1);
                        self.flag(Rule::PmTimer, now, format!("port {port_no} did not initiate U{ux} entry: {} ns without a packet (last at {la} ps), the timeout is {} ns", (now - la) / 1000, thr / 1000));
                        self.ports[p].pm_fired = true;
                    }
                }
            }
            if let Some((t, want)) = self.ports[p].u2_lmp_due {
                if now > t + LMP_WINDOW_PS {
                    self.flag(Rule::PmTimer, now, format!("PORT_U2_TIMEOUT {want:#x} on port {} did not make the port send the U2 Inactivity Timeout LMP", p + 1));
                    self.ports[p].u2_lmp_due = None;
                }
            }
            if let Some(t) = self.ports[p].reset_req {
                let bh = self.ports[p].reset_bh;
                if !self.ports[p].reset_started && now > t + RESET_START_PS + if bh { self.cfg.warm_ps } else { 0 } {
                    self.flag(Rule::PortReset, now, format!("SetPortFeature({}) on port {} did not start a {} on its link within 200 us{}", if bh { "BH_PORT_RESET" } else { "PORT_RESET" }, p + 1, if bh { "Warm Reset" } else { "Hot Reset" }, if bh { " plus the Warm Reset LFPS" } else { "" }));
                    self.ports[p].reset_req = None;
                }
            }
        }
    }
}

fn e_t(e: &HubEv) -> u64 {
    match e {
        HubEv::Hp { t1, .. } | HubEv::Dpp { t1, .. } | HubEv::Lfps { t1, .. } => *t1,
        HubEv::Link { t, .. } | HubEv::Lgo { t, .. } => *t,
    }
}

/// (Delta, Correction) of an ITP in PTM units.
fn itp_fields(dw: &[u32; 3]) -> (i64, i64) {
    let ts = (dw[0] >> 5) & 0x7ff_ffff;
    (i64::from((ts >> 14) & 0x1fff), i64::from((dw[1] >> 7) & 0x3fff))
}
