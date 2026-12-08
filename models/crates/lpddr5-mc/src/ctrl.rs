// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The LPDDR5 controller. One call of [`Lpddr5Mc::step`] is one DFI clock = `Rc` CK cycles (command phase `p` of DFI clock `n` is CK cycle `n * Rc + p`, data
//! phase `q` is data (WCK) cycle `n * Rd + q`; DFI 6.0.1 s2.1). Every command is one CK cycle (Table 201); ACT is ACT-1 + ACT-2 in consecutive cycles, MRW is
//! MRW-1 + MRW-2 in consecutive cycles, and a RD / WR that needs WCK2CK synchronization is preceded by CAS(WS_RD) / CAS(WS_WR) in the cycle before it (Tables 361/362).
//!
//! Scheduling: every command has an `e_*` function that returns the earliest CK cycle at which ALL limits of the device crate's tables allow it, computed
//! from a SHADOW of the bank, refresh and WCK2CK state kept by the controller (never read from the device). Each cycle the controller picks, by priority:
//! refresh (drain, then REFab / REFpb), column commands (same direction first, then a different bank group, then the oldest request), ACT, PRE.
//! Requests of one bank are served in order, so a read can never pass an older write of the same address.
//!
//! WCK: after initialization the controller keeps `dfi_wck_en` / FULL_TOGGLE on in every data phase (a free running WCK, DFI 6.0.1 s4.6) except while the DFI
//! hands over (initialization, PHY update acknowledge); the WCK2CK synchronization of the DRAM is the CAS(WS_*) sequencing above, tracked against the same
//! `sync_until = cycle + RL / WL + BL/n_max + RD(tWCKPST/tCK)` window as the device.

use std::collections::{BTreeMap, VecDeque};

use dfi::LinkCfg;
use dfi_phy::lpddr5::{cas, pack};
use dfi_phy::{DfiIn, DfiOut};
use lpddr5::command::Cmd;
use lpddr5::timing::{Config, Org, bl_n};

use crate::fault::{Fault, Lim};
use crate::params::Params;

const NONE: i64 = -(1 << 40);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshMode {
    AllBank,
    PerBank,
}

#[derive(Clone, Debug)]
pub struct McConfig {
    pub cfg: Config,
    pub org: Org,
    pub refresh: RefreshMode,
    /// REFab (or the equivalent eight REFpb) the controller may postpone behind demand traffic (the device allows 8).
    pub max_postpone: u32,
    /// Requests per bank queue.
    pub queue_depth: usize,
    /// A row is closed after it has been open this many CK cycles with nothing to do (the device limit is tRAS(max)).
    pub close_after: i64,
    /// Per-bank refresh: wait until this many REFpb are owed, then issue them back to back (1 = one at a time).
    pub pb_batch: i64,
    pub fault: Fault,
}

impl McConfig {
    pub fn new(cfg: Config, org: Org) -> McConfig {
        McConfig { cfg, org, refresh: RefreshMode::AllBank, max_postpone: 2, queue_depth: 8, close_after: 3000, pb_batch: 1, fault: Fault::None }
    }
}

/// One burst request of the native user interface: BL16 in BG / 16B mode, BL32 in 8B mode (`Params::beats` UIs of `data`).
#[derive(Clone, Copy, Debug)]
pub struct Request {
    pub id: u32,
    pub write: bool,
    /// Flat bank number (BG mode: bank group x 4 + bank address).
    pub bank: u8,
    pub row: u32,
    /// The column field C0..C5 of the command (0..63).
    pub col: u8,
    pub data: [u16; 32],
}

#[derive(Clone, Copy, Debug)]
pub struct Response {
    pub id: u32,
    pub write: bool,
    pub data: [u16; 32],
    /// CK cycle the response was produced at.
    pub at: i64,
}

/// An index to (bank, row, column) with the bank group in the lowest bits in BG mode (consecutive bursts alternate bank groups).
#[derive(Clone, Copy, Debug)]
pub struct AddrMap {
    pub org: Org,
    pub rows: u32,
}

