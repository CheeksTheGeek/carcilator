// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A TL-C caching client (master interface with a cache): random loads, stores, whole-line stores and evictions on a set of 64-byte
//! blocks, executed with the TL-C operations of chapter 8: AcquireBlock / AcquirePerm (channel A), Grant / GrantData (D) and GrantAck
//! (E), Probe (B) answered with ProbeAck / ProbeAckData (C), Release / ReleaseData (C) answered with ReleaseAck (D).
//!
//! The concurrency rules of 8.2 are followed: no Acquire or Release on a block with one outstanding on it, a ProbeAck is held back
//! while a Release of the block is unacknowledged, a Probe is answered with the permissions the cache has when it processes it (also
//! while a Grant is pending).
//!
//! The architectural value of every word is kept in the shared [`Golden`]: a store updates it at the instant the cache holds the block
//! with write permission, every load and every line received is compared against it, and every state change is reported to it so that
//! the single-writer / multiple-reader invariant and "every valid copy equals the golden line" are verified on the real cache states.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use amba::types::Rng;

use crate::types::*;

pub const LINE_BYTES: usize = 64;
pub const WORDS: usize = 8;
pub type Line = [u64; WORDS];

pub fn line_bytes(l: &Line) -> Vec<u8> {
    l.iter().flat_map(|w| w.to_le_bytes()).collect()
}

pub fn line_from_bytes(b: &[u8]) -> Line {
    let mut l = [0u64; WORDS];
    for (i, w) in l.iter_mut().enumerate() {
        let mut x = [0u8; 8];
        x.copy_from_slice(&b[8 * i..8 * i + 8]);
        *w = u64::from_le_bytes(x);
    }
    l
}

