// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TileLink <-> AXI bridges (written against the `amba` signal bundles; the AXI side is checked by `amba::check::Checker`).
//!
//! * [`TlToAxi`]: a TileLink slave (TL-UL or TL-UH) that is an AXI4 / AXI4-Lite manager. One operation at a time. Get becomes AR (a TL-UH
//!   burst an INCR burst, a sub-word access a narrow transfer; AXI4-Lite a full-width transfer), Put an AW + W burst (`mask` becomes `WSTRB`),
//!   `SLVERR` / `DECERR` become `denied` (a Get answered with `corrupt` data). Intent is acknowledged at once. TL-UH atomics
//!   (ArithmeticData, LogicalData) are carried out in one of two ways, selected by [`TlToAxi::with_axi5_atomics`]:
//!   * AXI5 atomics (`AWATOP`): one AtomicLoad (ADD, SMAX, SMIN, UMAX, UMIN, EOR, SET, and CLR with the operand inverted for TL AND) or
//!     AtomicSwap transaction of one beat (size = the TileLink size); its `R` beat is the old value, answered as AccessAckData. The Subordinate
//!     must support atomics (`Cfg::atomics`).
//!   * read-modify-write for an AXI4 Subordinate without atomics: an AR (narrow, the operand's size), the `R` old value, the operation
//!     applied here, then an AW + W with the operand's lanes and the `B` response. The old value is answered as AccessAckData after `B`. Ordering:
//!     the bridge handles one TileLink operation at a time, so the read completes before the write is issued and the response is sent after
//!     the write response; it is atomic with respect to this bridge only, a second AXI Manager on the same Subordinate can intervene
//!     between the read and the write (AXI4 has no lock; exclusive access is optional and the reference memory answers it OKAY).
//! * [`AxiToTl`]: an AXI4 / AXI4-Lite subordinate that is a TileLink master ([`ScriptMaster`]). An INCR burst of full-width aligned beats is
//!   split greedily into naturally aligned power-of-two TileLink operations (Get, PutFullData, PutPartialData), one at a time, TL-UL: one bus
//!   word per operation. Every other AXI beat sequence (FIXED, WRAP, narrow beats, an unaligned start) is bridged beat by beat: one bus-word
//!   Get / Put per AXI beat at the beat's word address, in the beat's order, with the beat's `WSTRB` as the TileLink `mask` (a Get reads the whole word: its mask
//!   covers every active lane, A-6), so the wrap order and a fixed address are carried by the sequence of operations.

use std::collections::VecDeque;

use amba::addr::{AtomicOp, Atop, beat_addrs, encode_atop};
use amba::types::{BResp, DECERR, INCR, MgrSig, RBeat, Req, SLVERR, SubSig, WBeat};

use crate::types::*;

// ---------------------------------------------------------------------------------------------------------------------
// TileLink -> AXI

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum T2A {
    Idle,
    Collect,
    Axi,
    Respond,
}

pub struct TlToAxi {
    /// the TileLink-side drive
    pub out: SOut,
    /// the AXI-side drive
    pub axi: MgrSig,
    cfg: TlCfg,
    lite: bool,
    st: T2A,
    first: Beat,
    beats: Vec<(Vec<u8>, u128)>,
    w_sent: usize,
    aw_done: bool,
    rdata: Vec<Vec<u8>>,
    got: usize,
    resp: u8,
    d_q: VecDeque<Beat>,
    pub transfers: u64,
    /// atomics as AXI5 `AWATOP` transactions (else read-modify-write)
    axi5: bool,
    /// the one write beat of an atomic (data, strobes)
    atom_w: Option<(Vec<u8>, u128)>,
    /// atomic read-modify-write: the read phase is running
    atom_reading: bool,
    /// AXI5 atomic: `B` and `R` seen
    b_done: bool,
    r_done: bool,
    pub atomics: u64,
}

impl TlToAxi {
    pub fn new(cfg: TlCfg, lite: bool) -> Self {
        TlToAxi { out: SOut::default(), axi: MgrSig::default(), cfg, lite, st: T2A::Idle, first: Beat::default(), beats: Vec::new(), w_sent: 0, aw_done: false, rdata: Vec::new(), got: 0, resp: 0, d_q: VecDeque::new(), transfers: 0, axi5: false, atom_w: None, atom_reading: false, b_done: false, r_done: false, atomics: 0 }
    }

