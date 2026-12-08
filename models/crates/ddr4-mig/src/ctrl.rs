// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The memory controller behind the MIG-shaped native interface. One call to [`Controller::cycle`] is one `ui_clk` (= DFI)
//! cycle: it samples the user's `app_*` signals and the PHY's DFI response and produces the new `app_*` outputs and the DFI
//! control cycle.
//!
//! * Initialization: `dfi_init_start`, DRAM power-up (RESET_n, CKE, MR3 MR6 MR5 MR4 MR2 MR1 MR0, ZQCL), the DFI leveling
//!   handshakes (write leveling, read gate, read data eye: instant success in the model PHY), then `init_calib_complete`.
//! * Scheduling: a request queue (8 deep); per request the next command (ACT / PRE / RD / WR) is picked oldest first with
//!   row hits first (open-page policy), one command per memory clock phase, every DRAM timing a per-bank / per-bank-group /
//!   global ready time taken from `DramParams`. Younger requests may pass older ones except to the same burst address
//!   (read-after-write and write-after-write order is kept); read data returns to the user in request order.
//! * `wr_bytes` (ECC channel, partial write): a read-modify-write that does NOT serialize the interface. PG150 (Read-Modify-Write Flow):
//!   the RMW "ties up a group machine for a longer time", and `app_rdy` falls only when every group FSM is occupied; so up to `RMW_MAX`
//!   RMWs are in flight, each with its own internal read; a younger request to the same burst address waits until the merged write of the
//!   RMW is queued (ahead of it), everything else passes. `MigStats::max_rmw` records the concurrency.
//! * Refresh every tREFI (precharge all, REF) and a ZQCS every `zq_every` refreshes.
//! * Ranks (`cfg.dfi.ranks`, 1, 2 or 4; PG150 "one cs_n, cke, odt per rank"): the bank, tRRD, tFAW, tCCD, tWTR and tRFC state is per rank,
//!   REF goes to one rank at a time (the ranks are staggered by tREFI / ranks, so each rank's tRFC overlaps the others' traffic), ZQCS
//!   goes to all ranks in parallel (PG150, user interface chapter), every rank is initialised with its own mode registers (RTT_NOM, RTT_WR,
//!   a different RTT_PARK per rank). Between ranks JESD79-4C has no spacing rule; the DQS / DQ drive windows (tRPRE 1 tCK, tRPST 0.5 tCK,
//!   a write burst needs its own preamble) give RD->RD 6 (the 0.5 tCK postamble and the 1 tCK preamble of the next rank may not overlap), WR->WR 5 (a fresh preamble for the next rank) and WR->RD `WL - RL + 7` clocks (6 + one for the PHY's trained write delay of up to three quarter clocks). The other ranks' ODT pins are pulsed
//!   (ODTH8 = 6) so RTT_NOM spans every burst: for a write from the command's clock, for a read `RL - WL` clocks later.

use crate::app::{AddrMap, AppIn, AppOut, CMD_READ, CMD_WR_BYTES, WORD};
use crate::ecc;
use ddr4_dfi::dfi::{Cmd, CtlCycle, Data, DfiCfg, MAX_PH, PhyCycle};
use ddr4_dfi::params::DramParams;
use std::collections::{BTreeMap, HashMap, VecDeque};

const NEVER: i64 = -1_000_000;
/// `next_ref` of a rank the controller never refreshes by itself (`internal_refresh == false`).
const NO_REF: i64 = i64::MAX / 2;
const QDEPTH: usize = 8;
const WDF_DEPTH: usize = 8;
const RD_INFLIGHT: usize = 16;
/// Read-modify-writes in flight (the group machines an RMW occupies; PG150).
const RMW_MAX: usize = 4;
/// ODT pin high time (ODTH8, memory clocks).
const ODTH: i64 = 6;