/// The initial value of word `w` of line `l`: memory and golden start identical.
pub fn init_word(line: usize, w: usize) -> u64 {
    (line as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ((w as u64) << 56) ^ 0x1234_5678
}

/// The initial value of the byte at `addr` of a coherent system whose block 0 is at `base`.
pub fn init_byte(base: u64, addr: u64) -> u8 {
    let o = (addr - base) as usize;
    init_word(o / LINE_BYTES, o % LINE_BYTES / 8).to_le_bytes()[o % 8]
}

pub fn init_line(line: usize) -> Line {
    let mut l = [0u64; WORDS];
    for (w, v) in l.iter_mut().enumerate() {
        *v = init_word(line, w);
    }
    l
}

struct GInner {
    lines: Vec<Line>,
    /// per line, per client: reported permissions, data and whether the copy is dirty
    state: Vec<Vec<(Perm, Line, bool)>>,
    stores: u64,
    /// words 0..n_cmp are compared with the golden (the others belong to agents that do not report)
    n_cmp: usize,
}

/// The shared architectural state and invariant checker of a coherent system.
#[derive(Clone)]
pub struct Golden(Arc<Mutex<GInner>>);

impl Golden {
    pub fn new(n_lines: usize, n_clients: usize) -> Self {
        Self::with_words(n_lines, n_clients, WORDS)
    }

    /// Only words `0..n_cmp` of a line are compared (words above belong to agents that do not report, e.g. an RTL client).
    pub fn with_words(n_lines: usize, n_clients: usize, n_cmp: usize) -> Self {
        Golden(Arc::new(Mutex::new(GInner { lines: (0..n_lines).map(init_line).collect(), state: vec![vec![(Perm::N, [0; WORDS], false); n_clients]; n_lines], stores: 0, n_cmp })))
    }

    pub fn store(&self, line: usize, word: usize, v: u64) {
        let mut g = self.0.lock().expect("golden");
        g.lines[line][word] = v;
        g.stores += 1;
    }

    pub fn word(&self, line: usize, word: usize) -> u64 {
        self.0.lock().expect("golden").lines[line][word]
    }

    pub fn line(&self, line: usize) -> Line {
        self.0.lock().expect("golden").lines[line]
    }

    pub fn stores(&self) -> u64 {
        self.0.lock().expect("golden").stores
    }

    /// A client reports its permissions (and data when it holds a copy) of `line`. Returns the invariant violations this exposes.
    pub fn report(&self, client: usize, line: usize, perm: Perm, data: &Line, dirty: bool) -> Vec<String> {
        let mut g = self.0.lock().expect("golden");
        let mut errs = Vec::new();
        g.state[line][client] = (perm, *data, dirty);
        let n = g.n_cmp;
        if perm >= Perm::B && let Some(w) = (0..n).find(|&w| data[w] != g.lines[line][w]) {
            errs.push(format!("client {client} holds line {line} as {perm:?} with word {w} = {:#x}, golden {:#x}", data[w], g.lines[line][w]));
        }
        let holders: Vec<(usize, Perm)> = g.state[line].iter().enumerate().filter(|(_, s)| s.0 != Perm::N).map(|(i, s)| (i, s.0)).collect();
        if holders.iter().filter(|h| h.1 == Perm::T).count() > 1 || (holders.iter().any(|h| h.1 == Perm::T) && holders.len() > 1) {
            errs.push(format!("single-writer / multiple-reader violated on line {line}: holders {holders:?}"));
        }
        errs
    }

    /// Bytes `off..off + n` of a line.
    pub fn read_bytes(&self, line: usize, off: usize, n: usize) -> Vec<u8> {
        let g = self.0.lock().expect("golden");
        line_bytes(&g.lines[line])[off..off + n].to_vec()
    }

    /// An access (Put / atomic) executed by some agent: the bytes `(offset in the line, value)` are the new architectural value.
    pub fn write_bytes(&self, line: usize, bytes: &[(usize, u8)]) {
        let mut g = self.0.lock().expect("golden");
        let mut b = line_bytes(&g.lines[line]);
        for &(o, v) in bytes {
            b[o] = v;
        }
        g.lines[line] = line_from_bytes(&b);
        g.stores += 1;
    }

    /// A client's permissions seen from outside (a monitor on its link, e.g. of an RTL client that reports no data): single-writer check only.
    pub fn report_perm(&self, client: usize, line: usize, perm: Perm) -> Vec<String> {
        let mut g = self.0.lock().expect("golden");
        g.state[line][client].0 = perm;
        let holders: Vec<(usize, Perm)> = g.state[line].iter().enumerate().filter(|(_, s)| s.0 != Perm::N).map(|(i, s)| (i, s.0)).collect();
        if holders.iter().filter(|h| h.1 == Perm::T).count() > 1 || (holders.iter().any(|h| h.1 == Perm::T) && holders.len() > 1) {
            return vec![format!("single-writer / multiple-reader violated on line {line}: holders {holders:?}")];
        }
        Vec::new()
    }

    /// Bytes a write-back (ProbeAckData / ReleaseData) of an agent that does not report its data carried. With `learn` the words in `own` are what
    /// that agent last stored (the golden learns them); otherwise (the agent's stores are reported with [`Golden::store`]) every word must equal
    /// the golden. Returns the words that differ.
    pub fn observe_writeback(&self, line: usize, data: &Line, own: std::ops::Range<usize>, learn: bool) -> Vec<usize> {
        let mut g = self.0.lock().expect("golden");
        let mut bad = Vec::new();
        for w in 0..WORDS {
            if learn && own.contains(&w) {
                if g.lines[line][w] != data[w] {
                    g.lines[line][w] = data[w];
                    g.stores += 1;
                }
            } else if g.lines[line][w] != data[w] {
                bad.push(w);
            }
        }
        bad
    }

    /// The permissions clients last reported for a line.
    pub fn perms(&self, line: usize) -> Vec<Perm> {
        self.0.lock().expect("golden").state[line].iter().map(|s| s.0).collect()
    }

    /// End-of-run check against the hub's memory and directory: with no dirty copy memory equals the golden, a dirty copy equals it, and the
    /// directory agrees with what the clients reported.
    pub fn flush_check(&self, n_lines: usize, mem: &dyn Fn(usize) -> Line, dir: &dyn Fn(usize, usize) -> Perm) -> Vec<String> {
        self.flush_check_lines(0..n_lines, mem, dir)
    }

    /// [`Golden::flush_check`] over the lines `lines` (global line numbers; `mem` and `dir` take the same numbers): one hub of several.
    pub fn flush_check_lines(&self, lines: std::ops::Range<usize>, mem: &dyn Fn(usize) -> Line, dir: &dyn Fn(usize, usize) -> Perm) -> Vec<String> {
        let g = self.0.lock().expect("golden");
        let mut errs = Vec::new();
        for line in lines {
            let any_dirty = g.state[line].iter().any(|s| s.2);
            if !any_dirty && let Some(w) = (0..g.n_cmp).find(|&w| mem(line)[w] != g.lines[line][w]) {
                errs.push(format!("line {line}: memory word {w} = {:#x}, golden {:#x} with no dirty copy", mem(line)[w], g.lines[line][w]));
            }
            for (c, s) in g.state[line].iter().enumerate() {
                if dir(line, c) != s.0 {
                    errs.push(format!("line {line}: the directory has client {c} as {:?}, the client reported {:?}", dir(line, c), s.0));
                }
            }
        }
        errs
    }
}

/// A defect a client can be told to have (once, after warm-up), to show that the checks catch it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheFault {
    /// A ProbeAck reports a transition that does not match the cache's real state: rule C-5.
    BadProbeAckParam,
    /// A GrantAck carries the wrong sink: rule E-1.
    BadGrantAckSink,
    /// A forwarded Get is answered with AccessAck instead of AccessAckData (channel C): rule U-1.
    BadUpdateOpcode,
    /// A forwarded access is answered with a size smaller than the request's (channel C): rule U-2.
    BadUpdateSize,
}

