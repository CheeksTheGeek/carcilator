// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The LPDDR4 controller. One call of [`Lpddr4Mc::step`] is one CK cycle and returns the pins of the command bus for it ([`Cycle`]); the data of a column command rides on
//! the cycle that completes it (the device's command stamp, JESD209-4E timing reference edge "defined here" in docs/ref/lpddr4/commands.md).
//!
//! Scheduling: every command has an `e_*` function that returns the earliest time (ps, as a multiple of the clock period from cycle 0) at which ALL limits of the
//! device crate's tables allow it, computed from a SHADOW of the bank, refresh and bus state kept by the controller (never read from the device). Each cycle the
//! controller picks, by priority: refresh (drain, then REFab / REFpb), column commands (same direction as the previous one first, then the oldest request), ACT, PRE.
//! Requests of one bank are served in order, so a read can never pass an older write of the same address.

use std::collections::{BTreeMap, VecDeque};

use dfi::LinkCfg;
use dfi_phy::{DfiIn, DfiOut};

use crate::cmd::{self, Seq};
use crate::fault::{Fault, Lim};
use crate::params::Params;
use lpddr4::Config;

const NONE: i64 = -(1 << 50);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshMode {
    AllBank,
    PerBank,
}

/// Row policy: leave the row open until a miss, or use auto-precharge when no queued request hits the row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Open,
    AutoPre,
}

#[derive(Clone, Debug)]
pub struct McConfig {
    pub cfg: Config,
    pub refresh: RefreshMode,
    /// REFab (or the equivalent eight REFpb) the controller may postpone behind demand traffic (the device allows 8).
    pub max_postpone: u32,
    /// Requests per bank queue.
    pub queue_depth: usize,
    /// A row is closed after it has been open this many CK cycles with nothing to do (the device limit is tRAS(max)).
    pub close_after: i64,
    /// Per-bank refresh: wait until this many REFpb are owed, then issue them back to back (1 = one at a time).
    pub pb_batch: i64,
    pub page: Page,
    pub fault: Fault,
}

impl McConfig {
    pub fn new(cfg: Config) -> McConfig {
        McConfig { cfg, refresh: RefreshMode::AllBank, max_postpone: 2, queue_depth: 8, close_after: 3000, pb_batch: 1, page: Page::Open, fault: Fault::None }
    }
}

/// One BL16 burst request of the native user interface: 16 beats of 16 bits = 32 bytes.
#[derive(Clone, Copy, Debug)]
pub struct Request {
    pub id: u32,
    pub write: bool,
    pub bank: u8,
    pub row: u32,
    /// The burst index in the row (C[9:4], 0..63).
    pub col: u8,
    pub data: [u16; 16],
}

#[derive(Clone, Copy, Debug)]
pub struct Response {
    pub id: u32,
    pub write: bool,
    pub data: [u16; 16],
    /// CK cycle the response was produced at.
    pub at: i64,
}

/// A flat burst index to (bank, row, column): bank in the lowest bits (consecutive bursts alternate banks), then the column, then the row.
#[derive(Clone, Copy, Debug)]
pub struct AddrMap {
    pub rows: u32,
}