#[derive(Clone, Debug)]
pub struct MigCfg {
    pub p: DramParams,
    pub dfi: DfiCfg,
    /// 72-bit channel with SECDED ECC (lane 8 carries the check byte).
    pub ecc: bool,
    /// Memory clocks of RESET_n low at power-up and of CKE low after RESET_n (the devices' fast-init waits).
    pub reset_clks: u64,
    pub cke_clks: u64,
    /// A deliberate timing bug of exactly one rule (1 tRCD, 2 tRP, 3 tRAS, 4 tRRD_L, 5 tCCD_L, 6 tWTR_L, 7 tRFC, 8 tFAW,
    /// 9 tWR, 10 tRTP, 11 rank RD->RD, 12 rank WR->RD, 13 unused, 14 no ODT on the other ranks): the controller shaves that
    /// value by one clock (14: leaves the termination out).
    pub neg: u32,
    /// ZQCS after every this many refreshes (0 = never).
    pub zq_every: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MigStats {
    pub reads: u64,
    pub writes: u64,
    pub activates: u64,
    pub row_hits: u64,
    pub refreshes: u64,
    pub zqcs: u64,
    pub max_queue: u64,
    pub ecc_corrected: u64,
    pub ecc_uncorrectable: u64,
    /// Most read-modify-writes in flight at once.
    pub max_rmw: u64,
}

#[derive(Clone, Copy, Debug)]
struct Req {
    seq: u64,
    write: bool,
    rank: u8,
    bg: u8,
    ba: u8,
    row: u32,
    col: u32,
    app_addr: u64,
    /// Memory clock the request arrived (a CAS to a row that was already open then is a row hit).
    t_acc: i64,
    /// Write data index (writes) in acceptance order.
    didx: u64,
    /// The merged write of a read-modify-write (not held behind the requests that waited for it).
    rmw_wr: bool,
}

type ReadDone = ([u8; WORD], [u8; WORD], u8, u8, u64, EccBeat, EccBeat);

/// The first beat of a read with a correctable / uncorrectable error: (data64 as returned, check byte as read from the DRAM).
pub type EccBeat = Option<(u64, u8)>;

/// An ECC error indication of a read-modify-write's read phase (PG353 "Read-Modify-Write Flow": the error signal is asserted although no data
/// is returned), waiting for a cycle in which no read data is returned.
#[derive(Clone, Copy, Debug)]
struct EccPending {
    single: u8,
    multi: u8,
    addr: u64,
    ce: EccBeat,
    ue: EccBeat,
}

#[derive(Clone, Copy, Debug)]
struct Rmw {
    /// Sequence number of the RMW's internal read (younger requests to its address wait for the merged write).
    read_seq: u64,
    didx: u64,
    d: crate::app::DramAddr,
    app_addr: u64,
    old: Option<[u8; WORD]>,
}

#[derive(Clone, Copy, Debug)]
struct Bank {
    open: Option<u32>,
    act: i64,
    pre: i64,
    last_rd: i64,
    last_wr: i64,
}

#[derive(Clone, Copy, Debug)]
enum Evt {
    Levels(bool, bool),
    Cmd(Cmd),
    Train,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    WaitPhy,
    Script,
    Train(u8, u32),
    Run,
}

pub struct Controller {
    cfg: MigCfg,
    p: DramParams,
    map: AddrMap,
    r: u64,
    lane_mask: u16,
    cyc: u64,
    phase: Phase,
    t0: u64,
    evts: VecDeque<(u64, Evt)>,
    reset_n: bool,
    cke: bool,
    out: AppOut,
    // queue
    queue: Vec<Req>,
    seq: u64,
    wdf: HashMap<u64, ([u8; WORD], u64)>,
    wdf_x: HashMap<u64, [u8; WORD]>,
    wdf_in: u64,
    wr_accepted: u64,
    rd_order: VecDeque<u64>,
    rd_inflight: VecDeque<(u64, u64)>,
    rd_acc: Vec<Data>,
    rd_ready: HashMap<u64, ReadDone>,
    ecc_pending: VecDeque<EccPending>,
    /// Fault injection (PG353 "Fault Injection"): XOR these data bits (word 0 .. 3 of beat 0) and check bits into the next write's first beat, after the encoding.
    pub fi: Option<([u32; 4], u16)>,
    /// Set when `fi` has been bound to a write (its data was accepted: the register file clears FI_D / FI_ECC then).
    pub fi_done: bool,
    wdf_fi: HashMap<u64, ([u32; 4], u16)>,
    /// Beat of the BL8 transfer the injection lands in (0 = the first, PG353; other values are for the fault model).
    pub fi_beat: usize,
    /// Fault model: inject before the encoding.
    pub fi_pre_encode: bool,
    /// A wr_bytes read-modify-write in progress: (write data index, DRAM address, the old word once it has been read, mask).
    rmws: Vec<Rmw>,
    // timing state
    nr: usize,
    banks: Vec<[[Bank; 4]; 4]>,
    acts: Vec<VecDeque<i64>>,
    last_act: Vec<(i64, u8)>,
    last_rd_bg: Vec<[i64; 4]>,
    last_wr_bg: Vec<[i64; 4]>,
    /// Last READ / WRITE CAS of each rank, and of any rank.
    last_rd_rk: Vec<i64>,
    last_wr_rk: Vec<i64>,
    last_rd_any: i64,
    ref_done: Vec<i64>,
    next_ref: Vec<i64>,
    /// `false` = the controller never schedules a refresh by itself (Versal DDRMC user refresh mode, PG313: "the MC does not track tREFI"); only
    /// `AppIn::ref_req` refreshes. Default `true` (the MIG behaviour).
    pub internal_refresh: bool,
    /// The rank being refreshed (`ref_state` 1).
    ref_rk: usize,
    /// ODT pin masks wanted at a memory clock.
    odt_sched: BTreeMap<i64, u8>,
    /// ODT mask of the previous memory clock (a write to a rank whose ODT just fell extends the pulse).
    odt_last: u8,
    refs_since_zq: u32,
    ref_state: u8,
    user_ref_left: u32,
    user_ref: bool,
    user_zq: bool,
    ref_ack: bool,
    zq_ack: bool,
    // DFI scheduling
    wr_sched: BTreeMap<u64, (Data, u32, u8)>,
    rd_sched: BTreeMap<u64, u8>,
    pub stats: MigStats,
}

impl Controller {
    pub fn new(cfg: MigCfg) -> Controller {
        let mut p = cfg.p.clone();
        match cfg.neg {
            1 => p.trcd -= 1,
            2 => p.trp -= 1,
            3 => p.tras -= 1,
            4 => p.trrd_l -= 1,
            5 => p.tccd_l -= 1,
            6 => p.twtr_l -= 1,
            7 => p.trfc -= 1,
            8 => p.tfaw -= 1,
            9 => p.wr -= 1,
            10 => p.rtp -= 1,
            _ => {}
        }
        let nr = cfg.dfi.ranks;
        let map = AddrMap::new(p.bank_groups, p.row_bits, p.col_bits).with_ranks(nr);
        let b = Bank {
            open: None,
            act: NEVER,
            pre: NEVER,
            last_rd: NEVER,
            last_wr: NEVER,
        };
        Controller {
            r: cfg.dfi.nph as u64,
            lane_mask: ((1u32 << cfg.dfi.lanes) - 1) as u16,
            map,
            p,
            cyc: 0,
            phase: Phase::WaitPhy,
            t0: 0,
            evts: VecDeque::new(),
            reset_n: false,
            cke: false,
            out: AppOut::default(),
            queue: Vec::new(),
            seq: 0,
            wdf: HashMap::new(),
            wdf_x: HashMap::new(),
            wdf_in: 0,
            wr_accepted: 0,
            rd_order: VecDeque::new(),
            rd_inflight: VecDeque::new(),
            rd_acc: Vec::new(),
            rd_ready: HashMap::new(),
            ecc_pending: VecDeque::new(),
            fi: None,
            fi_done: false,
            wdf_fi: HashMap::new(),
            fi_beat: 0,
            fi_pre_encode: false,
            rmws: Vec::new(),
            nr,
            banks: vec![[[b; 4]; 4]; nr],
            acts: vec![VecDeque::new(); nr],
            last_act: vec![(NEVER, 0); nr],
            last_rd_bg: vec![[NEVER; 4]; nr],
            last_wr_bg: vec![[NEVER; 4]; nr],
            last_rd_rk: vec![NEVER; nr],
            last_wr_rk: vec![NEVER; nr],
            last_rd_any: NEVER,
            ref_done: vec![NEVER; nr],
            next_ref: vec![0; nr],
            internal_refresh: true,
            ref_rk: 0,
            odt_sched: BTreeMap::new(),
            odt_last: 0,
            refs_since_zq: 0,
            ref_state: 0,
            user_ref_left: 0,
            user_ref: false,
            user_zq: false,
            ref_ack: false,
            zq_ack: false,
            wr_sched: BTreeMap::new(),
            rd_sched: Default::default(),
            stats: MigStats::default(),
            cfg,
        }
    }