#[derive(Clone, Debug)]
pub struct CacheCfg {
    pub cfg: TlCfg,
    pub id: usize,
    pub seed: u64,
    pub n_lines: usize,
    /// byte address of line 0
    pub base: u64,
    /// operations per client
    pub n_ops: u32,
    /// percent of idle cycles in which an operation starts
    pub issue_pct: u32,
    pub store_pct: u32,
    pub storeline_pct: u32,
    pub evict_pct: u32,
    /// percent of cycles in which channel valid / ready are offered
    pub valid_pct: u32,
    pub ready_pct: u32,
    /// lines this client stores to (the others it only loads): `store_lines`; every client loads all lines
    pub store_lines: usize,
    pub fault: Option<CacheFault>,
    /// the words (of 8 per block) this client loads and stores
    pub words: (usize, usize),
}

impl CacheCfg {
    pub fn new(cfg: TlCfg, id: usize, n_lines: usize) -> Self {
        CacheCfg { cfg, id, seed: 1 + id as u64, n_lines, base: 0x8000_0000, n_ops: 300, issue_pct: 30, store_pct: 35, storeline_pct: 5, evict_pct: 20, valid_pct: 85, ready_pct: 85, store_lines: n_lines, fault: None, words: (0, WORDS) }
    }
}

#[derive(Clone, Debug, Default)]
pub struct CacheStats {
    pub loads: u64,
    pub stores: u64,
    pub store_lines: u64,
    pub evicts: u64,
    pub acquire_block: u64,
    pub acquire_perm: u64,
    pub grants: u64,
    pub grant_data: u64,
    pub probes: u64,
    pub probe_ack_data: u64,
    pub releases: u64,
    pub release_data: u64,
    pub deferred_probes: u64,
    pub probes_while_acquiring: u64,
    pub btot: u64,
    /// accesses forwarded on channel B and performed on the copy / answered without effect (the copy was released meanwhile)
    pub updates: u64,
    pub updates_not_performed: u64,
}

#[derive(Clone, Debug)]
enum Op {
    Load { line: usize, word: usize },
    Store { line: usize, word: usize },
    StoreLine { line: usize },
    Evict { line: usize, keep: bool },
}

#[derive(Clone, Debug)]
struct Acq {
    source: u32,
    perm_only: bool,
}

#[derive(Clone, Debug)]
struct LineSt {
    perm: Perm,
    data: Line,
    dirty: bool,
    acq: Option<Acq>,
    /// release outstanding: its source
    rel: Option<u32>,
}

