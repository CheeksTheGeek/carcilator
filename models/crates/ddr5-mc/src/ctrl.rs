// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DDR5 controller. One call of [`Ddr5Mc::step`] is one DFI clock = two memory clocks (command phase `p` of DFI clock `n` is memory clock
//! `2n + p`, data phase `q` is data clock `2n + q`; DFI 6.0.1 s2.1, ratio 1:2). A two-cycle command (ACT, RD, WR, MRW, MRR) takes two
//! consecutive memory clocks, chip select in the first (1N mode, JESD79-5 4.1 Table 241); a one-cycle command also holds the bus for two clocks
//! (the DFI checker rule DFI6-CA-1 and the PHY pair a command with the clock after its chip select).
//!
//! Scheduling: every command has an `e_*` function that returns the earliest memory clock at which ALL the limits of JESD79-5 allow it, from a
//! shadow of the bank, bank group and refresh state kept by the controller (never read from the device). Each clock the controller picks, among
//! the commands that are legal now, by priority: refresh draining first, then column commands (preferring the direction of the last column
//! command, then a different bank group, then the oldest request), then ACT (a different bank group from the last ACT first), then PRE.
//! Requests of one bank are served in order, so a read can never pass an older write of the same address.

use std::collections::VecDeque;

use ddr5::command::{BankAddr, enc_act, enc_mpc, enc_mrr, enc_mrw, enc_preab, enc_prepb, enc_presb, enc_rd, enc_refab, enc_refsb, enc_rfmab, enc_rfmsb, enc_wr, mpc};
use ddr5::{Config, Width};
use dfi::LinkCfg;
use dfi_phy::{DfiIn, DfiOut};

use crate::fault::{Fault, Lim};
use crate::params::{BURST_CLOCKS, MR8_VALUE, Params};

const NONE: i64 = -(1 << 40);
/// UIs of one BL16 burst (16 beats of up to 16 bits).
pub const BURST_UIS: usize = 16;

/// Refresh scheme (JESD79-5 4.13): all-bank refresh in normal mode, or same-bank refresh, which needs fine granularity refresh mode (MR4 OP[4] = 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefreshMode {
    AllBank,
    SameBank,
}

#[derive(Clone, Copy, Debug)]
pub struct McConfig {
    pub cfg: Config,
    pub refresh: RefreshMode,
    /// Refreshes the controller may postpone behind demand traffic (JESD79-5 4.13: up to 4 may be postponed; the default keeps a margin).
    pub max_postpone: u32,
    /// Requests per bank queue.
    pub queue_depth: usize,
    /// A row is closed after it has been open this many tREFI1 (the device limit is 5, tRAS(max)).
    pub max_open_trefi: i64,
    /// Refresh management (JESD79-5 4.41): track the rolling accumulated ACT count (RAA) of every bank and issue RFM before it passes RAAMMT.
    /// The thresholds are the device's defaults (MR58 = 0x69, MR59 = 0: RAAIMT 32 / 16 in fine granularity mode, RAAMMT 96, a REF decrements by
    /// RAAIMT; "defined here": a controller on real silicon reads MR58 / MR59 by MRR).
    pub rfm: bool,
    pub fault: Fault,
}

impl McConfig {
    pub fn new(cfg: Config) -> McConfig {
        McConfig { cfg, refresh: RefreshMode::AllBank, max_postpone: 2, queue_depth: 8, max_open_trefi: 2, rfm: true, fault: Fault::None }
    }
}

/// One burst (BL16) request of the native user interface.
#[derive(Clone, Copy, Debug)]
pub struct Request {
    pub id: u32,
    pub write: bool,
    pub bg: u8,
    pub ba: u8,
    pub row: u32,
    /// Column in beats, a multiple of 16.
    pub col: u32,
    /// Write data: the 16 UIs of the burst (the PHY drives `u16` per UI; an x8 device uses the low 8 bits).
    pub data: [u16; BURST_UIS],
}

#[derive(Clone, Copy, Debug)]
pub struct Response {
    pub id: u32,
    pub write: bool,
    /// Read data (zero for a write acknowledge).
    pub data: [u16; BURST_UIS],
    /// Memory clock the response was produced at.
    pub at: i64,
}

