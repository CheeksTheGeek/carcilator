// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB4 rule checker. It sees only what is on the wires: every Transport Layer Packet of every Link in both directions (`pkt`), and the Control Packets at the boundary to the
//! Connection Manager (`hi`), with the time of each in ps. It does not know the Routers: configuration state is learned from the Control Packets themselves (what the Connection
//! Manager wrote, what the Routers answered). The harness may declare the Paths it set up (`declare_path`) and tell link state (`link_active`, `low_power`).
//! Every numeric limit goes through `mutation::lim` so `tools/usb4/mutate.sh` can shift it.

use crate::cfg::{self, PathEntry, adp, rtr, tmua, tmur};
use crate::drom;
use crate::ids;
use crate::codec::{self, Fix};
use crate::ctrl::{self, Body, Cs, Ctrl, Route, ev};
use crate::mutation::{limu, off};
use crate::net::Dir;
use crate::router::{MS, Ps, T_CP_FORWARD, T_CP_RESPONSE, T_CREDITS, T_SYNC, US};
use crate::rules::Rule;
use crate::tlp::{self, Class, GrantRec, Tlp};
use periph::rules::Violation;
use std::collections::{BTreeMap, BTreeSet};

/// Tunneled protocol of a declared Path (for the protocol rules of `chk_proto.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Proto {
    Pcie,
    Usb3,
    Usb3T,
    DpAux,
    DpMain,
    HostInterface,
    Other,
}

/// Slack for observation skew between the Router that sends and the point where the harness sees a packet ("defined here").
pub const SKEW: Ps = 50 * US;
/// Retransmission tolerance above the Notification Timeout ("defined here"): one millisecond of Router tick granularity.
pub const RETX_SLACK: Ps = MS;
/// Bound on the time of a Router Operation ("defined here": Table 8-26 gives none; 100 ms covers every operation of this model, NVM writes excepted).
pub const OP_BOUND: Ps = 100 * MS;
/// The Connection Manager's timeout for a Control Packet in a Domain (6.4.4: at least 10 ms recommended).
pub const CM_TIMEOUT_PS: Ps = 10 * MS;

#[derive(Clone, Debug, Default)]
struct HopSt {
    sent: u64,
    /// Latest credit limit received for the hop (None: no grant seen, flow control disabled so far).
    limit: Option<u8>,
    first_grant: Option<(u8, Ps)>,
    last_grant: Ps,
    last_sync: Option<Ps>,
    removed: bool,
}

#[derive(Clone, Debug)]
struct LinkSt {
    active: bool,
    active_since: Ps,
    first_grant_seen: [bool; 2],
    low_power: [bool; 2],
}

#[derive(Clone, Debug)]
struct Outstanding {
    t: Ps,
    req: Ctrl,
    len_ok: bool,
    hops: u32,
    expect: Expect,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expect {
    Response,
    Err(u8),
}

#[derive(Clone, Debug, Default)]
struct RouterView {
    enumerated: bool,
    cv: bool,
    max_adapter: Option<u8>,
    upstream: Option<u8>,
    caps: [bool; 8],
    retry_limit: u8,
    timeout_ms: u8,
    nvm_seen: bool,
    idx_next: BTreeMap<u16, u8>,
    idx_total: BTreeMap<u16, u8>,
    op: Option<(u16, u32, Vec<u32>, Ps, bool)>,
    locked: BTreeMap<u8, bool>,
}

#[derive(Clone, Debug)]
struct PendEv {
    ev: (u8, u8),
    last: Ps,
    retx: u32,
    sq: bool,
}

#[derive(Clone, Debug)]
struct PendHp {
    ev: (u8, bool),
    last: Ps,
    retx: u32,
}

/// What the checker saw (printed in the PASS line of the E2E runs, so a run that passes proves the mechanisms ran).
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub grants: u64,
    pub syncs: u64,
    pub notif_retx: u64,
    pub hp_retx: u64,
    pub tunneled: u64,
    pub ctrl: u64,
    pub acks: u64,
    pub followups: u64,
}

pub struct Checker {
    pub stats: Stats,
    pub viol: Vec<Violation<Rule>>,
    /// The Connection Manager side injects illegal Requests on purpose (a test of the Router): CM rules are not reported, the Router's answer is judged against 6.4.3.3.
    pub dut_is_router: bool,
    /// The harness declares every Path: a Tunneled Packet on an undeclared HopID is a violation (`PathKnown`).
    pub strict_paths: bool,
    /// Address range of the Router Configuration Space this Router implements (a parameter of the Router under test: 6.4.3.3 leaves it open).
    pub router_cs_len: u16,
    t: Ps,
    links: BTreeMap<usize, LinkSt>,
    hops: BTreeMap<(usize, Dir, u8), HopSt>,
    declared: BTreeMap<(usize, Dir, u8), Proto>,
    routers: BTreeMap<u64, RouterView>,
    out: Option<Outstanding>,
    shadow: BTreeMap<(u64, u8, u8, u16), (u32, u32)>,
    paths: BTreeMap<(u64, u8, u8), PathEntry>,
    pend_n: BTreeMap<u64, PendEv>,
    pend_hp: BTreeMap<u64, PendHp>,
    hp_last: BTreeMap<(u64, u8), bool>,
    last_sq: BTreeMap<u64, bool>,
    pub proto: crate::chk_proto::ProtoChk,
    drom_img: BTreeMap<u64, Vec<u8>>,
    drom_done: BTreeSet<u64>,
    tmu_unsup: BTreeSet<u64>,
    ids_out: BTreeMap<(u64, u8), (u32, Ps)>,
    ids_blk: Option<(usize, Vec<u32>)>,
    pub ext: crate::chk_ext::Ext,
    /// The Host Interface programming interface (Memory BAR accesses, interrupt causes and messages, the DVSEC).
    pub nhi: crate::chk_nhi::NhiChk,
}

fn dir_i(d: Dir) -> usize {
    match d {
        Dir::Down => 0,
        Dir::Up => 1,
    }
}

fn rev(d: Dir) -> Dir {
    match d {
        Dir::Down => Dir::Up,
        Dir::Up => Dir::Down,
    }
}

impl Default for Checker {
    fn default() -> Self {
        Checker::new()
    }
}

impl Checker {
    pub fn new() -> Checker {
        Checker {
            stats: Stats::default(),
            viol: vec![],
            dut_is_router: false,
            strict_paths: false,
            router_cs_len: cfg::rtr::LEN as u16,
            t: 0,
            links: BTreeMap::new(),
            hops: BTreeMap::new(),
            declared: BTreeMap::new(),
            routers: BTreeMap::new(),
            out: None,
            shadow: BTreeMap::new(),
            paths: BTreeMap::new(),
            pend_n: BTreeMap::new(),
            pend_hp: BTreeMap::new(),
            hp_last: BTreeMap::new(),
            last_sq: BTreeMap::new(),
            proto: crate::chk_proto::ProtoChk::default(),
            drom_img: BTreeMap::new(),
            drom_done: BTreeSet::new(),
            tmu_unsup: BTreeSet::new(),
            ids_out: BTreeMap::new(),
            ids_blk: None,
            ext: crate::chk_ext::Ext::default(),
            nhi: crate::chk_nhi::NhiChk::default(),
        }
    }

    pub fn rules(&self) -> BTreeSet<Rule> {
        self.viol.iter().map(|v| v.rule).collect()
    }

    /// A rule of the Connection Manager: not reported when the Connection Manager side is a Router test stimulus.
    pub(crate) fn vcm(&mut self, rule: Rule, msg: impl Into<String>) {
        if !self.dut_is_router {
            self.v(rule, msg);
        }
    }

    pub(crate) fn v(&mut self, rule: Rule, msg: impl Into<String>) {
        if off(rule.id()) {
            return;
        }
        self.viol.push(Violation { rule, t: self.t, msg: msg.into() });
    }

    fn link(&mut self, l: usize) -> &mut LinkSt {
        self.links.entry(l).or_insert(LinkSt { active: true, active_since: 0, first_grant_seen: [true, true], low_power: [false, false] })
    }