    /// Carry atomics out as AXI5 atomic transactions (the AXI Subordinate must support them) instead of read-modify-write.
    pub fn with_axi5_atomics(mut self, on: bool) -> Self {
        self.axi5 = on;
        self
    }

    /// The AXI5 operator of the current atomic and whether the operand must be inverted (TL AND = AXI CLR of the inverted operand).
    fn atop(&self) -> (Atop, bool) {
        let f = &self.first;
        if f.opcode == A_ARITH {
            let op = match f.param {
                ARITH_MIN => AtomicOp::Smin,
                ARITH_MAX => AtomicOp::Smax,
                ARITH_MINU => AtomicOp::Umin,
                ARITH_MAXU => AtomicOp::Umax,
                _ => AtomicOp::Add,
            };
            (Atop::Load { op, big: false }, false)
        } else {
            match f.param {
                LOGIC_XOR => (Atop::Load { op: AtomicOp::Eor, big: false }, false),
                LOGIC_OR => (Atop::Load { op: AtomicOp::Set, big: false }, false),
                LOGIC_AND => (Atop::Load { op: AtomicOp::Clr, big: false }, true),
                _ => (Atop::Swap, false),
            }
        }
    }

    /// The lanes the atomic's operand occupies: the TL mask restricted to the active lanes of the operation.
    fn atom_strb(&self) -> u128 {
        self.first.mask & self.cfg.active(self.first.address, self.first.size)
    }

    fn atom_req(&self, atop: u8) -> Req {
        Req { id: 0, addr: self.first.address, len: 0, size: self.first.size, burst: INCR, atop, ..Default::default() }
    }

    pub fn idle(&self) -> bool {
        self.st == T2A::Idle && self.d_q.is_empty()
    }

    fn req(&self) -> Req {
        let c = &self.cfg;
        let (addr, size, len) = if self.lite {
            (self.first.address & !(c.data_bytes as u64 - 1), c.log2w(), 0)
        } else {
            let s = self.first.size.min(c.log2w());
            (self.first.address, s, c.beats(self.first.size, true) - 1)
        };
        Req { id: 0, addr, len: len as u8, size, burst: INCR, ..Default::default() }
    }

    fn respond(&mut self) {
        let f = self.first.clone();
        let denied = self.resp >= SLVERR;
        let c = self.cfg.clone();
        let mk = |op: u8| Beat { opcode: op, size: f.size, source: f.source, denied, data: vec![0; c.data_bytes], ..Default::default() };
        match f.opcode {
            A_GET => {
                let n = c.beats(f.size, true) as usize;
                for i in 0..n {
                    let mut b = mk(D_ACCESS_ACK_DATA);
                    b.corrupt = denied;
                    if !denied && let Some(d) = self.rdata.get(i) {
                        b.data = d.clone();
                    }
                    self.d_q.push_back(b);
                }
            }
            A_PUT_FULL | A_PUT_PARTIAL => self.d_q.push_back(mk(D_ACCESS_ACK)),
            A_INTENT => self.d_q.push_back(mk(D_HINT_ACK)),
            A_ARITH | A_LOGIC if !(self.lite || self.first.size > self.cfg.log2w() || self.first.size > 3) => {
                // the old value (AccessAckData); an error is denied and corrupt
                let mut b = mk(D_ACCESS_ACK_DATA);
                b.corrupt = denied;
                if !denied && let Some(d) = self.rdata.first() {
                    b.data = d.clone();
                }
                self.d_q.push_back(b);
            }
            _ => {
                let mut b = mk(D_ACCESS_ACK_DATA);
                b.denied = true;
                b.corrupt = true;
                self.d_q.push_back(b);
            }
        }
        self.st = T2A::Respond;
    }

    fn start_axi(&mut self) {
        match self.first.opcode {
            A_GET => {
                self.axi.arvalid = true;
                self.axi.ar = self.req();
                self.axi.rready = true;
                self.rdata.clear();
                self.got = 0;
                self.aw_done = false;
                self.st = T2A::Axi;
            }
            A_PUT_FULL | A_PUT_PARTIAL => {
                self.axi.awvalid = true;
                self.axi.aw = self.req();
                self.axi.bready = true;
                self.aw_done = false;
                self.w_sent = 0;
                self.st = T2A::Axi;
            }
            A_INTENT => {
                self.resp = 0;
                self.respond();
            }
            A_ARITH | A_LOGIC if !self.lite && self.first.size <= self.cfg.log2w() && self.first.size <= 3 => self.start_atomic(),
            _ => {
                self.resp = DECERR; // an atomic through an AXI4-Lite bridge, or wider than the bus or 8 bytes
                self.respond();
            }
        }
    }