/// A flat burst address to (bank group, bank address, row, column): bank group in the lowest bits (consecutive bursts alternate bank groups, so
/// streams run at tCCD_S), then the column burst, the bank address, the row.
#[derive(Clone, Copy, Debug)]
pub struct AddrMap {
    pub bank_groups: u32,
    pub banks_per_group: u32,
    pub bursts_per_row: u32,
    pub rows: u32,
}

impl AddrMap {
    pub fn new(cfg: &Config) -> AddrMap {
        let g = cfg.geometry();
        AddrMap { bank_groups: g.bank_groups, banks_per_group: g.banks_per_group, bursts_per_row: g.cols / 16, rows: 1 << g.row_bits }
    }
    pub fn capacity_bursts(&self) -> u64 {
        self.bank_groups as u64 * self.banks_per_group as u64 * self.bursts_per_row as u64 * self.rows as u64
    }
    /// `burst` modulo the capacity.
    pub fn decode(&self, burst: u64) -> (u8, u8, u32, u32) {
        let mut a = burst % self.capacity_bursts();
        let bg = (a % self.bank_groups as u64) as u8;
        a /= self.bank_groups as u64;
        let cb = (a % self.bursts_per_row as u64) as u32;
        a /= self.bursts_per_row as u64;
        let ba = (a % self.banks_per_group as u64) as u8;
        a /= self.banks_per_group as u64;
        (bg, ba, a as u32, cb * 16)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Stats {
    pub acts: u64,
    pub reads: u64,
    pub writes: u64,
    pub pres: u64,
    pub preabs: u64,
    pub presbs: u64,
    pub refabs: u64,
    pub refsbs: u64,
    pub rfmabs: u64,
    pub rfmsbs: u64,
    pub mode_cmds: u64,
}

#[derive(Clone, Copy)]
struct Bank {
    open: Option<u32>,
    t_act: i64,
    t_pre: i64,
    t_rd: i64,
    t_wr_end: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cmd {
    Act(usize, u32),
    Col(usize),
    Pre(usize),
    PreAb,
    PreSb(u8),
    RefAb,
    RefSb(u8),
    RfmAb,
    RfmSb(u8),
}

#[derive(Clone, Copy, Default)]
struct Slot {
    wren: bool,
    wrdata: [u16; 2],
    rden: bool,
}

#[derive(Clone, Copy)]
enum InitStep {
    Mrw(u8, u8),
    Mpc(u8),
    Mrr(u8),
}

struct Queued {
    req: Request,
    seq: u64,
}

pub struct Ddr5Mc {
    mc: McConfig,
    pub p: Params,
    cmd_code: u8,
    data_code: u8,
    n: u64,
    banks: Vec<Bank>,
    queues: Vec<VecDeque<Queued>>,
    seq: u64,
    // shadow of the device's command history
    /// Per bank group: the clock of the last read, and of the last write with the clock its data ends (JESD79-5 Tables 255 to 257 relate every two column
    /// commands of a bank group, not only neighbours).
    last_rd: Vec<Option<i64>>,
    last_wr: Vec<Option<(i64, i64)>>,
    last_act_bg: Vec<i64>,
    last_act_bg_idx: Option<u8>,
    faw: VecDeque<i64>,
    last_pre_any: i64,
    last_refab: i64,
    refab_busy: i64,
    last_refsb: Vec<i64>,
    /// The last same-bank command of this bank address was an RFMsb (the device then reports tRFM, not tRFCsb).
    refsb_rfm: Vec<bool>,
    refsb_any: i64,
    last_col_write: Option<bool>,
    last_col_bg: Option<u8>,
    // refresh
    next_tick: i64,
    period: i64,
    debt: u32,
    latched: bool,
    refs_done: u32,
    rr_ba: u8,
    // refresh management
    raa: Vec<u32>,
    raa_imt: u32,
    raa_mmt: u32,
    rfm_latched: bool,
    rfm_ba: u8,
    // data
    slots: VecDeque<Slot>,
    slot_base: i64,
    cmd2: Option<u16>,
    inflight: VecDeque<(u32, Vec<[u16; 2]>)>,
    responses: VecDeque<Response>,
    // init
    init_seen: bool,
    init_seen_at: u64,
    init_steps: VecDeque<InitStep>,
    init_next: i64,
    pub init_done: bool,
    // phy update
    pu_ack: bool,
    pu_since: Option<u64>,
    pub stats: Stats,
    now: i64,
    /// Every command issued, with its memory clock, when `Some` (set it to `Some(Vec::new())` to record).
    pub trace: Option<Vec<(i64, String)>>,
}

impl Ddr5Mc {
    pub fn new(mc: McConfig, link: &LinkCfg) -> Ddr5Mc {
        let p = Params::new(mc.cfg, link);
        let nb = (p.bank_groups * p.banks_per_group) as usize;
        let bank = Bank { open: None, t_act: NONE, t_pre: NONE, t_rd: NONE, t_wr_end: NONE };
        let fgr = mc.refresh == RefreshMode::SameBank;
        let mut steps = VecDeque::new();
        steps.push_back(InitStep::Mrw(0, p.mr0_value));
        steps.push_back(InitStep::Mrw(6, p.mr6_value()));
        steps.push_back(InitStep::Mrw(8, MR8_VALUE));
        steps.push_back(InitStep::Mrw(13, p.mr13_code));
        steps.push_back(InitStep::Mrw(4, if fgr { 0x11 } else { 0x01 }));
        steps.push_back(InitStep::Mpc(mpc::ZQ_START));
        steps.push_back(InitStep::Mpc(mpc::ZQ_LATCH));
        steps.push_back(InitStep::Mpc(mpc::DLL_RESET));
        steps.push_back(InitStep::Mrr(8));
        let period = if fgr { p.trefi2 / p.banks_per_group as i64 } else { p.trefi1 };
        Ddr5Mc {
            mc,
            cmd_code: link.cmd_ratio.code(),
            data_code: link.data_ratio.code(),
            n: 0,
            banks: vec![bank; nb],
            queues: (0..nb).map(|_| VecDeque::new()).collect(),
            seq: 0,
            last_rd: vec![None; p.bank_groups as usize],
            last_wr: vec![None; p.bank_groups as usize],
            last_act_bg: vec![NONE; p.bank_groups as usize],
            last_act_bg_idx: None,
            faw: VecDeque::new(),
            last_pre_any: NONE,
            last_refab: NONE,
            refab_busy: 0,
            last_refsb: vec![NONE; p.banks_per_group as usize],
            refsb_rfm: vec![false; p.banks_per_group as usize],
            refsb_any: NONE,
            last_col_write: None,
            last_col_bg: None,
            next_tick: 0,
            period,
            debt: 0,
            latched: false,
            refs_done: 0,
            rr_ba: 0,
            raa: vec![0; nb],
            raa_imt: if fgr { 16 } else { 32 },
            raa_mmt: 96,
            rfm_latched: false,
            rfm_ba: 0,
            slots: VecDeque::new(),
            slot_base: 0,
            cmd2: None,
            inflight: VecDeque::new(),
            responses: VecDeque::new(),
            init_seen: false,
            init_seen_at: 0,
            init_steps: steps,
            init_next: NONE,
            init_done: false,
            pu_ack: false,
            pu_since: None,
            stats: Stats::default(),
            now: 0,
            trace: None,
            p,
        }
    }

    pub fn config(&self) -> &McConfig {
        &self.mc
    }
    /// The memory clock being processed (the first clock of the last `step`).
    pub fn now(&self) -> i64 {
        self.now
    }
    pub fn refreshes_issued(&self) -> u32 {
        self.refs_done
    }
    /// No queued request, no read in flight, no data window scheduled.
    pub fn idle(&self) -> bool {
        self.queues.iter().all(|q| q.is_empty()) && self.inflight.is_empty() && self.slots.iter().all(|s| !s.wren && !s.rden) && self.cmd2.is_none()
    }
    pub fn queued(&self) -> usize {
        self.queues.iter().map(|q| q.len()).sum()
    }

    fn bank_idx(&self, bg: u8, ba: u8) -> usize {
        bg as usize * self.p.banks_per_group as usize + ba as usize
    }
    fn bank_addr(&self, bi: usize) -> BankAddr {
        BankAddr { bg: (bi / self.p.banks_per_group as usize) as u8, ba: (bi % self.p.banks_per_group as usize) as u8 }
    }

    /// Offer a request to the user interface. `Err` returns it when the bank's queue is full (back pressure) or the address is out of range.
    pub fn submit(&mut self, r: Request) -> Result<(), Request> {
        let g = self.mc.cfg.geometry();
        if r.bg as u32 >= g.bank_groups || r.ba as u32 >= g.banks_per_group || r.row >= (1 << g.row_bits) || r.col >= g.cols || !r.col.is_multiple_of(16) {
            return Err(r);
        }
        let bi = self.bank_idx(r.bg, r.ba);
        if self.queues[bi].len() >= self.mc.queue_depth {
            return Err(r);
        }
        self.seq += 1;
        self.queues[bi].push_back(Queued { req: r, seq: self.seq });
        Ok(())
    }

    pub fn pop_response(&mut self) -> Option<Response> {
        self.responses.pop_front()
    }

    // ------------------------------------------------------------------ limits (with the fault knob)
    fn lim(&self, l: Lim) -> i64 {
        let p = &self.p;
        let base = match l {
            Lim::Trcd => p.trcd,
            Lim::Trp => p.trp,
            Lim::Tras => p.tras,
            Lim::TrrdS => p.trrd_s,
            Lim::TrrdL => p.trrd_l,
            Lim::Tfaw => p.tfaw,
            Lim::TccdS => p.tccd_s,
            Lim::TccdL => p.tccd_l,
            Lim::TccdLWr => p.tccd_l_wr,
            Lim::TwtrS => p.twtr_s,
            Lim::TwtrL => p.twtr_l,
            Lim::Trtw => p.trtw(),
            Lim::Trtp => p.nrtp,
            Lim::Twr => p.nwr,
            Lim::Tppd => p.tppd,
            Lim::Trfc => {
                if self.mc.refresh == RefreshMode::SameBank {
                    p.trfc2
                } else {
                    p.trfc1
                }
            }
            Lim::Trfcsb => p.trfcsb,
            Lim::Trefsbrd => p.trefsbrd,
        };
        match self.mc.fault {
            Fault::Short(x) if x == l => base - 1,
            Fault::BgConfuse(x) if x == l => match l {
                Lim::TccdL | Lim::TccdLWr => p.tccd_s,
                Lim::TrrdL => p.trrd_s,
                Lim::TwtrL => p.twtr_s,
                _ => base,
            },
            _ => base,
        }
    }

    /// tRFCsb after the last same-bank command of bank address `ba`: the fault knob changes it for a REFsb only (an RFMsb has its own rule).
    fn trfcsb_of(&self, ba: usize) -> i64 {
        if self.refsb_rfm[ba] { self.p.trfcsb } else { self.lim(Lim::Trfcsb) }
    }

    // ------------------------------------------------------------------ earliest legal clock of each command
    fn e_act(&self, bi: usize) -> i64 {
        let b = &self.banks[bi];
        let ba = bi % self.p.banks_per_group as usize;
        let bg = bi / self.p.banks_per_group as usize;
        let mut t = (b.t_act + self.p.trc).max(b.t_pre + self.lim(Lim::Trp));
        for (g, &la) in self.last_act_bg.iter().enumerate() {
            t = t.max(la + if g == bg { self.lim(Lim::TrrdL) } else { self.lim(Lim::TrrdS) });
        }
        if self.faw.len() >= 4 {
            t = t.max(self.faw[self.faw.len() - 4] + self.lim(Lim::Tfaw));
        }
        t = t.max(self.last_refab + self.refab_busy);
        t = t.max(self.last_refsb[ba] + self.trfcsb_of(ba));
        t.max(self.refsb_any + self.lim(Lim::Trefsbrd))
    }

    fn e_col(&self, bi: usize, write: bool) -> i64 {
        let b = &self.banks[bi];
        let bg = (bi / self.p.banks_per_group as usize) as u8;
        let mut t = b.t_act + self.lim(Lim::Trcd);
        if write {
            for (g, w) in self.last_wr.iter().enumerate() {
                if let Some((tw, _)) = *w {
                    t = t.max(tw + if g as u8 == bg { self.lim(Lim::TccdLWr) } else { self.lim(Lim::TccdS) });
                }
            }
            for tr in self.last_rd.iter().flatten() {
                t = t.max(tr + self.lim(Lim::Trtw));
            }
        } else {
            for (g, r) in self.last_rd.iter().enumerate() {
                if let Some(tr) = *r {
                    t = t.max(tr + if g as u8 == bg { self.lim(Lim::TccdL) } else { self.lim(Lim::TccdS) });
                }
            }
            for (g, w) in self.last_wr.iter().enumerate() {
                if let Some((_, wend)) = *w {
                    t = t.max(wend + if g as u8 == bg { self.lim(Lim::TwtrL) } else { self.lim(Lim::TwtrS) });
                }
            }
        }
        t
    }

    fn e_pre(&self, bi: usize) -> i64 {
        let b = &self.banks[bi];
        (b.t_act + self.lim(Lim::Tras)).max(b.t_rd + self.lim(Lim::Trtp)).max(b.t_wr_end + self.lim(Lim::Twr)).max(self.last_pre_any + self.lim(Lim::Tppd))
    }

    fn e_refab(&self) -> i64 {
        let tp = self.banks.iter().map(|b| b.t_pre).max().unwrap_or(NONE).max(self.last_pre_any);
        (tp + self.lim(Lim::Trp)).max(self.last_refab + self.refab_busy).max(self.refsb_any + self.lim(Lim::Trfcsb))
    }

    fn e_refsb(&self, ba: u8) -> i64 {
        let mut tp = NONE;
        for g in 0..self.p.bank_groups as usize {
            tp = tp.max(self.banks[g * self.p.banks_per_group as usize + ba as usize].t_pre);
        }
        (tp + self.lim(Lim::Trp))
            .max(self.last_refab + self.refab_busy)
            .max(self.last_refsb[ba as usize] + self.trfcsb_of(ba as usize))
            .max(self.refsb_any + self.lim(Lim::Trefsbrd))
    }

    // ------------------------------------------------------------------ refresh manager
    fn refresh_tick(&mut self, m: i64) {
        while m >= self.next_tick {
            self.debt += 1;
            self.next_tick += self.period;
        }
        if self.latched {
            return;
        }
        if let Fault::RefSkip { after } = self.mc.fault
            && self.refs_done >= after
        {
            return;
        }
        if self.debt >= 1 && (self.debt > self.mc.max_postpone || self.queued() == 0) {
            self.latched = true;
        }
    }

    fn rfm_tick(&mut self) {
        if !self.mc.rfm || self.rfm_latched {
            return;
        }
        let bpg = self.p.banks_per_group as usize;
        if let Some((bi, _)) = self.raa.iter().enumerate().filter(|&(_, &c)| c >= self.raa_imt).max_by_key(|&(_, &c)| c) {
            self.rfm_latched = true;
            self.rfm_ba = (bi % bpg) as u8;
        }
    }

    fn raa_sub(&mut self, ba: Option<u8>, dec: u32) {
        let bpg = self.p.banks_per_group as usize;
        for (i, c) in self.raa.iter_mut().enumerate() {
            if ba.is_none_or(|b| i % bpg == b as usize) {
                *c = c.saturating_sub(dec);
            }
        }
    }

    fn open_in_ba(&self, ba: u8) -> bool {
        (0..self.p.bank_groups as usize).any(|g| self.banks[g * self.p.banks_per_group as usize + ba as usize].open.is_some())
    }

    fn refresh_done(&mut self) {
        self.debt = self.debt.saturating_sub(1);
        self.refs_done += 1;
        self.latched = false;
        if let Fault::RefBurst { at, extra } = self.mc.fault
            && self.refs_done == at
        {
            self.debt += extra;
        }
    }

    // ------------------------------------------------------------------ the scheduler
    fn pick(&mut self, m: i64) -> Option<Cmd> {
        self.refresh_tick(m);
        self.rfm_tick();
        let mut blocked_ba: Option<u8> = None;
        if self.latched || self.rfm_latched {
            let rfm = !self.latched;
            match self.mc.refresh {
                RefreshMode::AllBank => {
                    let open: Vec<usize> = (0..self.banks.len()).filter(|&i| self.banks[i].open.is_some()).collect();
                    if !open.is_empty() {
                        let e = open.iter().map(|&i| self.e_pre(i)).max().unwrap();
                        return (e <= m).then_some(Cmd::PreAb);
                    }
                    return (self.e_refab() <= m).then_some(if rfm { Cmd::RfmAb } else { Cmd::RefAb });
                }
                RefreshMode::SameBank => {
                    let ba = if rfm { self.rfm_ba } else { self.rr_ba };
                    blocked_ba = Some(ba);
                    if self.open_in_ba(ba) {
                        let e = (0..self.p.bank_groups as usize)
                            .map(|g| g * self.p.banks_per_group as usize + ba as usize)
                            .filter(|&i| self.banks[i].open.is_some())
                            .map(|i| self.e_pre(i))
                            .max()
                            .unwrap();
                        if e <= m {
                            return Some(Cmd::PreSb(ba));
                        }
                    } else if self.e_refsb(ba) <= m {
                        return Some(if rfm { Cmd::RfmSb(ba) } else { Cmd::RefSb(ba) });
                    }
                }
            }
        }
        let max_open = self.p.trefi1 * self.mc.max_open_trefi;
        let mut best: Option<((u8, u8, u8, u64), Cmd)> = None;
        for bi in 0..self.banks.len() {
            let ba = (bi % self.p.banks_per_group as usize) as u8;
            if blocked_ba == Some(ba) {
                continue;
            }
            let bg = (bi / self.p.banks_per_group as usize) as u8;
            let b = self.banks[bi];
            let head = self.queues[bi].front();
            let cand: Option<((u8, u8, u8, u64), Cmd)> = match (b.open, head) {
                (Some(_), _) if m - b.t_act >= max_open && self.e_pre(bi) <= m => Some(((0, 0, 0, 0), Cmd::Pre(bi))),
                // a row open for the limit takes no more hits: a stream of them would otherwise keep the last write's recovery in the future for ever and the
                // guard above could never fire
                (Some(row), Some(h)) if h.req.row == row && m - b.t_act < max_open => {
                    (self.e_col(bi, h.req.write) <= m).then(|| ((1, (self.last_col_write != Some(h.req.write)) as u8, (self.last_col_bg == Some(bg)) as u8, h.seq), Cmd::Col(bi)))
                }
                (Some(_), Some(h)) => (self.e_pre(bi) <= m).then_some(((3, 0, 0, h.seq), Cmd::Pre(bi))),
                (None, Some(h)) => ((!self.mc.rfm || self.raa[bi] < self.raa_mmt) && self.e_act(bi) <= m).then(|| ((2, (self.last_act_bg_idx == Some(bg)) as u8, 0, h.seq), Cmd::Act(bi, h.req.row))),
                _ => None,
            };
            if let Some(c) = cand
                && best.as_ref().is_none_or(|b| c.0 < b.0)
            {
                best = Some(c);
            }
        }
        best.map(|b| b.1)
    }

    fn slot_at(&mut self, k: i64) -> &mut Slot {
        let i = (k - self.slot_base) as usize;
        if self.slots.len() <= i {
            self.slots.resize(i + 1, Slot::default());
        }
        &mut self.slots[i]
    }

    /// Apply a command at memory clock `m` to the shadow, schedule its data, and return its CA words.
    fn issue(&mut self, m: i64, cmd: Cmd) -> (u16, Option<u16>) {
        if let Some(t) = self.trace.as_mut() {
            let w = if let Cmd::Col(bi) = cmd { self.queues[bi].front().map(|q| if q.req.write { " WR" } else { " RD" }) } else { None };
            t.push((m, format!("{cmd:?}{}", w.unwrap_or(""))));
        }
        match cmd {
            Cmd::Act(bi, row) => {
                let bank = self.bank_addr(bi);
                let b = &mut self.banks[bi];
                b.open = Some(row);
                b.t_act = m;
                self.last_act_bg[bank.bg as usize] = m;
                self.last_act_bg_idx = Some(bank.bg);
                self.faw.push_back(m);
                if self.faw.len() > 8 {
                    self.faw.pop_front();
                }
                self.raa[bi] += 1;
                self.stats.acts += 1;
                let (a, b2) = enc_act(bank, row);
                (a, Some(b2))
            }
            Cmd::Col(bi) => {
                let q = self.queues[bi].pop_front().unwrap();
                let r = q.req;
                let bank = self.bank_addr(bi);
                self.last_col_write = Some(r.write);
                self.last_col_bg = Some(bank.bg);
                if r.write {
                    let wend = m + self.p.wl + BURST_CLOCKS;
                    self.last_wr[bank.bg as usize] = Some((m, wend));
                    self.banks[bi].t_wr_end = wend;
                    let e = m + 1 + self.p.tphy_wrlat;
                    for k in 0..BURST_CLOCKS {
                        let s = self.slot_at(e + k);
                        s.wren = true;
                        s.wrdata = [r.data[2 * k as usize], r.data[2 * k as usize + 1]];
                    }
                    self.responses.push_back(Response { id: r.id, write: true, data: [0; BURST_UIS], at: m });
                    self.stats.writes += 1;
                    let (a, b2) = enc_wr(bank, r.col, false, false, false);
                    (a, Some(b2))
                } else {
                    self.last_rd[bank.bg as usize] = Some(m);
                    self.banks[bi].t_rd = m;
                    let e = m + 1 + self.p.trddata_en;
                    for k in 0..BURST_CLOCKS {
                        self.slot_at(e + k).rden = true;
                    }
                    self.inflight.push_back((r.id, Vec::new()));
                    self.stats.reads += 1;
                    let (a, b2) = enc_rd(bank, r.col, false, false);
                    (a, Some(b2))
                }
            }
            Cmd::Pre(bi) => {
                self.banks[bi].open = None;
                self.banks[bi].t_pre = m;
                self.last_pre_any = m;
                self.stats.pres += 1;
                (enc_prepb(self.bank_addr(bi)), None)
            }
            Cmd::PreAb => {
                for b in self.banks.iter_mut().filter(|b| b.open.is_some()) {
                    b.open = None;
                    b.t_pre = m;
                }
                self.last_pre_any = m;
                self.stats.preabs += 1;
                (enc_preab(), None)
            }
            Cmd::PreSb(ba) => {
                for g in 0..self.p.bank_groups as usize {
                    let b = &mut self.banks[g * self.p.banks_per_group as usize + ba as usize];
                    if b.open.is_some() {
                        b.open = None;
                        b.t_pre = m;
                    }
                }
                self.last_pre_any = m;
                self.stats.presbs += 1;
                (enc_presb(ba), None)
            }
            Cmd::RefAb => {
                self.last_refab = m;
                self.refab_busy = self.lim(Lim::Trfc);
                for b in self.banks.iter_mut() {
                    b.t_pre = NONE;
                }
                self.stats.refabs += 1;
                self.raa_sub(None, self.raa_imt);
                self.refresh_done();
                (enc_refab(false, true), None)
            }
            Cmd::RefSb(ba) => {
                self.last_refsb[ba as usize] = m;
                self.refsb_rfm[ba as usize] = false;
                self.refsb_any = m;
                self.rr_ba = (ba + 1) % self.p.banks_per_group as u8;
                self.stats.refsbs += 1;
                self.raa_sub(Some(ba), self.raa_imt);
                self.refresh_done();
                (enc_refsb(ba, false, true), None)
            }
            Cmd::RfmAb => {
                self.last_refab = m;
                self.refab_busy = if self.mc.refresh == RefreshMode::SameBank { self.p.trfc2 } else { self.p.trfc1 };
                for b in self.banks.iter_mut() {
                    b.t_pre = NONE;
                }
                self.stats.rfmabs += 1;
                self.raa_sub(None, self.raa_imt);
                self.rfm_latched = false;
                (enc_rfmab(), None)
            }
            Cmd::RfmSb(ba) => {
                self.last_refsb[ba as usize] = m;
                self.refsb_rfm[ba as usize] = true;
                self.refsb_any = m;
                self.stats.rfmsbs += 1;
                self.raa_sub(Some(ba), self.raa_imt);
                self.rfm_latched = false;
                (enc_rfmsb(ba), None)
            }
        }
    }

    // ------------------------------------------------------------------ initialization (JESD79-5 3.4 / 3.5: MRW, MPC)
    fn init_issue(&mut self, m: i64) -> Option<(u16, Option<u16>)> {
        if !self.init_seen || self.n < self.init_seen_at + 4 {
            return None;
        }
        if self.init_next == NONE {
            self.init_next = m;
        }
        if m < self.init_next {
            return None;
        }
        let Some(step) = self.init_steps.pop_front() else {
            self.init_done = true;
            self.next_tick = m + self.period;
            return None;
        };
        let p = &self.p;
        let (words, gap) = match step {
            InitStep::Mrw(ma, op) => {
                let (a, b) = enc_mrw(ma, op, false);
                ((a, Some(b)), p.tmrd.max(p.tmrw) + 2)
            }
            InitStep::Mpc(op) => {
                let gap = match op {
                    mpc::ZQ_START => p.tzqcal + 4,
                    mpc::ZQ_LATCH => p.tzqlat + 4,
                    mpc::DLL_RESET => p.tdllk + 4,
                    _ => p.tmpc + 2,
                };
                ((enc_mpc(op), None), gap)
            }
            InitStep::Mrr(ma) => {
                let (a, b) = enc_mrr(ma);
                ((a, Some(b)), p.tmrr.max(p.rl + 9) + 4)
            }
        };
        self.init_next = m + gap;
        self.stats.mode_cmds += 1;
        Some(words)
    }

    // ------------------------------------------------------------------ one DFI clock
    /// Advance one DFI clock. `phy` is what the PHY drove in the previous DFI clock.
    pub fn step(&mut self, phy: &DfiOut) -> DfiIn {
        let n = self.n;
        let mut out = DfiIn::default();
        out.mc.cmd_freq_ratio = self.cmd_code;
        out.mc.data_freq_ratio = self.data_code;
        self.now = 2 * n as i64;
        if phy.phy.init_complete && !self.init_seen {
            self.init_seen = true;
            self.init_seen_at = n;
        }
        out.mc.init_start = !self.init_seen;
        // read data words in arrival order
        for q in 0..2 {
            if phy.phy.rddata_valid[q]
                && let Some(f) = self.inflight.front_mut()
            {
                f.1.push(phy.rddata[q]);
                if f.1.len() == BURST_CLOCKS as usize {
                    let (id, w) = self.inflight.pop_front().unwrap();
                    let mut d = [0u16; BURST_UIS];
                    for (k, x) in w.iter().enumerate() {
                        d[2 * k] = x[0];
                        d[2 * k + 1] = x[1];
                    }
                    self.responses.push_back(Response { id, write: false, data: d, at: self.now });
                }
            }
        }
        // PHY initiated update: stop issuing commands from the request until the PHY lowers it again
        // PHY initiated update (DFI 6.0.1 s3.6.3): no new command from the request on; the acknowledge waits until every data enable already
        // scheduled has gone out (no command or data enable may overlap the acknowledge, DFI6-UPD-6) but is never later than tphyupd_resp
        if phy.phy.phyupd_req {
            let since = *self.pu_since.get_or_insert(n);
            let drained = self.slots.iter().all(|s| !s.wren && !s.rden) && self.cmd2.is_none();
            self.pu_ack = self.pu_ack || drained || n - since + 2 >= self.p.tphyupd_resp;
        } else {
            self.pu_ack = false;
            self.pu_since = None;
        }
        out.mc.phyupd_ack = self.pu_ack;
        let blocked = self.pu_ack || phy.phy.phyupd_req;
        for p in 0..2usize {
            let m = 2 * n as i64 + p as i64;
            if let Some(w) = self.cmd2.take() {
                out.mc.cmd[p].cmdaddr = w as u32;
                continue;
            }
            if blocked {
                continue;
            }
            let words = if self.init_done {
                self.pick(m).map(|c| self.issue(m, c))
            } else {
                self.init_issue(m)
            };
            if let Some((a, b)) = words {
                out.mc.cmd[p].cs = 1;
                out.mc.cmd[p].cmdaddr = a as u32;
                // every command holds the bus for two memory clocks: the DFI checker (DFI6-CA-1) and `Ddr5Phy` pair a command with the clock after its
                // chip select, so a one-cycle command repeats its word with the chip select low (a deselect to the device) in the second clock
                self.cmd2 = Some(b.unwrap_or(a));
            }
        }
        // data windows of this DFI clock
        for q in 0..2usize {
            let s = self.slots.pop_front().unwrap_or_default();
            self.slot_base += 1;
            let d = &mut out.mc.data[q];
            d.wrdata_en = s.wren;
            d.wrdata_cs = s.wren as u32;
            d.rddata_en = s.rden;
            d.rddata_cs = s.rden as u32;
            out.wrdata[q] = s.wrdata;
        }
        self.n += 1;
        out
    }

    /// Whether the configured device is an x4 part.
    pub fn is_x4(&self) -> bool {
        self.mc.cfg.width == Width::X4
    }
}
