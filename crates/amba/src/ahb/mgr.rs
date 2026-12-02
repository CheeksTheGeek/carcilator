// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The AHB Manager model: configurable random traffic (SINGLE, INCR, INCR4/8/16, WRAP4/8/16, all sizes, BUSY, idle gaps, the
//! permitted changes during waited transfers, cancelling a burst after ERROR, locked read-modify-write sequences, exclusive
//! sequences with interference by other HMASTER values) with an in-order shadow-memory scoreboard.
//!
//! Scoreboard: AHB completes data phases in order, so a shadow memory updated at each completion is exact. Writes update it with the
//! strobes on the active lanes (unless an ERROR is expected), reads are compared lane by lane on completion, ERROR and HEXOKAY are
//! compared with the expectation (address window, error ranges, a mirror of the exclusive monitor).
//!
//! A scripted interface ([`Manager::push`]) lets bridges use the Manager as their AHB engine; beat results are queued in
//! [`Manager::results`].

use std::collections::VecDeque;

use super::addr;
use super::sub::{ErrRange, err_for};
use super::*;
use crate::mem::Memory;
use crate::types::Rng;

/// One burst to perform (a scripted burst or one generated at random).
#[derive(Clone, Debug, Default)]
pub struct Burst {
    pub write: bool,
    pub addr: u64,
    pub size: u8,
    pub kind: u8,
    pub beats: u32,
    /// BUSY cycles inserted before beat `i` (index 0 unused)
    pub busy: Vec<u32>,
    /// INCR only: end the burst with a BUSY (C 3.6.1)
    pub trail_busy: bool,
    pub prot: u8,
    pub nonsec: bool,
    pub master: u32,
    pub lock: bool,
    pub excl: bool,
    pub auser: u64,
    pub wuser: u64,
    /// IDLE cycles before the burst
    pub gap: u32,
    /// per beat, bus-wide lane arrays (active lanes valid)
    pub data: Vec<Vec<u8>>,
    pub strb: Vec<u128>,
    /// locked read-modify-write: the write data is the complement of the previous read's data
    pub not_prev: bool,
    pub tag: u64,
}

/// One completed beat (scripted use).
#[derive(Clone, Debug)]
pub struct BeatResult {
    pub tag: u64,
    pub beat: u32,
    pub addr: u64,
    pub write: bool,
    /// HRDATA as sampled (bus-wide)
    pub data: Vec<u8>,
    pub err: bool,
    pub exokay: bool,
    pub last: bool,
}

#[derive(Clone, Debug)]
pub struct MgrCfg {
    pub cfg: AhbCfg,
    pub seed: u64,
    /// Random bursts to generate (an exclusive or locked sequence counts as one).
    pub n_txns: u32,
    pub addr_lo: u64,
    /// exclusive; both are multiples of 1KB
    pub addr_hi: u64,
    /// HBURST values the generator may use
    pub kinds: Vec<u8>,
    pub narrow: bool,
    /// largest HSIZE the generator uses (capped at the bus width)
    pub max_size: u8,
    pub write_pct: u32,
    /// probability (percent) of BUSY cycles before a beat / of a trailing BUSY on INCR
    pub busy_pct: u32,
    pub gap_max: u32,
    /// percent of bursts started with no IDLE before them
    pub b2b_pct: u32,
    /// percent: during a waited transfer take a permitted change (IDLE to NONSEQ, BUSY to SEQ)
    pub early_pct: u32,
    /// percent: cancel the rest of a burst when the first ERROR cycle is seen
    pub cancel_pct: u32,
    pub lock_pct: u32,
    pub excl_pct: u32,
    /// HMASTER values 0..n_masters
    pub n_masters: u32,
    /// the Subordinate has an exclusive monitor (EXOKAY expected on a clean exclusive sequence)
    pub expect_excl: bool,
    pub err: Vec<ErrRange>,
    /// accesses outside `[mem_base, mem_base + mem_size)` get ERROR (0 = unlimited)
    pub mem_base: u64,
    pub mem_size: u64,
    /// probability (percent) of an address outside the window (needs a default Subordinate or a window)
    pub unmapped_pct: u32,
    pub random_strb: bool,
    /// drive random data on unused lanes, HWDATA while idle, and a random IDLE address / control
    pub junk: bool,
    pub max_cycles: u64,
    /// compare against the shadow memory (off for scripted use)
    pub check: bool,
}