    fn start_atomic(&mut self) {
        self.rdata.clear();
        self.aw_done = false;
        self.w_sent = 0;
        self.b_done = false;
        self.r_done = false;
        self.atom_w = None;
        self.atomics += 1;
        let strb = self.atom_strb();
        if self.axi5 {
            let (atop, inv) = self.atop();
            let mut data = self.beats[0].0.clone();
            if inv {
                let (lo, n) = ((self.first.address & (self.cfg.data_bytes as u64 - 1)) as usize, 1usize << self.first.size);
                for b in &mut data[lo..lo + n] {
                    *b = !*b;
                }
            }
            self.atom_w = Some((data, strb));
            self.axi.awvalid = true;
            self.axi.aw = self.atom_req(encode_atop(atop));
            self.axi.bready = true;
            self.axi.rready = true;
        } else {
            // read-modify-write: the read first
            self.atom_reading = true;
            self.axi.arvalid = true;
            self.axi.ar = self.atom_req(0);
            self.axi.rready = true;
        }
        self.st = T2A::Axi;
    }

    /// The old value arrived (read-modify-write): compute the new value and issue the write.
    fn atomic_write_phase(&mut self, old_beat: &[u8]) {
        let c = &self.cfg;
        let (lo, n) = ((self.first.address & (c.data_bytes as u64 - 1)) as usize, 1usize << self.first.size);
        let operand = &self.beats[0].0;
        let new = crate::master::atomic(self.first.opcode == A_ARITH, self.first.param, self.first.size, &old_beat[lo..lo + n], &operand[lo..lo + n]);
        let mut data = vec![0u8; c.data_bytes];
        data[lo..lo + n].copy_from_slice(&new);
        self.atom_w = Some((data, self.atom_strb()));
        self.atom_reading = false;
        self.aw_done = false;
        self.w_sent = 0;
        self.axi.awvalid = true;
        self.axi.aw = self.atom_req(0);
        self.axi.bready = true;
    }