impl AddrMap {
    pub fn new(p: &Params) -> AddrMap {
        AddrMap { rows: p.rows }
    }
    pub fn capacity(&self) -> u64 {
        8 * Params::BURSTS_PER_ROW as u64 * self.rows as u64
    }
    pub fn decode(&self, burst: u64) -> (u8, u32, u8) {
        let mut a = burst % self.capacity();
        let bank = (a % 8) as u8;
        a /= 8;
        let col = (a % Params::BURSTS_PER_ROW as u64) as u8;
        a /= Params::BURSTS_PER_ROW as u64;
        (bank, a as u32, col)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub acts: u64,
    pub reads: u64,
    pub writes: u64,
    pub aps: u64,
    pub pres: u64,
    pub preabs: u64,
    pub refabs: u64,
    pub refpbs: u64,
    pub mode_cmds: u64,
    pub zq_starts: u64,
    pub zq_latches: u64,
}

/// The data of a column command, carried by the last cycle of the command.
#[derive(Clone, Copy, Debug)]
pub struct ColEv {
    pub write: bool,
    pub data: [u16; 16],
}

/// The controller's pins for one CK cycle.
#[derive(Clone, Copy, Debug)]
pub struct Cycle {
    pub reset_n: bool,
    pub cke: bool,
    pub cs: bool,
    pub ca: u8,
    pub col: Option<ColEv>,
}

#[derive(Clone, Copy)]
struct Bank {
    open: Option<u32>,
    t_act: i64,
    t_pre: i64,
    pre_all: bool,
    pre_ok_rd: i64,
    pre_ok_wr: i64,
    ref_t: i64,
    ap_busy: bool,
    ap_ready: i64,
    last_use: i64,
}

impl Bank {
    fn new() -> Bank {
        Bank { open: None, t_act: NONE, t_pre: NONE, pre_all: false, pre_ok_rd: NONE, pre_ok_wr: NONE, ref_t: NONE, ap_busy: false, ap_ready: NONE, last_use: 0 }
    }
}

#[derive(Clone, Copy, Debug)]
enum Cmd {
    Act(usize, u32),
    Pre(usize),
    PreAb,
    Col { b: usize, write: bool, ap: bool },
    RefAb,
    RefPb(usize),
    /// ACT-1, a DES cycle, ACT-2 (never executed by the device): the sequence fault.
    BadAct,
    /// MRW-1, a DES cycle, MRW-2 (never executed).
    BadMrw,
}

enum Init {
    Mrw(u8, u8),
    ZqStart,
    ZqLatch,
}

pub struct Lpddr4Mc {
    pub p: Params,
    cfg: McConfig,
    fault: Fault,
    fault_done: bool,
    /// Forced early precharges issued by the `Short(Tras)` fault stimulus (see `pick`).
    tras_probes: u32,
    n: i64,
    c_rst: i64,
    c_cke: i64,
    c_init: i64,
    pend: VecDeque<Cycle>,
    init_q: VecDeque<Init>,
    /// Earliest stamp (ps) the next initialization command may complete at.
    init_floor: i64,
    pub init_done: bool,
    /// Earliest stamp (ps) of any command after the initialization (tZQLAT).
    gate_floor: i64,
    /// The refresh timer starts here (CK cycle CKE went high).
    t_ref0: i64,
    banks: [Bank; 8],
    queues: Vec<VecDeque<(u64, Request)>>,
    seq: u64,
    resp: VecDeque<Response>,
    rd_ids: VecDeque<u32>,
    act_log: VecDeque<i64>,
    last_refab: i64,
    last_refpb: i64,
    last_refpb_bank: i64,
    last_pre: i64,
    ccd_ready: i64,
    wr_ready: i64,
    rd_ready: i64,
    last_dir_write: bool,
    ref_units: i64,
    ref_pending: bool,
    pb_left: i64,
    pb_next: usize,
    pb_repeat: Option<usize>,
    force_refabs: u32,
    burst_done: bool,
    rfu_pending: bool,
    pub stats: Stats,
    dfi: DfiState,
}

/// The data enables of one data clock of the DFI.
#[derive(Clone, Copy, Default)]
struct Slot {
    wren: bool,
    rden: bool,
    wrdata: [u16; 2],
}

/// The DFI layer of the controller (`Lpddr4Mc::step_dfi`): ratio, link latencies, data enable schedule, read word collection, initialization and update handshakes.
struct DfiState {
    r: usize,
    tphy_wrlat: i64,
    trddata_en: i64,
    /// DFI clocks stepped.
    n: i64,
    init_seen: bool,
    slots: BTreeMap<i64, Slot>,
    rd_words: Vec<[u16; 2]>,
    rd_ptr: usize,
    pu_ack: bool,
    /// `reset_n` / CKE the pins had in the last clock (held while the controller is stopped for a PHY update).
    last: (bool, bool),
}

impl Lpddr4Mc {
    pub fn new(cfg: McConfig) -> Lpddr4Mc {
        let p = Params::new(&cfg.cfg);
        let fault = cfg.fault;
        let c_rst = p.ck(p.t_init1_ps + 20_000) + 1;
        let mut gap = p.ck(p.t_init3_ps) + 10;
        if fault == Fault::InitEarly {
            gap = p.ck(p.t_init3_ps) - 4;
        }
        let c_cke = c_rst + gap;
        let c_init = c_cke + 1 + p.ck(p.tinit5_ps) + 2;
        let mut init_q = VecDeque::new();
        for (i, &(ma, op)) in p.mrs.iter().enumerate() {
            let (ma, mut op) = (ma, op);
            if fault == Fault::MrReserved && i == 0 {
                init_q.push_back(Init::Mrw(0x3E, 0));
            }
            if fault == Fault::MrBand && ma == 1 {
                op = (((op >> 4) + 1) & 7) << 4;
            }
            init_q.push_back(Init::Mrw(ma, op));
        }
        init_q.push_back(Init::ZqStart);
        init_q.push_back(Init::ZqLatch);
        let queues = (0..8).map(|_| VecDeque::new()).collect();
        Lpddr4Mc {
            p,
            cfg,
            fault,
            fault_done: false,
            tras_probes: 0,
            n: 0,
            c_rst,
            c_cke,
            c_init,
            pend: VecDeque::new(),
            init_q,
            init_floor: NONE,
            init_done: false,
            gate_floor: NONE,
            t_ref0: c_cke,
            banks: [Bank::new(); 8],
            queues,
            seq: 0,
            resp: VecDeque::new(),
            rd_ids: VecDeque::new(),
            act_log: VecDeque::new(),
            last_refab: NONE,
            last_refpb: NONE,
            last_refpb_bank: -1,
            last_pre: NONE,
            ccd_ready: NONE,
            wr_ready: NONE,
            rd_ready: NONE,
            last_dir_write: false,
            ref_units: 0,
            ref_pending: false,
            pb_left: 0,
            pb_next: 0,
            pb_repeat: None,
            force_refabs: 0,
            burst_done: false,
            rfu_pending: fault == Fault::Rfu,
            stats: Stats::default(),
            dfi: DfiState { r: 1, tphy_wrlat: 0, trddata_en: 0, n: 0, init_seen: false, slots: BTreeMap::new(), rd_words: vec![], rd_ptr: 0, pu_ack: false, last: (false, false) },
        }
    }

