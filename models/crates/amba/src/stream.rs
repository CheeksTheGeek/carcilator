// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! AXI4-Stream (and AXI5-Stream `TWAKEUP`): protocol checker, packet source, packet sink with scoreboard
//! (`docs/ref/axi/stream.md`, IHI0051 Issue B).
//!
//! Byte model (S 2.4.2, 2.5): every byte of a transfer is a *data byte* (TKEEP=1, TSTRB=1), a *position byte* (TKEEP=1,
//! TSTRB=0) or a *null byte* (TKEEP=0). A packet is a list of data and position bytes ending with `TLAST`; null bytes carry no
//! information and are dropped by the sink. The scoreboard checks that data bytes (value, order, user bits), position bytes
//! (count, place) and the packet boundaries of each (`TID`,`TDEST`) stream arrive as sent (S 2.6, 4.2).

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use crate::types::Rng;

/// Interface configuration.
#[derive(Clone, Debug)]
pub struct StreamCfg {
    /// `TDATA_WIDTH` in bytes (1..=128).
    pub data_bytes: usize,
    pub has_strb: bool,
    pub has_keep: bool,
    pub id_bits: u32,
    pub dest_bits: u32,
    /// TUSER bits per data byte (m); `TUSER_WIDTH` = m * data_bytes (at most 128).
    pub user_per_byte: u32,
    /// `Continuous_Packets` (S 3.3): no interleaving, no TSTRB, no null bytes inside a packet.
    pub continuous: bool,
    /// AXI5-Stream `TWAKEUP` present.
    pub wakeup: bool,
}

impl StreamCfg {
    pub fn new(data_bytes: usize) -> Self {
        StreamCfg { data_bytes, has_strb: true, has_keep: true, id_bits: 4, dest_bits: 4, user_per_byte: 1, continuous: false, wakeup: false }
    }
    pub fn user_bits(&self) -> u32 {
        self.user_per_byte * self.data_bytes as u32
    }
    pub fn keep_mask(&self) -> u128 {
        if self.data_bytes >= 128 { u128::MAX } else { (1u128 << self.data_bytes) - 1 }
    }
    /// Configuration constraints of the specification (S 3.1.2, 3.1.5, 3.3).
    pub fn validate(&self) -> Result<(), String> {
        if self.data_bytes == 0 || self.data_bytes > 128 {
            return Err("TDATA_WIDTH must be 1..=128 bytes".into());
        }
        if self.user_bits() > 128 {
            return Err(format!("TUSER_WIDTH {} bits exceeds the 128 bits this model carries", self.user_bits()));
        }
        if self.continuous && self.has_strb {
            return Err("Continuous_Packets: TSTRB is not present (S 3.3)".into());
        }
        Ok(())
    }
}

/// One byte of a stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Data,
    Position,
    Null,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Elem {
    pub kind: Kind,
    pub val: u8,
    /// the TUSER bits of this byte (low `user_per_byte` bits)
    pub user: u8,
}

/// A packet of one (`TID`, `TDEST`) stream.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    pub id: u32,
    pub dest: u32,
    pub elems: Vec<Elem>,
}

impl Packet {
    pub fn data(id: u32, dest: u32, bytes: &[u8]) -> Self {
        Packet { id, dest, elems: bytes.iter().map(|&v| Elem { kind: Kind::Data, val: v, user: v & 1 }).collect() }
    }
}

/// The signals of one transfer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Beat {
    pub data: Vec<u8>,
    pub strb: u128,
    pub keep: u128,
    pub last: bool,
    pub id: u32,
    pub dest: u32,
    pub user: u128,
}

/// What the Transmitter drives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StreamTx {
    pub tvalid: bool,
    pub beat: Beat,
    pub twakeup: bool,
}

/// X/Z flags (four-state simulators).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct XStream {
    pub tvalid: bool,
    pub tready: bool,
    pub ctl: bool,
    pub data: bool,
}

/// One AXI4-Stream rule (`docs/ref/axi/rules.md`, `ST-*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StreamRule {
    TvalidLowInReset,
    TvalidAfterResetEdge,
    TvalidDrop,
    StreamStable,
    KeepStrbReserved,
    ContinuousInterleave,
    ContinuousNull,
    XTvalid,
    XTready,
    XStreamPayload,
    WakeupDrop,
}