    // ---- harness events -----------------------------------------------------------------------------------------------

    /// The Link reaches CL0 (`up`) at `t`, or goes down.
    pub fn link_active(&mut self, t: Ps, link: usize, up: bool) {
        self.t = t;
        let l = self.link(link);
        l.active = up;
        l.active_since = t;
        l.first_grant_seen = [!up, !up];
        for k in self.hops.keys().copied().collect::<Vec<_>>() {
            if k.0 == link {
                let h = self.hops.get_mut(&k).unwrap();
                h.limit = None;
                h.first_grant = None;
                h.last_sync = None;
                h.sent = 0;
                h.removed = true;
            }
        }
    }

    pub fn low_power(&mut self, t: Ps, link: usize, dir: Dir, on: bool) {
        self.t = t;
        self.link(link).low_power[dir_i(dir)] = on;
        let lp = self.link(link).low_power;
        if !on && !lp[0] && !lp[1] {
            // back in the Active state: the tCredits interval starts again
            for (k, h) in self.hops.iter_mut() {
                if k.0 == link && h.last_grant != 0 {
                    h.last_grant = t;
                }
            }
        }
    }

    /// A Time Sync Notification Ordered Set (Delay Request / Delay Response) crossed `link` in `dir` at `t`.
    pub fn tsnos(&mut self, t: Ps, link: usize, dir: Dir, kind: crate::chk_proto::TsKind) {
        self.t = t;
        self.advance(t);
        for (r, m) in self.proto.tsnos(t, link, dir, kind) {
            self.v(r, m);
        }
    }

    /// The time synchronization mode the Connection Manager configured on `link`.
    pub fn tmu_mode(&mut self, link: usize, m: crate::tmu::Mode) {
        self.proto.tmu_mode(link, m);
    }

    /// Time synchronization of the Link is off (or never was enabled).
    pub fn tmu_off(&mut self, link: usize) {
        self.proto.tmu_off(link);
    }

    pub fn declare_path(&mut self, link: usize, dir: Dir, hop: u8, p: Proto) {
        self.declared.insert((link, dir, hop), p);
        let h = self.hops.entry((link, dir, hop)).or_default();
        h.removed = false;
    }

    /// The Path is gone (the harness saw the Connection Manager tear it down): its Credit Grant and Sync obligations end.
    pub fn path_removed(&mut self, link: usize, dir: Dir, hop: u8) {
        self.declared.remove(&(link, dir, hop));
        if let Some(h) = self.hops.get_mut(&(link, dir, hop)) {
            h.removed = true;
            h.limit = None;
            h.first_grant = None;
            h.sent = 0;
            h.last_sync = None;
        }
    }

    // ---- links -----------------------------------------------------------------------------------------------------------------

    /// One Transport Layer Packet crossed `link` in direction `dir` at time `t` (`dws`: header then payload DWs as sent).
    pub fn pkt(&mut self, t: Ps, link: usize, dir: Dir, dws: &[u32]) {
        self.t = t;
        self.advance(t);
        let Some(&h0) = dws.first() else { return };
        // H1: the header the transmitter sent has a valid HEC
        let h = match codec::fix_hec(h0) {
            Fix::Clean(h) => h,
            Fix::Corrected(h, _) => {
                self.v(Rule::HecValid, format!("link {link} {dir:?}: header {h0:08x} has a wrong HEC (valid: {h:08x})"));
                h
            }
            Fix::Bad => {
                self.v(Rule::HecValid, format!("link {link} {dir:?}: header {h0:08x} has an uncorrectable HEC"));
                return;
            }
        };
        let (pdf, supp, hop, rsvd, nbytes) = Tlp::parse_header(h);
        let lenf = ((h >> 8) & 0xff) as usize;
        if rsvd != 0 {
            self.v(Rule::HeaderReserved, format!("header {h:08x}: bits 26:23 = {rsvd:x}"));
        }
        let is_idle = hop == 1 && supp && pdf == 0;
        if is_idle {
            if lenf != 0 || dws.len() != 1 || h != 0x0801_0011 {
                self.v(Rule::IdleFormat, format!("idle packet {h:08x} with {} DWs", dws.len()));
            }
            return;
        }
        let want_dws = 1 + nbytes / 4;
        if dws.len() != want_dws {
            self.v(Rule::LengthMatches, format!("header {h:08x} announces {nbytes} payload bytes, {} DWs sent", dws.len() - 1));
            return;
        }
        let Ok((p, _)) = Tlp::from_dws(dws) else { return };
        // H4: SuppID only on Idle and on a Path Credit Sync (HopID above 7, PDF 0)
        if p.supp && !(p.hop > 7 && p.pdf == 0) {
            self.v(Rule::SuppIdUse, format!("SuppID 1 on HopID {} PDF {}", p.hop, p.pdf));
        }
        if !p.supp && matches!(p.hop, 2 | 4..=7) {
            self.v(Rule::LinkHopId, format!("HopID {} on a Link", p.hop));
        }
        match p.class() {
            Class::Control => {
                self.ctrl_format(link, dir, &p);
                self.count_sent(link, dir, 0);
            }
            Class::CreditGrant => self.grant(link, dir, &p),
            Class::SharedSync => self.sync_format(&p, true),
            Class::PathSync => {
                self.sync_format(&p, false);
                self.path_sync(link, dir, &p);
            }
            Class::Tunneled => self.tunneled(link, dir, &p),
            Class::Tmu => {
                self.stats.followups += 1;
                for (r, m) in self.proto.tmu_pkt(t, link, dir, &p) {
                    self.v(r, m);
                }
            }
            _ => {}
        }
    }

    fn tunneled(&mut self, link: usize, dir: Dir, p: &Tlp) {
        self.stats.tunneled += 1;
        if self.strict_paths && !self.declared.contains_key(&(link, dir, p.hop)) {
            self.v(Rule::PathKnown, format!("link {link} {dir:?}: HopID {} has no Path", p.hop));
        }
        self.count_sent(link, dir, p.hop);
        if p.pdf == 0xe {
            // PM Packet
            let ok = p.payload.len() == 4 && matches!(p.payload[0] & 3, 0 | 1 | 3) && p.payload[0] & !3 == 0 && p.payload[1..].iter().all(|b| *b == 0);
            if !ok {
                self.v(Rule::PmFormat, format!("PM Packet payload {:02x?}", p.payload));
            }
        }
        if self.declared.get(&(link, dir, p.hop)) == Some(&Proto::Pcie) {
            let f = self.ext.ptm_pkt(link, dir, p);
            self.put_ext(f);
        }
        if let Some(pr) = self.declared.get(&(link, dir, p.hop)).copied() {
            let t = self.t;
            for (r, m) in self.proto.tunneled(t, link, dir, pr, p) {
                self.v(r, m);
            }
        }
    }

    /// A flow controlled packet leaves on (link, dir, hop): it needs a credit (F1) and counts as consumed.
    fn count_sent(&mut self, link: usize, dir: Dir, hop: u8) {
        let hs = self.hops.entry((link, dir, hop)).or_default();
        if let Some(l) = hs.limit
            && !tlp::credit_window_open(l, hs.sent as u8)
        {
            let sent = hs.sent as u8;
            self.v(Rule::NoCredit, format!("link {link} {dir:?} HopID {hop}: sent with PCL {l} PCC {sent}"));
        }
        self.hops.get_mut(&(link, dir, hop)).unwrap().sent += 1;
    }

    fn grant(&mut self, link: usize, dir: Dir, p: &Tlp) {
        let nrec = if p.payload.len() == 256 { 64 } else { p.payload.len() / 4 };
        if p.hop != 1 || p.supp || p.pdf != 1 || p.payload.is_empty() || !p.payload.len().is_multiple_of(4) || nrec > 64 {
            self.v(Rule::GrantFormat, format!("Credit Grant Packet with {} payload bytes", p.payload.len()));
            return;
        }
        self.stats.grants += 1;
        for r in tlp::grant_records(p) {
            let Some((rec, corrected)) = r else {
                self.v(Rule::GrantRecord, "Credit Grant Record with an uncorrectable ECC");
                continue;
            };
            if corrected {
                self.v(Rule::GrantRecord, "Credit Grant Record with a wrong ECC");
            }
            self.record(link, dir, rec);
        }
    }

