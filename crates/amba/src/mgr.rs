// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The AXI Manager model: configurable random traffic (outstanding transactions, IDs, FIXED / INCR / WRAP bursts, narrow and
//! unaligned transfers, exclusive sequences, AXI5 atomics, unique-ID indicators, write data leading or following the address,
//! AXI3 write data interleaving) with a scoreboard.
//!
//! Scoreboard: no transaction is issued whose byte range overlaps one in flight unless both are reads, so every outstanding
//! access is race free and its expected outcome (read data, response, atomic result, exclusive success) is computed from a shadow
//! memory when it is issued, and compared when the response arrives. Responses are matched per ID in order.
//!
//! Registered outputs: [`Manager::sig`] is the drive of the current cycle; [`Manager::clock`] consumes the Subordinate's signals of
//! the edge that ends it.

use std::collections::{BTreeMap, VecDeque};

use crate::addr::{self, Atop, AtomicOp, decode_atop, encode_atop};
use crate::mem::Memory;
use crate::sub::{ErrRange, err_for};
use crate::types::*;

/// Manager configuration.
#[derive(Clone, Debug)]
pub struct MgrCfg {
    pub cfg: Cfg,
    pub seed: u64,
    /// Total transactions to issue (an exclusive sequence counts as its two or three transactions).
    pub n_txns: u32,
    pub max_out_w: usize,
    pub max_out_r: usize,
    /// IDs `0..n_ids` for ordinary traffic.
    pub n_ids: u32,
    /// IDs `n_ids..n_ids + n_atomic_ids` are used only by atomics (they are never shared with other traffic).
    pub n_atomic_ids: u32,
    pub write_pct: u32,
    pub excl_pct: u32,
    pub atomic_pct: u32,
    pub fixed: bool,
    pub wrap: bool,
    pub incr: bool,
    pub narrow: bool,
    pub unaligned: bool,
    /// Longest burst in beats.
    pub max_len: u32,
    pub addr_lo: u64,
    /// exclusive
    pub addr_hi: u64,
    /// Probability (percent) that a pending request / data beat is presented in a cycle.
    pub valid_pct: u32,
    pub bready_pct: u32,
    pub rready_pct: u32,
    /// Probability that a write's data may be sent before its address.
    pub w_lead_pct: u32,
    /// A write's address is held back by up to this many cycles after it was created (time based, never waiting on a handshake,
    /// so it cannot deadlock against a Subordinate that waits for AWVALID before WREADY); with `w_lead_pct` this puts whole
    /// write bursts ahead of their address.
    pub aw_lag_max: u32,
    /// AXI3: interleave write data of up to `cfg.write_interleave_depth` transactions.
    pub w_interleave: bool,
    /// Drive some write strobes low inside the active lanes.
    pub random_strb: bool,
    /// The Subordinate supports exclusive access (EXOKAY expected on a clean sequence).
    pub expect_excl: bool,
    /// Probability an exclusive sequence has an intervening write (its exclusive write must fail).
    pub excl_break_pct: u32,
    /// The Subordinate's address window and injected errors (to predict responses).
    pub mem_base: u64,
    pub mem_size: u64,
    pub err: Vec<ErrRange>,
}

impl MgrCfg {
    pub fn new(cfg: Cfg) -> Self {
        let lite = cfg.proto.lite();
        let atomic = cfg.atomics && !lite;
        MgrCfg {
            seed: 1,
            n_txns: 200,
            max_out_w: 4,
            max_out_r: 4,
            n_ids: if lite { 1 } else { 4 },
            n_atomic_ids: if atomic { 2 } else { 0 },
            write_pct: 50,
            excl_pct: if lite { 0 } else { 8 },
            atomic_pct: if atomic { 10 } else { 0 },
            fixed: !lite,
            wrap: !lite,
            incr: true,
            narrow: !lite,
            unaligned: !lite,
            max_len: if cfg.proto == Proto::Axi3 { 16 } else { 64 },
            addr_lo: 0,
            addr_hi: 0x1_0000,
            valid_pct: 100,
            bready_pct: 100,
            rready_pct: 100,
            w_lead_pct: 0,
            aw_lag_max: 0,
            w_interleave: false,
            random_strb: true,
            expect_excl: true,
            excl_break_pct: 30,
            mem_base: 0,
            mem_size: 1 << 32,
            err: Vec::new(),
            cfg,
        }
    }
    /// A stressing configuration (gaps, outstanding transactions, data leading addresses).
    pub fn stress(cfg: Cfg, seed: u64) -> Self {
        let mut m = Self::new(cfg);
        m.seed = seed;
        m.max_out_w = 6;
        m.max_out_r = 6;
        m.valid_pct = 70;
        m.bready_pct = 60;
        m.rready_pct = 60;
        m.w_lead_pct = 40;
        m.w_interleave = m.cfg.proto == Proto::Axi3 && m.cfg.write_interleave_depth > 1;
        m
    }
}