const STABLE: &[(StreamRule, &str, &str)] = &[
    (StreamRule::TvalidLowInReset, "ST-1", "S 2.8.2"),
    (StreamRule::TvalidAfterResetEdge, "ST-2", "S 2.8.2 Fig 2-4"),
    (StreamRule::TvalidDrop, "ST-3", "S 2.2"),
    (StreamRule::StreamStable, "ST-4", "S 2.2.1"),
    (StreamRule::KeepStrbReserved, "ST-5", "S 2.5.3 Table 2-3"),
    (StreamRule::ContinuousInterleave, "ST-6", "S 3.3"),
    (StreamRule::ContinuousNull, "ST-7", "S 3.3"),
    (StreamRule::XTvalid, "ST-8", "hygiene"),
    (StreamRule::XTready, "ST-9", "hygiene"),
    (StreamRule::XStreamPayload, "ST-10", "hygiene"),
    (StreamRule::WakeupDrop, "ST-11", "S 2.3"),
];

impl StreamRule {
    pub fn all() -> impl Iterator<Item = StreamRule> {
        STABLE.iter().map(|t| t.0)
    }
    pub fn id(self) -> &'static str {
        STABLE.iter().find(|t| t.0 == self).map_or("?", |t| t.1)
    }
    pub fn cite(self) -> &'static str {
        STABLE.iter().find(|t| t.0 == self).map_or("?", |t| t.2)
    }
}

#[derive(Clone, Debug)]
pub struct StreamViolation {
    pub cycle: u64,
    pub rule: StreamRule,
    pub msg: String,
}

impl fmt::Display for StreamViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AXIS {} {:?} ({}) at cycle {}: {}", self.rule.id(), self.rule, self.rule.cite(), self.cycle, self.msg)
    }
}

/// Counters for positive tests.
#[derive(Clone, Debug, Default)]
pub struct StreamStats {
    pub transfers: u64,
    pub packets: u64,
    pub stalls: u64,
    pub ready_idle: u64,
    pub idle: u64,
}

pub struct StreamChecker {
    cfg: StreamCfg,
    pub violations: Vec<StreamViolation>,
    pub stats: StreamStats,
    cycle: u64,
    in_reset: bool,
    seen_reset: bool,
    prev: Option<(StreamTx, bool)>,
    last_hs: Option<Beat>,
}

impl StreamChecker {
    pub fn new(cfg: StreamCfg) -> Self {
        StreamChecker { cfg, violations: Vec::new(), stats: StreamStats::default(), cycle: 0, in_reset: true, seen_reset: false, prev: None, last_hs: None }
    }

    #[cfg_attr(feature = "mutation", track_caller)]
    fn v(&mut self, rule: StreamRule, msg: impl Into<String>) {
        #[cfg(feature = "mutation")]
        if busmut::off(file!(), &rule, std::panic::Location::caller()) {
            return;
        }
        self.violations.push(StreamViolation { cycle: self.cycle, rule, msg: msg.into() });
    }

    pub fn fired(&self, rule: StreamRule) -> bool {
        self.violations.iter().any(|v| v.rule == rule)
    }

    /// One clock edge.
    pub fn sample(&mut self, reset_n: bool, tx: &StreamTx, tready: bool, x: &XStream) {
        self.cycle += 1;
        if !reset_n {
            if tx.tvalid {
                self.v(StreamRule::TvalidLowInReset, "TVALID high while ARESETn is low");
            }
            self.in_reset = true;
            self.seen_reset = true;
            self.prev = None;
            self.last_hs = None;
            return;
        }
        if self.in_reset {
            self.in_reset = false;
            if self.seen_reset && tx.tvalid {
                self.v(StreamRule::TvalidAfterResetEdge, "TVALID high at the first edge sampling ARESETn high");
            }
        }
        if x.tvalid {
            self.v(StreamRule::XTvalid, "TVALID is X/Z");
        }
        if tx.tvalid && x.tready {
            self.v(StreamRule::XTready, "TREADY is X/Z while TVALID is high");
        }
        if tx.tvalid && (x.ctl || x.data) {
            self.v(StreamRule::XStreamPayload, "payload is X/Z while TVALID is high");
        }
        if let Some((p, pr)) = self.prev.clone()
            && p.tvalid
            && !pr
        {
            if !tx.tvalid {
                self.v(StreamRule::TvalidDrop, "TVALID deasserted before TREADY");
            } else if p.beat != tx.beat {
                self.v(StreamRule::StreamStable, "transfer information changed while TVALID waited for TREADY");
            }
            if self.cfg.wakeup && p.twakeup && !tx.twakeup {
                self.v(StreamRule::WakeupDrop, "TWAKEUP deasserted before TREADY while TVALID was high");
            }
        }
        let b = &tx.beat;
        if tx.tvalid {
            if self.cfg.has_strb && self.cfg.has_keep && b.strb & !b.keep != 0 {
                self.v(StreamRule::KeepStrbReserved, format!("TSTRB {:#x} has bits set where TKEEP {:#x} is clear", b.strb, b.keep));
            }
            if self.cfg.continuous {
                let keep = if self.cfg.has_keep { b.keep } else { self.cfg.keep_mask() };
                let full = self.cfg.keep_mask();
                let contiguous = keep & keep.wrapping_add(1) == 0;
                if !b.last && keep != full {
                    self.v(StreamRule::ContinuousNull, format!("TLAST low with TKEEP {keep:#x}: null bytes inside a continuous packet"));
                } else if b.last && !contiguous {
                    self.v(StreamRule::ContinuousNull, format!("TLAST high with TKEEP {keep:#x}: null bytes below data bytes"));
                }
            }
        }
        if tx.tvalid && tready {
            if self.cfg.continuous
                && let Some(l) = &self.last_hs
                && !l.last
                && (l.id != b.id || l.dest != b.dest)
            {
                self.v(StreamRule::ContinuousInterleave, format!("stream ({},{}) -> ({},{}) before TLAST", l.id, l.dest, b.id, b.dest));
            }
            self.last_hs = Some(b.clone());
            self.stats.transfers += 1;
            if b.last {
                self.stats.packets += 1;
            }
        }
        if tx.tvalid && !tready {
            self.stats.stalls += 1;
        }
        if tready && !tx.tvalid {
            self.stats.ready_idle += 1;
        }
        if !tx.tvalid {
            self.stats.idle += 1;
        }
        self.prev = Some((tx.clone(), tready));
    }
}