/// A message being sent: beats on one channel.
#[derive(Clone, Debug)]
struct Msg {
    beats: Vec<Beat>,
    next: usize,
}

pub struct Cache {
    pub out: MOut,
    pub cfg: CacheCfg,
    golden: Golden,
    rng: Rng,
    lines: Vec<LineSt>,
    probes: VecDeque<Vec<Beat>>,
    b_rx: Vec<Beat>,
    a_q: VecDeque<Msg>,
    c_q: VecDeque<Msg>,
    e_q: VecDeque<Msg>,
    cur: Option<Op>,
    issued: u32,
    next_val: u64,
    pub errors: Vec<String>,
    pub stats: CacheStats,
    cycle: u64,
    fault_armed: bool,
    pub fault_done: bool,
    /// the D message being received: beats so far
    d_rx: Vec<Beat>,
}

fn block_addr(c: &CacheCfg, line: usize) -> u64 {
    c.base + (line * LINE_BYTES) as u64
}

impl Cache {
    pub fn new(cfg: CacheCfg, golden: Golden) -> Self {
        let rng = Rng::new(cfg.seed);
        let lines = (0..cfg.n_lines).map(|_| LineSt { perm: Perm::N, data: [0; WORDS], dirty: false, acq: None, rel: None }).collect();
        Cache { out: MOut::default(), cfg, golden, rng, lines, probes: VecDeque::new(), b_rx: Vec::new(), a_q: VecDeque::new(), c_q: VecDeque::new(), e_q: VecDeque::new(), cur: None, issued: 0, next_val: 1, errors: Vec::new(), stats: CacheStats::default(), cycle: 0, fault_armed: false, fault_done: false, d_rx: Vec::new() }
    }

    pub fn arm_fault(&mut self) {
        self.fault_armed = true;
    }

    pub fn done(&self) -> bool {
        self.issued >= self.cfg.n_ops && self.cur.is_none() && self.lines.iter().all(|l| l.acq.is_none() && l.rel.is_none()) && self.probes.is_empty() && self.a_q.is_empty() && self.c_q.is_empty() && self.e_q.is_empty() && !self.out.a.valid && !self.out.c.valid && !self.out.e.valid
    }

    pub fn perm(&self, line: usize) -> Perm {
        self.lines[line].perm
    }

    pub fn line_data(&self, line: usize) -> Line {
        self.lines[line].data
    }

    pub fn dirty(&self, line: usize) -> bool {
        self.lines[line].dirty
    }

    fn line_of(&self, addr: u64) -> usize {
        ((addr - self.cfg.base) as usize) / LINE_BYTES
    }

    fn report(&mut self, line: usize) {
        let l = &self.lines[line];
        let (p, d) = (l.perm, l.data);
        let dirty = self.lines[line].dirty;
        for e in self.golden.report(self.cfg.id, line, p, &d, dirty) {
            self.errors.push(format!("cycle {}: client {}: {e}", self.cycle, self.cfg.id));
        }
    }

    fn data_beats(&self, line: &Line) -> Vec<Vec<u8>> {
        let w = self.cfg.cfg.data_bytes;
        line_bytes(line).chunks(w).map(<[u8]>::to_vec).collect()
    }

    fn mk(&self, opcode: u8, param: u8, source: u32, line: usize) -> Beat {
        Beat { opcode, param, size: self.cfg.cfg.block_log2, source, address: block_addr(&self.cfg, line), mask: self.cfg.cfg.mask_all(), data: vec![0; self.cfg.cfg.data_bytes], ..Default::default() }
    }