impl MgrCfg {
    pub fn new(cfg: AhbCfg) -> Self {
        let excl = cfg.excl;
        MgrCfg {
            cfg,
            seed: 1,
            n_txns: 100,
            addr_lo: 0,
            addr_hi: 0x1000,
            kinds: vec![SINGLE, INCR, WRAP4, INCR4, WRAP8, INCR8, WRAP16, INCR16],
            narrow: true,
            max_size: 7,
            write_pct: 50,
            busy_pct: 0,
            gap_max: 2,
            b2b_pct: 50,
            early_pct: 0,
            cancel_pct: 0,
            lock_pct: 0,
            excl_pct: 0,
            n_masters: if excl { 2 } else { 1 },
            expect_excl: excl,
            err: Vec::new(),
            mem_base: 0,
            mem_size: 0,
            unmapped_pct: 0,
            random_strb: true,
            junk: false,
            max_cycles: 2_000_000,
            check: true,
        }
    }
    pub fn stress(cfg: AhbCfg, seed: u64) -> Self {
        let lock = 8;
        let excl = if cfg.excl { 8 } else { 0 };
        MgrCfg { seed, n_txns: 400, busy_pct: 25, gap_max: 3, b2b_pct: 60, early_pct: 50, cancel_pct: 50, lock_pct: lock, excl_pct: excl, junk: true, ..Self::new(cfg) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum P {
    Idle,
    Busy,
    Beat,
}

#[derive(Clone, Debug)]
struct Act {
    b: Burst,
    idx: u32,
    busy_left: u32,
    trail_done: bool,
    addrs: Vec<u64>,
}

#[derive(Clone, Debug)]
struct Dp {
    b: Burst,
    idx: u32,
    addr: u64,
    data: Vec<u8>,
    strb: u128,
    expect_err: bool,
}

#[derive(Clone, Debug, Default)]
pub struct MgrStats {
    pub bursts: [u64; 8],
    pub beats: u64,
    pub writes: u64,
    pub reads: u64,
    pub busy: u64,
    pub errors: u64,
    pub cancelled: u64,
    pub early_changes: u64,
    pub locked_seqs: u64,
    pub excl_seqs: u64,
    pub excl_ok: u64,
    pub excl_failed: u64,
    pub narrow: u64,
    pub sparse: u64,
    pub wrap_wrapped: u64,
}

pub struct Manager {
    pub sig: AhbM,
    pub cfg: MgrCfg,
    pub stats: MgrStats,
    pub errors: Vec<String>,
    pub results: VecDeque<BeatResult>,
    rng: Rng,
    queue: VecDeque<Burst>,
    generated: u32,
    pending: Option<Burst>,
    act: Option<Act>,
    gap_left: u32,
    p: P,
    dp: Option<Dp>,
    shadow: Memory,
    resv: Vec<(u32, u64, u8, u8, u8, bool)>,
    last_read: Vec<u8>,
    pub cycle: u64,
    started: bool,
}

impl Manager {
    pub fn new(cfg: MgrCfg) -> Self {
        let rng = Rng::new(cfg.seed);
        let bus = cfg.cfg.data_bytes;
        Manager {
            sig: AhbM { hwdata: vec![0; bus], hwstrb: cfg.cfg.strb_mask(), ..Default::default() },
            cfg,
            stats: MgrStats::default(),
            errors: Vec::new(),
            results: VecDeque::new(),
            rng,
            queue: VecDeque::new(),
            generated: 0,
            pending: None,
            act: None,
            gap_left: 0,
            p: P::Idle,
            dp: None,
            shadow: Memory::new(),
            resv: Vec::new(),
            last_read: Vec::new(),
            cycle: 0,
            started: false,
        }
    }

    /// Queue a scripted burst (performed before any generated ones).
    pub fn push(&mut self, b: Burst) {
        self.queue.push_back(b);
    }

    /// Discard every scripted burst still queued and every unread beat result (a user of the engine that is itself reset: [`Manager::clock`] with `reset_n` LOW drops the
    /// burst in flight but keeps the script, which is what a scripted test wants and what a bridge must not).
    pub fn discard_queued(&mut self) {
        self.queue.clear();
        self.results.clear();
    }

    pub fn shadow(&self) -> &Memory {
        &self.shadow
    }

    fn has_work(&self) -> bool {
        self.act.is_some() || self.pending.is_some() || !self.queue.is_empty() || self.generated < self.cfg.n_txns
    }

    pub fn done(&self) -> bool {
        !self.has_work() && self.dp.is_none() && self.started
    }

    // ---- traffic generation

    fn rand_data(&mut self) -> Vec<u8> {
        (0..self.cfg.cfg.data_bytes).map(|_| self.rng.next_u64() as u8).collect()
    }

    fn pick_addr(&mut self, size: u8, kind: u8) -> (u64, u32) {
        let sz = addr::size_bytes(size);
        let c = &self.cfg;
        let unm = c.unmapped_pct > 0 && self.rng.pct(c.unmapped_pct);
        let (lo, hi) = if unm { (c.addr_hi, c.addr_hi + 0x1000) } else { (c.addr_lo, c.addr_hi) };
        let mut a = lo + self.rng.below((hi - lo) / sz) * sz;
        let n = addr::beats(kind);
        let beats = match n {
            Some(n) => n,
            None => 1 + self.rng.below(u64::from(addr::beats_to_1k(a, size).min(24))) as u32,
        };
        if addr::is_incr(kind) && kind != INCR && addr::crosses_1k(a, size, beats) {
            // slide the start down so the burst ends at the 1KB boundary
            let room = addr::beats_to_1k(a, size);
            a -= u64::from(beats - room) * sz;
        }
        (a, beats)
    }

    fn gen_burst(&mut self, master_override: Option<u32>, write: Option<bool>) -> Burst {
        let bus_sz = self.cfg.cfg.full_size().min(self.cfg.max_size);
        let size = if self.cfg.narrow { self.rng.below(u64::from(bus_sz) + 1) as u8 } else { bus_sz };
        let size = size.min(bus_sz);
        let kinds = self.cfg.kinds.clone();
        let kind = kinds[self.rng.below(kinds.len() as u64) as usize];
        let (a, beats) = self.pick_addr(size, kind);
        let w = write.unwrap_or_else(|| self.rng.pct(self.cfg.write_pct));
        let c = self.cfg.clone();
        let ext = c.cfg.ext_mem;
        let prot = if ext {
            loop {
                let h = self.rng.below(128) as u8;
                if addr::hprot_valid(h, true) {
                    break h;
                }
            }
        } else {
            self.rng.below(16) as u8
        };
        let mut busy = vec![0u32; beats as usize];
        if beats > 1 && c.busy_pct > 0 {
            for b in busy.iter_mut().skip(1) {
                if self.rng.pct(c.busy_pct) {
                    *b = 1 + self.rng.below(3) as u32;
                }
            }
        }
        let trail_busy = kind == INCR && c.busy_pct > 0 && self.rng.pct(c.busy_pct);
        let mut data = Vec::new();
        let mut strb = Vec::new();
        let sz = addr::size_bytes(size);
        let addrs = addr::burst_addrs(a, size, kind, beats);
        for &ba in &addrs {
            data.push(self.rand_data());
            let active = addr::lane_mask(ba, size, c.cfg.data_bytes, c.cfg.endian);
            let mut st = active;
            if c.cfg.write_strobes && c.random_strb && self.rng.pct(40) {
                st = u128::from(self.rng.next_u64()) & active;
            }
            if c.cfg.write_strobes && c.junk {
                st |= u128::from(self.rng.next_u64()) & !active & c.cfg.strb_mask();
            } else if !c.cfg.write_strobes {
                st = c.cfg.strb_mask();
            }
            strb.push(st);
        }
        let _ = sz;
        let b2b = self.rng.pct(c.b2b_pct);
        let gap = if b2b { 0 } else { self.rng.below(u64::from(c.gap_max) + 1) as u32 };
        let master = master_override.unwrap_or_else(|| if c.n_masters > 1 { self.rng.below(u64::from(c.n_masters)) as u32 } else { 0 });
        Burst {
            write: w,
            addr: a,
            size,
            kind,
            beats,
            busy,
            trail_busy,
            prot,
            nonsec: c.cfg.secure && self.rng.pct(50),
            master,
            lock: false,
            excl: false,
            auser: if c.cfg.user_req_bits > 0 { self.rng.next_u64() & (u64::MAX >> (64 - c.cfg.user_req_bits.min(64))) } else { 0 },
            wuser: if c.cfg.user_data_bits > 0 { self.rng.next_u64() & (u64::MAX >> (64 - c.cfg.user_data_bits.min(64))) } else { 0 },
            gap,
            data,
            strb,
            not_prev: false,
            tag: 0,
        }
    }

    fn single(&mut self, b: &mut Burst, write: bool) {
        b.write = write;
        b.kind = if self.rng.pct(50) { SINGLE } else { INCR };
        b.beats = 1;
        b.busy = vec![0];
        b.trail_busy = false;
        b.data.truncate(1);
        b.strb.truncate(1);
        b.addr &= !(addr::size_bytes(b.size) - 1);
    }

    /// Generate the next item(s) of the random plan into the queue.
    fn generate(&mut self) {
        self.generated += 1;
        let c = self.cfg.clone();
        if c.cfg.excl && c.excl_pct > 0 && self.rng.pct(c.excl_pct) {
            // read-exclusive, interference by other Managers, write-exclusive
            self.stats.excl_seqs += 1;
            let t = if c.n_masters > 1 { self.rng.below(u64::from(c.n_masters)) as u32 } else { 0 };
            let mut r = self.gen_burst(Some(t), Some(false));
            self.single(&mut r, false);
            r.excl = true;
            r.gap = r.gap.max(1);
            let mut w = r.clone();
            w.write = true;
            w.data = vec![self.rand_data()];
            let active = addr::lane_mask(w.addr, w.size, c.cfg.data_bytes, c.cfg.endian);
            w.strb = vec![if c.cfg.write_strobes && self.rng.pct(30) { u128::from(self.rng.next_u64()) & active } else { active | if c.cfg.write_strobes { 0 } else { c.cfg.strb_mask() } }];
            w.gap = 1 + self.rng.below(3) as u32;
            let no_read = self.rng.pct(15);
            if !no_read {
                self.queue.push_back(r.clone());
            }
            if c.n_masters > 1 {
                for _ in 0..self.rng.below(3) {
                    let mut o = self.gen_burst(None, None);
                    o.master = (t + 1 + self.rng.below(u64::from(c.n_masters - 1)) as u32) % c.n_masters;
                    if self.rng.pct(50) {
                        // hit the reserved location
                        o.write = true;
                        o.size = r.size;
                        o.kind = SINGLE;
                        o.beats = 1;
                        o.busy = vec![0];
                        o.trail_busy = false;
                        o.addr = r.addr;
                        o.data.truncate(1);
                        o.strb = vec![addr::lane_mask(o.addr, o.size, c.cfg.data_bytes, c.cfg.endian) | if c.cfg.write_strobes { 0 } else { c.cfg.strb_mask() }];
                    }
                    self.queue.push_back(o);
                }
            }
            self.queue.push_back(w);
            return;
        }
        if c.lock_pct > 0 && self.rng.pct(c.lock_pct) {
            // SWP: locked read then locked write of the complement, same address
            self.stats.locked_seqs += 1;
            let mut r = self.gen_burst(None, Some(false));
            self.single(&mut r, false);
            r.lock = true;
            let mut w = r.clone();
            w.write = true;
            w.not_prev = true;
            w.gap = 0;
            w.data = vec![self.rand_data()];
            let active = addr::lane_mask(w.addr, w.size, c.cfg.data_bytes, c.cfg.endian);
            w.strb = vec![active | if c.cfg.write_strobes { 0 } else { c.cfg.strb_mask() }];
            self.queue.push_back(r);
            self.queue.push_back(w);
            // the IDLE after a locked sequence (recommended) is the next burst's gap
            let mut n = self.gen_burst(None, None);
            n.gap = n.gap.max(1);
            self.queue.push_back(n);
            return;
        }
        let b = self.gen_burst(None, None);
        self.queue.push_back(b);
    }

    // ---- presentation

    fn expect_err(&self, a: u64, write: bool) -> bool {
        let c = &self.cfg;
        (c.mem_size != 0 && (a < c.mem_base || a >= c.mem_base + c.mem_size)) || err_for(&c.err, a, write) || (c.unmapped_pct > 0 && a >= c.addr_hi)
    }

    fn set_idle_sig(&mut self) {
        let junk = self.cfg.junk;
        self.sig.htrans = IDLE;
        if junk {
            let sz = addr::size_bytes(self.rng.below(u64::from(self.cfg.cfg.full_size()) + 1) as u8);
            let hi = (self.cfg.addr_hi - self.cfg.addr_lo).max(sz);
            self.sig.haddr = self.cfg.addr_lo + self.rng.below(hi / sz) * sz;
            self.sig.hwrite = self.rng.pct(50);
            self.sig.hsize = self.rng.below(u64::from(self.cfg.cfg.full_size()) + 1) as u8;
            self.sig.hburst = self.rng.below(8) as u8;
        }
        self.sig.hmastlock = false;
        self.sig.hexcl = false;
    }

    fn drive_beat(&mut self, trans: u8, addr_: u64) {
        let (b, _idx) = {
            let a = self.act.as_ref().expect("active burst");
            (a.b.clone(), a.idx)
        };
        self.sig.htrans = trans;
        self.sig.haddr = addr_;
        self.sig.hwrite = b.write;
        self.sig.hsize = b.size;
        self.sig.hburst = b.kind;
        self.sig.hprot = b.prot;
        self.sig.hmastlock = b.lock;
        self.sig.hnonsec = b.nonsec;
        self.sig.hexcl = b.excl;
        self.sig.hmaster = b.master;
        self.sig.hauser = b.auser;
    }

    /// Decide what the address phase of the coming cycle shows.
    fn present_next(&mut self) {
        if self.act.is_none() && self.pending.is_none() {
            if self.queue.is_empty() && self.generated < self.cfg.n_txns {
                self.generate();
            }
            self.pending = self.queue.pop_front();
            self.gap_left = self.pending.as_ref().map_or(0, |b| b.gap);
        }
        if self.act.is_none() {
            if self.gap_left > 0 || self.pending.is_none() {
                self.p = P::Idle;
                self.set_idle_sig();
                return;
            }
            let b = self.pending.take().expect("pending burst");
            let addrs = addr::burst_addrs(b.addr, b.size, b.kind, b.beats);
            self.stats.bursts[(b.kind & 7) as usize] += 1;
            if addr::size_bytes(b.size) < self.cfg.cfg.data_bytes as u64 {
                self.stats.narrow += 1;
            }
            if addr::is_wrap(b.kind) && addrs.windows(2).any(|w| w[1] < w[0]) {
                self.stats.wrap_wrapped += 1;
            }
            self.act = Some(Act { b, idx: 0, busy_left: 0, trail_done: false, addrs });
        }
        let (idx, busy_left, trail, n, next) = {
            let a = self.act.as_ref().expect("active burst");
            (a.idx, a.busy_left, a.b.trail_busy && !a.trail_done, a.b.beats, a.addrs.get(a.idx as usize).copied())
        };
        if idx >= n {
            if trail {
                let a = self.act.as_ref().expect("active burst");
                let last = *a.addrs.last().expect("beat");
                let nx = addr::next_addr(last, a.b.size, a.b.kind);
                self.p = P::Busy;
                self.drive_beat(BUSY, nx);
            } else {
                self.act = None;
                self.present_next();
            }
            return;
        }
        if busy_left > 0 {
            self.p = P::Busy;
            self.drive_beat(BUSY, next.expect("address"));
        } else {
            self.p = P::Beat;
            self.drive_beat(if idx == 0 { NONSEQ } else { SEQ }, next.expect("address"));
        }
    }

    /// The presented address phase is accepted (HREADY HIGH).
    fn accept(&mut self) {
        match self.p {
            P::Idle => {
                self.gap_left = self.gap_left.saturating_sub(1);
            }
            P::Busy => {
                self.stats.busy += 1;
                let a = self.act.as_mut().expect("active burst");
                if a.busy_left > 0 {
                    a.busy_left -= 1;
                } else {
                    a.trail_done = true;
                }
            }
            P::Beat => {
                let a = self.act.as_mut().expect("active burst");
                let i = a.idx as usize;
                let addr_ = a.addrs[i];
                let data = a.b.data.get(i).cloned().unwrap_or_default();
                let strb = a.b.strb.get(i).copied().unwrap_or(0);
                let b = a.b.clone();
                a.idx += 1;
                a.busy_left = if a.idx < a.b.beats { a.b.busy.get(a.idx as usize).copied().unwrap_or(0) } else { 0 };
                let idx = a.idx - 1;
                let finished = a.idx >= a.b.beats && !a.b.trail_busy;
                let expect_err = self.expect_err(addr_, b.write);
                self.dp = Some(Dp { b, idx, addr: addr_, data, strb, expect_err });
                self.stats.beats += 1;
                if finished {
                    self.act = None;
                }
            }
        }
    }

    fn lane_bytes(&self, d: &Dp) -> Vec<(u64, usize)> {
        let sz = addr::size_bytes(d.b.size);
        let lo = d.addr & !(sz - 1);
        (0..sz).map(|i| (lo + i, addr::lane_of_byte(lo + i, self.cfg.cfg.data_bytes, self.cfg.cfg.endian))).collect()
    }

    fn finish_dp(&mut self, d: Dp, s: &AhbS) {
        let c = self.cfg.clone();
        let err = s.hresp;
        let mut err_reported = false;
        if self.cfg.check && err != d.expect_err {
            self.errors.push(format!("cycle {}: {} {:#x} beat {}: HRESP ERROR = {err}, expected {}", self.cycle, if d.b.write { "write" } else { "read" }, d.addr, d.idx, d.expect_err));
        }
        if err {
            self.stats.errors += 1;
        }
        let key = (d.b.master, d.addr, d.b.size, d.b.prot, d.b.kind, d.b.nonsec);
        let lanes = self.lane_bytes(&d);
        let mut exokay_expected = false;
        if d.b.excl && c.cfg.excl && !err {
            exokay_expected = c.expect_excl && (!d.b.write || self.resv.contains(&key));
        }
        if self.cfg.check && c.cfg.excl && !err && s.hexokay != exokay_expected {
            self.errors.push(format!("cycle {}: exclusive {} {:#x}: HEXOKAY = {}, expected {exokay_expected}", self.cycle, if d.b.write { "write" } else { "read" }, d.addr, s.hexokay));
        }
        if d.b.write {
            self.stats.writes += 1;
            if c.cfg.write_strobes && d.strb & addr::lane_mask(d.addr, d.b.size, c.cfg.data_bytes, c.cfg.endian) != addr::lane_mask(d.addr, d.b.size, c.cfg.data_bytes, c.cfg.endian) {
                self.stats.sparse += 1;
            }
            if d.b.excl {
                if exokay_expected {
                    self.stats.excl_ok += 1;
                } else if !err {
                    self.stats.excl_failed += 1;
                }
                self.resv.retain(|r| r.0 != d.b.master);
            }
            let applies = !err && (!d.b.excl || exokay_expected);
            if applies {
                let mut touched = Vec::new();
                for &(a, lane) in &lanes {
                    if !c.cfg.write_strobes || d.strb >> lane & 1 != 0 {
                        self.shadow.write_byte(a, d.data.get(lane).copied().unwrap_or(0));
                    }
                    touched.push(a);
                }
                self.resv.retain(|r| {
                    let rs = addr::size_bytes(r.2);
                    let rlo = r.1 & !(rs - 1);
                    !touched.iter().any(|&a| a >= rlo && a < rlo + rs)
                });
            }
        } else {
            self.stats.reads += 1;
            if !err {
                self.last_read = vec![0; c.cfg.data_bytes];
                for &(a, lane) in &lanes {
                    let got = s.rbyte(lane);
                    self.last_read[lane] = got;
                    if self.cfg.check && !err_reported && got != self.shadow.read_byte(a) {
                        self.errors.push(format!("cycle {}: read {:#x}: byte {:#x} = {:#x}, expected {:#x}", self.cycle, d.addr, a, got, self.shadow.read_byte(a)));
                        err_reported = true;
                    }
                }
                if d.b.excl && exokay_expected {
                    self.resv.retain(|r| r.0 != d.b.master);
                    self.resv.push(key);
                }
            }
        }
        if !self.cfg.check {
            self.results.push_back(BeatResult { tag: d.b.tag, beat: d.idx, addr: d.addr, write: d.b.write, data: s.hrdata.clone(), err, exokay: s.hexokay, last: d.idx + 1 == d.b.beats });
        }
    }

    fn drive_wdata(&mut self) {
        let bus = self.cfg.cfg.data_bytes;
        let junk = self.cfg.junk;
        let mut w: Vec<u8> = if junk { self.rand_data() } else { vec![0; bus] };
        let mut strb = if self.cfg.cfg.write_strobes { 0 } else { self.cfg.cfg.strb_mask() };
        if let Some(d) = self.dp.clone()
            && d.b.write
        {
            let lanes = self.lane_bytes(&d);
            let src = if d.b.not_prev && !self.last_read.is_empty() { Some(self.last_read.clone()) } else { None };
            for &(_, lane) in &lanes {
                w[lane] = match &src {
                    Some(r) => !r[lane],
                    None => d.data.get(lane).copied().unwrap_or(0),
                };
            }
            strb = d.strb;
            self.sig.hwuser = d.b.wuser;
            // a `not_prev` beat's data is only known now: keep it for the scoreboard
            if d.b.not_prev && let Some(dpm) = self.dp.as_mut() {
                dpm.data = w.clone();
            }
        }
        self.sig.hwdata = w;
        self.sig.hwstrb = strb;
    }

    pub fn clock(&mut self, reset_n: bool, s: &AhbS) {
        self.clock_ex(reset_n, s, true);
    }

    /// As [`Manager::clock`]; `addr_taken` false means the presented address phase was not on the bus (an arbiter gave the bus to
    /// another Manager): the data phase of this Manager still completes, the address phase is held.
    pub fn clock_ex(&mut self, reset_n: bool, s: &AhbS, addr_taken: bool) {
        if !reset_n {
            self.sig = AhbM { hwdata: vec![0; self.cfg.cfg.data_bytes], hwstrb: self.cfg.cfg.strb_mask(), ..Default::default() };
            self.act = None;
            self.pending = None;
            self.dp = None;
            self.p = P::Idle;
            self.gap_left = 0;
            return;
        }
        self.cycle += 1;
        if s.hready {
            if let Some(d) = self.dp.take() {
                self.finish_dp(d, s);
            }
            if addr_taken {
                self.accept();
                self.present_next();
            }
            self.started = true;
        } else {
            self.waited(s);
        }
        self.drive_wdata();
    }

    /// Permitted changes while the Subordinate holds HREADY LOW (C 3.7).
    fn waited(&mut self, s: &AhbS) {
        if s.hresp && self.cfg.cancel_pct > 0 && matches!(self.p, P::Beat | P::Busy) && self.act.as_ref().is_some_and(|a| a.idx > 0 && a.idx < a.b.beats) && self.rng.pct(self.cfg.cancel_pct) {
            // first ERROR cycle: cancel the rest of the burst (HTRANS to IDLE during the two-cycle response)
            self.act = None;
            self.stats.cancelled += 1;
            self.p = P::Idle;
            self.gap_left = 0;
            self.pending = None;
            self.set_idle_sig();
            return;
        }
        if s.hresp {
            return;
        }
        let pct = self.cfg.early_pct;
        if pct == 0 || !self.rng.pct(pct) {
            if self.p == P::Idle && self.cfg.junk {
                self.set_idle_sig(); // the IDLE address may change freely
            }
            return;
        }
        match self.p {
            P::Idle => {
                if self.act.is_none() && (self.pending.is_some() || !self.queue.is_empty() || self.generated < self.cfg.n_txns) {
                    if self.pending.is_none() && self.queue.is_empty() {
                        self.generate();
                    }
                    if self.pending.is_none() {
                        self.pending = self.queue.pop_front();
                        self.gap_left = self.pending.as_ref().map_or(0, |b| b.gap);
                    }
                    // never start an exclusive transfer while the data phase of an exclusive transfer of the same HMASTER is in progress (C 10.4)
                    let blocked = match (&self.dp, &self.pending) {
                        (Some(d), Some(p)) => d.b.excl && p.excl && d.b.master == p.master,
                        _ => false,
                    };
                    if !blocked {
                        self.gap_left = 0;
                        self.present_next();
                        if self.p != P::Idle {
                            self.stats.early_changes += 1;
                        }
                    }
                }
            }
            P::Busy => {
                if let Some(a) = self.act.as_mut()
                    && a.busy_left > 0
                    && a.idx < a.b.beats
                {
                    a.busy_left = 0;
                    self.stats.early_changes += 1;
                    self.present_next();
                }
            }
            P::Beat => {}
        }
    }
}