    pub fn cycle(&self) -> i64 {
        self.n
    }

    /// Queue a request; false when the bank queue is full.
    pub fn push(&mut self, r: Request) -> bool {
        let q = &mut self.queues[r.bank as usize];
        if q.len() >= self.cfg.queue_depth {
            return false;
        }
        self.seq += 1;
        q.push_back((self.seq, r));
        true
    }

    pub fn pop_response(&mut self) -> Option<Response> {
        self.resp.pop_front()
    }

    /// The data of the oldest outstanding read, returned by the link.
    pub fn read_return(&mut self, data: [u16; 16]) {
        if let Some(id) = self.rd_ids.pop_front() {
            self.resp.push_back(Response { id, write: false, data, at: self.n });
        }
    }

    pub fn outstanding_reads(&self) -> usize {
        self.rd_ids.len()
    }

    /// Requests queued or reads in flight.
    pub fn busy(&self) -> bool {
        self.queues.iter().any(|q| !q.is_empty()) || !self.rd_ids.is_empty()
    }

    fn tck(&self) -> i64 {
        self.p.tck
    }

    /// The limit shortened by one clock when the fault says so.
    fn sub(&self, l: Lim) -> i64 {
        if self.fault == Fault::Short(l) { self.p.tck } else { 0 }
    }

    // ---- earliest-legal-time functions (ps)
    fn e_act(&self, b: usize) -> i64 {
        let p = &self.p;
        let bk = &self.banks[b];
        let mut e = self.gate_floor;
        if bk.ap_busy {
            e = e.max(bk.ap_ready - self.sub(Lim::ApPre));
        } else if bk.pre_all {
            e = e.max(bk.t_pre + p.trp_ab_ps - self.sub(Lim::TrpAb));
        } else {
            e = e.max(bk.t_pre + p.trp_pb_ps - self.sub(Lim::TrpPb));
        }
        let trp = if bk.pre_all { p.trp_ab_ps } else { p.trp_pb_ps };
        e = e.max(bk.t_act + p.tras_ps + trp - self.sub(Lim::Trc));
        if let Some(&la) = self.act_log.back() {
            e = e.max(la + p.trrd_ps - self.sub(Lim::Trrd));
        }
        if self.act_log.len() >= 4 {
            e = e.max(self.act_log[self.act_log.len() - 4] + p.tfaw_ps - self.sub(Lim::Tfaw));
        }
        e = e.max(self.last_refab + p.trfc_ab_ps - self.sub(Lim::TrfcAb));
        e.max(bk.ref_t + p.trfc_pb_ps - self.sub(Lim::TrfcPb))
    }

    fn e_pre_bank(&self, b: usize) -> i64 {
        let p = &self.p;
        let bk = &self.banks[b];
        let mut e = bk.t_act + p.tras_ps - self.sub(Lim::Tras);
        e = e.max(bk.pre_ok_rd).max(bk.pre_ok_wr);
        e
    }

    fn e_pre(&self, b: usize) -> i64 {
        self.e_pre_bank(b).max(self.last_pre + self.p.tppd_ps - self.sub(Lim::Tppd)).max(self.gate_floor)
    }

    fn e_prea(&self) -> i64 {
        let mut e = self.last_pre + self.p.tppd_ps - self.sub(Lim::Tppd);
        for b in 0..8 {
            if self.banks[b].open.is_some() {
                e = e.max(self.e_pre_bank(b));
            }
        }
        e.max(self.gate_floor)
    }

    fn e_col(&self, b: usize, write: bool) -> i64 {
        let bk = &self.banks[b];
        let dir = if write { self.wr_ready } else { self.rd_ready };
        (bk.t_act + self.p.trcd_ps - self.sub(Lim::Trcd)).max(self.ccd_ready).max(dir).max(self.gate_floor)
    }