    fn free_source(&self, lo: u32, hi: u32) -> Option<u32> {
        (lo..hi).find(|s| !self.lines.iter().any(|l| l.acq.as_ref().is_some_and(|a| a.source == *s) || l.rel == Some(*s)))
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // processor side

    fn acquire(&mut self, line: usize, perm_only: bool, grow: u8) -> bool {
        let Some(source) = self.free_source(0, 8) else { return false };
        let opcode = if perm_only { A_ACQUIRE_PERM } else { A_ACQUIRE_BLOCK };
        let b = self.mk(opcode, grow, source, line);
        self.a_q.push_back(Msg { beats: vec![b], next: 0 });
        self.lines[line].acq = Some(Acq { source, perm_only });
        if perm_only {
            self.stats.acquire_perm += 1;
        } else {
            self.stats.acquire_block += 1;
        }
        if grow == GROW_BTOT {
            self.stats.btot += 1;
        }
        true
    }

    fn word(&mut self) -> usize {
        let (lo, hi) = self.cfg.words;
        lo + self.rng.below((hi - lo) as u64) as usize
    }

    fn start_op(&mut self) {
        let nl = self.cfg.n_lines;
        let line = self.rng.below(nl as u64) as usize;
        let roll = self.rng.below(100) as u32;
        let can_store = line < self.cfg.store_lines;
        let op = if roll < self.cfg.evict_pct {
            Op::Evict { line, keep: self.rng.pct(30) }
        } else if can_store && roll < self.cfg.evict_pct + self.cfg.storeline_pct {
            Op::StoreLine { line }
        } else if can_store && roll < self.cfg.evict_pct + self.cfg.storeline_pct + self.cfg.store_pct {
            Op::Store { line, word: self.word() }
        } else {
            Op::Load { line, word: self.word() }
        };
        let l = match &op {
            Op::Load { line, .. } | Op::Store { line, .. } | Op::StoreLine { line } | Op::Evict { line, .. } => *line,
        };
        if self.lines[l].acq.is_some() || self.lines[l].rel.is_some() {
            return;
        }
        self.cur = Some(op);
        self.issued += 1;
    }

    /// Try to perform the current operation; issue an Acquire when permissions are missing.
    fn progress_op(&mut self) {
        let Some(op) = self.cur.clone() else { return };
        match op {
            Op::Load { line, word } => {
                if self.lines[line].acq.is_some() || self.lines[line].rel.is_some() {
                    return;
                }
                if self.lines[line].perm >= Perm::B {
                    let v = self.lines[line].data[word];
                    let g = self.golden.word(line, word);
                    if v != g {
                        self.errors.push(format!("cycle {}: client {}: load line {line} word {word} = {v:#x}, golden {g:#x} (stale data)", self.cycle, self.cfg.id));
                    }
                    self.stats.loads += 1;
                    self.cur = None;
                } else if self.acquire(line, false, GROW_NTOB) {
                    // wait for the Grant
                }
            }
            Op::Store { line, word } => {
                if self.lines[line].acq.is_some() || self.lines[line].rel.is_some() {
                    return;
                }
                if self.lines[line].perm == Perm::T {
                    let v = (self.cfg.id as u64 + 1) << 48 | self.next_val;
                    self.next_val += 1;
                    self.golden.store(line, word, v);
                    self.lines[line].data[word] = v;
                    self.lines[line].dirty = true;
                    self.report(line);
                    self.stats.stores += 1;
                    self.cur = None;
                } else {
                    let grow = if self.lines[line].perm == Perm::B { GROW_BTOT } else { GROW_NTOT };
                    self.acquire(line, false, grow);
                }
            }
            Op::StoreLine { line } => {
                if self.lines[line].acq.is_some() || self.lines[line].rel.is_some() {
                    return;
                }
                if self.lines[line].perm == Perm::T {
                    for w in 0..WORDS {
                        let v = (self.cfg.id as u64 + 1) << 48 | self.next_val;
                        self.next_val += 1;
                        self.golden.store(line, w, v);
                        self.lines[line].data[w] = v;
                    }
                    self.lines[line].dirty = true;
                    self.report(line);
                    self.stats.store_lines += 1;
                    self.cur = None;
                } else {
                    let grow = if self.lines[line].perm == Perm::B { GROW_BTOT } else { GROW_NTOT };
                    self.acquire(line, true, grow);
                }
            }
            Op::Evict { line, keep } => {
                if self.lines[line].acq.is_some() || self.lines[line].rel.is_some() {
                    return;
                }
                self.evict(line, keep);
                self.cur = None;
            }
        }
    }

    fn evict(&mut self, line: usize, keep: bool) {
        let p = self.lines[line].perm;
        if p == Perm::N {
            return;
        }
        let Some(source) = self.free_source(8, 16) else { return };
        let (to, param) = match (p, keep) {
            (Perm::T, true) => (Perm::B, PRUNE_TTOB),
            (Perm::T, false) => (Perm::N, PRUNE_TTON),
            _ => (Perm::N, PRUNE_BTON),
        };
        let dirty = self.lines[line].dirty;
        let mut beats = Vec::new();
        if dirty {
            for d in self.data_beats(&self.lines[line].data) {
                let mut b = self.mk(C_RELEASE_DATA, param, source, line);
                b.data = d;
                beats.push(b);
            }
            self.stats.release_data += 1;
        } else {
            beats.push(self.mk(C_RELEASE, param, source, line));
        }
        self.stats.releases += 1;
        self.stats.evicts += 1;
        self.c_q.push_back(Msg { beats, next: 0 });
        let l = &mut self.lines[line];
        l.perm = to;
        if to == Perm::N {
            l.data = [0; WORDS];
        }
        l.dirty = false;
        l.rel = Some(source);
        self.report(line);
    }

    // ------------------------------------------------------------------------------------------------------------------------
    // probes

    /// Answer the probe at the head of the queue when its block has no Release outstanding.
    fn handle_probes(&mut self) {
        let mut keep = VecDeque::new();
        while let Some(req) = self.probes.pop_front() {
            let p = req[0].clone();
            let line = self.line_of(p.address);
            if self.lines[line].rel.is_some() {
                self.stats.deferred_probes += 1;
                keep.push_back(req);
                continue;
            }
            if p.opcode < B_PROBE_BLOCK {
                self.serve_access(line, &req);
                continue;
            }
            if self.lines[line].acq.is_some() {
                self.stats.probes_while_acquiring += 1;
            }
            self.stats.probes += 1;
            let cap = Perm::cap(p.param).unwrap_or(Perm::N);
            let cur = self.lines[line].perm;
            let new = cur.min(cap);
            let changed = new != cur;
            let mut param = Perm::transition(cur, new);
            let with_data = changed && cur == Perm::T && self.lines[line].dirty && p.opcode == B_PROBE_BLOCK;
            if self.fault_armed && !self.fault_done && self.cfg.fault == Some(CacheFault::BadProbeAckParam) && cur == Perm::B {
                param = PRUNE_TTON; // claims it held Trunk
                self.fault_done = true;
            }
            let mut beats = Vec::new();
            if with_data {
                for d in self.data_beats(&self.lines[line].data) {
                    let mut b = self.mk(C_PROBE_ACK_DATA, param, p.source, line);
                    b.size = p.size;
                    b.data = d;
                    beats.push(b);
                }
                self.stats.probe_ack_data += 1;
            } else {
                let mut b = self.mk(C_PROBE_ACK, param, p.source, line);
                b.size = p.size;
                beats.push(b);
            }
            self.c_q.push_back(Msg { beats, next: 0 });
            if changed {
                let l = &mut self.lines[line];
                l.perm = new;
                l.dirty = false; // written back (ProbeBlock) or deliberately dropped (ProbePerm: the block is about to be overwritten)
                if new == Perm::N {
                    l.data = [0; WORDS];
                }
                self.report(line);
                if new == Perm::N {
                    // an Acquire written for a Branch copy that is not on the wire yet now starts from None (its contents may change until accepted)
                    let addr = block_addr(&self.cfg, line);
                    for m in self.a_q.iter_mut() {
                        if m.beats[0].address == addr && m.beats[0].param == GROW_BTOT {
                            m.beats[0].param = GROW_NTOT;
                        }
                    }
                    if self.out.a.valid && self.out.a.beat.address == addr && self.out.a.beat.param == GROW_BTOT {
                        self.out.a.beat.param = GROW_NTOT;
                    }
                }
            }
        }
        self.probes = keep;
    }

    /// A TL-UL / TL-UH access forwarded on channel B (TL 8.4): performed on the copy when the cache holds Trunk (the copy is then the only one and
    /// the authoritative one; the golden is updated at that instant), otherwise (the copy was released while the request was on its way, the
    /// hub is told by the Release it already saw) answered without effect: AccessAckData with every beat corrupt, AccessAck, HintAck.
    fn serve_access(&mut self, line: usize, req: &[Beat]) {
        let first = req[0].clone();
        let c = self.cfg.cfg.clone();
        let base = block_addr(&self.cfg, line);
        let performed = self.lines[line].perm == Perm::T;
        let resp_op = crate::access::resp_opcode(first.opcode);
        let mut resp: Vec<Vec<u8>> = Vec::new();
        if performed && first.opcode != A_INTENT {
            let mut bytes = line_bytes(&self.lines[line].data);
            let eff = crate::access::execute(&c, req, &mut |a, w| {
                let o = (a - base) as usize;
                if let Some(v) = w {
                    bytes[o] = v;
                }
                bytes[o]
            });
            for &(a, v) in &eff.reads {
                let o = (a - base) as usize;
                let g = self.golden.read_bytes(line, o, 1)[0];
                if g != v {
                    self.errors.push(format!("cycle {}: client {}: forwarded access at {:#x}: the copy has byte {:#04x}, golden {:#04x} (stale data)", self.cycle, self.cfg.id, a, v, g));
                    break;
                }
            }
            if !eff.writes.is_empty() {
                let w: Vec<(usize, u8)> = eff.writes.iter().map(|&(a, v)| ((a - base) as usize, v)).collect();
                self.golden.write_bytes(line, &w);
                self.lines[line].data = line_from_bytes(&bytes);
                self.lines[line].dirty = true;
                self.report(line);
            }
            resp = eff.resp;
            self.stats.updates += 1;
        } else if first.opcode != A_INTENT {
            self.stats.updates_not_performed += 1;
        }
        let mut opcode = resp_op;
        let mut size = first.size;
        if self.fault_armed && !self.fault_done {
            match self.cfg.fault {
                Some(CacheFault::BadUpdateOpcode) if first.opcode == A_GET => {
                    opcode = C_ACCESS_ACK;
                    self.fault_done = true;
                }
                Some(CacheFault::BadUpdateSize) if first.size >= 1 => {
                    size -= 1;
                    self.fault_done = true;
                }
                _ => {}
            }
        }
        let nb = if opcode == C_ACCESS_ACK_DATA { c.beats(size, true) as usize } else { 1 };
        let mut beats = Vec::new();
        for i in 0..nb {
            let mut b = Beat { opcode, param: 0, size, source: first.source, address: first.address, data: vec![0; c.data_bytes], ..Default::default() };
            if opcode == C_ACCESS_ACK_DATA {
                match resp.get(i) {
                    Some(d) => b.data = d.clone(),
                    None => b.corrupt = true,
                }
            }
            beats.push(b);
        }
        self.c_q.push_back(Msg { beats, next: 0 });
    }

    // ------------------------------------------------------------------------------------------------------------------------

    fn d_beat(&mut self, b: &Beat) {
        let n = self.cfg.cfg.beats(b.size, has_data(Chan::D, b.opcode)) as usize;
        self.d_rx.push(b.clone());
        if self.d_rx.len() < n {
            return;
        }
        let beats = std::mem::take(&mut self.d_rx);
        let first = beats[0].clone();
        match first.opcode {
            D_RELEASE_ACK => {
                for l in &mut self.lines {
                    if l.rel == Some(first.source) {
                        l.rel = None;
                    }
                }
            }
            D_GRANT | D_GRANT_DATA => {
                let Some(line) = (0..self.lines.len()).find(|&i| self.lines[i].acq.as_ref().is_some_and(|a| a.source == first.source)) else {
                    self.errors.push(format!("cycle {}: client {}: Grant for source {} with no Acquire", self.cycle, self.cfg.id, first.source));
                    return;
                };
                let cap = Perm::cap(first.param).unwrap_or(Perm::N);
                if first.opcode == D_GRANT_DATA {
                    let bytes: Vec<u8> = beats.iter().flat_map(|b| b.data.clone()).collect();
                    self.lines[line].data = line_from_bytes(&bytes);
                    self.stats.grant_data += 1;
                } else {
                    self.stats.grants += 1;
                }
                let perm_only = self.lines[line].acq.as_ref().is_some_and(|a| a.perm_only);
                let l = &mut self.lines[line];
                l.perm = cap;
                l.acq = None;
                if perm_only && matches!(self.cur, Some(Op::StoreLine { line: sl }) if sl == line) && cap == Perm::T {
                    // the block was acquired without data to be overwritten: the whole-line store happens at once, so that no cache
                    // ever holds write permission on a block whose contents are not the golden ones
                    for w in 0..WORDS {
                        let v = (self.cfg.id as u64 + 1) << 48 | self.next_val;
                        self.next_val += 1;
                        self.golden.store(line, w, v);
                        self.lines[line].data[w] = v;
                    }
                    self.lines[line].dirty = true;
                    self.stats.store_lines += 1;
                    self.cur = None;
                }
                self.report(line);
                let mut sink = first.sink;
                if self.fault_armed && !self.fault_done && self.cfg.fault == Some(CacheFault::BadGrantAckSink) {
                    sink ^= 1;
                    self.fault_done = true;
                }
                self.e_q.push_back(Msg { beats: vec![Beat { sink, ..Default::default() }], next: 0 });
            }
            _ => self.errors.push(format!("cycle {}: client {}: unexpected D opcode {}", self.cycle, self.cfg.id, first.opcode)),
        }
    }

    pub fn clock(&mut self, rst: bool, s: &SOut) {
        if rst {
            self.out = MOut::default();
            return;
        }
        self.cycle += 1;
        // beats accepted at this edge
        if self.out.b_ready && s.b.valid {
            let b = s.b.beat.clone();
            let need = self.cfg.cfg.beats(b.size, has_data(Chan::B, b.opcode)) as usize;
            self.b_rx.push(b);
            if self.b_rx.len() == need {
                let m = std::mem::take(&mut self.b_rx);
                self.probes.push_back(m);
            }
        }
        if self.out.d_ready && s.d.valid {
            let b = s.d.beat.clone();
            self.d_beat(&b);
        }
        if self.out.a.valid && s.a_ready {
            self.a_q.pop_front();
        }
        if self.out.c.valid && s.c_ready {
            let m = self.c_q.front_mut().expect("c message");
            m.next += 1;
            if m.next == m.beats.len() {
                self.c_q.pop_front();
            }
        }
        if self.out.e.valid && s.e_ready {
            self.e_q.pop_front();
        }
        self.handle_probes();
        if self.cur.is_none() && self.issued < self.cfg.n_ops && self.rng.pct(self.cfg.issue_pct) {
            self.start_op();
        }
        self.progress_op();
        // drive: hold a beat that was offered and not accepted (a burst in progress must continue)
        let mut a = self.out.a.clone();
        if !(a.valid && !s.a_ready) {
            a = match self.a_q.front() {
                Some(m) if self.rng.pct(self.cfg.valid_pct) => Out { valid: true, beat: m.beats[m.next].clone() },
                _ => Out::default(),
            };
        }
        let mut c = self.out.c.clone();
        let c_stuck = c.valid && !s.c_ready;
        if !c_stuck {
            let mid = self.c_q.front().is_some_and(|m| m.next > 0);
            c = match self.c_q.front() {
                Some(m) if mid || self.rng.pct(self.cfg.valid_pct) => Out { valid: true, beat: m.beats[m.next].clone() },
                _ => Out::default(),
            };
        }
        let mut e = self.out.e.clone();
        if !(e.valid && !s.e_ready) {
            e = match self.e_q.front() {
                Some(m) if self.rng.pct(self.cfg.valid_pct) => Out { valid: true, beat: m.beats[m.next].clone() },
                _ => Out::default(),
            };
        }
        self.out = MOut { a, c, e, b_ready: self.rng.pct(self.cfg.ready_pct), d_ready: self.rng.pct(self.cfg.ready_pct) };
    }
}
