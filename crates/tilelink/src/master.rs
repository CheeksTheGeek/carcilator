// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TileLink uncached Master (TL-UL, TL-UH): random Get, PutFullData, PutPartialData, ArithmeticData, LogicalData and Intent
//! operations with bursts, many outstanding source identifiers and responses in any order, and a scoreboard.
//!
//! Scoreboard: no operation is issued whose byte range overlaps one in flight unless both only read (Get, Intent), so every access is
//! race free and its effect on the shadow memory and its expected response (data, `denied`, `corrupt`) are computed when it is issued.
//! Registered outputs: [`Master::out`] is the drive of the current cycle.

use std::collections::BTreeMap;

use amba::mem::Memory;
use amba::types::Rng;

use crate::types::*;

/// A byte-address window (lo inclusive, hi exclusive).
#[derive(Clone, Debug)]
pub struct Win {
    pub lo: u64,
    pub hi: u64,
}

pub fn in_win(w: &[Win], a: u64) -> bool {
    w.iter().any(|x| a >= x.lo && a < x.hi)
}

/// Apply an atomic operation to `1 << size` little-endian bytes: `old` op `operand`.
pub fn atomic(arith: bool, param: u8, size: u8, old: &[u8], operand: &[u8]) -> Vec<u8> {
    let n = 1usize << size;
    let rd = |b: &[u8]| (0..n).fold(0u64, |v, i| v | u64::from(b[i]) << (8 * i));
    let sx = |v: u64| -> i64 {
        let sh = 64 - 8 * n as u32;
        ((v << sh) as i64) >> sh
    };
    let (o, p) = (rd(old), rd(operand));
    let r = if arith {
        match param {
            ARITH_MIN => if sx(o) <= sx(p) { o } else { p },
            ARITH_MAX => if sx(o) >= sx(p) { o } else { p },
            ARITH_MINU => o.min(p),
            ARITH_MAXU => o.max(p),
            _ => o.wrapping_add(p),
        }
    } else {
        match param {
            LOGIC_XOR => o ^ p,
            LOGIC_OR => o | p,
            LOGIC_AND => o & p,
            _ => p,
        }
    };
    (0..n).map(|i| (r >> (8 * i)) as u8).collect()
}

/// Byte address of lane `l` of beat `i` of an operation (data bus `w` bytes).
pub fn lane_addr(cfg: &TlCfg, addr: u64, _size: u8, beat: u32, lane: usize) -> u64 {
    let w = cfg.data_bytes as u64;
    (addr & !(w - 1)) + u64::from(beat) * w + lane as u64
}

#[derive(Clone, Debug)]
pub struct MasterCfg {
    pub cfg: TlCfg,
    pub seed: u64,
    pub n_ops: u32,
    pub addr_lo: u64,
    pub addr_hi: u64,
    /// operation mix in percent (the rest is Get); Arith / Logic / Intent only at TL-UH
    pub put_full_pct: u32,
    pub put_partial_pct: u32,
    pub arith_pct: u32,
    pub logic_pct: u32,
    pub intent_pct: u32,
    /// the largest operation (log2 bytes); at most the link's `max_size`
    pub max_size: u8,
    pub max_out: usize,
    /// percent of cycles in which a beat is offered / `d_ready` is HIGH
    pub valid_pct: u32,
    pub d_ready_pct: u32,
    /// operations starting in these windows are denied / answered with corrupt data by the Slave
    pub denied: Vec<Win>,
    pub corrupt: Vec<Win>,
    pub max_cycles: u64,
    /// When not empty the operations use these (private, read-write) windows instead of `addr_lo..addr_hi`; picked uniformly. Every window must
    /// be larger than the largest operation.
    pub ranges: Vec<Win>,
    /// Windows other agents write: Gets only (percent `ro_pct` of the operations), the data returned is not compared (the agent that owns
    /// the bytes, e.g. the coherent hub, checks it).
    pub ro: Vec<Win>,
    pub ro_pct: u32,
}