    fn e_refab(&self) -> i64 {
        let p = &self.p;
        let mut e = (self.last_refab + p.trfc_ab_ps - self.sub(Lim::TrfcAb)).max(self.last_refpb + p.trfc_pb_ps - self.sub(Lim::TrfcPb)).max(self.gate_floor);
        for bk in &self.banks {
            e = e.max(bk.t_pre + p.trp_ab_ps - self.sub(Lim::TrpAb));
            if bk.ap_busy {
                e = e.max(bk.ap_ready);
            }
        }
        e
    }

    fn e_refpb(&self, b: usize) -> i64 {
        let p = &self.p;
        let bk = &self.banks[b];
        let mut e = (bk.ref_t + p.trfc_pb_ps - self.sub(Lim::TrfcPb)).max(self.last_refab + p.trfc_ab_ps - self.sub(Lim::TrfcAb)).max(self.gate_floor);
        if self.last_refpb_bank != b as i64 {
            e = e.max(self.last_refpb + p.tpbr2pbr_ps - self.sub(Lim::Tpbr2pbr));
        }
        e = e.max(bk.t_pre + p.trp_pb_ps - self.sub(Lim::TrpPb));
        if bk.ap_busy {
            e = e.max(bk.ap_ready);
        }
        if let Some(&la) = self.act_log.back() {
            e = e.max(la + p.trrd_ps - self.sub(Lim::Trrd));
        }
        if self.act_log.len() >= 4 {
            e = e.max(self.act_log[self.act_log.len() - 4] + p.tfaw_ps - self.sub(Lim::Tfaw));
        }
        e
    }

    fn len(c: &Cmd) -> i64 {
        match c {
            Cmd::Act(..) | Cmd::Col { .. } => 4,
            Cmd::BadAct | Cmd::BadMrw => 5,
            _ => 2,
        }
    }

    fn e_of(&self, c: &Cmd) -> i64 {
        match *c {
            Cmd::Act(b, _) => self.e_act(b),
            Cmd::Pre(b) => self.e_pre(b),
            Cmd::PreAb => self.e_prea(),
            Cmd::Col { b, write, .. } => self.e_col(b, write),
            Cmd::RefAb => self.e_refab(),
            Cmd::RefPb(b) => self.e_refpb(b),
            Cmd::BadAct | Cmd::BadMrw => self.gate_floor,
        }
    }

    /// May `c` start at cycle `now`? (its stamp is the last cycle)
    fn legal(&self, c: &Cmd, now: i64) -> bool {
        (now + Self::len(c) - 1) * self.tck() >= self.e_of(c)
    }

    // ---- refresh
    fn debt(&self, now: i64) -> i64 {
        let el = (now - self.t_ref0 - 1).max(0) * self.tck();
        8 * el / self.p.trefi_ps - self.ref_units
    }

    fn refresh_cmd(&mut self, now: i64) -> Option<Cmd> {
        let issued_ab = self.ref_units / 8;
        if let Fault::RefSkip { after } = self.fault
            && issued_ab >= after as i64
        {
            return None;
        }
        if let Fault::RefBurst { at, extra } = self.fault
            && !self.burst_done
            && issued_ab >= at as i64
            && self.cfg.refresh == RefreshMode::AllBank
        {
            self.burst_done = true;
            self.force_refabs = extra;
        }
        let debt = self.debt(now);
        match self.cfg.refresh {
            RefreshMode::AllBank => {
                let idle = self.queues.iter().all(|q| q.is_empty());
                let urgent = debt >= 8 * self.cfg.max_postpone.max(1) as i64;
                if !self.ref_pending && (self.force_refabs > 0 || (debt >= 8 && (urgent || idle))) {
                    self.ref_pending = true;
                }
                if !self.ref_pending {
                    return None;
                }
                let open: Vec<usize> = (0..8).filter(|&b| self.banks[b].open.is_some()).collect();
                if self.fault == Fault::RefOpen && !self.fault_done {
                    let c = Cmd::RefAb;
                    return self.legal(&c, now).then_some(c);
                }
                if open.len() >= 2 && self.legal(&Cmd::PreAb, now) {
                    return Some(Cmd::PreAb);
                }
                for b in open.iter().copied() {
                    if self.legal(&Cmd::Pre(b), now) {
                        return Some(Cmd::Pre(b));
                    }
                }
                if open.is_empty() && self.legal(&Cmd::RefAb, now) {
                    return Some(Cmd::RefAb);
                }
                None
            }
            RefreshMode::PerBank => {
                if self.pb_left == 0 && debt >= self.cfg.pb_batch {
                    self.pb_left = self.cfg.pb_batch;
                }
                if self.pb_left == 0 {
                    return None;
                }
                let b = self.pb_repeat.unwrap_or(self.pb_next);
                if self.banks[b].open.is_some() {
                    let c = Cmd::Pre(b);
                    return self.legal(&c, now).then_some(c);
                }
                let c = Cmd::RefPb(b);
                self.legal(&c, now).then_some(c)
            }
        }
    }