impl AddrMap {
    pub fn new(org: Org) -> AddrMap {
        AddrMap { org, rows: 1 << 14 }
    }
    pub fn capacity(&self) -> u64 {
        self.org.banks() as u64 * 64 * self.rows as u64
    }
    pub fn decode(&self, burst: u64) -> (u8, u32, u8) {
        let mut a = burst % self.capacity();
        let nb = self.org.banks() as u64;
        let i = a % nb;
        a /= nb;
        let bank = if self.org == Org::Bg { (i % 4) * 4 + i / 4 } else { i };
        let col = (a % 64) as u8;
        a /= 64;
        (bank as u8, a as u32, col)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub acts: u64,
    pub reads: u64,
    pub writes: u64,
    pub pres: u64,
    pub preabs: u64,
    pub refabs: u64,
    pub refpbs: u64,
    pub cas_wr: u64,
    pub cas_rd: u64,
    pub mode_cmds: u64,
    pub zq_starts: u64,
    pub zq_latches: u64,
}

#[derive(Clone, Copy)]
struct Bank {
    open: Option<u32>,
    act1: i64,
    act2: i64,
    pre: i64,
    pre_ab: bool,
    busy_until: i64,
    rd: Option<(i64, i64)>,
    wr: Option<(i64, i64, i64)>,
}

impl Bank {
    fn new() -> Bank {
        Bank { open: None, act1: NONE, act2: NONE, pre: NONE, pre_ab: false, busy_until: NONE, rd: None, wr: None }
    }
}

#[derive(Clone, Copy, Default)]
struct Slot {
    wren: bool,
    rden: bool,
    wrdata: [u16; 2],
}

#[derive(Clone, Copy)]
enum Init {
    Mrw(u8, u8),
    ZqStart,
    ZqLatch,
}

struct Col {
    b: usize,
    write: bool,
    cc: i64,
    cas: bool,
}

pub struct Lpddr5Mc {
    pub p: Params,
    cfg: McConfig,
    fault: Fault,
    fault_done: bool,
    n: u64,
    cmd_code: u8,
    data_code: u8,
    init_seen: bool,
    init_seen_at: i64,
    pub init_done: bool,
    init_q: VecDeque<Init>,
    init_ready: i64,
    /// CK cycle the refresh timer started at (initialization finished).
    t_ref0: i64,
    banks: Vec<Bank>,
    queues: Vec<VecDeque<(u64, Request)>>,
    seq: u64,
    responses: VecDeque<Response>,
    inflight: VecDeque<(u32, Vec<[u16; 2]>)>,
    cmds: BTreeMap<i64, Cmd>,
    slots: VecDeque<Slot>,
    slot_base: i64,
    // shadow of the device
    last_act: i64,
    act_hist: VecDeque<i64>,
    last_pre: i64,
    pbr_last: Option<(i64, u8)>,
    all_busy: i64,
    gate_all: i64,
    last_rd: Option<(i64, u8)>,
    last_wr: Option<(i64, u8)>,
    last_dir: Option<bool>,
    last_bank: u8,
    synced: bool,
    sync_until: Option<i64>,
    sync_wr: bool,
    // refresh manager
    units: i64,
    next_pb: u8,
    pb_burst: bool,
    refs_done: u32,
    burst_left: u32,
    block_all: bool,
    block_mask: u32,
    want_close_idle: bool,
    // PHY update
    pu_since: Option<u64>,
    pu_ack: bool,
    rd_ptr: usize,
    pub stats: Stats,
}

impl Lpddr5Mc {
    pub fn new(cfg: McConfig, link: &LinkCfg) -> Lpddr5Mc {
        let p = Params::new(cfg.cfg.clone(), cfg.org, link);
        let nb = p.banks();
        let mut init_q: VecDeque<Init> = p.mrs.iter().map(|&(a, o)| Init::Mrw(a, o)).collect();
        init_q.push_back(Init::ZqStart);
        init_q.push_back(Init::ZqLatch);
        Lpddr5Mc {
            cmd_code: link.cmd_ratio.code(),
            data_code: link.data_ratio.code(),
            fault: cfg.fault,
            cfg,
            p,
            fault_done: false,
            n: 0,
            init_seen: false,
            init_seen_at: 0,
            init_done: false,
            init_q,
            init_ready: 0,
            t_ref0: 0,
            banks: vec![Bank::new(); nb],
            queues: (0..nb).map(|_| VecDeque::new()).collect(),
            seq: 0,
            responses: VecDeque::new(),
            inflight: VecDeque::new(),
            cmds: BTreeMap::new(),
            slots: VecDeque::new(),
            slot_base: 0,
            last_act: NONE,
            act_hist: VecDeque::new(),
            last_pre: NONE,
            pbr_last: None,
            all_busy: NONE,
            gate_all: NONE,
            last_rd: None,
            last_wr: None,
            last_dir: None,
            last_bank: 0,
            synced: false,
            sync_until: None,
            sync_wr: false,
            units: 0,
            next_pb: 0,
            pb_burst: false,
            refs_done: 0,
            burst_left: 0,
            block_all: false,
            block_mask: 0,
            want_close_idle: false,
            pu_since: None,
            pu_ack: false,
            rd_ptr: 0,
            stats: Stats::default(),
        }
    }