    pub fn out(&self) -> &AppOut {
        &self.out
    }

    fn build_script(&mut self) {
        let p = &self.cfg.p;
        let mut t = 0u64;
        let mut e: Vec<(u64, Evt)> = vec![(0, Evt::Levels(false, false))];
        t += self.cfg.reset_clks;
        e.push((t, Evt::Levels(true, false)));
        t += self.cfg.cke_clks;
        e.push((t, Evt::Levels(true, true)));
        let cke = t;
        t += p.txpr as u64 + 2;
        let nr = self.nr;
        for rk in 0..nr {
            for mri in [3usize, 6, 5, 4, 2, 1, 0] {
                e.push((t, Evt::Cmd(Cmd::mrs(mri as u32, p.mr_rank(mri, rk, nr)).on(1 << rk))));
                t += p.tmrd.max(8) as u64 + 2;
            }
        }
        t += p.tmod.max(24) as u64 + 2;
        e.push((t, Evt::Cmd(Cmd::zq(true).on(((1u32 << nr) - 1) as u8))));
        t += p.tzqinit as u64 + 4;
        t = t.max(cke + p.tdllk as u64 + 4096);
        e.push((t, Evt::Train));
        self.evts = e.into_iter().collect();
    }

    /// Earliest memory clock the next ACT may issue (bank-independent part).
    fn act_ok(&self, g: i64, rk: usize, bg: u8) -> bool {
        let la = self.last_act[rk];
        let rrd = if la.1 == bg { self.p.trrd_l } else { self.p.trrd_s } as i64;
        if g < la.0 + rrd || g < self.ref_done[rk] {
            return false;
        }
        let acts = &self.acts[rk];
        if acts.len() >= 4 && g < acts[acts.len() - 4] + self.p.tfaw as i64 {
            return false;
        }
        true
    }

    fn can_act(&self, g: i64, rk: usize, bg: u8, ba: u8) -> bool {
        let b = &self.banks[rk][bg as usize][ba as usize];
        b.open.is_none() && g >= b.pre + self.p.trp as i64 && g >= b.act + self.p.trc as i64 && self.act_ok(g, rk, bg)
    }