    fn record(&mut self, link: usize, gdir: Dir, r: GrantRec) {
        let ok_hop = if r.shared { r.hop == 0 } else { r.hop == 0 || r.hop >= 8 };
        if r.rsvd != 0 || !ok_hop {
            self.v(Rule::GrantRecord, format!("Credit Grant Record {r:?}"));
        }
        if r.shared {
            return;
        }
        let t = self.t;
        let ddir = rev(gdir);
        // a Credit Grant for a Path the Connection Manager just tore down (a dequeue before the teardown, the grant delayed by a Link that was asleep: Table 5-11) is dropped by the
        // egress Adapter (5.3.2.1.3) and starts no obligation
        if r.hop == 0 {
            self.link(link).first_grant_seen[dir_i(gdir)] = true;
        }
        if r.hop != 0 && self.hops.get(&(link, ddir, r.hop)).is_some_and(|h| h.removed) {
            return;
        }
        let received = self.hops.get(&(link, ddir, r.hop)).map(|h| h.sent).unwrap_or(0);
        let hs = self.hops.entry((link, ddir, r.hop)).or_default();
        let was_first = hs.first_grant.is_none();
        if was_first {
            hs.first_grant = Some((r.credits, t));
        } else {
            let (c0, _) = hs.first_grant.unwrap();
            let adv = r.credits.wrapping_sub(c0) as u64;
            if received < 128 && adv > received {
                self.v(Rule::GrantAhead, format!("link {link} HopID {}: {} credits advertised, first {c0}, {received} packets received", r.hop, r.credits));
            }
        }
        let hs = self.hops.get_mut(&(link, ddir, r.hop)).unwrap();
        hs.limit = Some(r.credits);
        let gap = t.saturating_sub(hs.last_grant);
        let late = !was_first && hs.last_grant != 0 && gap > limu("F_credits", T_CREDITS);
        hs.last_grant = t;
        if late {
            self.v(Rule::GrantInterval, format!("link {link} HopID {}: {} us between Credit Grant Records", r.hop, gap / US));
        }
    }

    fn sync_format(&mut self, p: &Tlp, shared: bool) {
        let ok_hdr = if shared { p.hop == 1 && !p.supp && p.pdf == 2 } else { p.supp && p.pdf == 0 && p.hop > 7 };
        let cnt = tlp::sync_count(p);
        let ok = ok_hdr && p.payload.len() == 4 && matches!(cnt, Some((_, 0, false)));
        if !ok {
            self.v(Rule::SyncFormat, format!("Credit Sync Packet hop {} pdf {} payload {:02x?}", p.hop, p.pdf, p.payload));
        }
    }

    fn path_sync(&mut self, link: usize, dir: Dir, p: &Tlp) {
        self.stats.syncs += 1;
        let t = self.t;
        let Some((pcc, _, _)) = tlp::sync_count(p) else { return };
        if self.link(link).low_power[dir_i(dir)] {
            self.v(Rule::SyncLowPower, format!("link {link} {dir:?}: Credit Sync Packet in a Low Power state"));
        }
        let hs = self.hops.entry((link, dir, p.hop)).or_default();
        if hs.limit.is_none() {
            self.v(Rule::SyncUnused, format!("link {link} {dir:?} HopID {}: Credit Sync Packet for a Path with no credits", p.hop));
            return;
        }
        if hs.sent as u8 != pcc {
            let sent = hs.sent as u8;
            self.v(Rule::SyncCount, format!("link {link} {dir:?} HopID {}: PCC {pcc}, {sent} packets sent", p.hop));
        }
        let hs = self.hops.get_mut(&(link, dir, p.hop)).unwrap();
        let late = hs.last_sync.is_some_and(|s| t - s > limu("F_sync", T_SYNC));
        hs.last_sync = Some(t);
        if late {
            self.v(Rule::SyncInterval, format!("link {link} {dir:?} HopID {}: Credit Sync Packets too far apart", p.hop));
        }
    }

    fn ctrl_format(&mut self, link: usize, dir: Dir, p: &Tlp) {
        let d = ctrl::decode(p);
        let ok_hdr = p.hop == 0 && !p.supp && (1..=8).contains(&p.pdf);
        if !ok_hdr || d.ctrl.is_none() || !d.len_ok {
            self.v(Rule::CtrlFormat, format!("link {link} {dir:?}: Control Packet pdf {} length {} DWs {}", p.pdf, p.payload.len(), d.dws.len()));
            return;
        }
        if !d.crc_ok {
            self.v(Rule::CtrlCrc, format!("link {link} {dir:?}: Control Packet CRC"));
        }
        if !d.rsvd_ok {
            self.v(Rule::CtrlReserved, format!("link {link} {dir:?}: reserved bits of a Control Packet"));
        }
        let c = d.ctrl.unwrap();
        let ids = matches!(c.body, Body::IdReq { .. } | Body::IdResp { .. });
        if !ids && c.route.cm != (dir == Dir::Up) {
            self.v(Rule::CmBit, format!("link {link} {dir:?}: CM bit {}", c.route.cm));
        }
    }

    // ---- time -------------------------------------------------------------------------------------------------------------------

    /// The harness declares the bandwidth (in units of the DP BW Granularity) the DP tunnels of the Domain may use together.
    pub fn dp_capacity(&mut self, units: u32) {
        self.ext.dp_capacity(units);
    }

    /// The DPTX behind the DP IN Adapter `adp` of the Router with this TopologyID enabled DP BW Allocation Mode or wrote REQUESTED_BW.
    pub fn dptx_event(&mut self, t: Ps, topo: u64, adp: u8, ev: crate::chk_ext::DptxEvent) {
        self.advance(t);
        self.ext.dptx_event(t, topo, adp, ev);
    }

    /// The harness injected a PCIe Wake event at the Upstream PCIe Adapter of the Router with this TopologyID.
    pub fn wake_event(&mut self, t: Ps, topo: u64) {
        self.advance(t);
        self.ext.wake_event(t, topo);
    }

    /// The harness declares a Path that carries the PTM ResponseD messages of the PTM function of a Router.
    pub fn ptm_declare(&mut self, link: usize, dir: Dir, hop: u8, role: crate::chk_ext::PtmRole) {
        self.ext.ptm_declare(link, dir, hop, role);
    }

    /// The harness declares the Host Interface under test: the number of rings (Total Paths) and the interrupt mode (MSI-X or MSI).
    pub fn nhi_declare(&mut self, n: usize, msix: bool) {
        self.nhi.declare(n, msix);
    }

    /// An access of the Host Interface Memory BAR (`write`: a write of `val`, else a read that returned `val`) at time `t`.
    pub fn nhi_bar(&mut self, t: Ps, write: bool, off: u32, val: u32) {
        self.advance(t);
        let f = self.nhi.bar(t, write, off, val);
        self.put_ext(f);
    }

    /// The Host Interface raised interrupt cause `c` (descriptor write-back with Interrupt Enable, vacancy).
    pub fn nhi_cause(&mut self, t: Ps, c: usize) {
        self.advance(t);
        self.nhi.cause(t, c);
    }

    /// The Host Interface issued an interrupt message for `vector`.
    pub fn nhi_irq(&mut self, t: Ps, vector: usize) {
        self.advance(t);
        let f = self.nhi.irq(t, vector);
        self.put_ext(f);
    }

    /// The USB4 DVSEC (four DWs) read from PCI configuration space.
    pub fn dvsec(&mut self, t: Ps, d: &[u32; 4]) {
        self.advance(t);
        let f = self.nhi.dvsec(d);
        self.put_ext(f);
    }

