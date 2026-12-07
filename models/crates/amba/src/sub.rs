// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The AXI Subordinate model: a memory with configurable latency, per-channel backpressure, response reordering across IDs,
//! read data interleaving, AXI3 write data interleaving, error injection, an exclusive-access monitor and AXI5 atomics.
//!
//! Registered outputs only (no combinational path from its inputs, H A3.1.1): [`Subordinate::sig`] is what it drives during the
//! current cycle; [`Subordinate::clock`] consumes the Manager's signals of the edge that ends the cycle and computes the next
//! drive. It obeys the dependency rules by construction: `BVALID` only after the address and all data were accepted, `RVALID`
//! only after the address, response order per ID.

use std::collections::{BTreeMap, VecDeque};

use crate::addr::{self, Atop, decode_atop};
use crate::mem::Memory;
use crate::types::*;

/// An address range answered with an error response.
#[derive(Clone, Debug)]
pub struct ErrRange {
    pub lo: u64,
    /// exclusive upper bound
    pub hi: u64,
    pub resp: u8,
    pub read: bool,
    pub write: bool,
    /// Reads: only this beat (0-based) carries the error, the others return data with OKAY (the spec allows per-beat
    /// responses); `None` = every beat.
    pub beat: Option<u32>,
}

/// Subordinate configuration.
#[derive(Clone, Debug)]
pub struct SubCfg {
    pub cfg: Cfg,
    /// Addresses outside `[mem_base, mem_base + mem_size)` get DECERR.
    pub mem_base: u64,
    pub mem_size: u64,
    /// Latency in cycles (min, max) from address accepted (reads) / last data accepted (writes) to the first response beat.
    pub read_lat: (u32, u32),
    pub write_lat: (u32, u32),
    /// Probability (percent) that a READY is high in a cycle (when there is room).
    pub awready_pct: u32,
    pub wready_pct: u32,
    pub arready_pct: u32,
    /// Probability that RVALID is held low in a cycle where a beat is available (gaps between read beats).
    pub rgap_pct: u32,
    pub max_writes: usize,
    pub max_reads: usize,
    /// Write data beats that may be accepted before their address (0 = data only after an address).
    pub wbuf: usize,
    /// Respond out of order across IDs.
    pub reorder: bool,
    /// Interleave read data beats of different IDs.
    pub interleave: bool,
    /// Support exclusive access (monitor); false answers OKAY and always updates memory.
    pub exclusive: bool,
    pub err: Vec<ErrRange>,
    pub seed: u64,
}

impl SubCfg {
    pub fn new(cfg: Cfg) -> Self {
        SubCfg {
            cfg,
            mem_base: 0,
            mem_size: 1 << 32,
            read_lat: (1, 1),
            write_lat: (1, 1),
            awready_pct: 100,
            wready_pct: 100,
            arready_pct: 100,
            rgap_pct: 0,
            max_writes: 8,
            max_reads: 8,
            wbuf: 4,
            reorder: false,
            interleave: false,
            exclusive: true,
            err: Vec::new(),
            seed: 1,
        }
    }
    /// A stressing configuration: backpressure, latency spread, reordering, interleaving.
    pub fn stress(cfg: Cfg, seed: u64) -> Self {
        let mut s = Self::new(cfg);
        s.read_lat = (1, 9);
        s.write_lat = (1, 7);
        s.awready_pct = 60;
        s.wready_pct = 55;
        s.arready_pct = 60;
        s.rgap_pct = 25;
        s.reorder = true;
        s.interleave = s.cfg.read_interleave;
        s.seed = seed;
        s
    }
}

/// The response an access to `addr` (beat `beat`) gets: DECERR outside the memory window, the injected error of the first matching
/// range, else none. Shared by the Subordinate and the Manager's scoreboard.
pub fn err_for(mem_base: u64, mem_size: u64, err: &[ErrRange], addr: u64, write: bool, beat: u32) -> Option<u8> {
    if addr < mem_base || addr >= mem_base.saturating_add(mem_size) {
        return Some(DECERR);
    }
    err.iter().find(|e| addr >= e.lo && addr < e.hi && (if write { e.write } else { e.read }) && e.beat.is_none_or(|b| b == beat)).map(|e| e.resp)
}

struct WTxn {
    req: Req,
    atop: Atop,
    beats: Vec<(Vec<u8>, u128)>,
}

struct Resp<T> {
    id: u32,
    order: u64,
    ready_at: u64,
    beats: VecDeque<T>,
    started: bool,
}

/// Subordinate statistics.
#[derive(Clone, Debug, Default)]
pub struct SubStats {
    pub writes: u64,
    pub reads: u64,
    pub atomics: u64,
    pub excl_ok: u64,
    pub excl_fail: u64,
    pub errors: u64,
    pub max_read_overlap: usize,
}