    // ------------------------------------------------------------------ user interface
    pub fn submit(&mut self, r: Request) -> Result<(), Request> {
        let q = &mut self.queues[r.bank as usize];
        if q.len() >= self.cfg.queue_depth {
            return Err(r);
        }
        self.seq += 1;
        q.push_back((self.seq, r));
        Ok(())
    }

    pub fn pop_response(&mut self) -> Option<Response> {
        self.responses.pop_front()
    }

    pub fn idle(&self) -> bool {
        self.queues.iter().all(|q| q.is_empty()) && self.inflight.is_empty() && self.cmds.is_empty() && self.slots.iter().all(|s| !s.wren && !s.rden)
    }

    pub fn refreshes_issued(&self) -> u32 {
        self.refs_done
    }

    // ------------------------------------------------------------------ limits
    /// A limit in nCK; the `Short` fault takes one nCK off its own limit and no other.
    fn l(&self, lim: Lim, base: u64) -> i64 {
        let b = base as i64;
        if self.fault == Fault::Short(lim) { (b - 1).max(0) } else { b }
    }

    fn nck(&self, name: &str) -> u64 {
        self.p.tm.nck(name)
    }

    fn same_bg(&self, a: u8, b: u8) -> bool {
        self.p.org == Org::Bg && (a >> 2) == (b >> 2)
    }

    fn bl32(&self) -> bool {
        self.p.org == Org::B8
    }

    fn bln(&self, same_bg: bool) -> (i64, i64, i64) {
        let (n, lo, hi) = bl_n(self.p.org, self.p.ckr as u8, self.bl32(), same_bg);
        (n as i64, lo as i64, hi as i64)
    }

    fn e_act(&self, b: usize) -> i64 {
        let bk = &self.banks[b];
        let mut e = self.gate_all.max(self.all_busy).max(bk.busy_until);
        if bk.pre > NONE {
            e = e.max(bk.pre + if bk.pre_ab { self.l(Lim::TrpAb, self.nck("tRPab")) } else { self.l(Lim::TrpPb, self.nck("tRPpb")) });
        }
        e = e.max(self.last_act + self.l(Lim::Trrd, self.nck("tRRD")));
        if self.act_hist.len() >= 4 {
            e = e.max(self.act_hist[self.act_hist.len() - 4] + self.l(Lim::Tfaw, self.nck("tFAW")));
        }
        if let Some((c, _)) = self.pbr_last {
            e = e.max(c + self.l(Lim::Tpbr2act, self.nck("tpbR2act")));
        }
        e
    }

    fn e_pre(&self, b: usize) -> i64 {
        let bk = &self.banks[b];
        let mut e = self.gate_all.max(bk.act1 + self.l(Lim::Tras, self.nck("tRAS"))).max(self.last_pre + self.l(Lim::Tppd, self.nck("tPPD")));
        if let Some((c, blmin)) = bk.rd {
            e = e.max(c + blmin + self.l(Lim::Trbtp, self.nck("tRBTP")));
        }
        if let Some((c, wl, blmin)) = bk.wr {
            e = e.max(c + wl + blmin + 1 + self.l(Lim::Twr, self.nck("tWR")));
        }
        e
    }

    fn e_col(&self, b: usize, write: bool) -> i64 {
        let bk = &self.banks[b];
        let (trcd, lim) = if write && self.p.tm.has("tRCD_WR") { (self.nck("tRCD_WR"), Lim::TrcdWr) } else { (self.nck("tRCD"), Lim::Trcd) };
        self.e_col_bus(b, write).max(bk.act2 + self.l(lim, trcd))
    }