    /// Time passes to `t`: obligations that have run out are reported.
    pub fn advance(&mut self, t: Ps) {
        self.t = self.t.max(t);
        let t = self.t;
        let f = self.nhi.advance(t);
        self.put_ext(f);
        let f = self.ext.advance(t);
        self.put_ext(f);
        // Credit Grant Records every tCredits; first record after the Link became Active
        let mut late = vec![];
        for (k, h) in &self.hops {
            if h.removed || h.first_grant.is_none() || k.2 == 0 {
                continue;
            }
            let l = self.links.get(&k.0);
            if l.is_some_and(|l| !l.active) {
                continue;
            }
            // 5.3.2.1.2: the interval counts while the Link is Active; in a Low Power state a Credit Grant follows a dequeue only (Table 5-11)
            if l.is_some_and(|l| l.low_power[0] || l.low_power[1]) {
                continue;
            }
            // k = (link, data dir, hop): the grants travel the other way
            if t > h.last_grant + limu("F_credits", T_CREDITS) + SKEW && h.last_grant != 0 {
                late.push((k.0, k.2));
            }
        }
        for (l, hop) in late {
            self.v(Rule::GrantInterval, format!("link {l} HopID {hop}: no Credit Grant Record for more than tCredits"));
            for d in [Dir::Down, Dir::Up] {
                if let Some(h) = self.hops.get_mut(&(l, d, hop)) {
                    h.last_grant = t;
                }
            }
        }
        let lids: Vec<usize> = self.links.keys().copied().collect();
        for l in lids {
            let st = self.links[&l].clone();
            if st.active && st.first_grant_seen.iter().any(|b| !*b) && t > st.active_since + limu("F_credits", T_CREDITS) + SKEW {
                self.v(Rule::FirstGrant, format!("link {l}: no Credit Grant Record for HopID 0 after the Link became Active"));
                self.link(l).first_grant_seen = [true, true];
            }
        }
        let mut stale = vec![];
        for (k, h) in &self.hops {
            if !h.removed && h.limit.is_some() && k.2 >= 8 && h.last_sync.is_some_and(|s| t > s + limu("F_sync", T_SYNC) + SKEW) {
                stale.push(*k);
            }
        }
        for k in stale {
            self.v(Rule::SyncInterval, format!("link {} {:?} HopID {}: no Path Credit Sync Packet for more than tSync", k.0, k.1, k.2));
            if let Some(h) = self.hops.get_mut(&k) {
                h.last_sync = Some(t);
            }
        }
        for (r, m) in self.proto.advance(t) {
            self.v(r, m);
        }
        self.advance_cm(t);
    }

    // ---- the Connection Manager boundary ---------------------------------------------------------------------------------------

    fn rview(&mut self, topo: u64) -> &mut RouterView {
        self.routers.entry(topo).or_default()
    }

    fn levels(r: &Route) -> u32 {
        (0..7).filter(|l| r.level(*l) != 0).count() as u32
    }

    /// A Control Packet crossed the boundary to the Connection Manager (`Down`: sent by the CM, `Up`: received by it).
    pub fn hi(&mut self, t: Ps, dir: Dir, dws: &[u32]) {
        self.t = t;
        self.advance(t);
        let Ok((p, _)) = Tlp::from_dws(dws) else { return };
        if p.class() != Class::Control {
            return;
        }
        let d = ctrl::decode(&p);
        if !d.crc_ok {
            self.v(Rule::CtrlCrc, format!("{dir:?}: Control Packet at the Connection Manager with a wrong CRC"));
        }
        let Some(c) = d.ctrl.clone().filter(|_| d.crc_ok) else { return };
        if let Some(ip) = ids::IdPacket::from_ctrl(&c) {
            self.ids_packet(t, dir, &ip, d.dws[2]);
            return;
        }
        match dir {
            Dir::Down => self.cm_down(t, c, d.len_ok),
            Dir::Up => self.cm_up(t, c),
        }
    }

    fn route_locked(&self, route: &Route) -> bool {
        let depth = Checker::levels(route) as usize;
        (0..depth).any(|k| {
            let prefix: u64 = route.topo & ((1u64 << (8 * k)) - 1);
            let lvl = route.level(k);
            self.routers.get(&prefix).is_some_and(|r| r.enumerated && r.locked.get(&lvl).copied().unwrap_or(false))
        })
    }

    fn expect_of(&mut self, c: &Ctrl, len_ok: bool) -> Expect {
        let topo = c.route.topo;
        let (addr, size, adp_n, cs, write) = match &c.body {
            Body::ReadReq { addr, size, adp, cs, .. } => (*addr, *size, *adp, *cs, false),
            Body::WriteReq { addr, size, adp, cs, .. } => (*addr, *size, *adp, *cs, true),
            _ => return Expect::Response,
        };
        // routing: a locked Downstream Facing Port on the way refuses (6.4.3.2)
        let depth = Checker::levels(&c.route) as usize;
        for k in 0..depth {
            let prefix: u64 = c.route.topo & ((1u64 << (8 * k)) - 1);
            let lvl = c.route.level(k);
            if self.routers.get(&prefix).and_then(|r| r.locked.get(&lvl)).copied().unwrap_or(false) && self.routers.get(&prefix).is_some_and(|r| r.enumerated) {
                return Expect::Err(ev::ERR_LOCK);
            }
        }
        let rv = self.routers.entry(topo).or_default().clone();
        if write && !len_ok {
            return Expect::Err(ev::ERR_LEN);
        }
        if size as u32 > ctrl::MAX_RW_DWS {
            return Expect::Err(ev::ERR_LEN);
        }
        if cs != Cs::Router && rv.max_adapter.is_some_and(|m| adp_n > m) {
            return Expect::Err(ev::ERR_ADP);
        }
        if cs == Cs::Router && addr as u32 + size as u32 > self.router_cs_len as u32 {
            return Expect::Err(ev::ERR_ADDR);
        }
        Expect::Response
    }

    /// An Inter-Domain packet at the Connection Manager boundary (IDS Chapter 2).
    fn ids_packet(&mut self, t: Ps, dir: Dir, ip: &ids::IdPacket, dw3: u32) {
        let bad = ids::check_packet(ip, dw3);
        if !bad.is_empty() {
            self.v(Rule::IdsHeader, format!("Inter-Domain packet: {bad:?}"));
        }
        let key = (ip.route.topo, ip.sn);
        if dir == Dir::Down && !ip.response {
            self.ids_out.insert(key, (ip.ptype, t));
        } else if dir == Dir::Up && ip.response {
            match self.ids_out.remove(&key) {
                None => self.v(Rule::IdsResponse, format!("Inter-Domain response SN {} without a request", ip.sn)),
                Some((rt, _)) => {
                    let want = match rt {
                        ids::ty::UUID_REQ => ids::ty::UUID_RESP,
                        ids::ty::PROP_READ_REQ => ids::ty::PROP_READ_RESP,
                        ids::ty::PROP_CHANGED => ids::ty::PROP_CHANGED_RESP,
                        ids::ty::LINK_STATUS_REQ => ids::ty::LINK_STATUS_RESP,
                        ids::ty::LINK_CHANGE_REQ => ids::ty::LINK_CHANGE_RESP,
                        x => x,
                    };
                    if ip.ptype != want && ip.ptype != ids::ty::ERROR {
                        self.v(Rule::IdsResponse, format!("request type {rt} answered with type {}", ip.ptype));
                    }
                }
            }
            if ip.ptype == ids::ty::PROP_READ_RESP && ip.data.len() >= 10 {
                // data: source UUID (4), destination UUID (4), offset + block size, generation, block data
                let (off, size) = ((ip.data[8] & 0xffff) as usize, (ip.data[8] >> 16) as usize);
                let blk = &ip.data[10..];
                if off == 0 {
                    self.ids_blk = Some((size, vec![]));
                }
                if let Some((sz, v)) = self.ids_blk.as_mut()
                    && v.len() == off
                {
                    v.extend_from_slice(blk);
                    if v.len() >= *sz {
                        let b = std::mem::take(v);
                        self.ids_blk = None;
                        let defects = ids::check_block(&b[..size.min(b.len())]);
                        for d in defects {
                            match d {
                                ids::BlockDefect::Required => self.v(Rule::IdsRequired, "Properties Block lacks a required entry"),
                                x => self.v(Rule::IdsBlock, format!("Properties Block: {x:?}")),
                            }
                        }
                    }
                }
            }
        }
    }