/// A reproducible random packet set for `cfg`: the same `(cfg, seed, n, sparse)` always gives the same packets, so a sink in another
/// simulator instance can regenerate exactly what a source sends. `sparse` mixes position and null bytes in (where the interface
/// can express them); without TKEEP every packet is a whole number of transfers (a short transfer would need null bytes).
pub fn random_packets(cfg: &StreamCfg, seed: u64, n: usize, sparse: bool) -> Vec<Packet> {
    let mut rng = Rng::new(seed);
    (0..n)
        .map(|_| {
            let len = 1 + rng.below(4 * cfg.data_bytes as u64 + 3) as usize;
            let id = rng.below(1 << cfg.id_bits.min(2)) as u32;
            let dest = rng.below(1 << cfg.dest_bits.min(2)) as u32;
            let mut elems: Vec<Elem> = Vec::new();
            for _ in 0..len {
                let kind = if !sparse {
                    Kind::Data
                } else {
                    match rng.below(10) {
                        0 | 1 if cfg.has_strb => Kind::Position,
                        2 | 3 if cfg.has_keep => Kind::Null,
                        _ => Kind::Data,
                    }
                };
                elems.push(Elem { kind, val: rng.next_u64() as u8, user: rng.next_u64() as u8 });
            }
            if !cfg.has_keep {
                elems.iter_mut().for_each(|e| e.kind = if cfg.has_strb && e.kind == Kind::Position { Kind::Position } else { Kind::Data });
                let whole = elems.len().div_ceil(cfg.data_bytes) * cfg.data_bytes;
                while elems.len() < whole {
                    elems.push(Elem { kind: Kind::Data, val: rng.next_u64() as u8, user: 0 });
                }
            }
            if cfg.continuous {
                elems.iter_mut().for_each(|e| e.kind = Kind::Data);
            }
            Packet { id, dest, elems }
        })
        .collect()
}

// ---- source

struct Stream {
    id: u32,
    dest: u32,
    pending: VecDeque<Vec<Beat>>,
    cur: VecDeque<Beat>,
}

/// Packet source. Beats of different streams interleave transfer by transfer unless `Continuous_Packets`.
pub struct StreamSource {
    pub cfg: StreamCfg,
    pub sig: StreamTx,
    /// percent chance a pending transfer is presented in a cycle
    pub valid_pct: u32,
    rng: Rng,
    streams: Vec<Stream>,
    cur: Option<usize>,
}

impl StreamSource {
    pub fn new(cfg: StreamCfg, seed: u64, valid_pct: u32) -> Self {
        cfg.validate().expect("stream configuration");
        StreamSource { cfg, sig: StreamTx::default(), valid_pct, rng: Rng::new(seed), streams: Vec::new(), cur: None }
    }