    /// The column spacing of the data bus (tCCD, write to read, read to write), without the bank's own limits.
    fn e_col_bus(&self, b: usize, write: bool) -> i64 {
        let mut e = self.gate_all.max(self.all_busy);
        let org = self.p.org;
        let bank = b as u8;
        if !write {
            if let Some((c, ob)) = self.last_rd {
                let (n, _, _) = self.bln(self.same_bg(ob, bank));
                e = e.max(c + self.l(Lim::Tccd, n as u64));
            }
            if let Some((c, ob)) = self.last_wr {
                let sg = self.same_bg(ob, bank);
                let (n, nmin, nmax) = self.bln(sg);
                let (lim, tw, bl) = match org {
                    Org::Bg if sg => (Lim::TwtrL, self.nck("tWTR_L"), nmax),
                    Org::Bg => (Lim::TwtrS, self.nck("tWTR_S"), nmin),
                    _ => (Lim::Twtr, self.nck("tWTR"), n),
                };
                e = e.max(c + self.p.wl + bl + self.l(lim, tw));
            }
        } else {
            if let Some((c, ob)) = self.last_rd {
                let sg = self.same_bg(ob, bank);
                let (n, nmin, nmax) = self.bln(sg);
                let bl = match org {
                    Org::Bg if sg => nmax,
                    Org::Bg => nmin,
                    _ => n,
                };
                // tWCK2DQO_LF: the controller programs MR18 OP[3] = 0 (low frequency WCK mode)
                let need = (self.p.rl + bl + self.nck("tWCK2DQO_LF") as i64 - self.p.wl).max(0);
                e = e.max(c + self.l(Lim::Trtw, need as u64));
            }
            if let Some((c, ob)) = self.last_wr {
                let (n, _, _) = self.bln(self.same_bg(ob, bank));
                e = e.max(c + self.l(Lim::Tccd, n as u64));
            }
        }
        e
    }

    fn e_refab(&self) -> i64 {
        let mut e = self.gate_all.max(self.all_busy);
        for bk in &self.banks {
            e = e.max(bk.busy_until);
            if bk.pre > NONE {
                e = e.max(bk.pre + if bk.pre_ab { self.l(Lim::TrpAb, self.nck("tRPab")) } else { self.l(Lim::TrpPb, self.nck("tRPpb")) });
            }
        }
        e
    }

    fn pair_banks(&self, pair: u8) -> Vec<usize> {
        if self.p.org == Org::B8 { vec![pair as usize] } else { vec![pair as usize, pair as usize + 8] }
    }

    fn e_refpb(&self, pair: u8) -> i64 {
        let mut e = self.gate_all.max(self.all_busy);
        for b in self.pair_banks(pair) {
            let bk = &self.banks[b];
            e = e.max(bk.busy_until);
            if bk.pre > NONE {
                e = e.max(bk.pre + if bk.pre_ab { self.l(Lim::TrpAb, self.nck("tRPab")) } else { self.l(Lim::TrpPb, self.nck("tRPpb")) });
            }
        }
        if let Some((c, _)) = self.pbr_last {
            e = e.max(c + self.l(Lim::Tpbr2pbr, self.nck("tpbR2pbR")));
        }
        if self.act_hist.len() >= 4 {
            e = e.max(self.act_hist[self.act_hist.len() - 4] + self.l(Lim::Tfaw, self.nck("tFAW")));
        }
        e
    }

    // ------------------------------------------------------------------ WCK2CK synchronization shadow
    fn alive(&self, c: i64, rd: bool) -> bool {
        self.synced && self.sync_until.is_none_or(|u| c <= u) && !(rd && self.sync_wr && self.sync_until.is_some())
    }

    fn free(&self, a: i64, b: i64) -> bool {
        (a..=b).all(|c| !self.cmds.contains_key(&c))
    }

    fn place(&mut self, c: i64, cmd: Cmd) {
        let old = self.cmds.insert(c, cmd);
        debug_assert!(old.is_none(), "two commands in one CK cycle");
    }

    fn slot(&mut self, d: i64) -> &mut Slot {
        let i = (d - self.slot_base) as usize;
        if self.slots.len() <= i {
            self.slots.resize(i + 1, Slot::default());
        }
        &mut self.slots[i]
    }

    // ------------------------------------------------------------------ issue
    fn record_act_hist(&mut self, c: i64) {
        self.act_hist.push_back(c);
        if self.act_hist.len() > 8 {
            self.act_hist.pop_front();
        }
    }

    fn issue_act(&mut self, m: i64, b: usize, row: u32) {
        self.place(m, Cmd::Act1 { bank: b as u8, row_hi: (row >> 11) as u8 });
        let late = self.fault == Fault::LateAct2 && !self.fault_done;
        if late {
            self.fault_done = true;
            self.place(m + 9, Cmd::Act2 { row_lo: (row & 0x7ff) as u16 });
        } else {
            self.place(m + 1, Cmd::Act2 { row_lo: (row & 0x7ff) as u16 });
        }
        self.record_act_hist(m);
        self.last_act = m;
        let bk = &mut self.banks[b];
        bk.act1 = m;
        bk.act2 = m + 1;
        bk.rd = None;
        bk.wr = None;
        // a late ACT-2 cancels the activation in the device: the bank stays idle
        bk.open = if late { None } else { Some(row) };
        self.stats.acts += 1;
    }