#[derive(Clone, Debug)]
struct ExpBeat {
    data: Vec<u8>,
    lanes: (usize, usize),
    resp: u8,
}

struct OutW {
    id: u32,
    exp_resp: u8,
    key: u64,
    seq: Option<u64>,
    /// the follow-up phase of an exclusive sequence this write is (intervening or exclusive write)
    seq_phase: u8,
    unq: bool,
}

struct OutR {
    id: u32,
    key: u64,
    beats: Vec<ExpBeat>,
    got: usize,
    seq: Option<u64>,
    atomic: bool,
    unq: bool,
}

struct WState {
    beats: VecDeque<WBeat>,
    aw_sent: bool,
    lead: bool,
    aw_seq: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum ExStage {
    ReadOut,
    WantIntervene,
    InterveneOut,
    WantWrite,
    WriteOut,
}

struct ExSeq {
    key: u64,
    tmpl: Req,
    intervene: bool,
    stage: ExStage,
    /// the monitor is not (or no longer) armed: the exclusive write must fail
    broken: bool,
}

struct Resv {
    key: u64,
    lo: u64,
    hi: u64,
    write: bool,
}

/// Manager statistics.
#[derive(Clone, Debug, Default)]
pub struct MgrStats {
    pub writes: u64,
    pub reads: u64,
    pub atomics: u64,
    pub excl_seqs: u64,
    pub excl_ok: u64,
    pub excl_failed: u64,
    pub narrow: u64,
    pub unaligned: u64,
    pub bursts: [u64; 3],
    pub err_resp: u64,
    pub max_out_w: usize,
    pub max_out_r: usize,
    pub bytes_written: u64,
    pub bytes_read: u64,
    pub w_before_aw: u64,
}

pub struct Manager {
    pub cfg: MgrCfg,
    /// What the Manager drives this cycle.
    pub sig: MgrSig,
    /// Scoreboard failures (empty = clean).
    pub errors: Vec<String>,
    pub stats: MgrStats,
    shadow: Memory,
    rng: Rng,
    issued: u32,
    next_key: u64,
    aw_seq: u64,
    aw_pending: VecDeque<(Req, u64, u64)>,
    now: u64,
    ar_pending: VecDeque<Req>,
    wq: Vec<WState>,
    wq_ids: BTreeMap<u64, u32>,
    w_src: Option<usize>,
    out_w: Vec<OutW>,
    out_r: Vec<OutR>,
    resv: Vec<Resv>,
    key_pending: BTreeMap<u64, u32>,
    seqs: BTreeMap<u64, ExSeq>,
    cnt_w: BTreeMap<u32, u32>,
    cnt_r: BTreeMap<u32, u32>,
    unq_w: BTreeMap<u32, u32>,
    unq_r: BTreeMap<u32, u32>,
}

const CACHES: [u8; 10] = [0, 1, 2, 3, 6, 7, 0xa, 0xb, 0xe, 0xf];

impl Manager {
    pub fn new(cfg: MgrCfg) -> Self {
        let rng = Rng::new(cfg.seed);
        Manager {
            cfg,
            sig: MgrSig::default(),
            errors: Vec::new(),
            stats: MgrStats::default(),
            shadow: Memory::new(),
            rng,
            issued: 0,
            next_key: 1,
            aw_seq: 0,
            aw_pending: VecDeque::new(),
            now: 0,
            ar_pending: VecDeque::new(),
            wq: Vec::new(),
            wq_ids: BTreeMap::new(),
            w_src: None,
            out_w: Vec::new(),
            out_r: Vec::new(),
            resv: Vec::new(),
            key_pending: BTreeMap::new(),
            seqs: BTreeMap::new(),
            cnt_w: BTreeMap::new(),
            cnt_r: BTreeMap::new(),
            unq_w: BTreeMap::new(),
            unq_r: BTreeMap::new(),
        }
    }

    /// All transactions issued and completed, nothing in flight.
    pub fn done(&self) -> bool {
        self.issued >= self.cfg.n_txns && self.in_flight() == 0 && self.seqs.is_empty()
    }

    pub fn in_flight(&self) -> usize {
        self.out_w.len() + self.out_r.len() + self.aw_pending.len() + self.ar_pending.len()
    }

    /// The scoreboard's shadow memory (for end-of-test comparison against the Subordinate).
    pub fn shadow(&self) -> &Memory {
        &self.shadow
    }

    fn fail(&mut self, msg: String) {
        if self.errors.len() < 50 {
            self.errors.push(msg);
        }
    }

    // ---- traffic generation