pub struct Subordinate {
    pub cfg: SubCfg,
    /// What the Subordinate drives this cycle.
    pub sig: SubSig,
    pub mem: Memory,
    pub stats: SubStats,
    rng: Rng,
    now: u64,
    order: u64,
    aw_q: Vec<WTxn>,
    wbuf: VecDeque<WBeat>,
    bq: Vec<Resp<BResp>>,
    rq: Vec<Resp<RBeat>>,
    monitors: BTreeMap<u32, (u64, u64)>,
    cur_r: Option<usize>,
}

impl Subordinate {
    pub fn new(cfg: SubCfg) -> Self {
        let rng = Rng::new(cfg.seed);
        Subordinate { cfg, sig: SubSig::default(), mem: Memory::new(), stats: SubStats::default(), rng, now: 0, order: 0, aw_q: Vec::new(), wbuf: VecDeque::new(), bq: Vec::new(), rq: Vec::new(), monitors: BTreeMap::new(), cur_r: None }
    }

    /// Nothing queued or in flight.
    pub fn idle(&self) -> bool {
        self.aw_q.is_empty() && self.wbuf.is_empty() && self.bq.is_empty() && self.rq.is_empty()
    }

    fn lat(&mut self, r: (u32, u32)) -> u64 {
        self.rng.range(u64::from(r.0), u64::from(r.1.max(r.0)))
    }

    fn err_for(&self, addr: u64, write: bool, beat: u32) -> Option<u8> {
        err_for(self.cfg.mem_base, self.cfg.mem_size, &self.cfg.err, addr, write, beat)
    }

    fn err_any_beat(&self, req: &Req, write: bool) -> Option<u8> {
        let addrs = addr::beat_addrs(req.addr, req.size, req.beats(), req.burst);
        (0..req.beats()).find_map(|n| self.err_for(addrs[n as usize], write, n))
    }

    fn clear_monitors(&mut self, lo: u64, len: u64) {
        self.monitors.retain(|_, &mut (a, l)| a + l <= lo || lo + len <= a);
    }

    fn bus(&self) -> usize {
        self.cfg.cfg.data_bytes
    }

    /// Execute a completed write (or atomic) and queue its responses.
    fn complete_write(&mut self, t: WTxn) {
        let bus = self.bus();
        let req = &t.req;
        let lat = self.lat(self.cfg.write_lat);
        self.order += 1;
        let order = self.order;
        let excl = !self.cfg.cfg.proto.lite() && if self.cfg.cfg.proto == Proto::Axi3 { req.lock == 1 } else { req.lock & 1 != 0 };
        let total = addr::total_bytes(req);
        let mut resp = OKAY;
        let mut perform = true;
        if let Some(e) = self.err_any_beat(req, true) {
            resp = e;
            perform = false;
            self.stats.errors += 1;
        }
        self.stats.writes += 1;
        if t.atop.is_atomic() {
            self.stats.atomics += 1;
            let mut rdata: Vec<Vec<u8>> = Vec::new();
            if perform {
                rdata = self.run_atomic(&t);
            } else if t.atop.has_read() {
                let n = addr::atomic_read_beats(t.atop, req) as usize;
                rdata = vec![vec![0; bus]; n];
            }
            if t.atop.has_read() {
                let n = rdata.len();
                let beats: VecDeque<RBeat> = rdata
                    .into_iter()
                    .enumerate()
                    .map(|(i, d)| RBeat { id: req.id, data: d, resp, last: i + 1 == n, user: 0, idunq: req.idunq })
                    .collect();
                self.rq.push(Resp { id: req.id, order, ready_at: self.now + lat + 1, beats, started: false });
            }
        } else if perform {
            if excl && self.cfg.exclusive {
                if self.monitors.get(&req.id) == Some(&(req.addr, total)) {
                    self.write_beats(&t);
                    self.clear_monitors(req.addr, total);
                    resp = EXOKAY;
                    self.stats.excl_ok += 1;
                } else {
                    self.stats.excl_fail += 1;
                }
            } else {
                self.write_beats(&t);
                let (lo, hi) = addr::container(req);
                self.clear_monitors(lo, hi - lo);
            }
        }
        self.bq.push(Resp { id: req.id, order, ready_at: self.now + lat + 1, beats: VecDeque::from([BResp { id: req.id, resp, user: 0, idunq: req.idunq }]), started: false });
    }