    fn issue_pre(&mut self, m: i64, b: usize) {
        self.place(m, Cmd::Pre { bank: Some(b as u8) });
        let bk = &mut self.banks[b];
        bk.open = None;
        bk.pre = m;
        bk.pre_ab = false;
        self.last_pre = m;
        self.stats.pres += 1;
    }

    fn issue_preab(&mut self, m: i64) {
        self.place(m, Cmd::Pre { bank: None });
        for bk in self.banks.iter_mut() {
            bk.open = None;
            bk.pre = m;
            bk.pre_ab = true;
        }
        self.last_pre = m;
        self.stats.preabs += 1;
    }

    fn issue_refab(&mut self, m: i64) {
        self.place(m, Cmd::Ref { bank: None });
        self.all_busy = m + self.l(Lim::TrfcAb, self.nck("tRFCab"));
        self.units += 8;
        self.refs_done += 1;
        self.stats.refabs += 1;
    }

    fn issue_refpb(&mut self, m: i64, pair: u8) {
        self.place(m, Cmd::Ref { bank: Some(pair) });
        let n = self.l(Lim::TrfcPb, self.nck("tRFCpb"));
        for b in self.pair_banks(pair) {
            self.banks[b].busy_until = m + n;
        }
        self.pbr_last = Some((m, pair));
        self.record_act_hist(m);
        self.units += 1;
        self.refs_done += 1;
        self.stats.refpbs += 1;
    }

    /// Issue a column command (with its CAS) planned by `plan_col`.
    fn issue_col(&mut self, m: i64, c: Col, closed: bool) {
        let Col { b, write, mut cc, cas: mut cas_needed } = c;
        let (_, req) = self.queues[b].pop_front().expect("request");
        let rd_dir = !write;
        // fault knobs on the CAS sequencing: the shadow follows what the device will do
        let mut skip_cas = false;
        if !self.fault_done {
            match self.fault {
                Fault::NoCas if cas_needed && !write => {
                    skip_cas = true;
                    self.fault_done = true;
                }
                Fault::DupCas if !cas_needed && self.free(m, m + 1) => {
                    cas_needed = true;
                    cc = m + 1;
                    self.fault_done = true;
                }
                Fault::CasGap if cas_needed && self.free(m, m + 2) => {
                    cc = m + 2;
                    self.fault_done = true;
                }
                _ => {}
            }
        }
        if cas_needed && !skip_cas {
            self.place(m, cas(write, rd_dir));
            if write {
                self.stats.cas_wr += 1;
            } else {
                self.stats.cas_rd += 1;
            }
        }
        let cmd = if write { Cmd::Wr { bank: b as u8, c: req.col, ap: false, bl32: false } } else { Cmd::Rd { bank: b as u8, c: req.col, ap: false, bl32: false, b4: false } };
        self.place(cc, cmd);
        let (_, blmin, blmax) = self.bln(true);
        if closed {
            // STATE fault: the device ignores the command; after a CAS it is synchronized with no window set
            if cas_needed {
                self.synced = true;
                self.sync_until = None;
                self.sync_wr = write;
            }
            // the data path still runs (the PHY drives the burst), so keep the column spacing of the real bus
            self.last_rd = Some((cc, b as u8));
        } else if skip_cas {
            // WS_state: the device marks itself unsynchronized and does not execute the command; the PHY still drives the burst slots
            self.synced = false;
            self.last_rd = Some((cc, b as u8));
        } else {
            let lat = if write { self.p.wl } else { self.p.rl };
            self.synced = true;
            self.sync_until = Some(cc + lat + blmax + self.p.wckpst);
            self.sync_wr = write;
            if write {
                self.last_wr = Some((cc, b as u8));
            } else {
                self.last_rd = Some((cc, b as u8));
            }
            let wl = self.p.wl;
            let bk = &mut self.banks[b];
            if write {
                bk.wr = Some((cc, wl, blmin));
            } else {
                bk.rd = Some((cc, blmin));
            }
        }
        self.last_dir = Some(write);
        self.last_bank = b as u8;
        // data path
        let ckr = self.p.ckr;
        if write {
            let e = cc * ckr + self.p.tphy_wrlat;
            for j in 0..self.p.bw {
                let w = [req.data[2 * j], req.data[2 * j + 1]];
                let s = self.slot(e + j as i64);
                s.wren = true;
                s.wrdata = w;
            }
            self.stats.writes += 1;
            self.responses.push_back(Response { id: req.id, write: true, data: [0; 32], at: m });
        } else {
            let e = cc * ckr + self.p.trddata_en;
            for j in 0..self.p.bw {
                self.slot(e + j as i64).rden = true;
            }
            self.inflight.push_back((req.id, Vec::new()));
            self.stats.reads += 1;
        }
    }