    fn can_pre(&self, g: i64, rk: usize, bg: u8, ba: u8) -> bool {
        let b = &self.banks[rk][bg as usize][ba as usize];
        let wl = self.p.wl() as i64;
        b.open.is_some()
            && g >= b.act + self.p.tras as i64
            && g >= b.last_rd + self.p.rtp as i64
            && g >= b.last_wr + wl + 4 + self.p.wr as i64
    }

    fn can_cas(&self, g: i64, q: &Req) -> bool {
        let rk = q.rank as usize;
        let b = &self.banks[rk][q.bg as usize][q.ba as usize];
        if b.open != Some(q.row) || g < b.act + self.p.trcd as i64 || g < self.ref_done[rk] {
            return false;
        }
        let (wl, rl) = (self.p.wl() as i64, self.p.rl() as i64);
        let bg = q.bg as usize;
        // another rank: only the DQS / DQ drive windows matter (see the module comment)
        let (rr, wr_wr, wr_rd) = (6 - (self.cfg.neg == 11) as i64, 5, (wl - rl + 7).max(1) - (self.cfg.neg == 12) as i64);
        let others = (0..self.nr).filter(|&r| r != rk);
        if q.write {
            g >= self.last_wr_bg[rk][bg] + self.p.tccd_l as i64
                && g >= self.last_wr_rk[rk] + self.p.tccd_s as i64
                && g >= self.last_rd_any + rl - wl + 4 + 2
                && others.clone().all(|r| g >= self.last_wr_rk[r] + wr_wr && g >= self.last_rd_rk[r] + rl - wl + 4 + 3)
        } else {
            g >= self.last_rd_bg[rk][bg] + self.p.tccd_l as i64
                && g >= self.last_rd_rk[rk] + self.p.tccd_s as i64
                && g >= self.last_wr_bg[rk][bg] + wl + 4 + self.p.twtr_l as i64
                && g >= self.last_wr_rk[rk] + wl + 4 + self.p.twtr_s as i64
                && others.clone().all(|r| g >= self.last_rd_rk[r] + rr && g >= self.last_wr_rk[r] + wr_rd)
        }
    }

    /// Does an older (or other) queued request to the same burst address forbid issuing queue entry `i` first?
    fn hazard(&self, i: usize) -> bool {
        let q = &self.queue[i];
        // a younger request to the address of an RMW in flight waits for the merged write
        if !q.rmw_wr && self.rmws.iter().any(|r| r.app_addr == q.app_addr && q.seq > r.read_seq) {
            return true;
        }
        self.queue[..i].iter().any(|o| {
            (o.rank, o.bg, o.ba, o.row, o.col) == (q.rank, q.bg, q.ba, q.row, q.col) && (o.write || q.write)
        })
    }

    /// Is the row a bank has open wanted by any queued request?
    fn row_wanted(&self, rk: usize, bg: u8, ba: u8, row: u32) -> bool {
        self.queue.iter().any(|q| q.rank as usize == rk && q.bg == bg && q.ba == ba && q.row == row)
    }