    /// Is the bank held back from new activations by a refresh in progress?
    fn act_blocked(&self, b: usize) -> bool {
        match self.cfg.refresh {
            RefreshMode::AllBank => self.ref_pending,
            RefreshMode::PerBank => self.pb_left > 0 && self.pb_repeat.unwrap_or(self.pb_next) == b,
        }
    }

    // ---- scheduling
    fn pick(&mut self, now: i64) -> Option<Cmd> {
        if !self.fault_done && matches!(self.fault, Fault::ActGap | Fault::MrwGap) {
            let c = if self.fault == Fault::ActGap { Cmd::BadAct } else { Cmd::BadMrw };
            if self.legal(&c, now) {
                return Some(c);
            }
        }
        // Short(Tras) stimulus: tRAS only binds when a PRE follows an ACT with no column command in between (a column pushes the PRE out by tRTP / tWR past
        // tRAS), which depends on the row sequence at the slower rates. So the first few ACTs are followed by a forced PRE at the earliest instant the shortened
        // tRAS allows (tRAS - 1 clock after the ACT): everything else waits for it, so nothing else can delay the PRE past the violation.
        if self.fault == Fault::Short(Lim::Tras)
            && self.tras_probes < 4
            && let Some(b) = (0..8).find(|&b| self.banks[b].open.is_some() && self.banks[b].pre_ok_rd == NONE && self.banks[b].pre_ok_wr == NONE)
        {
            let c = Cmd::Pre(b);
            if self.legal(&c, now) {
                self.tras_probes += 1;
                return Some(c);
            }
            return None;
        }
        if let Some(c) = self.refresh_cmd(now) {
            return Some(c);
        }
        // column commands: row hits, same direction as the previous one first, then the oldest
        let mut best: Option<(bool, u64, Cmd)> = None;
        for b in 0..8 {
            let Some(&(seq, r)) = self.queues[b].front() else { continue };
            if self.banks[b].open == Some(r.row) {
                let ap = self.cfg.page == Page::AutoPre && !self.queues[b].iter().skip(1).any(|(_, x)| x.row == r.row);
                let mut c = Cmd::Col { b, write: r.write, ap };
                if self.fault == Fault::RdClosed && !self.fault_done && !r.write {
                    continue;
                }
                if !self.legal(&c, now) {
                    continue;
                }
                if let Cmd::Col { ap: a, .. } = &mut c {
                    *a = ap;
                }
                let same = r.write == self.last_dir_write;
                let key = (!same, seq);
                if best.as_ref().is_none_or(|x| key < (x.0, x.1)) {
                    best = Some((key.0, key.1, c));
                }
            }
        }
        if let Some((_, _, c)) = best {
            return Some(c);
        }
        // RdClosed fault: read the first closed bank's head once (a bank with a queued read whose row is not open)
        if self.fault == Fault::RdClosed && !self.fault_done {
            for b in 0..8 {
                if self.banks[b].open.is_none()
                    && self.queues[b].front().is_some_and(|(_, r)| !r.write)
                    && self.legal(&Cmd::Col { b, write: false, ap: false }, now)
                    && self.banks[b].t_act + self.p.trcd_ps <= now * self.tck()
                {
                    return Some(Cmd::Col { b, write: false, ap: false });
                }
            }
        }
        // ACT of the oldest request to a closed bank
        let mut best_act: Option<(u64, Cmd)> = None;
        for b in 0..8 {
            if self.banks[b].open.is_some() || self.act_blocked(b) {
                continue;
            }
            let Some(&(seq, r)) = self.queues[b].front() else { continue };
            let c = Cmd::Act(b, r.row);
            if self.legal(&c, now) && best_act.as_ref().is_none_or(|x| seq < x.0) {
                best_act = Some((seq, c));
            }
        }
        if let Some((_, c)) = best_act {
            return Some(c);
        }
        // ActOpen fault: the first ACT to an open bank whose head wants another row
        if self.fault == Fault::ActOpen && !self.fault_done {
            for b in 0..8 {
                if let (Some(open), Some(&(_, r))) = (self.banks[b].open, self.queues[b].front())
                    && open != r.row
                    && self.legal(&Cmd::Act(b, r.row), now)
                    && self.banks[b].t_act + self.p.tras_ps + self.p.trp_pb_ps <= now * self.tck()
                {
                    return Some(Cmd::Act(b, r.row));
                }
            }
        }
        // PRE of a bank whose head misses, or that has been idle for a while
        for b in 0..8 {
            if self.banks[b].open.is_none() {
                continue;
            }
            let miss = self.queues[b].front().is_some_and(|(_, r)| Some(r.row) != self.banks[b].open);
            let idle = self.queues[b].is_empty() && now - self.banks[b].last_use > self.cfg.close_after;
            if (miss || idle) && self.legal(&Cmd::Pre(b), now) {
                return Some(Cmd::Pre(b));
            }
        }
        None
    }