    fn write_beats(&mut self, t: &WTxn) {
        let bus = self.bus() as u64;
        let req = &t.req;
        let addrs = addr::beat_addrs(req.addr, req.size, req.beats(), req.burst);
        let lanes = addr::req_lanes(req, self.bus());
        for (n, (data, strb)) in t.beats.iter().enumerate() {
            let base = (addrs[n] / bus) * bus;
            let (lo, hi) = lanes[n];
            for l in lo..=hi {
                if strb >> l & 1 != 0 {
                    self.mem.write_byte(base + l as u64, data[l]);
                }
            }
        }
    }

    /// Perform an atomic; returns the read data beats (full-width vectors).
    fn run_atomic(&mut self, t: &WTxn) -> Vec<Vec<u8>> {
        let bus = self.bus();
        let req = &t.req;
        let wlanes = addr::atomic_w_lanes(req, bus);
        let datas: Vec<Vec<u8>> = t.beats.iter().map(|b| b.0.clone()).collect();
        let wire = addr::beats_to_bytes(&wlanes, &datas);
        let total = addr::total_bytes(req) as usize;
        let old: Vec<u8>;
        match t.atop {
            Atop::Store { op, big } | Atop::Load { op, big } => {
                old = self.mem.read(req.addr, total);
                let new = addr::atomic_apply(op, big, &old, &wire);
                self.mem.write(req.addr, &new);
            }
            Atop::Swap => {
                old = self.mem.read(req.addr, total);
                self.mem.write(req.addr, &wire);
            }
            Atop::Compare => {
                let v = total / 2;
                old = self.mem.read(req.addr, v);
                let (first, second) = wire.split_at(v);
                let (cmp, swp) = if addr::compare_first_is_compare(req) { (first, second) } else { (second, first) };
                if old == cmp {
                    self.mem.write(req.addr, swp);
                }
            }
            _ => return Vec::new(),
        }
        let (lo, hi) = addr::container(req);
        self.clear_monitors(lo, hi - lo);
        let rl = addr::atomic_r_lanes(t.atop, req, bus);
        addr::bytes_to_beats(&rl, bus, &old).into_iter().map(|b| b.0).collect()
    }

    fn accept_read(&mut self, req: &Req) {
        let bus = self.bus();
        let total = addr::total_bytes(req);
        let excl = !self.cfg.cfg.proto.lite() && if self.cfg.cfg.proto == Proto::Axi3 { req.lock == 1 } else { req.lock & 1 != 0 };
        let addrs = addr::beat_addrs(req.addr, req.size, req.beats(), req.burst);
        let lanes = addr::req_lanes(req, bus);
        let any_err = self.err_any_beat(req, false);
        let excl_ok = excl && self.cfg.exclusive && any_err.is_none();
        if excl_ok {
            self.monitors.insert(req.id, (req.addr, total));
        }
        let mut beats = VecDeque::new();
        for n in 0..req.beats() {
            let mut data = vec![0u8; bus];
            let (lo, hi) = lanes[n as usize];
            let base = (addrs[n as usize] / bus as u64) * bus as u64;
            let err = self.err_for(addrs[n as usize], false, n);
            let resp = match err {
                Some(e) => e,
                None if excl_ok => EXOKAY,
                None => OKAY,
            };
            if err.is_none() {
                for l in lo..=hi {
                    data[l] = self.mem.read_byte(base + l as u64);
                }
            }
            beats.push_back(RBeat { id: req.id, data, resp, last: n + 1 == req.beats(), user: 0, idunq: req.idunq });
        }
        if any_err.is_some() {
            self.stats.errors += 1;
        }
        self.stats.reads += 1;
        let lat = self.lat(self.cfg.read_lat);
        self.order += 1;
        self.rq.push(Resp { id: req.id, order: self.order, ready_at: self.now + lat + 1, beats, started: false });
        self.stats.max_read_overlap = self.stats.max_read_overlap.max(self.rq.len());
    }

    /// Attach buffered write data to the pending transactions; complete those that have all their data.
    fn bind(&mut self) {
        let has_wid = self.cfg.cfg.proto == Proto::Axi3;
        let depth = self.cfg.cfg.write_interleave_depth.max(1);
        while let Some(front) = self.wbuf.front() {
            let owner = if has_wid && depth > 1 {
                self.aw_q.iter().position(|t| t.req.id == front.id && (t.beats.len() as u32) < t.req.beats())
            } else {
                self.aw_q.iter().position(|t| (t.beats.len() as u32) < t.req.beats())
            };
            let Some(oi) = owner else { break };
            let b = self.wbuf.pop_front().expect("front exists");
            self.aw_q[oi].beats.push((b.data, b.strb));
            // complete in AW order per ID: only the first not-yet-complete... a transaction is complete when all its beats are in
            if self.aw_q[oi].beats.len() as u32 == self.aw_q[oi].req.beats() {
                let t = self.aw_q.remove(oi);
                self.complete_write(t);
            }
        }
    }