    // ------------------------------------------------------------------ the scheduler
    fn plan_col(&self, m: i64, b: usize, write: bool) -> Option<Col> {
        if self.gate_all > m {
            return None;
        }
        let (cc, cas) = if self.alive(m, !write) {
            (m, false)
        } else {
            (m + 1, true)
        };
        if self.e_col(b, write) > cc || !self.free(m, cc) {
            return None;
        }
        Some(Col { b, write, cc, cas })
    }

    fn try_col(&mut self, m: i64) -> bool {
        // RdClosed fault: a read to a bank with no open row
        if self.fault == Fault::RdClosed && !self.fault_done && self.t_ref0 + 200 < m {
            for b in 0..self.banks.len() {
                let hit = self.queues[b].front().is_some_and(|(_, r)| !r.write);
                if hit
                    && self.banks[b].open.is_none()
                    && self.e_act(b) <= m
                    && let Some(c) = self.plan_col_nostate(m, b)
                {
                    self.fault_done = true;
                    self.issue_col(m, c, true);
                    return true;
                }
            }
        }
        let mut best: Option<((u8, u8, u64), Col)> = None;
        for b in 0..self.banks.len() {
            let Some((seq, r)) = self.queues[b].front() else { continue };
            if self.banks[b].open != Some(r.row) {
                continue;
            }
            let Some(c) = self.plan_col(m, b, r.write) else { continue };
            let dir_pen = (self.last_dir != Some(r.write)) as u8;
            let bg_pen = (self.same_bg(self.last_bank, b as u8) && self.last_dir.is_some()) as u8;
            let key = (dir_pen, bg_pen, *seq);
            if best.as_ref().is_none_or(|(k, _)| key < *k) {
                best = Some((key, c));
            }
        }
        if let Some((_, c)) = best {
            self.issue_col(m, c, false);
            return true;
        }
        false
    }

    /// A column plan that ignores the bank state (STATE fault only).
    fn plan_col_nostate(&self, m: i64, b: usize) -> Option<Col> {
        let (cc, cas) = if self.alive(m, true) { (m, false) } else { (m + 1, true) };
        if !self.free(m, cc) || self.e_col_bus(b, false) > cc {
            return None;
        }
        Some(Col { b, write: false, cc, cas })
    }

    fn try_act(&mut self, m: i64) -> bool {
        if self.block_all || !self.free(m, m + 1) || self.gate_all > m {
            return false;
        }
        let mut best: Option<((u8, u64), usize)> = None;
        for b in 0..self.banks.len() {
            let Some((seq, _)) = self.queues[b].front() else { continue };
            if self.banks[b].open.is_some() || self.block_mask >> b & 1 == 1 || self.e_act(b) > m {
                continue;
            }
            let same = self.same_bg(self.last_bank, b as u8) as u8;
            let key = (same, *seq);
            if best.is_none_or(|(k, _)| key < k) {
                best = Some((key, b));
            }
        }
        if let Some((_, b)) = best {
            let row = self.queues[b].front().unwrap().1.row;
            self.last_bank = b as u8;
            self.issue_act(m, b, row);
            return true;
        }
        false
    }

    fn try_pre(&mut self, m: i64) -> bool {
        if !self.free(m, m) {
            return false;
        }
        let mut best: Option<(i64, usize)> = None;
        for b in 0..self.banks.len() {
            let Some(row) = self.banks[b].open else { continue };
            let bk = self.banks[b];
            let conflict = self.queues[b].front().is_some_and(|(_, r)| r.row != row);
            let aged = m - bk.act1 > self.cfg.close_after && self.queues[b].front().is_none_or(|(_, r)| r.row != row);
            let idle_close = self.want_close_idle && self.queues[b].is_empty();
            if !(conflict || aged || idle_close) || self.e_pre(b) > m {
                continue;
            }
            if best.is_none_or(|(a, _)| bk.act1 < a) {
                best = Some((bk.act1, b));
            }
        }
        if let Some((_, b)) = best {
            self.issue_pre(m, b);
            return true;
        }
        false
    }