    /// Encode, schedule the cycles and update the shadow state.
    fn issue(&mut self, c: Cmd, now: i64) -> Cycle {
        let tck = self.tck();
        let seq: Seq = match c {
            Cmd::Act(b, row) => cmd::act(b as u32, row),
            Cmd::Pre(b) => cmd::pre(b as u32),
            Cmd::PreAb => cmd::prea(),
            Cmd::Col { b, write, ap } => {
                let r = self.queues[b].front().map(|x| x.1);
                let col = match (r, self.fault == Fault::RdClosed && !self.fault_done) {
                    (Some(r), _) => (r.col as u32) * 16,
                    _ => 0,
                };
                if write { cmd::wr(b as u32, col, false, ap) } else { cmd::rd(b as u32, col, false, ap) }
            }
            Cmd::RefAb => cmd::refab(),
            Cmd::RefPb(b) => cmd::refpb(b as u32),
            Cmd::BadAct => {
                let mut s = cmd::act(7, 0);
                s.insert(2, (false, 0));
                s
            }
            Cmd::BadMrw => {
                let mut s = cmd::mrw(1, self.p.mrs[0].1 as u32);
                s.insert(2, (false, 0));
                s
            }
        };
        let len = seq.len() as i64;
        let stamp = (now + len - 1) * tck;
        let mut col = None;
        match c {
            Cmd::BadAct | Cmd::BadMrw => self.fault_done = true,
            Cmd::Act(b, row) => {
                let bk = &mut self.banks[b];
                bk.open = Some(row);
                bk.t_act = stamp;
                bk.ap_busy = false;
                bk.pre_ok_rd = NONE;
                bk.pre_ok_wr = NONE;
                bk.last_use = now;
                self.act_log.push_back(stamp);
                if self.act_log.len() > 4 {
                    self.act_log.pop_front();
                }
                self.stats.acts += 1;
                if self.fault == Fault::ActOpen && self.banks[b].open.is_some() {
                    // (the bank was open before this ACT only in the fault case: handled by the caller's choice of command)
                }
            }
            Cmd::Pre(b) => {
                let bk = &mut self.banks[b];
                bk.open = None;
                bk.t_pre = stamp;
                bk.pre_all = false;
                self.last_pre = stamp;
                self.stats.pres += 1;
            }
            Cmd::PreAb => {
                for bk in self.banks.iter_mut() {
                    if bk.open.is_some() {
                        bk.open = None;
                        bk.t_pre = stamp;
                        bk.pre_all = true;
                    }
                }
                self.last_pre = stamp;
                self.stats.preabs += 1;
            }
            Cmd::Col { b, write, ap } => {
                let faulty_closed = self.banks[b].open.is_none();
                let (_, r) = self.queues[b].pop_front().expect("column command without a request");
                self.last_dir_write = write;
                let p = self.p.clone();
                self.ccd_ready = stamp + p.tccd * tck - self.sub(Lim::Tccd);
                let data_end = stamp + (p.wl + 1 + 8) * tck;
                let (s_wr, s_rtp, s_wtr) = (self.sub(Lim::Twr), self.sub(Lim::Trtp), self.sub(Lim::Twtr));
                let bk = &mut self.banks[b];
                bk.last_use = now;
                if write {
                    bk.pre_ok_wr = data_end + p.twr_ps - s_wr;
                    self.rd_ready = data_end + p.twtr_ps - s_wtr;
                    self.wr_ready = NONE;
                    col = Some(ColEv { write: true, data: r.data });
                    self.stats.writes += 1;
                    self.resp.push_back(Response { id: r.id, write: true, data: r.data, at: now });
                } else {
                    bk.pre_ok_rd = stamp + p.trtp_ps - s_rtp;
                    self.wr_ready = stamp + (p.trtw - if self.fault == Fault::Short(Lim::Trtw) { 1 } else { 0 }) * tck;
                    col = Some(ColEv { write: false, data: [0; 16] });
                    self.rd_ids.push_back(r.id);
                    self.stats.reads += 1;
                }
                if ap && !faulty_closed {
                    // set_ap of the device: the precharge starts when nRTP / nWR has elapsed and tRAS is met; the bank is ready tRPpb later
                    let bk = &mut self.banks[b];
                    let after = if write { data_end + p.nwr * tck } else { stamp + p.nrtp * tck };
                    let pre_start = after.max(bk.t_act + p.tras_ps);
                    bk.open = None;
                    bk.ap_busy = true;
                    bk.ap_ready = pre_start + p.trp_pb_ps;
                    bk.t_pre = pre_start;
                    bk.pre_all = false;
                    self.stats.aps += 1;
                }
                if self.fault == Fault::RdClosed && faulty_closed && !write {
                    self.fault_done = true;
                }
            }
            Cmd::RefAb => {
                self.last_refab = stamp;
                self.ref_pending = false;
                self.ref_units += 8;
                self.stats.refabs += 1;
                if self.fault == Fault::RefOpen {
                    self.fault_done = true;
                }
                if self.force_refabs > 0 {
                    self.force_refabs -= 1;
                    if self.force_refabs > 0 {
                        self.ref_pending = true;
                    }
                }
            }
            Cmd::RefPb(b) => {
                self.banks[b].ref_t = stamp;
                self.last_refpb = stamp;
                self.last_refpb_bank = b as i64;
                self.act_log.push_back(stamp);
                if self.act_log.len() > 4 {
                    self.act_log.pop_front();
                }
                self.ref_units += 1;
                self.stats.refpbs += 1;
                if self.fault == Fault::PbRepeat && !self.fault_done {
                    if self.pb_repeat.is_none() {
                        self.pb_repeat = Some(b);
                        self.pb_left += 1;
                    } else {
                        self.pb_repeat = None;
                        self.fault_done = true;
                        self.pb_next = (b + 1) % 8;
                        self.pb_left -= 1;
                    }
                } else {
                    self.pb_next = (b + 1) % 8;
                    self.pb_left -= 1;
                }
            }
        }
        let n = seq.len();
        for (i, &(cs, ca)) in seq.iter().enumerate() {
            self.pend.push_back(Cycle { reset_n: true, cke: true, cs, ca, col: if i + 1 == n { col } else { None } });
        }
        self.pend.pop_front().unwrap()
    }