impl MasterCfg {
    pub fn new(cfg: TlCfg) -> Self {
        let uh = cfg.level != Level::Ul;
        let max_size = cfg.max_size.min(6);
        MasterCfg { cfg, seed: 1, n_ops: 300, addr_lo: 0, addr_hi: 0x2000, put_full_pct: 25, put_partial_pct: 15, arith_pct: if uh { 8 } else { 0 }, logic_pct: if uh { 8 } else { 0 }, intent_pct: if uh { 5 } else { 0 }, max_size, max_out: 6, valid_pct: 80, d_ready_pct: 75, denied: Vec::new(), corrupt: Vec::new(), max_cycles: 2_000_000, ranges: Vec::new(), ro: Vec::new(), ro_pct: 0 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MasterStats {
    pub gets: u64,
    pub puts_full: u64,
    pub puts_partial: u64,
    pub arith: u64,
    pub logic: u64,
    pub intents: u64,
    pub bursts: u64,
    pub denied: u64,
    pub corrupt: u64,
    pub max_inflight: usize,
    pub out_of_order: u64,
    pub ro_gets: u64,
}

#[derive(Clone, Debug)]
struct Op {
    source: u32,
    opcode: u8,
    param: u8,
    size: u8,
    addr: u64,
    /// per beat: data (w bytes) and mask
    beats: Vec<(Vec<u8>, u128)>,
    sent: usize,
    got: usize,
    /// expected response: opcode, per-beat data (only masked lanes are compared), denied, corrupt
    exp_opcode: u8,
    exp_data: Vec<Vec<u8>>,
    exp_mask: u128,
    denied: bool,
    corrupt: bool,
    seq: u64,
}

pub struct Master {
    pub out: MOut,
    pub cfg: MasterCfg,
    rng: Rng,
    shadow: Memory,
    issued: u32,
    inflight: BTreeMap<u32, Op>,
    /// the operation whose beats are being sent
    cur: Option<u32>,
    pub errors: Vec<String>,
    pub stats: MasterStats,
    pub cycle: u64,
    seq: u64,
    last_resp_seq: u64,
}

impl Master {
    pub fn new(cfg: MasterCfg) -> Self {
        let rng = Rng::new(cfg.seed);
        Master { out: MOut::default(), cfg, rng, shadow: Memory::new(), issued: 0, inflight: BTreeMap::new(), cur: None, errors: Vec::new(), stats: MasterStats::default(), cycle: 0, seq: 0, last_resp_seq: 0 }
    }

    /// Preset the private windows of `ranges` to the initial memory content `f` (the shadow starts zeroed otherwise).
    pub fn preload(&mut self, f: &dyn Fn(u64) -> u8) {
        for w in &self.cfg.ranges {
            for a in w.lo..w.hi {
                self.shadow.write_byte(a, f(a));
            }
        }
    }

    pub fn shadow(&self) -> &Memory {
        &self.shadow
    }

    pub fn done(&self) -> bool {
        self.issued >= self.cfg.n_ops && self.inflight.is_empty()
    }

    fn rand_bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.rng.next_u64() as u8).collect()
    }

    fn overlaps(&self, a: u64, size: u8, read_only: bool) -> bool {
        self.inflight.values().any(|o| {
            let ro = matches!(o.opcode, A_GET | A_INTENT);
            !(ro && read_only) && a < o.addr + (1u64 << o.size) && o.addr < a + (1u64 << size)
        })
    }

    /// Create the next operation (or none this cycle).
    fn gen_op(&mut self) -> Option<Op> {
        let c = self.cfg.cfg.clone();
        let m = &self.cfg;
        let roll = self.rng.below(100) as u32;
        let (pf, pp, ar, lg, it) = (m.put_full_pct, m.put_partial_pct, m.arith_pct, m.logic_pct, m.intent_pct);
        let ro_get = !m.ro.is_empty() && self.rng.pct(m.ro_pct);
        let opcode = if ro_get {
            A_GET
        } else if roll < pf {
            A_PUT_FULL
        } else if roll < pf + pp {
            A_PUT_PARTIAL
        } else if roll < pf + pp + ar {
            A_ARITH
        } else if roll < pf + pp + ar + lg {
            A_LOGIC
        } else if roll < pf + pp + ar + lg + it {
            A_INTENT
        } else {
            A_GET
        };
        let atomic_op = matches!(opcode, A_ARITH | A_LOGIC);
        let max_size = if atomic_op { m.max_size.min(c.log2w()).min(3) } else { m.max_size };
        let size = self.rng.below(u64::from(max_size) + 1) as u8;
        let (lo, hi) = if ro_get {
            let w = &m.ro[self.rng.below(m.ro.len() as u64) as usize];
            (w.lo, w.hi)
        } else if !m.ranges.is_empty() {
            let w = &m.ranges[self.rng.below(m.ranges.len() as u64) as usize];
            (w.lo, w.hi)
        } else {
            (m.addr_lo, m.addr_hi)
        };
        let span = hi - lo;
        let addr = lo + (self.rng.below((span - (1u64 << size)).max(1)) & !((1u64 << size) - 1));
        let read_only = matches!(opcode, A_GET | A_INTENT);
        if self.overlaps(addr, size, read_only) {
            return None;
        }
        let free: Vec<u32> = (0..(1u32 << c.source_bits)).filter(|s| !self.inflight.contains_key(s)).collect();
        if free.is_empty() {
            return None;
        }
        let source = free[self.rng.below(free.len() as u64) as usize];
        let w = c.data_bytes;
        let nb = c.beats(size, has_data(Chan::A, opcode));
        let denied = in_win(&self.cfg.denied, addr);
        let corrupt = in_win(&self.cfg.corrupt, addr);
        let mut op = Op { source, opcode, param: 0, size, addr, beats: Vec::new(), sent: 0, got: 0, exp_opcode: D_ACCESS_ACK, exp_data: Vec::new(), exp_mask: 0, denied, corrupt, seq: self.seq };
        self.seq += 1;
        let active = c.active(addr, size);
        match opcode {
            A_PUT_FULL | A_PUT_PARTIAL => {
                for i in 0..nb {
                    let data = self.rand_bytes(w);
                    let mask = if opcode == A_PUT_FULL { active } else { active & (self.rng.next_u64() as u128 | (self.rng.next_u64() as u128) << 64) };
                    if !denied {
                        for l in 0..w {
                            if mask >> l & 1 != 0 {
                                self.shadow.write_byte(lane_addr(&c, addr, size, i, l), data[l]);
                            }
                        }
                    }
                    op.beats.push((data, mask));
                }
                if opcode == A_PUT_FULL {
                    self.stats.puts_full += 1;
                } else {
                    self.stats.puts_partial += 1;
                }
            }
            A_ARITH | A_LOGIC => {
                op.param = if opcode == A_ARITH { self.rng.below(5) as u8 } else { self.rng.below(4) as u8 };
                op.exp_opcode = D_ACCESS_ACK_DATA;
                let data = self.rand_bytes(w);
                let lane0 = (addr & (w as u64 - 1)) as usize;
                let n = 1usize << size;
                let old: Vec<u8> = (0..n).map(|k| self.shadow.read_byte(lane_addr(&c, addr, size, 0, lane0 + k))).collect();
                let mut exp = vec![0u8; w];
                exp[lane0..lane0 + n].copy_from_slice(&old);
                if !denied {
                    let new = atomic(opcode == A_ARITH, op.param, size, &old, &data[lane0..lane0 + n]);
                    for (k, b) in new.iter().enumerate() {
                        self.shadow.write_byte(lane_addr(&c, addr, size, 0, lane0 + k), *b);
                    }
                }
                op.exp_data.push(exp);
                op.exp_mask = active;
                op.beats.push((data, active));
                if opcode == A_ARITH {
                    self.stats.arith += 1;
                } else {
                    self.stats.logic += 1;
                }
            }
            A_INTENT => {
                op.param = self.rng.below(2) as u8;
                op.exp_opcode = D_HINT_ACK;
                op.beats.push((vec![0; w], active));
                self.stats.intents += 1;
            }
            _ => {
                op.exp_opcode = D_ACCESS_ACK_DATA;
                for i in 0..nb {
                    let d: Vec<u8> = (0..w).map(|l| self.shadow.read_byte(lane_addr(&c, addr, size, i, l))).collect();
                    op.exp_data.push(d);
                }
                op.exp_mask = if ro_get { 0 } else { active };
                op.beats.push((vec![0; w], active));
                self.stats.gets += 1;
                if ro_get {
                    self.stats.ro_gets += 1;
                }
            }
        }
        if nb > 1 {
            self.stats.bursts += 1;
        }
        if denied {
            self.stats.denied += 1;
        }
        if corrupt {
            self.stats.corrupt += 1;
        }
        Some(op)
    }

    fn drive_a(&mut self) {
        let c = self.cfg.cfg.clone();
        let Some(src) = self.cur else {
            self.out.a = Out::default();
            return;
        };
        let op = &self.inflight[&src];
        let i = op.sent;
        let (data, mask) = if op.beats.len() > 1 { op.beats[i].clone() } else { op.beats[0].clone() };
        let b = Beat { opcode: op.opcode, param: op.param, size: op.size, source: op.source, address: op.addr, mask, data: if has_data(Chan::A, op.opcode) { data } else { vec![0; c.data_bytes] }, ..Default::default() };
        self.out.a = Out { valid: true, beat: b };
    }

    fn response(&mut self, b: &Beat) {
        let c = self.cfg.cfg.clone();
        let Some(op) = self.inflight.get_mut(&b.source) else {
            self.errors.push(format!("cycle {}: response for source {} with no operation", self.cycle, b.source));
            return;
        };
        let i = op.got;
        op.got += 1;
        let (exp_opcode, exp_mask, corrupt, denied, size, addr) = (op.exp_opcode, op.exp_mask, op.corrupt, op.denied, op.size, op.addr);
        let exp = op.exp_data.get(i).cloned();
        let nresp = c.beats(size, matches!(exp_opcode, D_ACCESS_ACK_DATA));
        let done = op.got as u32 == nresp;
        let seq = op.seq;
        let mut bad = Vec::new();
        if b.opcode != exp_opcode {
            bad.push(format!("opcode {} expected {exp_opcode}", b.opcode));
        }
        if b.denied != denied {
            bad.push(format!("denied {} expected {denied}", b.denied));
        }
        if exp_opcode == D_ACCESS_ACK_DATA {
            if b.corrupt != (corrupt || denied) {
                bad.push(format!("corrupt {} expected {}", b.corrupt, corrupt || denied));
            }
            if let Some(e) = exp
                && !b.corrupt
                && !denied
            {
                for l in 0..c.data_bytes {
                    if exp_mask >> l & 1 != 0 && b.data.get(l) != e.get(l) {
                        bad.push(format!("beat {i} lane {l} data {:#04x} expected {:#04x}", b.data.get(l).copied().unwrap_or(0), e[l]));
                        break;
                    }
                }
            }
        }
        if !bad.is_empty() {
            self.errors.push(format!("cycle {}: response to source {} ({} at {addr:#x}): {}", self.cycle, b.source, if exp_opcode == D_ACCESS_ACK_DATA { "read" } else { "write" }, bad.join("; ")));
        }
        if done {
            if seq < self.last_resp_seq {
                self.stats.out_of_order += 1;
            }
            self.last_resp_seq = self.last_resp_seq.max(seq);
            self.inflight.remove(&b.source);
        }
    }

    pub fn clock(&mut self, rst: bool, s: &SOut) {
        if rst {
            self.out = MOut::default();
            self.inflight.clear();
            self.cur = None;
            return;
        }
        self.cycle += 1;
        // channel D beat accepted at this edge
        if self.out.d_ready && s.d.valid {
            let b = s.d.beat.clone();
            self.response(&b);
        }
        // channel A beat accepted at this edge
        if self.out.a.valid && s.a_ready
            && let Some(src) = self.cur
        {
            // a response that names the source of a request still being sent (a defective slave) has already retired it
            if let Some(op) = self.inflight.get_mut(&src) {
                op.sent += 1;
                let n = self.cfg.cfg.beats(op.size, has_data(Chan::A, op.opcode)) as usize;
                if op.sent == n {
                    self.cur = None;
                }
            } else {
                self.errors.push(format!("cycle {}: the request of source {src} was answered before its last beat was accepted", self.cycle));
                self.cur = None;
            }
        }
        // next A drive
        if self.cur.is_none()
            && self.issued < self.cfg.n_ops
            && self.inflight.len() < self.cfg.max_out
            && self.rng.pct(self.cfg.valid_pct)
            && let Some(op) = self.gen_op()
        {
            self.issued += 1;
            self.cur = Some(op.source);
            self.inflight.insert(op.source, op);
            self.stats.max_inflight = self.stats.max_inflight.max(self.inflight.len());
        }
        if self.cur.is_some() && !(self.out.a.valid && !s.a_ready) {
            // a burst in progress may pause; a new or continuing beat is offered with `valid_pct`
            let mid = self.inflight[&self.cur.expect("cur")].sent > 0;
            if !mid || self.rng.pct(self.cfg.valid_pct) {
                self.drive_a();
            } else {
                self.out.a.valid = false;
            }
        } else if self.cur.is_none() {
            self.out.a = Out::default();
        }
        self.out.d_ready = self.rng.pct(self.cfg.d_ready_pct);
        self.out.b_ready = true;
    }
}