    /// Precharge the open banks of `set` for a refresh (PREab when it closes every open bank at once).
    fn close_for_refresh(&mut self, m: i64, all: bool, set: &[usize]) -> bool {
        if !self.free(m, m) {
            return false;
        }
        let open: Vec<usize> = set.iter().copied().filter(|&b| self.banks[b].open.is_some()).collect();
        if open.is_empty() {
            return false;
        }
        if all && open.len() >= 2 {
            let ready = open.iter().map(|&b| self.e_pre(b)).max().unwrap();
            if ready <= m {
                self.issue_preab(m);
                return true;
            }
            // a few cycles from every bank being closeable: wait for the PREab (one command instead of one per bank)
            if ready - m <= 40 {
                return false;
            }
        }
        for &b in &open {
            if self.e_pre(b) <= m {
                self.issue_pre(m, b);
                return true;
            }
        }
        false
    }

    fn refresh_step(&mut self, m: i64) -> bool {
        self.block_all = false;
        self.block_mask = 0;
        self.want_close_idle = false;
        if let Fault::RefSkip { after } = self.fault
            && self.refs_done >= after
        {
            return false;
        }
        if let Fault::RefBurst { at, extra } = self.fault
            && !self.fault_done
            && self.refs_done == at
            && self.burst_left == 0
        {
            self.burst_left = extra;
        }
        let due = ((m - self.t_ref0).max(0) as u64 * self.p.tck_ps / self.p.unit_ps.max(1)) as i64;
        let debt = due - self.units;
        let mp = self.cfg.max_postpone as i64;
        let all: Vec<usize> = (0..self.banks.len()).collect();
        match self.cfg.refresh {
            RefreshMode::AllBank => {
                let forced = self.burst_left > 0;
                if debt < 8 && !forced {
                    return false;
                }
                let urgent = debt >= 8 * (1 + mp) || forced;
                let any_open = self.banks.iter().any(|b| b.open.is_some());
                if self.fault == Fault::RefOpen && !self.fault_done && any_open {
                    // REF_state: refresh with a row open (the device then has the bank in the refresh and the open row)
                    let e = self.e_refab_ignoring_open();
                    if e <= m && self.free(m, m) {
                        self.fault_done = true;
                        self.issue_refab(m);
                        return true;
                    }
                    return false;
                }
                if !any_open {
                    self.block_all = true;
                    if self.e_refab() <= m && self.free(m, m) {
                        self.issue_refab(m);
                        if self.burst_left > 0 {
                            self.burst_left -= 1;
                            if self.burst_left == 0 {
                                self.fault_done = true;
                            }
                        }
                        return true;
                    }
                    return false;
                }
                if urgent {
                    self.block_all = true;
                    return self.close_for_refresh(m, true, &all);
                }
                self.want_close_idle = true;
                false
            }
            RefreshMode::PerBank => {
                if debt < if self.pb_burst { 1 } else { self.cfg.pb_batch } {
                    self.pb_burst = false;
                    return false;
                }
                let pair = self.next_pb;
                let set = self.pair_banks(pair);
                let any_open = set.iter().any(|&b| self.banks[b].open.is_some());
                let urgent = debt >= 8 * (1 + mp);
                let mask: u32 = set.iter().fold(0, |a, &b| a | 1 << b);
                if !any_open {
                    self.block_mask = mask;
                    if self.e_refpb(pair) <= m && self.free(m, m) {
                        self.issue_refpb(m, pair);
                        self.pb_burst = debt >= 2;
                        self.next_pb = (pair + 1) % 8;
                        return true;
                    }
                    return false;
                }
                if urgent {
                    self.block_mask = mask;
                    return self.close_for_refresh(m, false, &set);
                }
                self.want_close_idle = true;
                false
            }
        }
    }

    fn e_refab_ignoring_open(&self) -> i64 {
        self.e_refab()
    }

    fn decide(&mut self, m: i64) {
        if self.gate_all > m || self.cmds.contains_key(&m) {
            return;
        }
        if self.refresh_step(m) {
            return;
        }
        if self.try_col(m) {
            return;
        }
        if self.try_act(m) {
            return;
        }
        self.try_pre(m);
    }

