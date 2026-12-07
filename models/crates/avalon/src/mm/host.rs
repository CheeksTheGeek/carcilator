// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Avalon-MM Host model: random or scripted reads, writes, bursts and locked read-modify-write sequences, honouring `waitrequest`
//! (holding the command, or `waitrequestAllowance`), pipelined reads (`readdatavalid`, up to `maximumPendingReadTransactions` in flight)
//! or fixed-latency reads, write responses, `beginbursttransfer`, `constantBurstBehavior`. Scoreboard: the expected read data and
//! response of every command is computed from a shadow memory when the command is accepted (the interface is in order and hazard free,
//! Avalon 3.5.6) and compared when the response arrives.

use std::collections::VecDeque;

use amba::mem::Memory;
use amba::types::Rng;

use super::*;

/// A word-address window answered with an error response (transactions whose first address lies inside it).
#[derive(Clone, Debug)]
pub struct ErrWin {
    pub lo: u64,
    /// exclusive
    pub hi: u64,
    pub resp: u8,
}

pub fn err_resp(w: &[ErrWin], addr: u64) -> u8 {
    w.iter().find(|e| addr >= e.lo && addr < e.hi).map_or(RESP_OKAY, |e| e.resp)
}

/// One bus operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AvOp {
    /// read `n` words from `addr` (a burst when n > 1); `be` applies to every beat
    Read { addr: u64, n: u32, be: u128, tag: u64 },
    /// write the beats starting at `addr`
    Write { addr: u64, beats: Vec<(Vec<u8>, u128)>, tag: u64 },
    /// locked read of `addr`, then a write of the value read xor `k` (the write is the last transaction of the locked sequence)
    Rmw { addr: u64, k: u64 },
}

#[derive(Clone, Debug)]
pub struct HostCfg {
    pub cfg: AvmCfg,
    pub seed: u64,
    pub n_ops: u32,
    pub addr_lo: u64,
    pub addr_hi: u64,
    pub write_pct: u32,
    pub rmw_pct: u32,
    /// percent of operations that are bursts (when the interface has `burstcount`)
    pub burst_pct: u32,
    /// percent: a command / beat is presented in a cycle where one could be
    pub valid_pct: u32,
    /// percent: `write` is deasserted for a cycle inside a write burst
    pub pause_pct: u32,
    pub err: Vec<ErrWin>,
    pub max_cycles: u64,
}