    fn cm_down(&mut self, t: Ps, c: Ctrl, len_ok: bool) {
        match &c.body {
            Body::ReadReq { .. } | Body::WriteReq { .. } => {
                if let Some(o) = &self.out {
                    let _ = o;
                    if !self.dut_is_router && t < self.out.as_ref().unwrap().t + CM_TIMEOUT_PS {
                        self.vcm(Rule::OneOutstanding, "a Request while another is outstanding");
                    }
                }
                self.cm_request_rules(&c, len_ok);
                let expect = self.expect_of(&c, len_ok);
                let hops = Checker::levels(&c.route);
                self.out = Some(Outstanding { t, req: c, len_ok, hops, expect });
            }
            Body::Notif { code: ev::HP_ACK, info, pg, .. } => {
                let topo = c.route.topo;
                if let Some(p) = self.pend_hp.get(&topo)
                    && p.ev.0 == *info
                    && p.ev.1 == (*pg == 3)
                {
                    self.pend_hp.remove(&topo);
                }
            }
            Body::NotifAck | Body::EnhNotifAck { .. } => {
                self.stats.acks += 1;
                let topo = c.route.topo;
                let seq = self.routers.get(&topo).is_some_and(|r| r.caps[2]);
                if !self.dut_is_router && (seq != matches!(c.body, Body::EnhNotifAck { .. })) {
                    self.v(Rule::AckKind, format!("acknowledgement kind with the Sequence bit capability {}", if seq { "enabled" } else { "disabled" }));
                }
                if let Some(p) = self.pend_n.get(&topo).cloned() {
                    let ok = match c.body {
                        Body::EnhNotifAck { sq } => {
                            if sq != p.sq && !self.dut_is_router {
                                self.v(Rule::AckKind, "Enhanced Notification Acknowledgement carries the wrong Sq");
                            }
                            sq == p.sq
                        }
                        _ => true,
                    };
                    if ok {
                        self.pend_n.remove(&topo);
                    }
                }
            }
            _ => {}
        }
    }

    fn cm_request_rules(&mut self, c: &Ctrl, len_ok: bool) {
        let topo = c.route.topo;
        let (addr, size, adp_n, cs, write, data) = match &c.body {
            Body::ReadReq { addr, size, adp, cs, .. } => (*addr, *size, *adp, *cs, false, vec![]),
            Body::WriteReq { addr, size, adp, cs, data, .. } => (*addr, *size, *adp, *cs, true, data.clone()),
            _ => return,
        };
        if !self.dut_is_router && self.route_locked(&c.route) {
            self.vcm(Rule::DfpUnlock, "a Request through a locked Downstream Facing Port");
        }
        let _ = len_ok;
        if !self.dut_is_router && (size == 0 || size as u32 > ctrl::MAX_RW_DWS || (cs == Cs::Router && adp_n != 0)) {
            self.vcm(Rule::ReqSize, format!("Request size {size} adapter {adp_n} cs {cs:?}"));
        }
        if write {
            let f = self.ext.cfg_write(self.t, topo, cs, adp_n, addr, &data);
            self.put_ext(f);
        }
        if !write {
            return;
        }
        // writes: enumeration, Path entries, operations
        let rv = self.rview(topo).clone();
        let covers = |dw: usize| (addr as usize) <= dw && dw < addr as usize + data.len();
        let at = |dw: usize| data[dw - addr as usize];
        if cs == Cs::Router {
            let valid_set = covers(rtr::TOPO_HIGH) && at(rtr::TOPO_HIGH) & rtr::TOPO_VALID != 0;
            if !rv.enumerated && !valid_set {
                self.vcm(Rule::WriteUninitialized, "write to an Uninitialized Router");
            }
            if valid_set && !rv.enumerated {
                let single = addr as usize <= rtr::CS_1 && addr as usize + data.len() > rtr::CS_4;
                if !single {
                    self.vcm(Rule::EnumSingleWrite, format!("enumerating write covers DW{}..DW{}", addr, addr as usize + data.len() - 1));
                }
                if single {
                    let depth = (at(rtr::CS_1) >> 20) & 7;
                    let topo_w = ((at(rtr::TOPO_HIGH) & 0x00ff_ffff) as u64) << 32 | at(rtr::TOPO_LOW) as u64;
                    let up_ok = rv.upstream.is_none_or(|u| ((at(rtr::CS_1) >> 8) & 0x3f) as u8 == u);
                    if depth != Checker::levels(&c.route) || topo_w != topo || !up_ok || at(rtr::CS_4) & 0xff == 0 {
                        self.vcm(Rule::EnumFields, format!("enumerating write depth {depth} topology {topo_w:x} for route {topo:x}"));
                    }
                }
                let r = self.rview(topo);
                r.enumerated = true;
                r.timeout_ms = if covers(rtr::CS_4) { (at(rtr::CS_4) & 0xff) as u8 } else { 10 };
                r.locked = (1..64).map(|a| (a, true)).collect();
                r.nvm_seen = false;
                r.idx_next.clear();
                // a new enumeration restarts the capabilities
                r.caps = [false; 8];
            }
            if covers(rtr::CS_5) {
                let v = at(rtr::CS_5);
                if v & rtr::UTO != 0 && v & rtr::HCO != 0 {
                    self.vcm(Rule::TunnelOnExclusive, "USB3 Tunneling On and Internal Host Controller On both set");
                }
                if v & rtr::CV != 0 {
                    self.rview(topo).cv = true;
                }
            }
            if covers(rtr::OPCODE) && at(rtr::OPCODE) & rtr::OV != 0 {
                let opc = (at(rtr::OPCODE) & 0xffff) as u16;
                let meta = if covers(rtr::METADATA) { at(rtr::METADATA) } else { self.shadow.get(&(topo, 2, 0, rtr::METADATA as u16)).map_or(0, |s| s.0) };
                let dat: Vec<u32> = (0..16).map(|i| if covers(rtr::DATA0 + i) { at(rtr::DATA0 + i) } else { 0 }).collect();
                let t = self.t;
                if opc == 0x32 {
                    let (idx, en) = ((meta & 0xff) as usize, (meta >> 8) & 1 == 1);
                    if (1..8).contains(&idx) {
                        let r = self.rview(topo);
                        r.caps[idx] = en;
                        if idx == 4 {
                            r.retry_limit = (dat[0] & 0xff) as u8;
                        }
                    }
                }
                self.rview(topo).op = Some((opc, meta, dat, t, false));
            }
        } else if cs == Cs::Adapter {
            if covers(adp::CS_4) {
                let lock = at(adp::CS_4) & adp::LOCK != 0;
                self.rview(topo).locked.insert(adp_n, lock);
            }
            if covers(adp::CS_5) {
                self.shadow.insert((topo, 1, adp_n, adp::CS_5 as u16), (at(adp::CS_5), adp::HEE | adp::FCEE | adp::DHP));
            }
            // PCIe Adapter Extended Encapsulation (ADP_PCIE_CS_1 bit 0)
            if covers(adp::CAPS + crate::cfg::pcie::CS_1) && at(adp::CAPS + crate::cfg::pcie::CS_1) & crate::cfg::pcie::EE != 0 {
                self.proto.ee = true;
            }
            // time synchronization enabled on a Downstream Facing Port: the Router behind it must support it (ECN)
            let tmu_cs3 = adp::CAPS + crate::cfg::lane::LEN + tmua::CS_3;
            let tmu_cs8 = adp::CAPS + crate::cfg::lane::LEN + tmua::CS_8;
            let enable = (covers(tmu_cs3) && at(tmu_cs3) & tmua::UDM != 0) || (covers(tmu_cs8) && at(tmu_cs8) & tmua::EUDM != 0);
            if enable {
                let depth = Checker::levels(&c.route) as u64;
                let child = topo | ((adp_n as u64) << (8 * depth));
                if self.tmu_unsup.contains(&child) {
                    self.vcm(Rule::TmuUnsupported, format!("time synchronization enabled toward Router {child:x} that does not support it"));
                }
            }
        } else if cs == Cs::Path {
            self.path_write(topo, adp_n, addr, &data);
        }
        if cs == Cs::Router {
            for (dw, mask) in [(rtr::TOPO_LOW, u32::MAX), (rtr::TOPO_HIGH, 0x80ff_ffff), (rtr::CS_4, 0xffff)] {
                if covers(dw) {
                    self.shadow.insert((topo, 2, 0, dw as u16), (at(dw), mask));
                }
            }
            if covers(rtr::METADATA) {
                self.shadow.insert((topo, 2, 0, rtr::METADATA as u16), (at(rtr::METADATA), u32::MAX));
            }
        }
    }