    fn pick<T>(q: &mut [Resp<T>], now: u64, reorder: bool, interleave: bool, rng: &mut Rng, cur: Option<usize>) -> Option<usize> {
        // a burst in progress without interleaving must finish
        if !interleave
            && let Some(c) = cur
            && c < q.len()
            && q[c].started
        {
            return Some(c);
        }
        let mut oldest_per_id: Vec<usize> = Vec::new();
        for i in 0..q.len() {
            if !oldest_per_id.iter().any(|&j| q[j].id == q[i].id) {
                oldest_per_id.push(i);
            } else {
                let j = oldest_per_id.iter().position(|&j| q[j].id == q[i].id).expect("found");
                if q[i].order < q[oldest_per_id[j]].order {
                    oldest_per_id[j] = i;
                }
            }
        }
        if !reorder && !interleave {
            let i = (0..q.len()).min_by_key(|&i| q[i].order)?;
            return (q[i].ready_at <= now).then_some(i);
        }
        let ready: Vec<usize> = oldest_per_id.into_iter().filter(|&i| q[i].ready_at <= now).collect();
        if ready.is_empty() {
            return None;
        }
        Some(ready[rng.below(ready.len() as u64) as usize])
    }

    /// One clock edge: `m` is what the Manager drove during the cycle that ends here.
    pub fn clock(&mut self, reset_n: bool, m: &MgrSig) {
        if !reset_n {
            self.sig = SubSig::default();
            self.aw_q.clear();
            self.wbuf.clear();
            self.bq.clear();
            self.rq.clear();
            self.monitors.clear();
            self.cur_r = None;
            return;
        }
        self.now += 1;
        let (aw_hs, w_hs, ar_hs) = (self.sig.awready && m.awvalid, self.sig.wready && m.wvalid, self.sig.arready && m.arvalid);
        let (b_hs, r_hs) = (self.sig.bvalid && m.bready, self.sig.rvalid && m.rready);
        if aw_hs {
            let atop = if self.cfg.cfg.atomics && !self.cfg.cfg.proto.lite() { decode_atop(m.aw.atop) } else { Atop::None };
            let atop = if atop == Atop::Reserved { Atop::None } else { atop };
            self.aw_q.push(WTxn { req: m.aw.clone(), atop, beats: Vec::new() });
        }
        if w_hs {
            self.wbuf.push_back(m.w.clone());
        }
        if ar_hs {
            let r = m.ar.clone();
            self.accept_read(&r);
        }
        self.bind();
        // B channel
        if b_hs {
            self.sig.bvalid = false;
            let i = self.bq.iter().position(|x| x.started).expect("sent B");
            self.bq.remove(i);
        }
        if !self.sig.bvalid {
            let r = self.cfg.reorder;
            if let Some(i) = Self::pick(&mut self.bq, self.now, r, false, &mut self.rng, None) {
                let b = self.bq[i].beats.front().cloned().expect("beat");
                self.bq[i].started = true;
                self.sig.b = b;
                self.sig.bvalid = true;
            }
        }
        // R channel
        if r_hs {
            let i = self.rq.iter().position(|x| x.started && x.beats.front().is_some_and(|b| *b == self.sig.r)).expect("sent R");
            let beat = self.rq[i].beats.pop_front().expect("beat");
            self.sig.rvalid = false;
            if beat.last {
                self.rq.remove(i);
                self.cur_r = None;
            } else {
                self.cur_r = Some(i);
            }
        }
        if !self.sig.rvalid && !self.rng.pct(self.cfg.rgap_pct) {
            let (r, il) = (self.cfg.reorder, self.cfg.interleave);
            if let Some(i) = Self::pick(&mut self.rq, self.now, r, il, &mut self.rng, self.cur_r) {
                let beat = self.rq[i].beats.front().cloned().expect("beat");
                self.rq[i].started = true;
                self.sig.r = beat;
                self.sig.rvalid = true;
            }
        }
        // ready outputs for the next cycle
        let aw_open = self.aw_q.len() < self.cfg.max_writes;
        let w_open = self.wbuf.len() < self.cfg.wbuf.max(1) && (self.cfg.wbuf > 0 || self.aw_q.iter().any(|t| (t.beats.len() as u32) < t.req.beats()));
        let ar_open = self.rq.len() < self.cfg.max_reads;
        self.sig.awready = aw_open && self.rng.pct(self.cfg.awready_pct);
        self.sig.wready = w_open && self.rng.pct(self.cfg.wready_pct);
        self.sig.arready = ar_open && self.rng.pct(self.cfg.arready_pct);
    }
}
