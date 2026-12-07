// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Wishbone Master model: bus cycles of four kinds (single, block, read-modify-write, registered-feedback burst with constant or
//! incrementing / wrapping addresses), classic or pipelined, with configurable gaps, a shadow-memory scoreboard and ERR / RTY handling
//! (an ERR aborts the cycle, an RTY restarts it).
//!
//! Scoreboard: a write takes effect in the shadow memory when its termination is seen, a read is compared with the shadow when its
//! termination is seen (data under `SEL` only), so effects follow the order the Slave executes them in. `ADR` is a word address;
//! memory byte address = `ADR * data_bytes`.

use std::collections::VecDeque;

use amba::mem::Memory;
use amba::types::Rng;

use crate::types::*;

/// Word-address window the Slave answers with `ERR`.
#[derive(Clone, Debug)]
pub struct ErrWin {
    pub lo: u64,
    /// exclusive
    pub hi: u64,
}

pub fn in_win(w: &[ErrWin], adr: u64) -> bool {
    w.iter().any(|e| adr >= e.lo && adr < e.hi)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Single,
    Block,
    Rmw,
    Burst,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Beat {
    pub write: bool,
    pub adr: u64,
    /// write data (RMW write: the constant xored into the value read)
    pub dat: u64,
    pub sel: u8,
    pub cti: u8,
    pub bte: u8,
}

/// One bus cycle (CYC asserted for all of its beats).
#[derive(Clone, Debug)]
pub struct WbCycle {
    /// caller's tag, returned in the [`CycleResult`]
    pub tag: u64,
    pub kind: Kind,
    pub beats: Vec<Beat>,
}

/// The outcome of one finished bus cycle (a bridge reads it).
#[derive(Clone, Debug, Default)]
pub struct CycleResult {
    pub tag: u64,
    /// the cycle ended with `ERR` (or gave up after too many `RTY`s)
    pub err: bool,
    /// data of the read beats, in order
    pub reads: Vec<u64>,
}

#[derive(Clone, Debug)]
pub struct MasterCfg {
    pub cfg: WbCfg,
    pub seed: u64,
    pub n_cycles: u32,
    pub adr_lo: u64,
    pub adr_hi: u64,
    pub write_pct: u32,
    pub block_pct: u32,
    pub rmw_pct: u32,
    pub burst_pct: u32,
    pub max_block: u32,
    /// percent: `STB` is LOW for a few cycles between beats of one bus cycle
    pub stb_gap_pct: u32,
    /// idle cycles with `CYC` LOW between bus cycles, uniform in `0..=idle_max`
    pub idle_max: u32,
    /// pipelined: requests in flight
    pub max_out: usize,
    pub err: Vec<ErrWin>,
    /// restarts of one bus cycle on `RTY` before the Master gives up
    pub max_retry: u32,
    pub max_cycles: u64,
    /// percent of BLOCK cycles that assert `LOCK_O` (RMW cycles always do when this is non-zero); 0 = `LOCK_O` is never driven
    pub lock_pct: u32,
}

impl MasterCfg {
    pub fn new(cfg: WbCfg) -> Self {
        let burst = if cfg.cti { 25 } else { 0 };
        MasterCfg { cfg, seed: 1, n_cycles: 200, adr_lo: 0, adr_hi: 0x400, write_pct: 50, block_pct: 15, rmw_pct: 10, burst_pct: burst, max_block: 5, stb_gap_pct: 20, idle_max: 2, max_out: 4, err: Vec::new(), max_retry: 50, max_cycles: 2_000_000, lock_pct: 0 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MasterStats {
    pub writes: u64,
    pub reads: u64,
    pub errors: u64,
    pub retries: u64,
    pub cycles_single: u64,
    pub cycles_block: u64,
    pub cycles_rmw: u64,
    pub cycles_burst: u64,
    pub burst_beats: u64,
    pub wrap_bursts: u64,
}

pub struct Master {
    pub sig: WbM,
    pub cfg: MasterCfg,
    rng: Rng,
    shadow: Memory,
    queue: VecDeque<WbCycle>,
    generated: u32,
    cur: Option<WbCycle>,
    /// beats of `cur` issued (presented and accepted) so far
    issued: usize,
    /// beats completed (terminated)
    completed: usize,
    outq: VecDeque<usize>,
    /// idle cycles before the next bus cycle / the next beat
    idle: u32,
    retries: u32,
    pub errors: Vec<String>,
    pub stats: MasterStats,
    pub cycle: u64,
    orig: Option<WbCycle>,
    /// record a [`CycleResult`] per finished bus cycle (for bridges)
    pub keep_results: bool,
    pub results: VecDeque<CycleResult>,
    cur_reads: Vec<u64>,
    rmw_value: Option<u64>,
}

impl Master {
    pub fn new(cfg: MasterCfg) -> Self {
        let rng = Rng::new(cfg.seed);
        Master { sig: WbM::default(), cfg, rng, shadow: Memory::new(), queue: VecDeque::new(), generated: 0, cur: None, issued: 0, completed: 0, outq: VecDeque::new(), idle: 0, retries: 0, errors: Vec::new(), stats: MasterStats::default(), cycle: 0, orig: None, keep_results: false, results: VecDeque::new(), cur_reads: Vec::new(), rmw_value: None }
    }

    /// Queue a scripted bus cycle (performed before the random ones).
    pub fn push(&mut self, c: WbCycle) {
        self.queue.push_back(c);
    }

    /// Discard every scripted bus cycle still queued and every unread result: [`Master::clock`] in reset drops the cycle in progress but keeps the script (what a scripted
    /// test wants and what a bridge that is itself reset must not).
    pub fn discard_queued(&mut self) {
        self.queue.clear();
        self.results.clear();
    }

    pub fn shadow(&self) -> &Memory {
        &self.shadow
    }

    pub fn done(&self) -> bool {
        self.cur.is_none() && self.queue.is_empty() && self.generated >= self.cfg.n_cycles && !self.sig.cyc
    }

    fn word_mask(&self) -> u64 {
        self.cfg.cfg.data_mask()
    }

    fn rand_sel(&mut self) -> u8 {
        let c = &self.cfg.cfg;
        if self.rng.pct(50) { c.sel_mask() } else { 1 + self.rng.below(u64::from(c.sel_mask())) as u8 }
    }

    fn rand_adr(&mut self) -> u64 {
        self.cfg.adr_lo + self.rng.below(self.cfg.adr_hi - self.cfg.adr_lo)
    }

    fn rand_dat(&mut self) -> u64 {
        self.rng.next_u64() & self.word_mask()
    }

    fn gen_cycle(&mut self) -> WbCycle {
        let c = self.cfg.cfg.clone();
        let roll = self.rng.below(100) as u32;
        let (bp, rp, kp) = (self.cfg.burst_pct, self.cfg.rmw_pct, self.cfg.block_pct);
        if c.cti && roll < bp {
            let write = self.rng.pct(self.cfg.write_pct);
            let sel = self.rand_sel();
            let constant = self.rng.pct(30);
            let bte = if constant { 0 } else { self.rng.below(4) as u8 };
            let n = if bte == 0 { 2 + self.rng.below(6) as usize } else { 2usize << bte };
            // the address window starts 16-word aligned and is at least 32 words, so a wrap window and a linear run both fit
            let mut adr = self.cfg.adr_lo + self.rng.below(self.cfg.adr_hi - self.cfg.adr_lo - 16);
            let mut beats = Vec::new();
            for i in 0..n {
                let cti = if i + 1 == n { CTI_EOB } else if constant { CTI_CONST } else { CTI_INC };
                let dat = self.rand_dat();
                beats.push(Beat { write, adr, dat, sel, cti, bte });
                if !constant {
                    adr = next_adr(adr, bte);
                }
            }
            return WbCycle { tag: 0, kind: Kind::Burst, beats };
        }
        if roll < bp + rp {
            let adr = self.rand_adr();
            let k = self.rand_dat();
            let full = c.sel_mask();
            return WbCycle { tag: 0, kind: Kind::Rmw, beats: vec![Beat { write: false, adr, dat: 0, sel: full, cti: CTI_CLASSIC, bte: 0 }, Beat { write: true, adr, dat: k, sel: full, cti: CTI_CLASSIC, bte: 0 }] };
        }
        if roll < bp + rp + kp {
            let n = 2 + self.rng.below(u64::from(self.cfg.max_block.max(2) - 1)) as usize;
            let beats = (0..n)
                .map(|_| {
                    let write = self.rng.pct(self.cfg.write_pct);
                    Beat { write, adr: self.rand_adr(), dat: self.rand_dat(), sel: self.rand_sel(), cti: CTI_CLASSIC, bte: 0 }
                })
                .collect();
            return WbCycle { tag: 0, kind: Kind::Block, beats };
        }
        let write = self.rng.pct(self.cfg.write_pct);
        let cti = if c.cti && self.rng.pct(50) { CTI_EOB } else { CTI_CLASSIC };
        WbCycle { tag: 0, kind: Kind::Single, beats: vec![Beat { write, adr: self.rand_adr(), dat: self.rand_dat(), sel: self.rand_sel(), cti, bte: 0 }] }
    }

    fn next_cycle(&mut self) -> Option<WbCycle> {
        if let Some(c) = self.queue.pop_front() {
            return Some(c);
        }
        if self.generated < self.cfg.n_cycles {
            self.generated += 1;
            return Some(self.gen_cycle());
        }
        None
    }

    fn present(&mut self, i: usize) {
        if self.cur.as_ref().is_some_and(|k| k.kind == Kind::Rmw && k.beats[i].write) {
            // read-modify-write: the write carries the value read, xored with the cycle's constant
            let k = self.orig.as_ref().expect("cycle").beats[i].dat;
            let v = (self.rmw_value.unwrap_or(0) ^ k) & self.cfg.cfg.data_mask();
            if let Some(c) = self.cur.as_mut() {
                c.beats[i].dat = v;
            }
        }
        let b = self.cur.as_ref().expect("cycle").beats[i].clone();
        let c = self.cfg.cfg.clone();
        let ub = |bits: u32, r: &mut Rng| if bits == 0 { 0 } else { r.next_u64() & (u64::MAX >> (64 - bits.min(64))) };
        self.sig.stb = true;
        self.sig.we = b.write;
        self.sig.adr = b.adr;
        self.sig.sel = b.sel;
        self.sig.dat = if b.write { b.dat & c.data_mask() } else { 0 };
        self.sig.cti = if c.cti { b.cti } else { 0 };
        self.sig.bte = if c.cti { b.bte } else { 0 };
        self.sig.tga = ub(c.tga_bits, &mut self.rng);
        self.sig.tgd = if b.write { ub(c.tgd_bits, &mut self.rng) } else { 0 };
    }

    fn start_cycle(&mut self) {
        let Some(c) = self.next_cycle() else { return };
        match c.kind {
            Kind::Single => self.stats.cycles_single += 1,
            Kind::Block => self.stats.cycles_block += 1,
            Kind::Rmw => self.stats.cycles_rmw += 1,
            Kind::Burst => {
                self.stats.cycles_burst += 1;
                if c.beats[0].bte != 0 && c.beats[0].cti == CTI_INC {
                    self.stats.wrap_bursts += 1;
                }
            }
        }
        self.begin(c);
    }

    fn begin(&mut self, c: WbCycle) {
        self.orig = Some(c.clone());
        self.cur = Some(c);
        self.rmw_value = None;
        self.cur_reads.clear();
        self.issued = 0;
        self.completed = 0;
        self.outq.clear();
        self.sig.cyc = true;
        if self.cfg.lock_pct > 0 {
            let kind = self.cur.as_ref().map(|k| k.kind.clone());
            self.sig.lock = kind == Some(Kind::Rmw) || (kind == Some(Kind::Block) && self.rng.pct(self.cfg.lock_pct));
        }
        let cb = self.cfg.cfg.tgc_bits;
        self.sig.tgc = if cb == 0 { 0 } else { self.rng.next_u64() & (u64::MAX >> (64 - cb.min(64))) };
        self.idle = 0;
        self.present(0);
    }

    fn end_cycle(&mut self) {
        self.cur = None;
        self.sig.cyc = false;
        self.sig.stb = false;
        self.sig.lock = false;
        self.outq.clear();
        self.idle = self.rng.below(u64::from(self.cfg.idle_max) + 1) as u32;
    }

    /// Scoreboard one terminated beat; returns true when the bus cycle must stop (ERR) or restart (RTY).
    fn complete(&mut self, i: usize, s: &WbS) -> Option<bool> {
        let c = self.cfg.cfg.clone();
        let b = self.cur.as_ref().expect("cycle").beats[i].clone();
        let expect_err = c.err && in_win(&self.cfg.err, b.adr);
        if s.rty {
            self.stats.retries += 1;
            return Some(true);
        }
        if s.err != expect_err {
            self.errors.push(format!("cycle {}: {} adr {:#x}: ERR = {}, expected {}", self.cycle, if b.write { "write" } else { "read" }, b.adr, s.err, expect_err));
        }
        if s.err {
            self.stats.errors += 1;
            return Some(false);
        }
        let w = c.data_bytes as u64;
        let base = b.adr * w;
        if b.write {
            self.stats.writes += 1;
            let dat = b.dat;
            for l in 0..c.data_bytes {
                if b.sel >> l & 1 != 0 {
                    self.shadow.write_byte(base + l as u64, (dat >> (8 * l)) as u8);
                }
            }
        } else {
            self.stats.reads += 1;
            let mut want = 0u64;
            for l in 0..c.data_bytes {
                want |= u64::from(self.shadow.read_byte(base + l as u64)) << (8 * l);
            }
            let m = (0..c.data_bytes).filter(|l| b.sel >> l & 1 != 0).fold(0u64, |a, l| a | (0xffu64 << (8 * l)));
            if (s.dat ^ want) & m != 0 {
                self.errors.push(format!("cycle {}: read adr {:#x} sel {:#x}: got {:#x}, expected {:#x}", self.cycle, b.adr, b.sel, s.dat & m, want & m));
            }
            self.cur_reads.push(s.dat & c.data_mask());
            if self.cur.as_ref().is_some_and(|k| k.kind == Kind::Rmw) {
                self.rmw_value = Some(want & c.data_mask());
            }
        }
        if b.cti != CTI_CLASSIC && c.cti {
            self.stats.burst_beats += 1;
        }
        None
    }

    fn finish_cycle(&mut self, err: bool) {
        let tag = self.cur.as_ref().map_or(0, |c| c.tag);
        let reads = std::mem::take(&mut self.cur_reads);
        if self.keep_results {
            self.results.push_back(CycleResult { tag, err, reads });
        }
    }

    /// An ERR / RTY ended the bus cycle: stop it, or restart it (RTY).
    fn abort(&mut self, retry: bool) {
        let cyc = self.orig.clone();
        if !retry || self.retries >= self.cfg.max_retry {
            self.finish_cycle(true);
        }
        self.end_cycle();
        if retry {
            self.retries += 1;
            if self.retries > self.cfg.max_retry {
                self.errors.push(format!("cycle {}: bus cycle retried {} times", self.cycle, self.retries - 1));
                self.retries = 0;
            } else if let Some(c) = cyc {
                self.queue.push_front(c);
                self.idle = self.idle.max(1);
            }
        } else {
            self.retries = 0;
        }
    }

    pub fn clock(&mut self, rst: bool, s: &WbS) {
        if rst {
            self.sig = WbM::default();
            self.cur = None;
            self.outq.clear();
            self.idle = 0;
            return;
        }
        self.cycle += 1;
        if self.cur.is_none() {
            if self.idle > 0 {
                self.idle -= 1;
                return;
            }
            self.start_cycle();
            return;
        }
        if self.cfg.cfg.pipelined { self.clock_pipelined(s) } else { self.clock_classic(s) }
    }

    fn clock_classic(&mut self, s: &WbS) {
        let n = self.cur.as_ref().map_or(0, |c| c.beats.len());
        if self.sig.stb {
            if !s.term() {
                return;
            }
            let i = self.issued;
            if let Some(stop) = self.complete(i, s) {
                self.abort(stop);
                return;
            }
            self.issued += 1;
            self.completed += 1;
            self.sig.stb = false;
            if self.issued == n {
                self.retries = 0;
                self.finish_cycle(false);
                self.end_cycle();
                return;
            }
            self.idle = if self.rng.pct(self.cfg.stb_gap_pct) { 1 + self.rng.below(3) as u32 } else { 0 };
            if self.idle == 0 {
                self.present(self.issued);
            }
        } else if self.idle > 0 {
            self.idle -= 1;
            if self.idle == 0 {
                self.present(self.issued);
            }
        } else {
            self.present(self.issued);
        }
    }

    fn clock_pipelined(&mut self, s: &WbS) {
        let n = self.cur.as_ref().map_or(0, |c| c.beats.len());
        let rmw = self.cur.as_ref().is_some_and(|c| c.kind == Kind::Rmw);
        // request accepted at this edge
        if self.sig.stb && !s.stall {
            self.outq.push_back(self.issued);
            self.issued += 1;
            self.sig.stb = false;
        }
        // response
        if s.term() {
            let Some(i) = self.outq.pop_front() else {
                // a response with nothing outstanding: the checker reports it (PIPE-2); do not crash
                return;
            };
            if let Some(stop) = self.complete(i, s) {
                self.abort(stop);
                return;
            }
            self.completed += 1;
        }
        if self.completed == n {
            self.retries = 0;
            self.finish_cycle(false);
            self.end_cycle();
            return;
        }
        if self.sig.stb {
            return; // held by STALL
        }
        if self.issued < n && self.outq.len() < self.cfg.max_out && !(rmw && !self.outq.is_empty()) {
            if self.idle > 0 {
                self.idle -= 1;
                return;
            }
            self.present(self.issued);
            self.idle = if self.rng.pct(self.cfg.stb_gap_pct) { 1 + self.rng.below(2) as u32 } else { 0 };
        }
    }
}