impl HostCfg {
    pub fn new(cfg: AvmCfg) -> Self {
        let burst = if cfg.burst_bits > 0 { 40 } else { 0 };
        HostCfg { cfg, seed: 1, n_ops: 200, addr_lo: 0, addr_hi: 0x400, write_pct: 50, rmw_pct: 0, burst_pct: burst, valid_pct: 80, pause_pct: 20, err: Vec::new(), max_cycles: 2_000_000 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct HostStats {
    pub reads: u64,
    pub writes: u64,
    pub read_bursts: u64,
    pub write_bursts: u64,
    pub rmw: u64,
    pub errors: u64,
    pub max_pending: usize,
    pub allowance_beats: u64,
    pub paused_beats: u64,
}

/// The outcome of a finished tagged read / write.
#[derive(Clone, Debug, Default)]
pub struct AvResult {
    pub tag: u64,
    pub resp: u8,
    /// read data beats
    pub data: Vec<Vec<u8>>,
}

/// A read command accepted and not yet fully answered.
struct ExpRead {
    tag: u64,
    data: Vec<Vec<u8>>,
    /// per beat: expected bytes, byteenable, whether the data is checked
    beats: Vec<(Vec<u8>, u128, bool)>,
    resp: u8,
    got: usize,
}

/// Fixed-latency read: compare at edge `due`.
struct FixedRead {
    tag: u64,
    due: u64,
    data: Vec<u8>,
    be: u128,
    resp: u8,
}

#[derive(Clone, Debug)]
struct Cur {
    op: AvOp,
    /// beats of a write already accepted
    beat: usize,
    /// accepted read command (RMW first half) waiting for its data
    rmw_read_done: bool,
}

pub struct Host {
    pub sig: AvM,
    /// fault injection: treat the command of the coming edge as not accepted although `waitrequest` is LOW (responses are still processed)
    pub ignore_accept: bool,
    /// record an [`AvResult`] per finished read / write (for bridges)
    pub keep_results: bool,
    pub results: VecDeque<AvResult>,
    pub cfg: HostCfg,
    rng: Rng,
    shadow: Memory,
    queue: VecDeque<AvOp>,
    generated: u32,
    cur: Option<Cur>,
    exp_reads: VecDeque<ExpRead>,
    fixed: VecDeque<FixedRead>,
    exp_writes: VecDeque<(u8, u64)>,
    /// wait state run (allowance accounting)
    run: u32,
    /// the first cycle of a command was presented (drop `beginbursttransfer` after it)
    first_cycle: bool,
    /// RMW: data read, to build the write
    rmw_val: Option<Vec<u8>>,
    /// first-beat values held for `constantBurstBehavior`
    burst_hold: (u64, u32),
    pub errors: Vec<String>,
    pub stats: HostStats,
    pub cycle: u64,
}

impl Host {
    pub fn new(cfg: HostCfg) -> Self {
        let rng = Rng::new(cfg.seed);
        Host { sig: AvM::default(), ignore_accept: false, keep_results: false, results: VecDeque::new(), cfg, rng, shadow: Memory::new(), queue: VecDeque::new(), generated: 0, cur: None, exp_reads: VecDeque::new(), fixed: VecDeque::new(), exp_writes: VecDeque::new(), run: 0, first_cycle: false, rmw_val: None, burst_hold: (0, 0), errors: Vec::new(), stats: HostStats::default(), cycle: 0 }
    }

    pub fn push(&mut self, op: AvOp) {
        self.queue.push_back(op);
    }

    /// Discard every queued operation and every unread result: [`Host::clock`] in reset drops the operation in progress but keeps the script (what a scripted test
    /// wants and what a bridge that is itself reset must not).
    pub fn discard_queued(&mut self) {
        self.queue.clear();
        self.results.clear();
    }

    pub fn shadow(&self) -> &Memory {
        &self.shadow
    }

    fn pending_reads(&self) -> usize {
        self.exp_reads.len() + self.fixed.len()
    }

    pub fn done(&self) -> bool {
        self.cur.is_none() && self.queue.is_empty() && self.generated >= self.cfg.n_ops && self.exp_reads.is_empty() && self.fixed.is_empty() && self.exp_writes.is_empty() && !self.sig.read && !self.sig.write
    }

    fn rand_bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.rng.next_u64() as u8).collect()
    }

    fn rand_be(&mut self) -> u128 {
        let nb = self.cfg.cfg.data_bytes;
        if !self.cfg.cfg.byteenable || self.rng.pct(40) {
            return self.cfg.cfg.be_mask();
        }
        let lo = self.rng.below(nb as u64) as usize;
        let len = 1 + self.rng.below((nb - lo) as u64) as usize;
        ((1u128 << len) - 1) << lo
    }

    fn gen_op(&mut self) -> AvOp {
        let c = self.cfg.cfg.clone();
        let span = self.cfg.addr_hi - self.cfg.addr_lo;
        let burst = c.burst_bits > 0 && self.rng.pct(self.cfg.burst_pct);
        let n = if burst { 2 + self.rng.below(u64::from(c.max_burst() - 1).max(1)) as u32 } else { 1 }.min(c.max_burst());
        // a line-wrapped burst is a power of two words long (its burst boundary)
        let n = if c.linewrap && n > 1 { 1 << n.ilog2() } else { n };
        let mut addr = self.cfg.addr_lo + self.rng.below(span - u64::from(c.max_burst()));
        if c.burst_boundary && n > 1 {
            addr -= addr % u64::from(c.max_burst());
        }
        if c.lock && self.rng.pct(self.cfg.rmw_pct) && n == 1 {
            return AvOp::Rmw { addr, k: self.rng.next_u64() };
        }
        if self.rng.pct(self.cfg.write_pct) {
            let beats = (0..n).map(|_| (self.rand_bytes(c.data_bytes), self.rand_be())).collect();
            AvOp::Write { addr, beats, tag: 0 }
        } else {
            let be = if n > 1 { c.be_mask() } else { self.rand_be() };
            AvOp::Read { addr, n, be, tag: 0 }
        }
    }

    fn next_op(&mut self) -> Option<AvOp> {
        if let Some(o) = self.queue.pop_front() {
            return Some(o);
        }
        if self.generated < self.cfg.n_ops {
            self.generated += 1;
            return Some(self.gen_op());
        }
        None
    }

    fn word(&self, addr: u64) -> Vec<u8> {
        let nb = self.cfg.cfg.data_bytes as u64;
        (0..nb).map(|l| self.shadow.read_byte(addr * nb + l)).collect()
    }

    fn write_word(&mut self, addr: u64, data: &[u8], be: u128) {
        let nb = self.cfg.cfg.data_bytes as u64;
        for l in 0..nb {
            if be >> l & 1 != 0 {
                self.shadow.write_byte(addr * nb + l, data[l as usize]);
            }
        }
    }

    /// Drive the command (or a beat of it) for the next cycle.
    fn present(&mut self) {
        let c = self.cfg.cfg.clone();
        let cur = self.cur.clone().expect("op");
        let mut m = AvM { lock: self.sig.lock, ..Default::default() };
        let first;
        match &cur.op {
            AvOp::Read { addr, n, be, .. } => {
                m.read = true;
                m.address = *addr;
                m.byteenable = *be;
                m.burstcount = *n;
                first = true;
            }
            AvOp::Rmw { addr, k } => {
                if !cur.rmw_read_done {
                    m.read = true;
                    m.lock = true;
                    first = true;
                } else {
                    m.write = true;
                    m.lock = false;
                    let v = self.rmw_val.clone().expect("the write of a read-modify-write waits for the data of its read");
                    m.writedata = v.iter().enumerate().map(|(i, b)| b ^ (*k >> (8 * (i % 8))) as u8).collect();
                    first = true;
                }
                m.address = *addr;
                m.byteenable = c.be_mask();
                m.burstcount = 1;
            }
            AvOp::Write { addr, beats, .. } => {
                m.write = true;
                let (d, be) = &beats[cur.beat];
                m.writedata = d.clone();
                m.byteenable = *be;
                first = cur.beat == 0;
                if first {
                    m.address = *addr;
                    m.burstcount = beats.len() as u32;
                    self.burst_hold = (m.address, m.burstcount);
                } else if c.constant_burst {
                    (m.address, m.burstcount) = self.burst_hold;
                } else {
                    // the Agent samples address and burstcount only on the first beat: drive garbage (burstcount stays non-zero)
                    m.address = self.rng.next_u64() & ((1u64 << c.addr_bits.min(40)) - 1);
                    m.burstcount = 1 + self.rng.below(u64::from(c.max_burst())) as u32;
                }
            }
        }
        if c.burst_bits == 0 {
            m.burstcount = 1;
        }
        if !c.byteenable {
            m.byteenable = c.be_mask();
        }
        m.beginbursttransfer = c.beginburst && first;
        self.first_cycle = first;
        self.sig = m;
    }

    fn pend_limit_ok(&self, op: &AvOp, rmw_read_done: bool) -> bool {
        let c = &self.cfg.cfg;
        let is_read = matches!(op, AvOp::Read { .. }) || matches!(op, AvOp::Rmw { .. } if !rmw_read_done);
        if is_read && c.rdv && self.pending_reads() >= c.max_pending_reads as usize {
            return false;
        }
        if !is_read && c.wrv && c.max_pending_writes > 0 && self.exp_writes.len() >= c.max_pending_writes as usize {
            return false;
        }
        true
    }

    /// The read command (or burst) was accepted: queue its expected response.
    fn accepted_read(&mut self, addr: u64, n: u32, be: u128, tag: u64) {
        let c = self.cfg.cfg.clone();
        let resp = err_resp(&self.cfg.err, addr);
        self.stats.reads += 1;
        if n > 1 {
            self.stats.read_bursts += 1;
        }
        let beats: Vec<(Vec<u8>, u128, bool)> = (0..u64::from(n)).map(|i| (self.word(c.beat_addr(addr, n, i)), be, resp == RESP_OKAY)).collect();
        if c.rdv {
            self.exp_reads.push_back(ExpRead { tag, data: Vec::new(), beats, resp, got: 0 });
            self.stats.max_pending = self.stats.max_pending.max(self.exp_reads.len());
        } else {
            let (d, b, _) = beats[0].clone();
            self.fixed.push_back(FixedRead { tag, due: self.cycle + u64::from(c.read_latency), data: d, be: b, resp });
        }
    }

    fn compare(&mut self, what: &str, got: &[u8], exp: &[u8], be: u128, check: bool) {
        if !check {
            return;
        }
        for l in 0..self.cfg.cfg.data_bytes {
            if be >> l & 1 != 0 && got.get(l) != exp.get(l) {
                self.errors.push(format!("cycle {}: {what}: lane {l} got {:#04x}, expected {:#04x}", self.cycle, got.get(l).copied().unwrap_or(0), exp[l]));
                return;
            }
        }
    }

    fn check_resp(&mut self, what: &str, got: u8, exp: u8) {
        if self.cfg.cfg.response && got != exp {
            self.errors.push(format!("cycle {}: {what}: response {got}, expected {exp}", self.cycle));
        }
        if self.cfg.cfg.response && exp != RESP_OKAY {
            self.stats.errors += 1;
        }
    }

    pub fn clock(&mut self, reset_n: bool, s: &AvS) {
        if !reset_n {
            self.sig = AvM::default();
            self.cur = None;
            self.exp_reads.clear();
            self.fixed.clear();
            self.exp_writes.clear();
            self.run = 0;
            return;
        }
        self.cycle += 1;
        let c = self.cfg.cfg.clone();
        // ---- responses of this edge
        if s.readdatavalid && c.rdv {
            if let Some(f) = self.exp_reads.front_mut() {
                let (exp, be, chk) = f.beats[f.got].clone();
                let resp = f.resp;
                f.data.push(s.readdata.clone());
                f.got += 1;
                let done = f.got == f.beats.len();
                if done {
                    let f = self.exp_reads.pop_front().expect("front");
                    if self.keep_results {
                        self.results.push_back(AvResult { tag: f.tag, resp: if c.response { s.response } else { f.resp }, data: f.data });
                    }
                }
                self.compare("read data", &s.readdata, &exp, be, chk);
                self.check_resp("read response", s.response, resp);
            } else {
                self.errors.push(format!("cycle {}: readdatavalid with no read outstanding", self.cycle));
            }
        }
        if s.writeresponsevalid && c.wrv {
            if let Some((r, tag)) = self.exp_writes.pop_front() {
                self.check_resp("write response", s.response, r);
                if self.keep_results {
                    self.results.push_back(AvResult { tag, resp: s.response, data: Vec::new() });
                }
            } else {
                self.errors.push(format!("cycle {}: writeresponsevalid with no write outstanding", self.cycle));
            }
        }
        while self.fixed.front().is_some_and(|f| f.due <= self.cycle) {
            let f = self.fixed.pop_front().expect("fixed");
            self.compare("read data", &s.readdata, &f.data, f.be, f.resp == RESP_OKAY);
            self.check_resp("read response", s.response, f.resp);
            if self.keep_results {
                self.results.push_back(AvResult { tag: f.tag, resp: s.response, data: vec![s.readdata.clone()] });
            }
            // the locked read of a read-modify-write is the last read accepted (its write follows it), so its data is the one that leaves `fixed` empty;
            // the data of an earlier read still in flight is not the value to modify (AV 3.2 lock: the write modifies what the locked read returned)
            if self.fixed.is_empty() && self.cur.as_ref().is_some_and(|k| matches!(k.op, AvOp::Rmw { .. }) && k.rmw_read_done && self.rmw_val.is_none()) {
                self.rmw_val = Some(s.readdata.clone());
            }
        }
        if let (true, Some(f)) = (c.rdv, self.cur.as_ref()) && matches!(f.op, AvOp::Rmw { .. }) && f.rmw_read_done && self.rmw_val.is_none() && s.readdatavalid && self.exp_reads.is_empty() {
            // the RMW read data of the beat that just arrived
            self.rmw_val = Some(s.readdata.clone());
        }
        // ---- the command of this edge
        let cmd = self.sig.read || self.sig.write;
        let wr = c.waitrequest && s.waitrequest;
        if wr {
            if cmd {
                self.run += 1;
            }
        } else {
            self.run = 0;
        }
        let accepted = cmd && (!wr || (c.allowance > 0 && self.run <= c.allowance)) && !self.ignore_accept;
        self.ignore_accept = false;
        if accepted && wr {
            self.stats.allowance_beats += 1;
        }
        if self.first_cycle {
            self.sig.beginbursttransfer = false;
            self.first_cycle = false;
        }
        if accepted {
            let cur = self.cur.clone().expect("op");
            match &cur.op {
                AvOp::Read { addr, n, be, tag } => {
                    self.accepted_read(*addr, *n, *be, *tag);
                    self.cur = None;
                }
                AvOp::Rmw { addr, .. } if !cur.rmw_read_done => {
                    self.accepted_read(*addr, 1, c.be_mask(), 0);
                    self.cur.as_mut().expect("op").rmw_read_done = true;
                    self.rmw_val = None;
                }
                AvOp::Rmw { addr, .. } => {
                    let d = self.sig.writedata.clone();
                    let resp = err_resp(&self.cfg.err, *addr);
                    if resp == RESP_OKAY {
                        self.write_word(*addr, &d, c.be_mask());
                    }
                    self.stats.rmw += 1;
                    self.stats.writes += 1;
                    if c.wrv {
                        self.exp_writes.push_back((resp, 0));
                    }
                    self.sig.lock = false;
                    self.cur = None;
                }
                AvOp::Write { addr, beats, tag } => {
                    let resp = err_resp(&self.cfg.err, *addr);
                    let (d, be) = beats[cur.beat].clone();
                    if resp == RESP_OKAY {
                        self.write_word(self.cfg.cfg.beat_addr(*addr, beats.len() as u32, cur.beat as u64), &d, be);
                    }
                    if cur.beat + 1 == beats.len() {
                        self.stats.writes += 1;
                        if beats.len() > 1 {
                            self.stats.write_bursts += 1;
                        }
                        if c.wrv {
                            self.exp_writes.push_back((resp, *tag));
                        } else if self.keep_results {
                            self.results.push_back(AvResult { tag: *tag, resp, data: Vec::new() });
                        }
                        self.cur = None;
                    } else {
                        self.cur.as_mut().expect("op").beat += 1;
                    }
                }
            }
        }
        // ---- next drive
        let mut hold = cmd && !accepted;
        if hold && c.allowance > 0 {
            hold = false; // cannot happen (a command cycle with allowance is always accepted or illegal)
        }
        if hold {
            return; // present the same command again
        }
        // after an accepted command: the cycle may stay idle
        self.sig.read = false;
        self.sig.write = false;
        if wr && c.allowance > 0 && self.run >= c.allowance {
            return; // the allowance of this waitrequest run is spent: no command until waitrequest drops
        }
        if self.cur.is_none() {
            if let Some(op) = self.next_op() {
                self.cur = Some(Cur { op, beat: 0, rmw_read_done: false });
            } else {
                return;
            }
        }
        let cur = self.cur.clone().expect("op");
        let mid_write = matches!(&cur.op, AvOp::Write { .. }) && cur.beat > 0;
        // an RMW write waits for the data of its read
        if matches!(cur.op, AvOp::Rmw { .. }) && cur.rmw_read_done {
            if self.rmw_val.is_none() {
                return;
            }
        } else if !mid_write && !self.pend_limit_ok(&cur.op, cur.rmw_read_done) {
            return;
        }
        if !self.rng.pct(self.cfg.valid_pct) {
            return;
        }
        if mid_write && self.rng.pct(self.cfg.pause_pct) {
            self.stats.paused_beats += 1;
            return;
        }
        self.present();
    }
}