    fn idle_cycle(&self, now: i64) -> Cycle {
        Cycle { reset_n: now >= self.c_rst, cke: now >= self.c_cke, cs: false, ca: 0, col: None }
    }

    fn step_init(&mut self, now: i64) -> Option<Cycle> {
        let tck = self.tck();
        let len = match self.init_q.front()? {
            Init::Mrw(..) => 4,
            _ => 2,
        };
        if (now + len - 1) * tck < self.init_floor {
            return None;
        }
        let p = self.p.clone();
        let q = self.init_q.pop_front().unwrap();
        let (seq, floor_after) = match q {
            Init::Mrw(ma, op) => {
                let next_is_mrw = matches!(self.init_q.front(), Some(Init::Mrw(..)));
                self.stats.mode_cmds += 1;
                let gap = if next_is_mrw { p.tmrw_ps - self.sub(Lim::Tmrw) } else { p.tmrd_ps - self.sub(Lim::Tmrd) };
                (cmd::mrw(ma as u32, op as u32), gap)
            }
            Init::ZqStart => {
                self.stats.zq_starts += 1;
                (cmd::mpc(cmd::MPC_ZQ_START), p.tzqcal_ps - self.sub(Lim::Tzqcal))
            }
            Init::ZqLatch => {
                self.stats.zq_latches += 1;
                (cmd::mpc(cmd::MPC_ZQ_LATCH), p.tzqlat_ps - self.sub(Lim::Tzqlat))
            }
        };
        let stamp = (now + seq.len() as i64 - 1) * tck;
        // a command's gate (tMRD, tMRW, tZQCAL, tZQLAT) runs from its stamp to the stamp of the next command
        match q {
            Init::ZqLatch => self.gate_floor = stamp + floor_after,
            _ => self.init_floor = stamp + floor_after,
        }
        if self.init_q.is_empty() {
            self.init_done = true;
        }
        for &(cs, ca) in &seq {
            self.pend.push_back(Cycle { reset_n: true, cke: true, cs, ca, col: None });
        }
        self.pend.pop_front()
    }

    /// Join a DFI link (ratio and the PHY's write / read latencies, `LinkCfg` of `dfi_phy::lpddr4::Lpddr4Phy::link`); [`Lpddr4Mc::step_dfi`] then drives it.
    pub fn set_link(&mut self, link: &LinkCfg) {
        self.dfi.r = link.cmd_ratio.phases();
        self.dfi.tphy_wrlat = link.timing.tphy_wrlat as i64;
        self.dfi.trddata_en = link.timing.trddata_en as i64;
    }