    fn path_write(&mut self, topo: u64, adp_n: u8, addr: u16, data: &[u32]) {
        let aligned = addr.is_multiple_of(2) && data.len().is_multiple_of(2) && !data.is_empty();
        let host_up = self.routers.get(&topo).and_then(|r| r.upstream);
        if !aligned {
            self.vcm(Rule::PathEntryRanges, format!("Path write at DW {addr} size {} does not cover whole entries", data.len()));
            return;
        }
        for (k, pair) in data.chunks(2).enumerate() {
            let hop = addr as usize / 2 + k;
            let e = PathEntry::from_dws([pair[0], pair[1]]);
            let prev = self.paths.get(&(topo, adp_n, hop as u8)).copied();
            self.shadow.insert((topo, 0, adp_n, (2 * hop) as u16), (pair[0], 0x7f | (0x3f << 11) | (1 << 31)));
            self.shadow.insert((topo, 0, adp_n, (2 * hop + 1) as u16), (pair[1], 0xf | (7 << 8)));
            if hop >= 1 && (e.valid || prev.is_some_and(|p| p.valid)) {
                let hi_egress = topo == 0 && host_up == Some(e.out_adapter);
                let min_out = if hi_egress { 1 } else { 8 };
                if e.valid {
                    if !(1..=15).contains(&e.weight) || !(1..=7).contains(&e.priority) || e.out_hopid < min_out {
                        self.vcm(Rule::PathEntryRanges, format!("Path entry hop {hop}: weight {} priority {} output HopID {}", e.weight, e.priority, e.out_hopid));
                    }
                    let dup = self.paths.iter().any(|(kk, p)| p.valid && kk.0 == topo && (kk.1, kk.2) != (adp_n, hop as u8) && p.out_adapter == e.out_adapter && p.out_hopid == e.out_hopid);
                    if dup {
                        self.vcm(Rule::PathHopUnique, format!("Output HopID {} at Adapter {} used twice", e.out_hopid, e.out_adapter));
                    }
                }
                if let Some(p) = prev
                    && p.valid
                    && e.valid
                {
                    let mut a = p;
                    a.weight = e.weight;
                    if a != e {
                        self.vcm(Rule::PathImmutable, format!("Path entry hop {hop} changed while valid"));
                    }
                }
                if let Some(p) = prev
                    && p.valid
                    && !e.valid
                {
                    self.teardown_order(topo, &p);
                }
                if e.valid && prev.is_none_or(|p| !p.valid) && topo != 0 && !self.routers.get(&topo).is_some_and(|r| r.cv) {
                    self.vcm(Rule::PathBeforeConfigValid, "Path entry valid before Configuration Valid");
                }
            }
            self.paths.insert((topo, adp_n, hop as u8), e);
        }
    }

    /// P4: when a Path entry is cleared the entry it leads to (in the next Router) must already be cleared.
    fn teardown_order(&mut self, topo: u64, p: &PathEntry) {
        let Some(rv) = self.routers.get(&topo) else { return };
        let depth = (0..7).filter(|l| (topo >> (8 * l)) & 0xff != 0).count();
        let (ntopo, nadp) = if Some(p.out_adapter) == rv.upstream {
            if depth == 0 {
                return;
            }
            let parent = topo & !(0xffu64 << (8 * (depth - 1)));
            (parent, ((topo >> (8 * (depth - 1))) & 0xff) as u8)
        } else {
            let child = topo | ((p.out_adapter as u64) << (8 * depth));
            let Some(c) = self.routers.get(&child) else { return };
            let Some(up) = c.upstream else { return };
            (child, up)
        };
        if self.paths.get(&(ntopo, nadp, p.out_hopid)).is_some_and(|e| e.valid) {
            self.vcm(Rule::PathTeardownOrder, format!("Path cleared before the entry it leads to (Router {ntopo:x} Adapter {nadp} HopID {})", p.out_hopid));
        }
    }

    fn cm_up(&mut self, t: Ps, c: Ctrl) {
        let topo = c.route.topo;
        match &c.body {
            Body::ReadResp { addr, size, adp: radp, cs, sn, data } => {
                let Some(o) = self.out.clone() else {
                    self.v(Rule::RespUnsolicited, "Read Response without a Request");
                    return;
                };
                let ok = matches!(&o.req.body, Body::ReadReq { addr: a, size: s, adp: p, cs: c2, sn: n } if a == addr && s == size && c2 == cs && n == sn && (*cs == Cs::Router || p == radp)) && o.req.route.topo == topo;
                if !ok {
                    self.v(Rule::RespMatches, "Read Response differs from its Request");
                } else {
                    self.responded(t, &o);
                    self.read_back(topo, *cs, *radp, *addr, data);
                    if o.expect != Expect::Response && !self.dut_is_router {
                        let _ = o.len_ok;
                    }
                    if let Expect::Err(code) = o.expect
                        && self.dut_is_router
                    {
                        self.v(Self::err_rule(code), format!("a Read Response where {code} was due"));
                    }
                }
                self.out = None;
            }
            Body::WriteResp { addr, size, adp: radp, cs, sn } => {
                let Some(o) = self.out.clone() else {
                    self.v(Rule::RespUnsolicited, "Write Response without a Request");
                    return;
                };
                let ok = matches!(&o.req.body, Body::WriteReq { addr: a, size: s, adp: p, cs: c2, sn: n, .. } if a == addr && s == size && c2 == cs && n == sn && p == radp) && o.req.route.topo == topo;
                if !ok {
                    self.v(Rule::RespMatches, "Write Response differs from its Request");
                } else {
                    self.responded(t, &o);
                    if let Expect::Err(code) = o.expect
                        && self.dut_is_router
                    {
                        self.v(Self::err_rule(code), format!("a Write Response where {code} was due"));
                    }
                }
                self.out = None;
            }
            Body::Notif { code, info, sq, pg } => self.notif(t, topo, *code, *info, *sq, *pg),
            Body::HotPlug { adp: a, unplug } => self.hot_plug(t, topo, *a, *unplug),
            _ => {}
        }
    }

    fn err_rule(code: u8) -> Rule {
        match code {
            ev::ERR_LEN => Rule::ErrLen,
            ev::ERR_ADP => Rule::ErrAdp,
            ev::ERR_LOCK => Rule::ErrLock,
            _ => Rule::ErrAddr,
        }
    }

    fn responded(&mut self, t: Ps, o: &Outstanding) {
        let bound = limu("C_resp", T_CP_RESPONSE) + 2 * o.hops as u64 * limu("C_fwd", T_CP_FORWARD) + SKEW;
        if t - o.t > bound {
            self.v(Rule::RespTime, format!("Response after {} us (bound {} us)", (t - o.t) / US, bound / US));
        }
    }

    /// Record what the extension rules (`chk_ext.rs`) found: Connection Manager rules are not reported when the Connection Manager side is a Router test stimulus.
    fn put_ext(&mut self, f: crate::chk_ext::Found) {
        for (r, m) in f {
            if crate::chk_ext::is_cm_rule(r) {
                self.vcm(r, m);
            } else {
                self.v(r, m);
            }
        }
    }