    /// Cut a packet into transfers: elements fill lanes from byte 0; a short last transfer pads with null bytes.
    pub fn beats_of(cfg: &StreamCfg, p: &Packet) -> Vec<Beat> {
        let n = cfg.data_bytes;
        let mut out = Vec::new();
        let m = cfg.user_per_byte;
        let umask = if m >= 8 { 0xffu8 } else { ((1u16 << m) - 1) as u8 };
        let chunks: Vec<&[Elem]> = if p.elems.is_empty() { vec![&[][..]] } else { p.elems.chunks(n).collect() };
        let nch = chunks.len();
        for (ci, ch) in chunks.iter().enumerate() {
            let mut b = Beat { data: vec![0; n], id: p.id, dest: p.dest, last: ci + 1 == nch, ..Default::default() };
            for (l, e) in ch.iter().enumerate() {
                match e.kind {
                    Kind::Data => {
                        b.keep |= 1 << l;
                        b.strb |= 1 << l;
                        b.data[l] = e.val;
                    }
                    Kind::Position => {
                        b.keep |= 1 << l;
                        b.data[l] = e.val;
                    }
                    Kind::Null => {
                        b.data[l] = e.val;
                    }
                }
                b.user |= u128::from(e.user & umask) << (l as u32 * m);
            }
            if !cfg.has_keep {
                b.keep = cfg.keep_mask();
            }
            if !cfg.has_strb {
                b.strb = b.keep;
            }
            out.push(b);
        }
        out
    }

    pub fn push(&mut self, p: &Packet) {
        let beats = Self::beats_of(&self.cfg, p);
        if let Some(s) = self.streams.iter_mut().find(|s| s.id == p.id && s.dest == p.dest) {
            s.pending.push_back(beats);
        } else {
            self.streams.push(Stream { id: p.id, dest: p.dest, pending: VecDeque::from([beats]), cur: VecDeque::new() });
        }
    }

    pub fn idle(&self) -> bool {
        !self.sig.tvalid && self.streams.iter().all(|s| s.pending.is_empty() && s.cur.is_empty())
    }

    fn pick(&mut self) -> Option<usize> {
        for s in &mut self.streams {
            if s.cur.is_empty()
                && let Some(p) = s.pending.pop_front()
            {
                s.cur = p.into();
            }
        }
        if self.cfg.continuous {
            if let Some(c) = self.cur
                && !self.streams[c].cur.is_empty()
            {
                return Some(c);
            }
            let ready: Vec<usize> = (0..self.streams.len()).filter(|&i| !self.streams[i].cur.is_empty()).collect();
            if ready.is_empty() {
                return None;
            }
            let c = ready[self.rng.below(ready.len() as u64) as usize];
            self.cur = Some(c);
            return Some(c);
        }
        let ready: Vec<usize> = (0..self.streams.len()).filter(|&i| !self.streams[i].cur.is_empty()).collect();
        if ready.is_empty() { None } else { Some(ready[self.rng.below(ready.len() as u64) as usize]) }
    }

    /// One clock edge; `tready` is the Receiver's TREADY of the cycle that ends here.
    pub fn clock(&mut self, reset_n: bool, tready: bool) {
        if !reset_n {
            self.sig = StreamTx::default();
            return;
        }
        let hs = self.sig.tvalid && tready;
        if hs {
            self.sig.tvalid = false;
            if self.cfg.continuous && self.sig.beat.last {
                self.cur = None;
            }
        }
        if !self.sig.tvalid {
            let any = self.streams.iter().any(|s| !s.cur.is_empty() || !s.pending.is_empty());
            // TWAKEUP is asserted at least one cycle ahead of TVALID when there is work and dropped when there is none (S 2.3)
            let was = self.sig.twakeup;
            if self.cfg.wakeup {
                self.sig.twakeup = any;
            }
            if any
                && (!self.cfg.wakeup || was)
                && self.rng.pct(self.valid_pct)
                && let Some(i) = self.pick()
            {
                let b = self.streams[i].cur.pop_front().expect("beat");
                self.sig.beat = b;
                self.sig.tvalid = true;
            }
        }
    }
}

// ---- sink and scoreboard

/// Packets expected per stream, packets received per stream.
#[derive(Default)]
pub struct StreamScoreboard {
    expected: BTreeMap<(u32, u32), VecDeque<Packet>>,
    partial: BTreeMap<(u32, u32), Vec<Elem>>,
    pub errors: Vec<String>,
    pub packets: u64,
    pub bytes: u64,
}

impl StreamScoreboard {
    pub fn expect(&mut self, p: &Packet) {
        let clean = Packet { id: p.id, dest: p.dest, elems: p.elems.iter().copied().filter(|e| e.kind != Kind::Null).collect() };
        self.expected.entry((p.id, p.dest)).or_default().push_back(clean);
    }