    // ------------------------------------------------------------------ initialization
    fn init_step(&mut self, m: i64) {
        if m < self.init_ready || self.cmds.contains_key(&m) || self.cmds.contains_key(&(m + 2)) {
            return;
        }
        let Some(it) = self.init_q.pop_front() else {
            self.init_done = true;
            self.t_ref0 = m;
            return;
        };
        match it {
            Init::Mrw(ma, op) => {
                self.place(m, Cmd::Mrw1(ma));
                let gap = if self.fault == Fault::MrwGap && !self.fault_done {
                    self.fault_done = true;
                    2
                } else {
                    1
                };
                self.place(m + gap, Cmd::Mrw2(op));
                let wait = match self.init_q.front() {
                    Some(Init::Mrw(..)) => self.l(Lim::Tmrd, self.nck("tMRD")),
                    _ => self.l(Lim::Tmrw, self.nck("tMRW")),
                };
                self.init_ready = m + gap + wait;
                self.stats.mode_cmds += 1;
            }
            Init::ZqStart => {
                self.place(m, Cmd::Mpc(0x85));
                self.init_ready = m + self.l(Lim::Tzqcal, self.p.tzqcal_ck as u64);
                self.stats.zq_starts += 1;
            }
            Init::ZqLatch => {
                self.place(m, Cmd::Mpc(0x86));
                self.gate_all = m + self.l(Lim::Tzqlat, self.nck("tZQLAT"));
                self.init_ready = m + 1;
                self.stats.zq_latches += 1;
            }
        }
    }

    // ------------------------------------------------------------------ one DFI clock
    /// Advance one DFI clock. `phy` is what the PHY drove in the previous DFI clock.
    pub fn step(&mut self, phy: &DfiOut) -> DfiIn {
        let n = self.n as i64;
        let (rc, rd) = (self.p.rc, self.p.rd);
        let mut out = DfiIn::default();
        out.mc.cmd_freq_ratio = self.cmd_code;
        out.mc.data_freq_ratio = self.data_code;
        if phy.phy.init_complete && !self.init_seen {
            self.init_seen = true;
            self.init_seen_at = n;
        }
        out.mc.init_start = !self.init_seen;
        self.slot_base = n * rd as i64;
        // read data words in arrival order
        // (rolling order, DFI 6.0.1 s4.8.4: the valid words of a clock are a cyclic run that starts at the word pointer)
        let nvalid = phy.phy.rddata_valid[..rd].iter().filter(|&&v| v).count();
        for i in 0..nvalid {
            let w = phy.rddata[(self.rd_ptr + i) % rd];
            if let Some(f) = self.inflight.front_mut() {
                f.1.push(w);
                if f.1.len() == self.p.bw {
                    let (id, w) = self.inflight.pop_front().unwrap();
                    let mut d = [0u16; 32];
                    for (k, x) in w.iter().enumerate() {
                        d[2 * k] = x[0];
                        d[2 * k + 1] = x[1];
                    }
                    self.responses.push_back(Response { id, write: false, data: d, at: n * rc as i64 });
                }
            }
        }
        self.rd_ptr = (self.rd_ptr + nvalid) % rd;
        // PHY initiated update (DFI 6.0.1 s3.6.3): no new decision from the request on; the acknowledge waits until every command and data enable already
        // scheduled has gone out and the WCK2CK window of the last burst is over (the WCK stops during the acknowledge), but is never later than tphyupd_resp
        if phy.phy.phyupd_req {
            let since = *self.pu_since.get_or_insert(self.n);
            let m0 = n * rc as i64;
            let drained = self.cmds.is_empty() && self.slots.iter().all(|s| !s.wren && !s.rden) && self.sync_until.is_none_or(|u| m0 > u + 2);
            self.pu_ack = self.pu_ack || drained || self.n - since + 2 >= self.p.tphyupd_resp;
        } else {
            self.pu_ack = false;
            self.pu_since = None;
        }
        out.mc.phyupd_ack = self.pu_ack;
        let blocked = self.pu_ack || phy.phy.phyupd_req;
        for p in 0..rc {
            let m = n * rc as i64 + p as i64;
            if self.init_seen && n >= self.init_seen_at + 6 && !blocked {
                if self.init_done {
                    self.decide(m);
                } else {
                    self.init_step(m);
                }
            }
            if let Some(c) = self.cmds.remove(&m) {
                out.mc.cmd[p].cs = 1;
                out.mc.cmd[p].cmdaddr = pack(&c, self.p.org);
            }
        }
        // data windows and the WCK of this DFI clock
        let wck = self.init_seen && !self.pu_ack;
        for q in 0..rd {
            let s = self.slots.pop_front().unwrap_or_default();
            let d = &mut out.mc.data[q];
            d.wrdata_en = s.wren;
            d.wrdata_cs = s.wren as u32;
            d.rddata_en = s.rden;
            d.rddata_cs = s.rden as u32;
            d.wck_en = wck;
            d.wck_toggle = 3;
            out.wrdata[q] = s.wrdata;
        }
        self.n += 1;
        out
    }
}