    fn random_bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.rng.next_u64() as u8).collect()
    }

    fn overlaps(a: (u64, u64), b: (u64, u64)) -> bool {
        a.0 < b.1 && b.0 < a.1
    }

    fn blocked(&self, range: (u64, u64), write: bool, key: Option<u64>) -> bool {
        self.resv.iter().any(|r| Some(r.key) != key && (write || r.write) && Self::overlaps(range, (r.lo, r.hi)))
    }

    fn reserve(&mut self, key: u64, range: (u64, u64), write: bool) {
        self.resv.push(Resv { key, lo: range.0, hi: range.1, write });
    }

    fn pending_inc(&mut self, key: u64) {
        *self.key_pending.entry(key).or_default() += 1;
    }

    fn pending_dec(&mut self, key: u64) {
        let n = self.key_pending.get_mut(&key).map(|n| {
            *n -= 1;
            *n
        });
        if n == Some(0) && !self.seqs.values().any(|s| s.key == key) {
            self.key_pending.remove(&key);
            self.resv.retain(|r| r.key != key);
        }
    }

    fn pick_id(&mut self, write: bool) -> Option<u32> {
        if self.cfg.n_ids == 0 {
            return None;
        }
        let id = self.rng.below(u64::from(self.cfg.n_ids)) as u32;
        let id = if self.cfg.cfg.proto == Proto::Axi4Lite { 0 } else { id };
        let unq = if write { &self.unq_w } else { &self.unq_r };
        if unq.get(&id).copied().unwrap_or(0) > 0 {
            return None;
        }
        Some(id)
    }

    /// A random legal request (no address yet constrained by in-flight traffic).
    fn rand_req(&mut self) -> Option<Req> {
        let c = self.cfg.clone();
        let lite = c.cfg.proto.lite();
        let full = c.cfg.full_size();
        let mut bursts = Vec::new();
        if c.incr || lite {
            bursts.push(INCR);
        }
        if c.fixed {
            bursts.push(FIXED);
        }
        if c.wrap {
            bursts.push(WRAP);
        }
        let burst = bursts[self.rng.below(bursts.len() as u64) as usize];
        let size = if c.narrow && !lite { self.rng.below(u64::from(full) + 1) as u8 } else { full };
        let nb = addr::nbytes(size);
        let beats = match burst {
            _ if lite => 1,
            WRAP => [2u32, 4, 8, 16][self.rng.below(4) as usize],
            FIXED => 1 + self.rng.below(u64::from(c.max_len.min(16))) as u32,
            _ => 1 + self.rng.below(u64::from(c.max_len.min(c.cfg.max_incr_len()))) as u32,
        };
        let span = c.addr_hi.saturating_sub(c.addr_lo);
        if span < 8192 {
            return None;
        }
        let a = c.addr_lo + self.rng.below(span);
        let aligned = a & !(nb - 1);
        let unal = c.unaligned && !lite && burst != WRAP && self.rng.pct(40);
        let addr = if unal { a } else { aligned };
        let mut req = Req { addr, size, len: (beats - 1) as u8, burst, cache: if lite { 0 } else { CACHES[self.rng.below(10) as usize] }, prot: self.rng.below(8) as u8, ..Default::default() };
        if !lite && c.cfg.proto != Proto::Axi3 {
            req.qos = self.rng.below(16) as u8;
            req.region = ((addr >> 12) & 0xf) as u8;
        }
        // shrink an INCR burst that would cross 4 KB (WRAP and FIXED never do)
        while burst == INCR && addr::crosses(&req, 4096) && req.len > 0 {
            req.len /= 2;
        }
        let (lo, hi) = addr::container(&req);
        if hi > c.addr_hi || lo < c.addr_lo {
            return None;
        }
        Some(req)
    }

    fn lanes_data(&mut self, req: &Req, full_strb: bool) -> Vec<WBeat> {
        let bus = self.cfg.cfg.data_bytes;
        let lanes = addr::req_lanes(req, bus);
        let n = lanes.len();
        let mut out = Vec::with_capacity(n);
        for (i, &(lo, hi)) in lanes.iter().enumerate() {
            let mut data = vec![0u8; bus];
            let mut strb = addr::lane_mask(lo, hi);
            for l in lo..=hi {
                data[l] = self.rng.next_u64() as u8;
                if !full_strb && self.cfg.random_strb && self.rng.pct(15) {
                    strb &= !(1u128 << l);
                    data[l] = 0;
                }
            }
            if !full_strb && self.cfg.random_strb && self.rng.pct(5) {
                // a fully disabled beat (legal: H A3.4.1 "deasserting all the write strobes")
                strb = 0;
                data.iter_mut().for_each(|b| *b = 0);
            }
            let id = if self.cfg.cfg.proto == Proto::Axi3 { req.id } else { 0 };
            out.push(WBeat { id, data, strb, last: i + 1 == n, user: 0 });
        }
        out
    }

    /// Apply the write to the shadow memory (when it will take effect) and return the expected response.
    fn shadow_write(&mut self, req: &Req, beats: &[WBeat], apply: bool) -> u8 {
        let c = &self.cfg;
        let addrs = addr::beat_addrs(req.addr, req.size, req.beats(), req.burst);
        let err = (0..req.beats()).find_map(|n| err_for(c.mem_base, c.mem_size, &c.err, addrs[n as usize], true, n));
        if let Some(e) = err {
            return e;
        }
        if apply {
            let bus = c.cfg.data_bytes as u64;
            let lanes = addr::req_lanes(req, c.cfg.data_bytes);
            for (n, b) in beats.iter().enumerate() {
                let base = (addrs[n] / bus) * bus;
                let (lo, hi) = lanes[n];
                for l in lo..=hi {
                    if b.strb >> l & 1 != 0 {
                        self.shadow.write_byte(base + l as u64, b.data[l]);
                        self.stats.bytes_written += 1;
                    }
                }
            }
        }
        OKAY
    }

    fn expected_read(&self, req: &Req, excl_ok: bool) -> Vec<ExpBeat> {
        let c = &self.cfg;
        let bus = c.cfg.data_bytes;
        let addrs = addr::beat_addrs(req.addr, req.size, req.beats(), req.burst);
        let lanes = addr::req_lanes(req, bus);
        // an exclusive read arms the monitor (and answers EXOKAY) only if no beat errors; otherwise its non-error beats are OKAY
        // (a mixture of OKAY with SLVERR/DECERR is allowed, EXOKAY with OKAY is not: H A7.2.5)
        let any_err = (0..req.beats() as usize).any(|n| err_for(c.mem_base, c.mem_size, &c.err, addrs[n], false, n as u32).is_some());
        let excl_ok = excl_ok && !any_err;
        (0..req.beats() as usize)
            .map(|n| {
                let err = err_for(c.mem_base, c.mem_size, &c.err, addrs[n], false, n as u32);
                let (lo, hi) = lanes[n];
                let base = (addrs[n] / bus as u64) * bus as u64;
                let mut data = vec![0u8; bus];
                if err.is_none() {
                    for l in lo..=hi {
                        data[l] = self.shadow.read_byte(base + l as u64);
                    }
                }
                let resp = err.unwrap_or(if excl_ok { EXOKAY } else { OKAY });
                ExpBeat { data, lanes: (lo, hi), resp }
            })
            .collect()
    }

    fn count(&mut self, req: &Req) {
        let full = self.cfg.cfg.full_size();
        if req.size < full {
            self.stats.narrow += 1;
        }
        if !req.addr.is_multiple_of(addr::nbytes(req.size)) {
            self.stats.unaligned += 1;
        }
        self.stats.bursts[usize::from(req.burst).min(2)] += 1;
    }

    #[allow(clippy::too_many_arguments)]
    fn issue_write(&mut self, mut req: Req, beats: Vec<WBeat>, key: u64, seq: Option<u64>, phase: u8, exp_resp: u8, atomic_r: Option<Vec<ExpBeat>>) {
        let unq = self.cfg.cfg.unique_id && self.cnt_w.get(&req.id).copied().unwrap_or(0) == 0 && self.cnt_r.get(&req.id).copied().unwrap_or(0) == 0 && self.rng.pct(50);
        req.idunq = unq;
        let lead = self.rng.pct(self.cfg.w_lead_pct);
        self.aw_seq += 1;
        let aseq = self.aw_seq;
        let lag = if self.cfg.aw_lag_max > 0 { self.rng.range(0, u64::from(self.cfg.aw_lag_max)) } else { 0 };
        self.aw_pending.push_back((req.clone(), aseq, self.now + lag));
        self.wq.push(WState { beats: beats.into(), aw_sent: false, lead, aw_seq: aseq });
        self.wq_ids.insert(aseq, req.id);
        *self.cnt_w.entry(req.id).or_default() += 1;
        if unq {
            *self.unq_w.entry(req.id).or_default() += 1;
        }
        self.pending_inc(key);
        self.out_w.push(OutW { id: req.id, exp_resp, key, seq, seq_phase: phase, unq });
        if let Some(rb) = atomic_r {
            *self.cnt_r.entry(req.id).or_default() += 1;
            self.pending_inc(key);
            self.out_r.push(OutR { id: req.id, key, beats: rb, got: 0, seq: None, atomic: true, unq: false });
        }
        self.stats.writes += 1;
        self.stats.max_out_w = self.stats.max_out_w.max(self.out_w.len());
        self.count(&req);
        self.issued += 1;
    }

    fn issue_read(&mut self, mut req: Req, key: u64, seq: Option<u64>, exp: Vec<ExpBeat>) {
        let unq = self.cfg.cfg.unique_id && self.cnt_r.get(&req.id).copied().unwrap_or(0) == 0 && self.cnt_w.get(&req.id).copied().unwrap_or(0) == 0 && self.rng.pct(50);
        req.idunq = unq;
        self.ar_pending.push_back(req.clone());
        *self.cnt_r.entry(req.id).or_default() += 1;
        if unq {
            *self.unq_r.entry(req.id).or_default() += 1;
        }
        self.pending_inc(key);
        self.out_r.push(OutR { id: req.id, key, beats: exp, got: 0, seq, atomic: false, unq });
        self.stats.reads += 1;
        self.stats.max_out_r = self.stats.max_out_r.max(self.out_r.len());
        self.count(&req);
        self.issued += 1;
    }

    fn new_key(&mut self) -> u64 {
        self.next_key += 1;
        self.next_key
    }

    /// Continue an exclusive sequence that is waiting to issue its next transaction.
    fn continue_seqs(&mut self) -> bool {
        let ids: Vec<u64> = self.seqs.iter().filter(|(_, s)| matches!(s.stage, ExStage::WantIntervene | ExStage::WantWrite)).map(|(k, _)| *k).collect();
        for sid in ids {
            if self.out_w.len() >= self.cfg.max_out_w {
                return false;
            }
            let (key, tmpl, intervene, stage) = {
                let s = &self.seqs[&sid];
                (s.key, s.tmpl.clone(), s.intervene, s.stage)
            };
            let mut req = tmpl.clone();
            req.idunq = false;
            if stage == ExStage::WantIntervene {
                // a plain write by another ID to the monitored bytes breaks the sequence
                let mut id = self.rng.below(u64::from(self.cfg.n_ids.max(1))) as u32;
                if id == tmpl.id && self.cfg.n_ids > 1 {
                    id = (id + 1) % self.cfg.n_ids;
                }
                if self.unq_w.get(&id).copied().unwrap_or(0) > 0 || (id == tmpl.id) {
                    continue;
                }
                req.id = id;
                req.lock = 0;
                let beats = self.lanes_data(&req, false);
                let resp = self.shadow_write(&req, &beats, true);
                let s = self.seqs.get_mut(&sid).expect("seq");
                s.stage = ExStage::InterveneOut;
                // an intervening write that took effect clears the monitor; one that errored left it intact
                s.broken |= resp == OKAY;
                self.issue_write(req, beats, key, Some(sid), 1, resp, None);
                return true;
            }
            // the exclusive write (its ID may not be reused while a unique-ID transaction of that ID is outstanding)
            if self.unq_w.get(&req.id).copied().unwrap_or(0) > 0 {
                continue;
            }
            let beats = self.lanes_data(&req, true);
            let _ = intervene;
            let ok = self.cfg.expect_excl && !self.seqs[&sid].broken;
            // a Subordinate without exclusive support always updates memory and answers OKAY
            let r = self.shadow_write(&req, &beats, ok || !self.cfg.expect_excl);
            let resp = if r != OKAY { r } else if ok { EXOKAY } else { OKAY };
            if resp == EXOKAY {
                self.stats.excl_ok += 1;
            } else if resp == OKAY {
                self.stats.excl_failed += 1;
            }
            self.seqs.get_mut(&sid).expect("seq").stage = ExStage::WriteOut;
            self.issue_write(req, beats, key, Some(sid), 2, resp, None);
            return true;
        }
        false
    }

    fn try_create(&mut self) {
        if self.aw_pending.len() >= 2 || self.ar_pending.len() >= 2 {
            return;
        }
        // an exclusive sequence that was started is always finished, even past the transaction budget
        if self.continue_seqs() || self.issued >= self.cfg.n_txns {
            return;
        }
        let c = self.cfg.clone();
        let want_write = self.rng.pct(c.write_pct);
        let roll = self.rng.below(100) as u32;
        if c.atomic_pct > 0 && roll < c.atomic_pct && self.out_w.len() < c.max_out_w {
            self.create_atomic();
            return;
        }
        if c.excl_pct > 0 && roll >= 100 - c.excl_pct && self.out_r.len() < c.max_out_r {
            self.create_excl();
            return;
        }
        if want_write {
            if self.out_w.len() >= c.max_out_w {
                return;
            }
            let Some(mut req) = self.rand_req() else { return };
            let Some(id) = self.pick_id(true) else { return };
            req.id = id;
            let range = addr::container(&req);
            if self.blocked(range, true, None) {
                return;
            }
            let key = self.new_key();
            self.reserve(key, range, true);
            let beats = self.lanes_data(&req, false);
            let resp = self.shadow_write(&req, &beats, true);
            self.issue_write(req, beats, key, None, 0, resp, None);
        } else {
            if self.out_r.len() >= c.max_out_r {
                return;
            }
            let Some(mut req) = self.rand_req() else { return };
            let Some(id) = self.pick_id(false) else { return };
            req.id = id;
            let range = addr::container(&req);
            if self.blocked(range, false, None) {
                return;
            }
            let key = self.new_key();
            self.reserve(key, range, false);
            let exp = self.expected_read(&req, false);
            self.issue_read(req, key, None, exp);
        }
    }

    fn create_excl(&mut self) {
        let c = self.cfg.clone();
        let full = c.cfg.full_size();
        let size = if c.narrow { self.rng.below(u64::from(full) + 1) as u8 } else { full };
        let nb = addr::nbytes(size);
        let beats = [1u64, 2, 4, 8, 16][self.rng.below(5) as usize].min(128 / nb);
        let total = nb * beats;
        let span = c.addr_hi - c.addr_lo;
        let addr = (c.addr_lo + self.rng.below(span - 4096)) & !(total - 1);
        let Some(id) = self.pick_id(false) else { return };
        // the monitor is per ID: one sequence per ID at a time
        if self.seqs.values().any(|s| s.tmpl.id == id) {
            return;
        }
        let req = Req { id, addr, size, len: (beats - 1) as u8, burst: INCR, lock: 1, cache: if self.rng.pct(50) { 2 } else { 0 }, prot: self.rng.below(8) as u8, region: ((addr >> 12) & 0xf) as u8, ..Default::default() };
        if addr::crosses(&req, 4096) {
            return;
        }
        let range = addr::container(&req);
        if self.blocked(range, true, None) {
            return;
        }
        let key = self.new_key();
        self.reserve(key, range, true);
        let sid = key;
        let intervene = self.rng.pct(c.excl_break_pct);
        let ok = c.expect_excl;
        let exp = self.expected_read(&req, ok);
        let broken = exp.iter().any(|b| b.resp >= SLVERR);
        self.seqs.insert(sid, ExSeq { key, tmpl: req.clone(), intervene, stage: ExStage::ReadOut, broken });
        self.stats.excl_seqs += 1;
        self.issue_read(req, key, Some(sid), exp);
    }

    fn create_atomic(&mut self) {
        let c = self.cfg.clone();
        let bus = c.cfg.data_bytes;
        if c.n_atomic_ids == 0 {
            return;
        }
        let id = c.n_ids + self.rng.below(u64::from(c.n_atomic_ids)) as u32;
        if self.cnt_w.get(&id).copied().unwrap_or(0) > 0 || self.cnt_r.get(&id).copied().unwrap_or(0) > 0 {
            return;
        }
        let kind = self.rng.below(4);
        let ops = [AtomicOp::Add, AtomicOp::Clr, AtomicOp::Eor, AtomicOp::Set, AtomicOp::Smax, AtomicOp::Smin, AtomicOp::Umax, AtomicOp::Umin];
        let op = ops[self.rng.below(8) as usize];
        let big = self.rng.pct(50);
        let atop = match kind {
            0 => Atop::Store { op, big },
            1 => Atop::Load { op, big },
            2 => Atop::Swap,
            _ => Atop::Compare,
        };
        let totals: &[u64] = if atop == Atop::Compare { &[2, 4, 8, 16, 32] } else { &[1, 2, 4, 8] };
        let total = totals[self.rng.below(totals.len() as u64) as usize];
        let (size, beats) = if total as usize <= bus { (total.trailing_zeros() as u8, 1u64) } else { (bus.trailing_zeros() as u8, total / bus as u64) };
        // a WRAP compare is at most 16 beats
        if beats > 16 {
            return;
        }
        let unit = if atop == Atop::Compare { total / 2 } else { total };
        let span = c.addr_hi - c.addr_lo;
        let addr = (c.addr_lo + self.rng.below(span - 4096)) & !(unit - 1);
        let burst = if atop == Atop::Compare {
            let base = (addr / total) * total;
            if addr - base < total / 2 { INCR } else { WRAP }
        } else {
            INCR
        };
        let mut req = Req { id, addr, size, len: (beats - 1) as u8, burst, cache: CACHES[self.rng.below(10) as usize], prot: self.rng.below(8) as u8, atop: encode_atop(atop), region: ((addr >> 12) & 0xf) as u8, ..Default::default() };
        req.qos = self.rng.below(16) as u8;
        let range = addr::container(&req);
        let range = (range.0.min(addr), range.1.max(addr + unit));
        if self.blocked(range, true, None) {
            return;
        }
        // operands
        let mut wire = self.random_bytes(total as usize);
        let old_len = unit as usize;
        let old = self.shadow.read(addr, old_len);
        let mut new_val: Option<Vec<u8>> = None;
        match atop {
            Atop::Store { op, big } | Atop::Load { op, big } => new_val = Some(addr::atomic_apply(op, big, &old, &wire)),
            Atop::Swap => new_val = Some(wire.clone()),
            Atop::Compare => {
                let v = total as usize / 2;
                let cmp_first = addr::compare_first_is_compare(&req);
                if self.rng.pct(50) {
                    // make the compare value match memory so the swap takes effect
                    let a = if cmp_first { 0 } else { v };
                    wire[a..a + v].copy_from_slice(&old);
                }
                let (first, second) = wire.split_at(v);
                let (cmp, swp) = if cmp_first { (first, second) } else { (second, first) };
                if old == cmp {
                    new_val = Some(swp.to_vec());
                }
            }
            _ => {}
        }
        let wl = addr::atomic_w_lanes(&req, bus);
        let beats: Vec<WBeat> = addr::bytes_to_beats(&wl, bus, &wire).into_iter().enumerate().map(|(i, (data, strb))| WBeat { id: if c.cfg.proto == Proto::Axi3 { id } else { 0 }, data, strb, last: i as u64 + 1 == beats, user: 0 }).collect();
        // expected outcome (an injected error on the address means no effect and error responses)
        let addrs = addr::beat_addrs(req.addr, req.size, req.beats(), req.burst);
        let err = (0..req.beats()).find_map(|n| err_for(c.mem_base, c.mem_size, &c.err, addrs[n as usize], true, n));
        let resp = err.unwrap_or(OKAY);
        let rl = addr::atomic_r_lanes(atop, &req, bus);
        let rexp = if atop.has_read() {
            let data = if err.is_some() { vec![0u8; old_len] } else { old.clone() };
            let rb = addr::bytes_to_beats(&rl, bus, &data);
            Some(rb.into_iter().zip(&rl).map(|((d, _), &lanes)| ExpBeat { data: d, lanes, resp }).collect::<Vec<_>>())
        } else {
            None
        };
        if err.is_none()
            && let Some(nv) = new_val
        {
            self.shadow.write(addr, &nv);
        }
        let key = self.new_key();
        self.reserve(key, range, true);
        self.stats.atomics += 1;
        debug_assert!(decode_atop(req.atop) == atop);
        self.issue_write(req, beats, key, None, 0, resp, rexp);
    }

    // ---- responses

    fn on_b(&mut self, b: &BResp) {
        let Some(i) = self.out_w.iter().position(|w| w.id == b.id) else {
            self.fail(format!("B with id {} but no outstanding write", b.id));
            return;
        };
        let w = self.out_w.remove(i);
        if b.resp != w.exp_resp {
            self.fail(format!("write id {}: BRESP {} expected {}", b.id, b.resp, w.exp_resp));
        }
        if b.resp >= SLVERR {
            self.stats.err_resp += 1;
        }
        if let Some(c) = self.cnt_w.get_mut(&w.id) {
            *c -= 1;
        }
        if w.unq && let Some(c) = self.unq_w.get_mut(&w.id) {
            *c -= 1;
        }
        if let Some(sid) = w.seq {
            let done = if let Some(s) = self.seqs.get_mut(&sid) {
                match w.seq_phase {
                    1 => {
                        s.stage = ExStage::WantWrite;
                        false
                    }
                    _ => true,
                }
            } else {
                false
            };
            if done {
                self.seqs.remove(&sid);
            }
        }
        self.pending_dec(w.key);
    }

    fn on_r(&mut self, r: &RBeat) {
        let Some(i) = self.out_r.iter().position(|t| t.id == r.id) else {
            self.fail(format!("R with id {} but no outstanding read", r.id));
            return;
        };
        let t = &mut self.out_r[i];
        let n = t.got;
        t.got += 1;
        let mut msgs = Vec::new();
        match t.beats.get(n) {
            None => msgs.push(format!("read id {}: more beats than requested", r.id)),
            Some(e) => {
                if r.resp != e.resp {
                    msgs.push(format!("read id {} beat {n}: RRESP {} expected {}", r.id, r.resp, e.resp));
                }
                if e.resp < SLVERR && r.resp < SLVERR {
                    let (lo, hi) = e.lanes;
                    if r.data.len() <= hi || r.data[lo..=hi] != e.data[lo..=hi] {
                        msgs.push(format!("read id {} beat {n}: data {:02x?} expected {:02x?} (lanes {lo}..={hi})", r.id, r.data.get(lo..=hi.min(r.data.len().saturating_sub(1))), &e.data[lo..=hi]));
                    }
                }
                if r.resp >= SLVERR {
                    self.stats.err_resp += 1;
                }
            }
        }
        let last = t.got >= t.beats.len();
        if last {
            let t = self.out_r.remove(i);
            if let Some(c) = self.cnt_r.get_mut(&t.id) {
                *c -= 1;
            }
            if t.unq && let Some(c) = self.unq_r.get_mut(&t.id) {
                *c -= 1;
            }
            self.stats.bytes_read += t.beats.iter().map(|b| (b.lanes.1 - b.lanes.0 + 1) as u64).sum::<u64>();
            if let Some(sid) = t.seq && let Some(s) = self.seqs.get_mut(&sid) && s.stage == ExStage::ReadOut {
                s.stage = if s.intervene { ExStage::WantIntervene } else { ExStage::WantWrite };
            }
            let _ = t.atomic;
            self.pending_dec(t.key);
        }
        for m in msgs {
            self.fail(m);
        }
    }

    /// AWID of the write whose address got sequence number `aseq` (the beat's WID in AXI3).
    fn out_w_id_of(&self, aseq: u64) -> u32 {
        self.wq_ids.get(&aseq).copied().unwrap_or(0)
    }

    // ---- the cycle

    /// One clock edge: `s` is what the Subordinate drove during the cycle that ends here.
    pub fn clock(&mut self, reset_n: bool, s: &SubSig) {
        if !reset_n {
            self.sig = MgrSig::default();
            return;
        }
        self.now += 1;
        let aw_hs = self.sig.awvalid && s.awready;
        let w_hs = self.sig.wvalid && s.wready;
        let ar_hs = self.sig.arvalid && s.arready;
        let b_hs = s.bvalid && self.sig.bready;
        let r_hs = s.rvalid && self.sig.rready;
        let aw_done = if aw_hs { self.aw_pending.pop_front().map(|(_, aseq, _)| aseq) } else { None };
        if ar_hs {
            self.ar_pending.pop_front();
        }
        if w_hs {
            let i = self.w_src.take().expect("w source");
            let w = &mut self.wq[i];
            // before the AW handshake of this very edge is applied: a beat accepted at the same edge as its address is not "early"
            if !w.aw_sent {
                self.stats.w_before_aw += 1;
            }
            w.beats.pop_front();
            if w.beats.is_empty() {
                let done = self.wq.remove(i);
                self.wq_ids.remove(&done.aw_seq);
            }
        }
        if let Some(aseq) = aw_done
            && let Some(w) = self.wq.iter_mut().find(|w| w.aw_seq == aseq)
        {
            w.aw_sent = true;
        }
        if b_hs {
            let b = s.b.clone();
            self.on_b(&b);
        }
        if r_hs {
            let r = s.r.clone();
            self.on_r(&r);
        }
        self.try_create();
        // AW
        if !self.sig.awvalid || aw_hs {
            if let Some((req, _, at)) = self.aw_pending.front() && self.now >= *at && self.rng.pct(self.cfg.valid_pct) {
                self.sig.aw = req.clone();
                self.sig.awvalid = true;
            } else {
                self.sig.awvalid = false;
            }
        }
        // AR
        if !self.sig.arvalid || ar_hs {
            if let Some(req) = self.ar_pending.front() && self.rng.pct(self.cfg.valid_pct) {
                self.sig.ar = req.clone();
                self.sig.arvalid = true;
            } else {
                self.sig.arvalid = false;
            }
        }
        // W
        if !self.sig.wvalid || w_hs {
            let depth = if self.cfg.w_interleave { self.cfg.cfg.write_interleave_depth.max(1) as usize } else { 1 };
            // data is sent in address order: only a prefix of the queue is eligible (interleaving: up to `depth` of it)
            let mut elig: Vec<usize> = (0..self.wq.len()).take_while(|&i| self.wq[i].aw_sent || self.wq[i].lead).take(depth).collect();
            // data of one ID is never interleaved: only the oldest transaction of each ID may send
            let ids: Vec<u32> = elig.iter().map(|&i| self.out_w_id_of(self.wq[i].aw_seq)).collect();
            let mut seen = Vec::new();
            let mut keep = Vec::new();
            for (k, id) in ids.iter().enumerate() {
                if !seen.contains(id) {
                    seen.push(*id);
                    keep.push(elig[k]);
                }
            }
            elig = keep;
            if !elig.is_empty() && self.rng.pct(self.cfg.valid_pct) {
                let i = elig[self.rng.below(elig.len() as u64) as usize];
                self.sig.w = self.wq[i].beats.front().cloned().expect("beat");
                self.sig.wvalid = true;
                self.w_src = Some(i);
            } else {
                self.sig.wvalid = false;
                self.w_src = None;
            }
        }
        self.sig.bready = self.rng.pct(self.cfg.bready_pct);
        self.sig.rready = self.rng.pct(self.cfg.rready_pct);
    }
}