    /// One DFI clock (`r` memory clocks) of the controller: `phy` is what the PHY drove in the previous DFI clock. The controller waits for `dfi_init_complete`
    /// (holding `dfi_init_start`, DFI 4.0 s4.1), then runs its own reset / CKE / mode register initialization through `dfi_reset_n` and `dfi_cke`; every memory clock it
    /// emits goes to its command phase, and the data of a column command to the data enables `tphy_wrlat` / `trddata_en` data clocks after the 4th clock of the
    /// command (the reference of 4.0 s4.5.1). Read words come back in order, up to `r` per clock from the word pointer (rolling order, 4.0 s4.9.4), eight to a read.
    /// A PHY initiated update request (`dfi_phyupd_req`) is acknowledged once the commands and data enables already scheduled have gone out; the controller issues
    /// nothing new from the request until the acknowledge drops.
    pub fn step_dfi(&mut self, phy: &DfiOut) -> DfiIn {
        let r = self.dfi.r;
        let n = self.dfi.n;
        let mut out = DfiIn::default();
        let code = if r == 1 { dfi::Ratio::R1 } else { dfi::Ratio::R2 }.code();
        out.mc.cmd_freq_ratio = code;
        out.mc.data_freq_ratio = code;
        if phy.phy.init_complete {
            self.dfi.init_seen = true;
        }
        out.mc.init_start = !self.dfi.init_seen;
        let nvalid = phy.phy.rddata_valid[..r].iter().filter(|&&v| v).count();
        for i in 0..nvalid {
            let w = phy.rddata[(self.dfi.rd_ptr + i) % r];
            self.dfi.rd_words.push(w);
            if self.dfi.rd_words.len() == 8 {
                let mut d = [0u16; 16];
                for (k, x) in self.dfi.rd_words.drain(..).enumerate() {
                    d[2 * k] = x[0];
                    d[2 * k + 1] = x[1];
                }
                self.read_return(d);
            }
        }
        self.dfi.rd_ptr = (self.dfi.rd_ptr + nvalid) % r;
        if phy.phy.phyupd_req {
            self.dfi.pu_ack = self.dfi.pu_ack || (self.pend.is_empty() && self.dfi.slots.is_empty());
        } else {
            self.dfi.pu_ack = false;
        }
        out.mc.phyupd_ack = self.dfi.pu_ack;
        let blocked = self.dfi.pu_ack || phy.phy.phyupd_req;
        for p in 0..r {
            let m = n * r as i64 + p as i64;
            let c = if self.dfi.init_seen && (!blocked || !self.pend.is_empty()) {
                self.step()
            } else {
                if self.dfi.init_seen {
                    // blocked by a PHY update: no command, but the scheduler's clock (refresh debt, tREFI) keeps running with real time
                    self.n += 1;
                }
                Cycle { reset_n: self.dfi.last.0, cke: self.dfi.last.1, cs: false, ca: 0, col: None }
            };
            self.dfi.last = (c.reset_n, c.cke);
            out.mc.reset_n[p] = c.reset_n;
            out.mc.cke[p] = c.cke;
            out.mc.cmd[p].cs = c.cs as u32;
            out.mc.cmd[p].cmdaddr = c.ca as u32;
            if let Some(ColEv { write, data }) = c.col {
                for j in 0..8usize {
                    if write {
                        let s = self.dfi.slots.entry(m + self.dfi.tphy_wrlat + j as i64).or_default();
                        s.wren = true;
                        s.wrdata = [data[2 * j], data[2 * j + 1]];
                    } else {
                        self.dfi.slots.entry(m + self.dfi.trddata_en + j as i64).or_default().rden = true;
                    }
                }
            }
        }
        for q in 0..r {
            let s = self.dfi.slots.remove(&(n * r as i64 + q as i64)).unwrap_or_default();
            let d = &mut out.mc.data[q];
            d.wrdata_en = s.wren;
            d.wrdata_cs = s.wren as u32;
            d.rddata_en = s.rden;
            d.rddata_cs = s.rden as u32;
            out.wrdata[q] = s.wrdata;
        }
        self.dfi.n += 1;
        out
    }

    /// The scheduler's clock in memory clocks (the next `step` is clock `mem_clock()`); it must advance with real time, also while a PHY update blocks the command bus.
    pub fn mem_clock(&self) -> i64 {
        self.n
    }

    pub fn step(&mut self) -> Cycle {
        let now = self.n;
        self.n += 1;
        if let Some(c) = self.pend.pop_front() {
            return c;
        }
        if now < self.c_init {
            return self.idle_cycle(now);
        }
        if !self.init_q.is_empty() {
            return self.step_init(now).unwrap_or_else(|| self.idle_cycle(now));
        }
        if self.rfu_pending && now * self.tck() >= self.gate_floor {
            self.rfu_pending = false;
            let seq = cmd::rfu();
            for &(cs, ca) in &seq {
                self.pend.push_back(Cycle { reset_n: true, cke: true, cs, ca, col: None });
            }
            return self.pend.pop_front().unwrap();
        }
        if let Some(c) = self.pick(now) {
            return self.issue(c, now);
        }
        self.idle_cycle(now)
    }
}