    /// Pick the command for memory clock `g`: returns the pins and updates the timing state.
    fn pick(&mut self, g: i64) -> Option<Cmd> {
        let nr = self.nr;
        // refresh sequence: one rank at a time (PG150: a refresh request produces a REF to each rank in series)
        if self.ref_state == 0
            && let Some(r) = (0..nr).find(|&r| g >= self.next_ref[r])
        {
            self.ref_rk = r;
            self.ref_state = 1;
        }
        if self.ref_state == 1 {
            let rk = self.ref_rk;
            let open: Vec<(u8, u8)> = (0..4u8)
                .flat_map(|bg| (0..4u8).map(move |ba| (bg, ba)))
                .filter(|&(bg, ba)| self.banks[rk][bg as usize][ba as usize].open.is_some())
                .collect();
            if open.is_empty() {
                let ready = self.banks[rk].iter().flatten().all(|b| g >= b.pre + self.p.trp as i64) && g >= self.ref_done[rk];
                if ready {
                    self.next_ref[rk] = if self.internal_refresh { self.next_ref[rk] + self.p.trefi as i64 } else { NO_REF };
                    self.ref_done[rk] = g + self.p.trfc as i64;
                    self.stats.refreshes += 1;
                    self.refs_since_zq += 1;
                    if self.user_ref {
                        self.user_ref_left = self.user_ref_left.saturating_sub(1);
                        if self.user_ref_left == 0 {
                            self.user_ref = false;
                            self.ref_ack = true;
                        }
                    }
                    if self.user_zq {
                        self.refs_since_zq = self.refs_since_zq.max(self.cfg.zq_every.max(1));
                    }
                    self.ref_state = if self.cfg.zq_every != 0 && self.refs_since_zq >= self.cfg.zq_every { 2 } else { 0 };
                    return Some(Cmd::refresh().on(1 << rk));
                }
                return None;
            }
            if open.iter().all(|&(bg, ba)| self.can_pre(g, rk, bg, ba)) {
                for b in self.banks[rk].iter_mut().flatten() {
                    if b.open.is_some() {
                        b.open = None;
                    }
                    b.pre = g;
                }
                return Some(Cmd::prea().on(1 << rk));
            }
            return None;
        }
        if self.ref_state == 2 {
            // ZQCS goes to every rank in parallel: all banks of all ranks closed (precharge the ranks that have open banks first)
            for rk in 0..nr {
                let open: Vec<(u8, u8)> = (0..4u8)
                    .flat_map(|bg| (0..4u8).map(move |ba| (bg, ba)))
                    .filter(|&(bg, ba)| self.banks[rk][bg as usize][ba as usize].open.is_some())
                    .collect();
                if !open.is_empty() {
                    if open.iter().all(|&(bg, ba)| self.can_pre(g, rk, bg, ba)) {
                        for b in self.banks[rk].iter_mut().flatten() {
                            b.open = None;
                            b.pre = g;
                        }
                        return Some(Cmd::prea().on(1 << rk));
                    }
                    return None;
                }
            }
            let ready = (0..nr).all(|r| g >= self.ref_done[r] && self.banks[r].iter().flatten().all(|b| g >= b.pre + self.p.trp as i64));
            if ready {
                for r in 0..nr {
                    self.ref_done[r] = g + self.p.tzqcs as i64;
                }
                self.refs_since_zq = 0;
                self.ref_state = 0;
                self.stats.zqcs += 1;
                if self.user_zq {
                    self.user_zq = false;
                    self.zq_ack = true;
                }
                return Some(Cmd::zq(false).on(((1u32 << nr) - 1) as u8));
            }
            return None;
        }
        // CAS of a row hit (oldest first)
        let rd_buf = self.rd_inflight.len() + self.rd_ready.len();
        for i in 0..self.queue.len() {
            let q = self.queue[i];
            if !self.can_cas(g, &q) || self.hazard(i) {
                continue;
            }
            if q.write {
                if !self.wdf.contains_key(&q.didx) {
                    continue;
                }
            } else if rd_buf >= RD_INFLIGHT && self.rd_order.front() != Some(&q.seq) {
                continue;
            }
            self.queue.remove(i);
            self.issue_cas(g, q);
            let cmd = if q.write {
                Cmd::wr(q.bg, q.ba, q.col, false)
            } else {
                Cmd::rd(q.bg, q.ba, q.col, false)
            };
            return Some(cmd.on(1 << q.rank));
        }
        // ACT / PRE for the oldest requests that need one
        for i in 0..self.queue.len().min(QDEPTH) {
            let q = self.queue[i];
            let rk = q.rank as usize;
            let b = self.banks[rk][q.bg as usize][q.ba as usize];
            match b.open {
                None => {
                    if self.can_act(g, rk, q.bg, q.ba) {
                        let bank = &mut self.banks[rk][q.bg as usize][q.ba as usize];
                        bank.open = Some(q.row);
                        bank.act = g;
                        self.last_act[rk] = (g, q.bg);
                        self.acts[rk].push_back(g);
                        if self.acts[rk].len() > 8 {
                            self.acts[rk].pop_front();
                        }
                        self.stats.activates += 1;
                        return Some(Cmd::act(q.bg, q.ba, q.row).on(1 << rk));
                    }
                }
                Some(row) if row != q.row && !self.row_wanted(rk, q.bg, q.ba, row) && self.can_pre(g, rk, q.bg, q.ba) => {
                    let bank = &mut self.banks[rk][q.bg as usize][q.ba as usize];
                    bank.open = None;
                    bank.pre = g;
                    return Some(Cmd::pre(q.bg, q.ba).on(1 << rk));
                }
                _ => {}
            }
        }
        None
    }