    pub fn clock(&mut self, rst: bool, m: &MOut, a: &SubSig) {
        if rst {
            self.out = SOut::default();
            self.axi = MgrSig::default();
            self.st = T2A::Idle;
            self.d_q.clear();
            // an error response of the interrupted operation must not deny the next one
            self.resp = 0;
            return;
        }
        let c = self.cfg.clone();
        // AXI handshakes of this edge (before any new valid is raised)
        if self.axi.awvalid && a.awready {
            self.axi.awvalid = false;
            self.aw_done = true;
        }
        if self.axi.wvalid && a.wready {
            self.axi.wvalid = false;
            self.w_sent += 1;
        }
        if self.axi.arvalid && a.arready {
            self.axi.arvalid = false;
        }
        // a request beat accepted at this edge
        if m.a.valid && self.out.a_ready {
            let b = m.a.beat.clone();
            if self.st == T2A::Idle {
                self.first = b.clone();
                self.beats.clear();
            }
            self.beats.push((b.data.clone(), b.mask));
            let need = c.beats(self.first.size, has_data(Chan::A, self.first.opcode)) as usize;
            if self.beats.len() == need {
                self.start_axi();
            } else {
                self.st = T2A::Collect;
            }
        }
        if self.st == T2A::Axi {
            if matches!(self.first.opcode, A_ARITH | A_LOGIC) {
                // the read of a read-modify-write, or the R beat of an AXI5 atomic
                if a.rvalid && self.axi.rready {
                    self.axi.rready = false;
                    if a.r.resp >= SLVERR {
                        self.resp = a.r.resp;
                    }
                    self.rdata = vec![a.r.data.clone()];
                    if self.atom_reading {
                        if self.resp >= SLVERR {
                            self.atom_reading = false;
                            self.transfers += 1;
                            self.respond();
                        } else {
                            let old = a.r.data.clone();
                            self.atomic_write_phase(&old);
                        }
                    } else {
                        self.r_done = true;
                    }
                }
                if self.st == T2A::Axi && !self.axi.wvalid && self.aw_done && self.w_sent < 1 && let Some((d, strb)) = self.atom_w.clone() {
                    self.axi.wvalid = true;
                    self.axi.w = WBeat { id: 0, data: d, strb, last: true, user: 0 };
                }
                if self.st == T2A::Axi && a.bvalid && self.axi.bready {
                    self.axi.bready = false;
                    if a.b.resp >= SLVERR {
                        self.resp = a.b.resp;
                    }
                    self.b_done = true;
                }
                if self.st == T2A::Axi && self.b_done && (self.r_done || !self.axi5) {
                    self.b_done = false;
                    self.transfers += 1;
                    self.respond();
                }
            } else if matches!(self.first.opcode, A_PUT_FULL | A_PUT_PARTIAL) {
                if !self.axi.wvalid && self.aw_done && self.w_sent < self.beats.len() {
                    let (d, mask) = self.beats[self.w_sent].clone();
                    let strb = if self.lite { mask } else { mask & c.active(self.first.address, self.first.size) };
                    self.axi.wvalid = true;
                    self.axi.w = WBeat { id: 0, data: d, strb, last: self.w_sent + 1 == self.beats.len(), user: 0 };
                }
                if a.bvalid && self.axi.bready {
                    self.axi.bready = false;
                    self.resp = a.b.resp;
                    self.transfers += 1;
                    self.respond();
                }
            } else if a.rvalid && self.axi.rready {
                self.rdata.push(a.r.data.clone());
                if a.r.resp >= SLVERR {
                    self.resp = a.r.resp;
                }
                self.got += 1;
                if a.r.last {
                    self.axi.rready = false;
                    self.transfers += 1;
                    self.respond();
                }
            }
        }
        // channel D beat accepted at this edge
        if self.out.d.valid && m.d_ready {
            self.d_q.pop_front();
            if self.d_q.is_empty() && self.st == T2A::Respond {
                self.st = T2A::Idle;
                self.resp = 0;
            }
        }
        self.out.d = match self.d_q.front() {
            Some(b) => Out { valid: true, beat: b.clone() },
            None => Out::default(),
        };
        self.out.a_ready = matches!(self.st, T2A::Idle | T2A::Collect);
        self.out.c_ready = true;
        self.out.e_ready = true;
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// a scripted TileLink master

/// One scripted operation: its request beats and how many response beats to expect.
#[derive(Clone, Debug)]
pub struct ScriptOp {
    pub beats: Vec<Beat>,
    pub n_resp: usize,
}

#[derive(Clone, Debug, Default)]
pub struct ScriptResult {
    pub denied: bool,
    pub corrupt: bool,
    pub data: Vec<Vec<u8>>,
}

/// A TL-UL / TL-UH master that performs queued operations one at a time (source 0) and returns their results.
pub struct ScriptMaster {
    pub out: MOut,
    queue: VecDeque<ScriptOp>,
    cur: Option<(ScriptOp, usize)>,
    rx: ScriptResult,
    rx_n: usize,
    pub results: VecDeque<ScriptResult>,
}

impl Default for ScriptMaster {
    fn default() -> Self {
        Self::new()
    }
}

impl ScriptMaster {
    pub fn new() -> Self {
        ScriptMaster { out: MOut { d_ready: true, b_ready: true, ..Default::default() }, queue: VecDeque::new(), cur: None, rx: ScriptResult::default(), rx_n: 0, results: VecDeque::new() }
    }

    pub fn push(&mut self, op: ScriptOp) {
        self.queue.push_back(op);
    }

    pub fn idle(&self) -> bool {
        self.queue.is_empty() && self.cur.is_none() && self.rx_n == 0
    }

    pub fn clock(&mut self, rst: bool, s: &SOut) {
        if rst {
            self.out = MOut { d_ready: true, b_ready: true, ..Default::default() };
            self.cur = None;
            self.queue.clear();
            // the responses still expected for the operation in flight will never come
            self.rx_n = 0;
            self.rx = ScriptResult::default();
            self.results.clear();
            return;
        }
        if self.out.a.valid && s.a_ready
            && let Some((op, i)) = self.cur.as_mut()
        {
            *i += 1;
            if *i == op.beats.len() {
                self.rx_n = op.n_resp;
                self.cur = None;
            }
        }
        // a response beat that no operation waits for (the slave was not reset with this master) is taken and dropped
        if s.d.valid && self.out.d_ready && self.rx_n > 0 {
            let b = &s.d.beat;
            self.rx.denied |= b.denied;
            self.rx.corrupt |= b.corrupt;
            self.rx.data.push(b.data.clone());
            self.rx_n = self.rx_n.saturating_sub(1);
            if self.rx_n == 0 {
                self.results.push_back(std::mem::take(&mut self.rx));
            }
        }
        if self.cur.is_none() && self.rx_n == 0 && let Some(op) = self.queue.pop_front() {
            self.cur = Some((op, 0));
        }
        self.out.a = match &self.cur {
            Some((op, i)) => Out { valid: true, beat: op.beats[*i].clone() },
            None => Out::default(),
        };
        self.out.d_ready = true;
        self.out.b_ready = true;
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// AXI -> TileLink

struct Txn {
    write: bool,
    id: u32,
    beats: usize,
    chunks_left: usize,
    data: Vec<Vec<u8>>,
    resp: u8,
}

/// An INCR burst of full-width beats from a bus-word aligned address: the case that is merged into large aligned TileLink operations.
fn plain(a: &Req, c: &TlCfg) -> bool {
    a.burst == INCR && a.size == c.log2w() && a.addr.is_multiple_of(c.data_bytes as u64)
}

pub struct AxiToTl {
    /// the AXI-side drive
    pub axi: SubSig,
    pub master: ScriptMaster,
    cfg: TlCfg,
    lite: bool,
    awq: Option<Req>,
    arq: Option<Req>,
    wq: VecDeque<WBeat>,
    busy: Option<Txn>,
    bq: VecDeque<BResp>,
    rq: VecDeque<RBeat>,
    pub writes: u64,
    pub reads: u64,
    pub ops: u64,
}

impl AxiToTl {
    pub fn new(cfg: TlCfg, lite: bool) -> Self {
        AxiToTl { axi: SubSig::default(), master: ScriptMaster::new(), cfg, lite, awq: None, arq: None, wq: VecDeque::new(), busy: None, bq: VecDeque::new(), rq: VecDeque::new(), writes: 0, reads: 0, ops: 0 }
    }

    pub fn idle(&self) -> bool {
        self.busy.is_none() && self.awq.is_none() && self.arq.is_none() && self.bq.is_empty() && self.rq.is_empty() && self.master.idle()
    }

    /// The largest naturally aligned power-of-two size (log2 bytes) usable at `addr` with `left` bytes to go.
    fn chunk(&self, addr: u64, left: u64) -> u8 {
        let max = if self.lite { self.cfg.log2w() } else { self.cfg.max_size };
        let mut s = max;
        while s > 0 && (addr & ((1u64 << s) - 1) != 0 || (1u64 << s) > left) {
            s -= 1;
        }
        s
    }

    fn push_ops(&mut self, write: bool, addr: u64, nbytes: u64, words: &[(Vec<u8>, u128)]) -> usize {
        let c = self.cfg.clone();
        let w = c.data_bytes as u64;
        let (mut a, mut left, mut chunks) = (addr, nbytes, 0);
        while left > 0 {
            let s = self.chunk(a, left);
            let n = 1u64 << s;
            let nb = c.beats(s, true);
            let mut beats = Vec::new();
            if write {
                for i in 0..u64::from(nb) {
                    let widx = ((a - addr) / w + i) as usize;
                    let (d, m) = words[widx].clone();
                    // a beat narrower than the bus carries the strobes of its own lanes only
                    let mask = m & c.active(a, s);
                    beats.push(Beat { opcode: A_PUT_PARTIAL, size: s, source: 0, address: a, mask, data: d, ..Default::default() });
                }
                if beats.iter().all(|b| b.mask == c.active(a, s)) {
                    for b in &mut beats {
                        b.opcode = A_PUT_FULL;
                    }
                }
                self.master.push(ScriptOp { n_resp: 1, beats });
            } else {
                beats.push(Beat { opcode: A_GET, size: s, source: 0, address: a, mask: c.active(a, s), data: vec![0; c.data_bytes], ..Default::default() });
                self.master.push(ScriptOp { n_resp: nb as usize, beats });
            }
            a += n;
            left -= n;
            chunks += 1;
            self.ops += 1;
        }
        chunks
    }

    /// One TileLink operation of bus-word size per AXI beat (FIXED, WRAP, narrow or unaligned bursts); returns the operation count.
    fn push_beat_ops(&mut self, write: bool, a: &Req, words: &[(Vec<u8>, u128)]) -> usize {
        let c = self.cfg.clone();
        let w = c.data_bytes as u64;
        let sz = c.log2w();
        let addrs = beat_addrs(a.addr, a.size, a.beats(), a.burst);
        for (i, &ad) in addrs.iter().enumerate() {
            let word = ad & !(w - 1);
            let act = c.active(word, sz);
            if write {
                let (d, m) = words[i].clone();
                let mask = m & act;
                let opcode = if mask == act { A_PUT_FULL } else { A_PUT_PARTIAL };
                self.master.push(ScriptOp { n_resp: 1, beats: vec![Beat { opcode, size: sz, source: 0, address: word, mask, data: d, ..Default::default() }] });
            } else {
                // a Get's mask covers every active lane (A-6): the whole word is read, the manager uses its beat's lanes
                self.master.push(ScriptOp { n_resp: 1, beats: vec![Beat { opcode: A_GET, size: sz, source: 0, address: word, mask: act, data: vec![0; c.data_bytes], ..Default::default() }] });
            }
            self.ops += 1;
        }
        addrs.len()
    }

    pub fn clock(&mut self, rst: bool, m: &MgrSig, s: &SOut) {
        let c = self.cfg.clone();
        if rst {
            self.axi = SubSig::default();
            self.awq = None;
            self.arq = None;
            self.wq.clear();
            self.busy = None;
            self.bq.clear();
            self.rq.clear();
            self.master.clock(true, s);
            return;
        }
        if self.axi.awready && m.awvalid {
            self.awq = Some(m.aw.clone());
        }
        if self.axi.wready && m.wvalid {
            self.wq.push_back(m.w.clone());
        }
        if self.axi.arready && m.arvalid {
            self.arq = Some(m.ar.clone());
        }
        if self.axi.bvalid && m.bready {
            self.bq.pop_front();
        }
        if self.axi.rvalid && m.rready {
            self.rq.pop_front();
        }
        self.master.clock(false, s);
        while let Some(res) = self.master.results.pop_front() {
            let t = self.busy.as_mut().expect("a TileLink result without a transaction");
            t.chunks_left -= 1;
            if res.denied && t.resp == 0 {
                t.resp = SLVERR;
            }
            if !t.write {
                t.data.extend(res.data);
            }
            if t.chunks_left == 0 {
                let t = self.busy.take().expect("txn");
                if t.write {
                    self.bq.push_back(BResp { id: t.id, resp: t.resp, ..Default::default() });
                    self.writes += 1;
                } else {
                    let w = c.data_bytes;
                    // the response beats of all chunks, regrouped into bus words
                    for i in 0..t.beats {
                        let d = if t.resp == 0 { t.data.get(i).cloned().unwrap_or_else(|| vec![0; w]) } else { vec![0; w] };
                        self.rq.push_back(RBeat { id: t.id, data: d, resp: t.resp, last: i + 1 == t.beats, ..Default::default() });
                    }
                    self.reads += 1;
                }
            }
        }
        if self.busy.is_none() {
            let w = c.data_bytes as u64;
            let wr_ready = self.awq.as_ref().is_some_and(|a| self.wq.len() > a.len as usize);
            if wr_ready {
                let a = self.awq.take().expect("aw");
                let n = a.len as usize + 1;
                let words: Vec<(Vec<u8>, u128)> = (0..n)
                    .map(|_| {
                        let b = self.wq.pop_front().expect("w beat");
                        (b.data, b.strb)
                    })
                    .collect();
                let chunks = if plain(&a, &c) { self.push_ops(true, a.addr, n as u64 * w, &words) } else { self.push_beat_ops(true, &a, &words) };
                self.busy = Some(Txn { write: true, id: a.id, beats: n, chunks_left: chunks, data: Vec::new(), resp: 0 });
            } else if let Some(a) = self.arq.take() {
                let n = a.len as usize + 1;
                let chunks = if plain(&a, &c) { self.push_ops(false, a.addr, n as u64 * w, &[]) } else { self.push_beat_ops(false, &a, &[]) };
                self.busy = Some(Txn { write: false, id: a.id, beats: n, chunks_left: chunks, data: Vec::new(), resp: 0 });
            }
        }
        self.axi.awready = self.awq.is_none() && self.busy.as_ref().is_none_or(|t| !t.write);
        self.axi.wready = self.wq.len() < 300;
        self.axi.arready = self.arq.is_none();
        match self.bq.front() {
            Some(b) => {
                self.axi.bvalid = true;
                self.axi.b = b.clone();
            }
            None => self.axi.bvalid = false,
        }
        match self.rq.front() {
            Some(r) => {
                self.axi.rvalid = true;
                self.axi.r = r.clone();
            }
            None => self.axi.rvalid = false,
        }
    }
}