    fn read_back(&mut self, topo: u64, cs: Cs, adp_n: u8, addr: u16, data: &[u32]) {
        let f = self.ext.cfg_read(self.t, topo, cs, adp_n, addr, data);
        self.put_ext(f);
        let space = match cs {
            Cs::Path => 0,
            Cs::Adapter => 1,
            Cs::Router => 2,
            Cs::Counters => 3,
        };
        let a = if cs == Cs::Router { 0 } else { adp_n };
        for (i, d) in data.iter().enumerate() {
            let dw = addr + i as u16;
            if let Some((v, m)) = self.shadow.get(&(topo, space, a, dw)).copied()
                && d & m != v & m
                && !(space == 2 && dw as usize == rtr::METADATA)
            {
                self.v(Rule::ReadBack, format!("Router {topo:x} space {cs:?} adapter {a} DW{dw}: read {d:08x}, wrote {v:08x} (mask {m:08x})"));
            }
        }
        if cs == Cs::Router {
            let tw = rtr::TMU_CAP + tmur::CS_0;
            if addr as usize <= tw && addr as usize + data.len() > tw {
                if data[tw - addr as usize] & tmur::NOT_SUPPORTED != 0 {
                    self.tmu_unsup.insert(topo);
                } else {
                    self.tmu_unsup.remove(&topo);
                }
            }
            if addr <= 1 && addr as usize + data.len() > 1 {
                let w = data[1 - addr as usize];
                let r = self.rview(topo);
                r.upstream = Some(((w >> 8) & 0x3f) as u8);
                r.max_adapter = Some(((w >> 14) & 0x3f) as u8);
            }
            self.op_completion(topo, addr, data);
        }
    }

    fn notif(&mut self, t: Ps, topo: u64, code: u8, info: u8, sq: bool, pg: u8) {
        let f = self.ext.notif(topo, code, info);
        self.put_ext(f);
        let bad_info = code == ev::ROP_CMPLT && info > 3;
        if !ev::ALL.contains(&code) || bad_info || pg != 0 {
            self.v(Rule::NotifFields, format!("Notification code {code} info {info} PG {pg}"));
            return;
        }
        // an error Notification answers an outstanding Request
        if code <= ev::ERR_LOCK && code != ev::HP_ACK && !ev::needs_ack(code) {
            if let Some(o) = self.out.clone() {
                match o.expect {
                    Expect::Err(want) if want == code => {}
                    Expect::Err(want) => {
                        if self.dut_is_router {
                            self.v(Self::err_rule(want), format!("expected {want}, got {code}"));
                        }
                    }
                    Expect::Response => {
                        // an error where a Response was due: judged as the rule of that error when this Router test stimulus asked for it, else it is a Router fault of the matching class
                        if self.dut_is_router {
                            self.v(Self::err_rule(code), format!("{code} where a Response was due"));
                        }
                    }
                }
                self.responded(t, &o);
                self.out = None;
            }
            return;
        }
        if code == ev::ROP_CMPLT && info == 0
            && let Some(op) = self.routers.get_mut(&topo).and_then(|r| r.op.as_mut()) {
                op.4 = true;
            }
        if !ev::needs_ack(code) {
            return;
        }
        let r = self.rview(topo).clone();
        let timeout = limu("N_timeout", (if r.timeout_ms == 0 { 10 } else { r.timeout_ms as u64 }) * MS);
        let seq = r.caps[2];
        if !seq && sq {
            self.v(Rule::SeqBit, "Sq set while the Sequence bit capability is disabled");
        }
        match self.pend_n.get(&topo).cloned() {
            Some(p) if p.ev == (code, info) => {
                self.stats.notif_retx += 1;
                let gap = t - p.last;
                if gap + limu("N_skew", SKEW) < timeout {
                    self.v(Rule::RetransmitEarly, format!("retransmitted {} us after the previous packet (timeout {} ms)", gap / US, timeout / MS));
                }
                if gap > timeout + limu("N_slack", RETX_SLACK) {
                    self.v(Rule::RetransmitLate, format!("retransmitted {} us after the previous packet (timeout {} ms)", gap / US, timeout / MS));
                }
                if seq && sq != p.sq {
                    self.v(Rule::SeqBit, "Sq changed on a retransmission");
                }
                let n = p.retx + 1;
                if r.caps[4] && n > r.retry_limit as u32 {
                    self.v(Rule::RetryLimit, format!("retransmission {n} with a limit of {}", r.retry_limit));
                }
                self.pend_n.insert(topo, PendEv { last: t, retx: n, ..p });
            }
            Some(p) => {
                let exhausted = r.caps[4] && p.retx >= r.retry_limit as u32 && t >= p.last + timeout;
                if !exhausted {
                    self.v(Rule::OnePendingNotif, format!("new event ({code},{info}) while ({},{}) is pending", p.ev.0, p.ev.1));
                }
                if seq && self.last_sq.get(&topo) == Some(&sq) {
                    self.v(Rule::SeqBit, "Sq did not flip for a new event");
                }
                self.last_sq.insert(topo, sq);
                self.pend_n.insert(topo, PendEv { ev: (code, info), last: t, retx: 0, sq });
            }
            None => {
                if seq && self.last_sq.get(&topo) == Some(&sq) {
                    self.v(Rule::SeqBit, "Sq did not flip for a new event");
                }
                self.last_sq.insert(topo, sq);
                self.pend_n.insert(topo, PendEv { ev: (code, info), last: t, retx: 0, sq });
            }
        }
    }

    /// The Routers behind Adapter `a` of the Router `topo` are gone: forget what the checker learned about them.
    fn purge_below(&mut self, topo: u64, a: u8) {
        let depth = (0..7).filter(|l| (topo >> (8 * l)) & 0xff != 0).count();
        let base = topo | ((a as u64) << (8 * depth));
        let mask = (1u64 << (8 * (depth + 1))) - 1;
        let below = |t: u64| (t & mask) == base;
        self.routers.retain(|k, _| !below(*k));
        self.shadow.retain(|k, _| !below(k.0));
        self.paths.retain(|k, _| !below(k.0));
        self.pend_n.retain(|k, _| !below(*k));
        self.pend_hp.retain(|k, _| !below(*k));
        self.hp_last.retain(|k, _| !below(k.0));
        self.last_sq.retain(|k, _| !below(*k));
    }

    fn hot_plug(&mut self, t: Ps, topo: u64, a: u8, unplug: bool) {
        if unplug {
            self.purge_below(topo, a);
        }
        let r = self.rview(topo).clone();
        let timeout = limu("N_timeout", (if r.timeout_ms == 0 { 10 } else { r.timeout_ms as u64 }) * MS);
        match self.pend_hp.get(&topo).cloned() {
            Some(p) if p.ev == (a, unplug) => {
                self.stats.hp_retx += 1;
                let gap = t - p.last;
                if gap + limu("N_skew", SKEW) < timeout {
                    self.v(Rule::RetransmitEarly, "Hot Plug Event retransmitted early");
                }
                if gap > timeout + limu("N_slack", RETX_SLACK) {
                    self.v(Rule::RetransmitLate, "Hot Plug Event retransmitted late");
                }
                let n = p.retx + 1;
                if r.caps[4] && n > r.retry_limit as u32 {
                    self.v(Rule::RetryLimit, format!("Hot Plug Event retransmission {n} with a limit of {}", r.retry_limit));
                }
                self.pend_hp.insert(topo, PendHp { last: t, retx: n, ..p });
            }
            Some(p) => {
                let exhausted = r.caps[4] && p.retx >= r.retry_limit as u32 && t >= p.last + timeout;
                if !exhausted {
                    self.v(Rule::OnePendingHotPlug, "a new Hot Plug Event while the previous one is not acknowledged");
                }
                self.hp_new(t, topo, a, unplug);
            }
            None => self.hp_new(t, topo, a, unplug),
        }
    }

    fn hp_new(&mut self, t: Ps, topo: u64, a: u8, unplug: bool) {
        if self.hp_last.get(&(topo, a)) == Some(&unplug) {
            self.v(Rule::HotPlugAlternate, format!("two consecutive {} events for Adapter {a}", if unplug { "Hot Unplug" } else { "Hot Plug" }));
        }
        self.hp_last.insert((topo, a), unplug);
        self.pend_hp.insert(topo, PendHp { ev: (a, unplug), last: t, retx: 0 });
    }