    fn issue_cas(&mut self, g: i64, q: Req) {
        let t = self.cfg.dfi.timing;
        let bg = q.bg as usize;
        let rk = q.rank as usize;
        let (wl, rl) = (self.p.wl() as i64, self.p.rl() as i64);
        if self.nr > 1 && self.cfg.neg != 14 {
            // the other ranks terminate (ODTH8 = 6 clocks; DODTLon = DODTLoff = WL - 2): a write's burst follows the command by WL,
            // a read's by RL, so its ODT edge is RL - WL later
            let at = if q.write { g } else { g + rl - wl };
            for r in (0..self.nr).filter(|&r| r != rk) {
                for k in 0..ODTH {
                    *self.odt_sched.entry(at + k).or_insert(0) |= 1 << r;
                }
            }
        }
        if q.write && self.nr > 1 && self.cfg.neg != 14 {
            // JESD79-4C 5.2.2 Table 109: a rank written while its ODT pin is high (or just fell) needs ODTH8 from the command
            let hi = self.odt_sched.get(&g).copied().unwrap_or(0) | self.odt_last;
            if (hi >> rk) & 1 == 1 {
                for k in 0..ODTH {
                    *self.odt_sched.entry(g + k).or_insert(0) |= 1 << rk;
                }
            }
        }
        let bank = &mut self.banks[rk][bg][q.ba as usize];
        if bank.act < q.t_acc {
            self.stats.row_hits += 1;
        }
        if q.write {
            bank.last_wr = g;
            self.last_wr_bg[rk][bg] = g;
            self.last_wr_rk[rk] = g;
            self.stats.writes += 1;
            let (word, mask) = self.wdf.remove(&q.didx).unwrap();
            let wx = self.wdf_x.remove(&q.didx).unwrap_or([0; WORD]);
            // the fault injection that was pending when this write's data was accepted (PG353: an XOR in the write datapath after the encoding)
            let fi = self.wdf_fi.remove(&q.didx);
            for i in 0..self.cfg.dfi.burst_clocks() as usize {
                let mut d = Data::default();
                let mut m = 0u32;
                for b in 0..2usize {
                    let beat = 2 * i + b;
                    let mut data64 = 0u64;
                    for l in 0..8 {
                        let v = word[beat * 8 + l];
                        d.v[Data::idx(b, l)] = v;
                        d.x[Data::idx(b, l)] = wx[beat * 8 + l];
                        data64 |= (v as u64) << (8 * l);
                        if !self.cfg.ecc && (mask >> (beat * 8 + l)) & 1 == 1 {
                            m |= 1 << Data::idx(b, l);
                        }
                    }
                    if self.cfg.ecc {
                        if self.fi_pre_encode && i == 0 && b == 0 && let Some((fd, _)) = fi {
                            // fault model only (V4-INJ-2): the XOR before the encoding, the check bits cover the corrupted data
                            data64 ^= fd[0] as u64 | (fd[1] as u64) << 32;
                            for l in 0..8usize {
                                d.v[Data::idx(0, l)] = (data64 >> (8 * l)) as u8;
                            }
                        }
                        d.v[Data::idx(b, 8)] = ecc::encode(data64);
                    }
                }
                // PG353 "Fault Injection": an XOR block after the encoding, first data beat of the next write only
                if i == self.fi_beat / 2
                    && self.cfg.ecc
                    && !self.fi_pre_encode
                    && let Some((fd, fe)) = fi
                {
                    let bb = self.fi_beat % 2;
                    for l in 0..8usize {
                        d.v[Data::idx(bb, l)] ^= (fd[l / 4] >> (8 * (l % 4))) as u8;
                    }
                    d.v[Data::idx(bb, 8)] ^= fe as u8;
                }
                self.wr_sched.insert((g + t.tphy_wrlat as i64) as u64 + i as u64, (d, m, 1 << rk));
            }
        } else {
            bank.last_rd = g;
            self.last_rd_bg[rk][bg] = g;
            self.last_rd_rk[rk] = g;
            self.last_rd_any = g;
            self.stats.reads += 1;
            for i in 0..self.cfg.dfi.burst_clocks() as u64 {
                self.rd_sched.insert((g + t.trddata_en as i64) as u64 + i, 1 << rk);
            }
            self.rd_inflight.push_back((q.seq, q.app_addr));
        }
    }