    /// A transfer accepted by the Receiver.
    pub fn transfer(&mut self, cfg: &StreamCfg, b: &Beat) {
        let key = (b.id, b.dest);
        let m = cfg.user_per_byte;
        let umask = if m >= 8 { 0xffu8 } else { ((1u16 << m) - 1) as u8 };
        let part = self.partial.entry(key).or_default();
        for l in 0..cfg.data_bytes {
            let keep = if cfg.has_keep { b.keep >> l & 1 != 0 } else { true };
            let strb = if cfg.has_strb { b.strb >> l & 1 != 0 } else { keep };
            if !keep {
                continue;
            }
            let user = ((b.user >> (l as u32 * m)) as u8) & umask;
            part.push(Elem { kind: if strb { Kind::Data } else { Kind::Position }, val: b.data[l], user });
        }
        if b.last {
            let got = Packet { id: b.id, dest: b.dest, elems: self.partial.remove(&key).unwrap_or_default() };
            self.packets += 1;
            self.bytes += got.elems.len() as u64;
            match self.expected.get_mut(&key).and_then(|q| q.pop_front()) {
                None => self.errors.push(format!("unexpected packet on stream {key:?}")),
                Some(want) => {
                    if want.elems.len() != got.elems.len() {
                        self.errors.push(format!("stream {key:?}: {} bytes expected, {} received", want.elems.len(), got.elems.len()));
                    } else {
                        for (i, (w, g)) in want.elems.iter().zip(&got.elems).enumerate() {
                            let same = w.kind == g.kind && (w.kind == Kind::Position || w.val == g.val) && (w.kind == Kind::Position || w.user & umask == g.user);
                            if !same {
                                self.errors.push(format!("stream {key:?} byte {i}: {w:?} expected, {g:?} received"));
                                break;
                            }
                        }
                    }
                }
            }
        }
    }

    /// Everything expected arrived and nothing is half received.
    pub fn finish(&mut self) {
        for (k, q) in &self.expected {
            if !q.is_empty() {
                self.errors.push(format!("stream {k:?}: {} packet(s) never arrived", q.len()));
            }
        }
        for (k, p) in &self.partial {
            if !p.is_empty() {
                self.errors.push(format!("stream {k:?}: {} byte(s) received without a TLAST", p.len()));
            }
        }
    }
}

/// Packet sink with TREADY backpressure and the scoreboard.
pub struct StreamSink {
    pub cfg: StreamCfg,
    pub tready: bool,
    pub ready_pct: u32,
    pub sb: StreamScoreboard,
    rng: Rng,
}

impl StreamSink {
    pub fn new(cfg: StreamCfg, seed: u64, ready_pct: u32) -> Self {
        StreamSink { cfg, tready: false, ready_pct, sb: StreamScoreboard::default(), rng: Rng::new(seed) }
    }

    /// One clock edge; `tx` is the Transmitter's drive of the cycle that ends here.
    pub fn clock(&mut self, reset_n: bool, tx: &StreamTx) {
        if !reset_n {
            self.tready = false;
            return;
        }
        if tx.tvalid && self.tready {
            let cfg = self.cfg.clone();
            self.sb.transfer(&cfg, &tx.beat);
        }
        self.tready = self.rng.pct(self.ready_pct);
    }
}

/// Source -> sink with the checker watching.
pub struct StreamPair {
    pub src: StreamSource,
    pub sink: StreamSink,
    pub ck: StreamChecker,
    pub cycles: u64,
}

impl StreamPair {
    pub fn new(cfg: StreamCfg, seed: u64, valid_pct: u32, ready_pct: u32) -> Self {
        StreamPair { src: StreamSource::new(cfg.clone(), seed, valid_pct), sink: StreamSink::new(cfg.clone(), seed ^ 0x55, ready_pct), ck: StreamChecker::new(cfg), cycles: 0 }
    }

    pub fn send(&mut self, p: &Packet) {
        self.src.push(p);
        self.sink.sb.expect(p);
    }

    pub fn step(&mut self, reset_n: bool) {
        let tx = self.src.sig.clone();
        let rdy = self.sink.tready;
        self.ck.sample(reset_n, &tx, rdy, &XStream::default());
        self.src.clock(reset_n, rdy);
        self.sink.clock(reset_n, &tx);
        self.cycles += 1;
    }

    /// Run to completion; returns true if everything was delivered within `max_cycles`.
    pub fn run(&mut self, max_cycles: u64) -> bool {
        for _ in 0..3 {
            self.step(false);
        }
        let mut done = false;
        while self.cycles < max_cycles {
            self.step(true);
            if self.src.idle() {
                done = true;
                break;
            }
        }
        for _ in 0..4 {
            self.step(true);
        }
        self.sink.sb.finish();
        done
    }
}