    fn advance_cm(&mut self, t: Ps) {
        if let Some(o) = self.out.clone()
            && t > o.t + limu("C_resp", T_CP_RESPONSE) + 2 * o.hops as u64 * limu("C_fwd", T_CP_FORWARD) + SKEW + 10 * MS
        {
            match o.expect {
                Expect::Err(code) => {
                    if self.dut_is_router {
                        self.v(Self::err_rule(code), format!("no Notification {code} for the Request"));
                    }
                }
                Expect::Response => self.v(Rule::RespTime, "no Response within the timeout"),
            }
            self.out = None;
        }
        // retransmission that never comes: an unacknowledged event with the limit disabled
        let late: Vec<u64> = self.pend_n.iter().filter(|(k, p)| {
            let r = self.routers.get(k).cloned().unwrap_or_default();
            let to = limu("N_timeout", (if r.timeout_ms == 0 { 10 } else { r.timeout_ms as u64 }) * MS);
            let stop = r.caps[4] && p.retx >= r.retry_limit as u32;
            !stop && t > p.last + to + limu("N_slack", RETX_SLACK) + SKEW
        }).map(|(k, _)| *k).collect();
        for k in late {
            self.v(Rule::RetransmitLate, "an unacknowledged Notification is not retransmitted");
            self.pend_n.remove(&k);
        }
        let late: Vec<u64> = self.pend_hp.iter().filter(|(k, p)| {
            let r = self.routers.get(k).cloned().unwrap_or_default();
            let to = limu("N_timeout", (if r.timeout_ms == 0 { 10 } else { r.timeout_ms as u64 }) * MS);
            let stop = r.caps[4] && p.retx >= r.retry_limit as u32;
            !stop && t > p.last + to + limu("N_slack", RETX_SLACK) + SKEW
        }).map(|(k, _)| *k).collect();
        for k in late {
            self.v(Rule::RetransmitLate, "an unacknowledged Hot Plug Event is not retransmitted");
            self.pend_hp.remove(&k);
        }
        let stuck: Vec<u64> = self.routers.iter().filter(|(_, r)| r.op.as_ref().is_some_and(|o| t > o.3 + limu("O_bound", OP_BOUND) && !o.4)).map(|(k, _)| *k).collect();
        for k in stuck {
            self.v(Rule::OpComplete, "a Router Operation without ROP_CMPLT");
            self.routers.get_mut(&k).unwrap().op = None;
        }
    }

    /// Read data of the Router Configuration Space after a posted Router Operation.
    fn op_completion(&mut self, topo: u64, addr: u16, data: &[u32]) {
        let Some(r) = self.routers.get(&topo).cloned() else { return };
        let Some((opc, _meta, _dat, _t, done)) = r.op.clone() else { return };
        let covers = |dw: usize| (addr as usize) <= dw && dw < addr as usize + data.len();
        let at = |dw: usize| data[dw - addr as usize];
        if !covers(rtr::OPCODE) {
            return;
        }
        let w = at(rtr::OPCODE);
        if !done || w & rtr::OV != 0 {
            self.v(Rule::OpComplete, "Operation Valid still set or ROP_CMPLT missing at completion read");
        }
        let ons = w & rtr::ONS != 0;
        let status = (w >> 24) & 0x3f;
        let defined = matches!(opc, 0x10..=0x13 | 0x20..=0x25 | 0x30..=0x37);
        if !defined && opc < 0x8000 && !ons {
            self.v(Rule::OpUnknown, format!("reserved Opcode {opc:04x} completed without Operation Not Supported"));
        }
        let max_status = match opc {
            0x20 => 1,
            0x21 => 3,
            0x23 | 0x25 => 2,
            _ => 1,
        };
        if (ons && status != 0) || status > max_status {
            self.v(Rule::OpStatus, format!("Opcode {opc:04x}: Status {status} with ONS {ons}"));
        }
        let meta = if covers(rtr::METADATA) { Some(at(rtr::METADATA)) } else { None };
        if opc == 0x24 && !ons && status == 0 {
            // the request's metadata holds the DW address and the size
            let rm = self.routers.get(&topo).and_then(|r| r.op.as_ref().map(|o| o.1)).unwrap_or(0);
            let (da, n) = (((rm >> 2) & 0x1fff) as usize, ((rm >> 15) & 0x1f) as usize);
            let img = self.drom_img.entry(topo).or_default();
            if img.len() < (da + n) * 4 {
                img.resize((da + n) * 4, 0);
            }
            for i in 0..n {
                if covers(rtr::DATA0 + i) {
                    img[(da + i) * 4..(da + i) * 4 + 4].copy_from_slice(&at(rtr::DATA0 + i).to_le_bytes());
                }
            }
            if img.len() >= drom::HEADER_LEN {
                let len = (u16::from_le_bytes([img[14], img[15]]) & 0x0fff) as usize + drom::OFF_VERSION;
                if img.len() >= len && !self.drom_done.contains(&topo) {
                    self.drom_done.insert(topo);
                    let defects = drom::check(&img[..len]);
                    for d in defects {
                        let r = match d {
                            drom::Defect::Truncated | drom::Defect::HeaderReserved | drom::Defect::Version | drom::Defect::LengthReserved => Rule::DromHeader,
                            drom::Defect::Crc => Rule::DromCrc,
                            drom::Defect::EntryLength | drom::Defect::AdapterEntry | drom::Defect::GenericBits | drom::Defect::Order => Rule::DromEntry,
                            _ => Rule::DromContent,
                        };
                        self.v(r, format!("DROM of Router {topo:x}: {d:?}"));
                    }
                }
            }
        }
        if matches!(opc, 0x30 | 0x37) && !ons && status == 0
            && let Some(m) = meta
        {
            let (total, idx) = ((m & 0xff) as u8, ((m >> 8) & 0xff) as u8);
            let rv = self.rview(topo);
            let want = rv.idx_next.get(&opc).copied().unwrap_or(0);
            rv.idx_next.insert(opc, if total == 0 { 0 } else { (idx + 1) % total });
            rv.idx_total.insert(opc, total);
            if idx != want {
                self.v(Rule::OpIndexReset, format!("Opcode {opc:04x}: Entry Index {idx}, expected {want}"));
            }
        }
        if opc == 0x31 && !ons && status == 0
            && let Some(m) = meta
        {
            let (_, set_idx, _, _) = (0, ((self.shadow.get(&(topo, 2, 0, rtr::METADATA as u16)).map_or(0, |s| s.0)) & 0xff) as usize, 0, 0);
            let rv = self.rview(topo).clone();
            let max = (m & 0xff) as usize;
            if set_idx == 0 {
                for i in 1..=max.min(15) {
                    if covers(rtr::DATA0) {
                        let bit = (at(rtr::DATA0) >> (2 * i + 1)) & 1 == 1;
                        let sup = (at(rtr::DATA0) >> (2 * i)) & 1 == 1;
                        if bit != (rv.caps.get(i).copied().unwrap_or(false) && sup) {
                            self.v(Rule::OpCapabilities, format!("capability {i}: enabled bit {bit} but expected {}", rv.caps.get(i).copied().unwrap_or(false)));
                        }
                    }
                }
                if (at(rtr::DATA0) & 3) != 0 && covers(rtr::DATA0) {
                    self.v(Rule::OpCapabilities, "capability entry 0 is reserved but not 0");
                }
            } else if set_idx < 8 {
                let en = (m >> 31) & 1 == 1;
                let sup = (m >> 30) & 1 == 1;
                if en != (rv.caps[set_idx] && sup) || (set_idx == 4 && sup && covers(rtr::DATA0) && at(rtr::DATA0) & 0xff != rv.retry_limit as u32 && rv.caps[4]) {
                    self.v(Rule::OpCapabilities, format!("capability {set_idx}: Get returned enabled {en}"));
                }
            }
        }
        self.rview(topo).op = None;
    }

    pub fn finish(&mut self, t: Ps) {
        self.advance(t);
    }
}

#[allow(dead_code)]
fn _unused(_: Route) {}