    /// Sample the application interface and the PHY, produce the next outputs and the DFI control cycle.
    pub fn cycle(&mut self, app: &AppIn, rsp: &PhyCycle) -> (AppOut, CtlCycle) {
        let r = self.r;
        let mut c = CtlCycle::idle(self.reset_n, self.cke);
        let now = self.cyc * r;
        c.init_start = true;
        let mut out = AppOut {
            ecc_err_addr: self.out.ecc_err_addr,
            ..AppOut::default()
        };

        // --- user refresh / ZQ requests (held by the application until acknowledged)
        if self.phase == Phase::Run {
            // a user refresh request refreshes every rank in series, staggered by tRFC / 2 (PG150); a ZQ request goes to all ranks
            if app.ref_req && !self.user_ref {
                self.user_ref = true;
                self.user_ref_left = self.nr as u32;
                for r in 0..self.nr {
                    self.next_ref[r] = self.next_ref[r].min(now as i64 + (r as u64 * self.p.trfc as u64 / 2) as i64);
                }
            }
            if app.zq_req && !self.user_zq {
                self.user_zq = true;
                for r in 0..self.nr {
                    self.next_ref[r] = self.next_ref[r].min(now as i64);
                }
            }
        }
        out.ref_ack = std::mem::take(&mut self.ref_ack);
        out.zq_ack = std::mem::take(&mut self.zq_ack);

        // --- accept application inputs (against the outputs of the previous cycle)
        if self.phase == Phase::Run {
            if app.en && self.out.rdy {
                let d = self.map.decode(app.addr);
                let rmw_cmd = self.cfg.ecc && app.cmd == CMD_WR_BYTES;
                let write = app.cmd != CMD_READ && !rmw_cmd;
                let didx = if write || rmw_cmd {
                    self.wr_accepted += 1;
                    self.wr_accepted - 1
                } else {
                    0
                };
                if rmw_cmd {
                    // read-modify-write: an internal read now, the merged write when both the old word and the new data are here
                    self.rmws.push(Rmw { read_seq: self.seq, didx, d, app_addr: app.addr & !7, old: None });
                    self.stats.max_rmw = self.stats.max_rmw.max(self.rmws.len() as u64);
                    self.queue.push(Req { seq: self.seq, write: false, rank: d.rank, bg: d.bg, ba: d.ba, row: d.row, col: d.col, app_addr: app.addr & !7, t_acc: now as i64, didx: 0, rmw_wr: false });
                    self.seq += 1;
                } else {
                    self.queue.push(Req {
                        seq: self.seq,
                        write,
                        rank: d.rank,
                        bg: d.bg,
                        ba: d.ba,
                        row: d.row,
                        col: d.col,
                        app_addr: app.addr & !7,
                        t_acc: now as i64,
                        didx,
                        rmw_wr: false,
                    });
                    if !write {
                        self.rd_order.push_back(self.seq);
                    }
                    self.seq += 1;
                }
                self.stats.max_queue = self.stats.max_queue.max(self.queue.len() as u64);
            }
            if app.wdf_wren && app.wdf_end && self.out.wdf_rdy {
                self.wdf.insert(self.wdf_in, (app.wdf_data, app.wdf_mask));
                self.wdf_x.insert(self.wdf_in, app.wdf_x);
                if self.cfg.ecc
                    && let Some(f) = self.fi.take()
                {
                    self.wdf_fi.insert(self.wdf_in, f);
                    self.fi_done = true;
                }
                self.wdf_in += 1;
            }
        }

        // --- DFI read data
        for p in 0..self.cfg.dfi.nph {
            if rsp.ph[p].rddata_valid {
                self.rd_acc.push(rsp.ph[p].rddata);
                if self.rd_acc.len() == self.cfg.dfi.burst_clocks() as usize {
                    let mut word = [0u8; WORD];
                    let mut xw = [0u8; WORD];
                    let (mut single, mut multi) = (0u8, 0u8);
                    let (mut ce_beat, mut ue_beat): (EccBeat, EccBeat) = (None, None);
                    for (i, d) in self.rd_acc.iter().enumerate() {
                        for b in 0..2usize {
                            let beat = 2 * i + b;
                            let mut data64 = 0u64;
                            for l in 0..8 {
                                data64 |= (d.v[Data::idx(b, l)] as u64) << (8 * l);
                            }
                            if self.cfg.ecc {
                                let (fixed, st) = ecc::decode(data64, d.v[Data::idx(b, 8)]);
                                match st {
                                    ecc::Status::Ok => {}
                                    ecc::Status::Corrected => {
                                        single |= 1 << beat;
                                        self.stats.ecc_corrected += 1;
                                        if ce_beat.is_none() {
                                            ce_beat = Some((if app.correct_en { fixed } else { data64 }, d.v[Data::idx(b, 8)]));
                                        }
                                    }
                                    ecc::Status::Uncorrectable => {
                                        multi |= 1 << beat;
                                        self.stats.ecc_uncorrectable += 1;
                                        if ue_beat.is_none() {
                                            ue_beat = Some((data64, d.v[Data::idx(b, 8)]));
                                        }
                                    }
                                }
                                data64 = if app.correct_en { fixed } else { data64 };
                            }
                            for l in 0..8 {
                                word[beat * 8 + l] = (data64 >> (8 * l)) as u8;
                                xw[beat * 8 + l] = d.x[Data::idx(b, l)];
                            }
                        }
                    }
                    self.rd_acc.clear();
                    if let Some((seq, addr)) = self.rd_inflight.pop_front() {
                        if let Some(r) = self.rmws.iter_mut().find(|r| r.read_seq == seq) {
                            r.old = Some(word);
                            if single != 0 || multi != 0 {
                                self.ecc_pending.push_back(EccPending { single, multi, addr, ce: ce_beat, ue: ue_beat });
                            }
                        } else {
                            self.rd_ready.insert(seq, (word, xw, single, multi, addr, ce_beat, ue_beat));
                        }
                    }
                }
            }
        }
        if let Some(&front) = self.rd_order.front()
            && let Some((word, xw, s, m, addr, ce, ue)) = self.rd_ready.remove(&front)
        {
            self.rd_order.pop_front();
            out.rd_valid = true;
            out.rd_end = true;
            out.rd_data = word;
            out.rd_x = xw;
            out.ecc_single = s;
            out.ecc_multiple = m;
            if s != 0 || m != 0 {
                out.ecc_err_addr = addr;
            }
            out.ecc_ce = ce;
            out.ecc_ue = ue;
        } else if let Some(p) = self.ecc_pending.pop_front() {
            // an RMW read phase found errors: the ECC signals are asserted without read data (PG353 "Read-Modify-Write Flow")
            out.ecc_single = p.single;
            out.ecc_multiple = p.multi;
            out.ecc_err_addr = p.addr;
            out.ecc_ce = p.ce;
            out.ecc_ue = p.ue;
        }

        // --- wr_bytes: merge the old word with the new data under the byte mask, then write it
        while let Some(i) = self.rmws.iter().position(|r| r.old.is_some() && self.wdf.contains_key(&r.didx)) {
            let r = self.rmws.remove(i);
            let old = r.old.unwrap();
            let (new, mask) = self.wdf[&r.didx];
            let mut merged = [0u8; WORD];
            for (i, m) in merged.iter_mut().enumerate() {
                *m = if (mask >> i) & 1 == 1 { old[i] } else { new[i] };
            }
            self.wdf.insert(r.didx, (merged, 0));
            let w = Req { seq: self.seq, write: true, rank: r.d.rank, bg: r.d.bg, ba: r.d.ba, row: r.d.row, col: r.d.col, app_addr: r.app_addr, t_acc: now as i64, didx: r.didx, rmw_wr: true };
            self.seq += 1;
            // ahead of the younger requests to the same burst address that waited for this RMW
            let at = self.queue.iter().position(|q| q.app_addr == r.app_addr && q.seq > r.read_seq).unwrap_or(self.queue.len());
            self.queue.insert(at, w);
        }

        // --- state machine
        match self.phase {
            Phase::WaitPhy => {
                if rsp.init_complete {
                    self.phase = Phase::Script;
                    self.t0 = now;
                    self.build_script();
                }
            }
            Phase::Script | Phase::Train(..) | Phase::Run => {}
        }

        // --- per phase
        for p in 0..self.cfg.dfi.nph {
            let g = now + p as u64;
            // levels in effect for this phase
            let mut cmd: Option<Cmd> = None;
            if self.phase == Phase::Script {
                while let Some(&(t, e)) = self.evts.front() {
                    if self.t0 + t > g {
                        break;
                    }
                    self.evts.pop_front();
                    match e {
                        Evt::Levels(rst, ck) => {
                            self.reset_n = rst;
                            self.cke = ck;
                        }
                        Evt::Cmd(cm) => cmd = Some(cm),
                        Evt::Train => self.phase = Phase::Train(0, 0),
                    }
                }
            }
            if self.phase == Phase::Run && cmd.is_none() {
                cmd = self.pick(g as i64);
            }
            let ph = &mut c.ph[p];
            ph.cmd = match cmd {
                Some(cm) => Cmd { reset_n: self.reset_n, cke: self.cke, ..cm },
                None => Cmd::idle(self.reset_n, self.cke),
            };
            if let Some((d, m, cs)) = self.wr_sched.remove(&g) {
                ph.wrdata_en = true;
                ph.wrdata_cs = cs;
                ph.wrdata = d;
                ph.wrdata_mask = m;
            }
            if let Some(cs) = self.rd_sched.remove(&g) {
                ph.rddata_en = true;
                ph.rddata_cs = cs;
            }
            ph.cmd.odt = self.odt_sched.remove(&(g as i64)).unwrap_or(0);
            self.odt_last = ph.cmd.odt;
        }
        for p in self.cfg.dfi.nph..MAX_PH {
            c.ph[p] = c.ph[0];
            c.ph[p].cmd = Cmd::idle(self.reset_n, self.cke);
            c.ph[p].wrdata_en = false;
            c.ph[p].rddata_en = false;
        }
        for p in 0..MAX_PH {
            c.ph[p].cmd.reset_n = self.reset_n;
            c.ph[p].cmd.cke = self.cke;
        }

        // --- training handshakes (after the init script)
        if let Phase::Train(step, cnt) = self.phase {
            let mask = self.lane_mask;
            let (en_w, en_g, en_r) = (step == 0, step == 1, step == 2);
            c.wrlvl_en = en_w;
            c.wrlvl_strobe = en_w && cnt >= 2;
            c.rdlvl_gate_en = en_g;
            c.rdlvl_en = en_r;
            // (a response belongs to an enable from the second cycle after it rose on: the PHY latches the enable mid-cycle and the shell registers its answer on the falling DFI clock edge, so the answer of the previous enable is still on the bus for two cycles)
            let done = cnt >= 2 && ((en_w && rsp.wrlvl_resp == mask) || ((en_g || en_r) && rsp.rdlvl_resp == mask));
            self.phase = if done {
                if step == 2 { Phase::Run } else { Phase::Train(step + 1, 0) }
            } else {
                Phase::Train(step, cnt + 1)
            };
            if self.phase == Phase::Run {
                for rk in 0..self.nr {
                    // the ranks refresh staggered by tREFI / ranks
                    self.next_ref[rk] = if self.internal_refresh {
                        (now + 2 * r + self.p.trefi as u64) as i64 + (rk as u32 * self.p.trefi / self.nr as u32) as i64
                    } else {
                        NO_REF
                    };
                }
                // all banks idle: timing state starts clean (the init script ended with tZQinit)
            }
        }

        // --- outputs for the next cycle
        if self.phase == Phase::Run {
            out.calib_complete = true;
            out.rdy = self.queue.len() < QDEPTH && self.ref_state == 0 && self.rmws.len() < RMW_MAX;
            out.wdf_rdy = self.wdf.len() < WDF_DEPTH;
        } else {
            out.calib_complete = false;
        }
        self.out = out;
        self.cyc += 1;
        (out, c)
    }
}
