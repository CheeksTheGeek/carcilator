// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Avalon-ST: configuration, signal bundles, the protocol checker (every rule of `docs/ref/avalon/rules.md`, Avalon-ST section, as a named
//! [`Rule`]), a Source and a Sink with `readyLatency` / `readyAllowance`, packets (`startofpacket`, `endofpacket`, `empty`), `channel`
//! and `error`.
//!
//! Transfer definition (Avalon 5.9). The sink asserts `ready` in cycle n to mark cycle n + `readyLatency` a *ready cycle*. With
//! `readyLatency` 0 a transfer is a cycle with `valid` and `ready`, plus up to `readyAllowance` cycles with `valid` after `ready` fell
//! (the source keeps `valid` up and waits otherwise). With `readyLatency` > 0 the source asserts `valid` only in ready cycles, or while
//! `ready` is LOW and fewer than `readyAllowance` transfers have been made since it fell; every such `valid` cycle is a transfer.
//! The source and the checker use the same `Tracker`, so they agree on what a transfer is.

use std::collections::VecDeque;
use std::fmt;

use amba::types::Rng;

/// Interface configuration.
#[derive(Clone, Debug)]
pub struct StCfg {
    /// Symbols (bytes) per beat.
    pub symbols: usize,
    /// `ready` present (backpressure).
    pub ready: bool,
    pub ready_latency: u32,
    pub ready_allowance: u32,
    /// `startofpacket`, `endofpacket`, `empty` present.
    pub packets: bool,
    pub channel_bits: u32,
    /// `maxChannel` (0 = no channel).
    pub max_channel: u32,
    pub error_bits: u32,
    /// Watchdog in cycles (0 = off), rule SYS-1.
    pub timeout: u32,
}

impl StCfg {
    pub fn new(symbols: usize) -> Self {
        StCfg { symbols, ready: true, ready_latency: 0, ready_allowance: 0, packets: true, channel_bits: 0, max_channel: 0, error_bits: 0, timeout: 0 }
    }
    /// Width of `empty`: ceil(log2(symbols)).
    pub fn empty_bits(&self) -> u32 {
        self.symbols.next_power_of_two().trailing_zeros()
    }
}

/// The signals the Source drives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StSrc {
    pub valid: bool,
    pub data: Vec<u8>,
    pub sop: bool,
    pub eop: bool,
    pub empty: u32,
    pub channel: u32,
    pub error: u64,
}

/// X/Z flags (four-state simulators).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StXf {
    pub valid: bool,
    pub ready: bool,
    /// data, sop, eop, empty, channel, error
    pub payload: bool,
}

/// What counts as a transfer, shared by the Source and the checker.
#[derive(Clone, Debug, Default)]
pub struct Tracker {
    /// ready history, newest last (`readyLatency` + 1 entries are kept)
    hist: VecDeque<bool>,
    /// transfers since `ready` fell
    tail: u32,
    /// `ready` has been seen asserted (the allowance applies to transfers after it deasserts)
    armed: bool,
}

impl Tracker {
    /// Is the cycle with this `ready` a ready cycle (`ready` asserted `latency` cycles earlier)? The history includes the current cycle.
    fn is_ready_cycle(&self, latency: u32) -> bool {
        let n = self.hist.len();
        n > latency as usize && self.hist[n - 1 - latency as usize]
    }

    /// Advance one cycle with `ready` as sampled; `valid` as sampled. Returns (the cycle is a transfer, `valid` is legal).
    pub fn step(&mut self, c: &StCfg, ready: bool, valid: bool) -> (bool, bool) {
        let ready = ready || !c.ready;
        self.hist.push_back(ready);
        while self.hist.len() > c.ready_latency as usize + 2 {
            self.hist.pop_front();
        }
        if ready {
            self.tail = 0;
            self.armed = true;
        }
        if !c.ready {
            return (valid, true);
        }
        let rc = self.is_ready_cycle(c.ready_latency);
        if !valid {
            return (false, true);
        }
        if c.ready_latency == 0 {
            let xfer = ready || (self.armed && u64::from(self.tail) < crate::lim("st_ready_allowance", u64::from(c.ready_allowance)));
            if !ready && xfer {
                self.tail += 1;
            }
            (xfer, true)
        } else {
            let legal = rc || (!ready && self.armed && u64::from(self.tail) < crate::lim("st_ready_allowance", u64::from(c.ready_allowance)));
            if !ready {
                self.tail += 1;
            }
            (legal, legal)
        }
    }
}

/// One Avalon-ST rule. IDs, citations and statements are in `docs/ref/avalon/rules.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    ValidNotReadyCycle,
    SopInPacket,
    DataOutsidePacket,
    EmptyTooLarge,
    ChannelRange,
    ReadyLatencyAllowance,
    ReadyParams,
    XValid,
    XReady,
    XPayload,
    Timeout,
    PacketOpenAtEnd,
}

/// (rule, catalogue ID, citation)
const TABLE: &[(Rule, &str, &str)] = &[
    (Rule::ValidNotReadyCycle, "ST-1", "AV 5.2 ready, 5.4 readyLatency / readyAllowance, 5.9.1"),
    (Rule::SopInPacket, "PK-1", "AV 5.11 startofpacket"),
    (Rule::DataOutsidePacket, "PK-2", "AV 5.11 startofpacket / endofpacket"),
    (Rule::EmptyTooLarge, "PK-3", "AV 5.11 empty"),
    (Rule::ChannelRange, "CH-1", "AV 5.2 channel, 5.4 maxChannel"),
    (Rule::ReadyLatencyAllowance, "SCF-1", "AV 5.4 readyAllowance (footnote 1)"),
    (Rule::ReadyParams, "SCF-2", "AV 5.4 readyLatency, readyAllowance ranges"),
    (Rule::XValid, "SX-1", "AV 5.2 valid (derived)"),
    (Rule::XReady, "SX-2", "AV 5.2 ready (derived)"),
    (Rule::XPayload, "SX-3", "AV 5.2 valid: the sink samples the payload on transfers (derived)"),
    (Rule::Timeout, "SSYS-1", "hygiene"),
    (Rule::PacketOpenAtEnd, "SSYS-2", "hygiene"),
];

impl Rule {
    /// Every rule, in catalogue order.
    pub fn all() -> impl Iterator<Item = Rule> {
        TABLE.iter().map(|t| t.0)
    }
    pub fn id(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.1).unwrap_or("?")
    }
    pub fn cite(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.2).unwrap_or("?")
    }
}

#[derive(Clone, Debug)]
pub struct Violation {
    pub cycle: u64,
    pub rule: Rule,
    pub msg: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AVST {} {:?} ({}) at cycle {}: {}", self.rule.id(), self.rule, self.rule.cite(), self.cycle, self.msg)
    }
}

#[derive(Clone, Debug, Default)]
pub struct StStats {
    pub samples: u64,
    pub transfers: u64,
    pub packets: u64,
    /// transfers made while `ready` was LOW (readyAllowance)
    pub allowance_transfers: u64,
    pub stalled_cycles: u64,
    pub single_beat_packets: u64,
    pub empty_beats: u64,
}

pub struct Checker {
    cfg: StCfg,
    pub violations: Vec<Violation>,
    pub stats: StStats,
    cycle: u64,
    trk: Tracker,
    in_packet: bool,
    stall: u32,
    cfg_checked: bool,
}

impl Checker {
    pub fn new(cfg: StCfg) -> Self {
        Checker { cfg, violations: Vec::new(), stats: StStats::default(), cycle: 0, trk: Tracker::default(), in_packet: false, stall: 0, cfg_checked: false }
    }

    pub fn cfg(&self) -> &StCfg {
        &self.cfg
    }

    #[cfg_attr(feature = "mutation", track_caller)]
    fn v(&mut self, rule: Rule, msg: impl Into<String>) {
        #[cfg(feature = "mutation")]
        if busmut::off(file!(), &rule, std::panic::Location::caller()) {
            return;
        }
        self.violations.push(Violation { cycle: self.cycle, rule, msg: msg.into() });
    }

    pub fn fired(&self, rule: Rule) -> bool {
        self.violations.iter().any(|v| v.rule == rule)
    }

    /// End of test: a packet left open (SYS-2).
    pub fn finish(&mut self) {
        if self.in_packet {
            self.v(Rule::PacketOpenAtEnd, "a packet was started and never ended");
        }
    }

    /// One clock edge. `reset_n` as sampled (LOW = reset).
    pub fn sample(&mut self, reset_n: bool, ready: bool, m: &StSrc, x: &StXf) {
        self.cycle += 1;
        self.stats.samples += 1;
        if !self.cfg_checked {
            self.cfg_checked = true;
            let c = self.cfg.clone();
            if c.ready_latency > 0 && u64::from(c.ready_allowance) < crate::lim("st_ready_latency", u64::from(c.ready_latency)) {
                self.v(Rule::ReadyLatencyAllowance, format!("readyAllowance {} is below readyLatency {}", c.ready_allowance, c.ready_latency));
            }
            if u64::from(c.ready_latency) > crate::lim("st_ready_max", 8) || u64::from(c.ready_allowance) > crate::lim("st_ready_max", 8) {
                self.v(Rule::ReadyParams, "readyLatency / readyAllowance above 8");
            }
        }
        if !reset_n {
            self.trk = Tracker::default();
            self.in_packet = false;
            self.stall = 0;
            return;
        }
        let c = self.cfg.clone();
        if x.valid {
            self.v(Rule::XValid, "valid is X/Z");
        }
        if c.ready && x.ready {
            self.v(Rule::XReady, "ready is X/Z");
        }
        let (xfer, legal) = self.trk.step(&c, ready, m.valid);
        if !legal {
            self.v(Rule::ValidNotReadyCycle, format!("valid asserted outside a ready cycle (readyLatency {}, readyAllowance {})", c.ready_latency, c.ready_allowance));
        }
        if m.valid && !ready && c.ready && xfer {
            self.stats.allowance_transfers += 1;
        }
        if m.valid && !xfer {
            self.stats.stalled_cycles += 1;
        }
        if !xfer {
            if m.valid && c.ready {
                self.stall += 1;
                if c.timeout > 0 && u64::from(self.stall) == crate::lim("st_timeout", u64::from(c.timeout)) + 1 {
                    self.v(Rule::Timeout, format!("valid held for {} cycles without a transfer", c.timeout));
                }
            } else {
                self.stall = 0;
            }
            return;
        }
        self.stall = 0;
        self.stats.transfers += 1;
        if x.payload {
            self.v(Rule::XPayload, "data / packet / channel / error signals are X/Z on a transfer");
        }
        if c.max_channel > 0 && u64::from(m.channel) > crate::lim("st_max_channel", u64::from(c.max_channel)) {
            self.v(Rule::ChannelRange, format!("channel {} exceeds maxChannel {}", m.channel, c.max_channel));
        }
        if c.packets {
            if m.sop && self.in_packet {
                self.v(Rule::SopInPacket, "startofpacket inside a packet");
            }
            if !m.sop && !self.in_packet {
                self.v(Rule::DataOutsidePacket, "a beat outside a packet (no startofpacket)");
            }
            if m.eop {
                if c.symbols > 1 && m.empty as u64 >= crate::lim("st_symbols", c.symbols as u64) {
                    self.v(Rule::EmptyTooLarge, format!("empty {} with {} symbols per beat", m.empty, c.symbols));
                }
                if m.empty > 0 {
                    self.stats.empty_beats += 1;
                }
                self.stats.packets += 1;
                if m.sop {
                    self.stats.single_beat_packets += 1;
                }
                self.in_packet = false;
            } else {
                self.in_packet = true;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Traffic

/// One packet (or, without packets, one run of beats): bytes, channel, and an error value per beat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    pub channel: u32,
    pub bytes: Vec<u8>,
    pub errors: Vec<u64>,
}

#[derive(Clone, Debug)]
pub struct GenCfg {
    pub seed: u64,
    pub n_packets: u32,
    /// packet length in bytes, uniform in `min..=max`
    pub len: (usize, usize),
}

/// Deterministic packet generator: the Source and the Sink build the same stream from the same seed.
pub struct PacketGen {
    cfg: GenCfg,
    st: StCfg,
    rng: Rng,
    pub generated: u32,
}

impl PacketGen {
    pub fn new(st: StCfg, cfg: GenCfg) -> Self {
        let rng = Rng::new(cfg.seed ^ 0xA5A5);
        PacketGen { cfg, st, rng, generated: 0 }
    }

    pub fn next_packet(&mut self) -> Option<Packet> {
        if self.generated >= self.cfg.n_packets {
            return None;
        }
        self.generated += 1;
        let (lo, hi) = self.cfg.len;
        let len = if self.st.packets { self.rng.range(lo as u64, hi as u64) as usize } else { self.st.symbols * (1 + self.rng.below(4) as usize) };
        let channel = if self.st.max_channel > 0 { self.rng.below(u64::from(self.st.max_channel) + 1) as u32 } else { 0 };
        let bytes: Vec<u8> = (0..len).map(|_| self.rng.next_u64() as u8).collect();
        let beats = len.div_ceil(self.st.symbols);
        let errors = (0..beats).map(|_| if self.st.error_bits > 0 && self.rng.pct(10) { self.rng.next_u64() & ((1u64 << self.st.error_bits.min(63)) - 1) } else { 0 }).collect();
        Some(Packet { channel, bytes, errors })
    }
}

/// The beats of a packet.
pub fn beats_of(st: &StCfg, p: &Packet) -> Vec<StSrc> {
    let n = p.bytes.len().div_ceil(st.symbols);
    (0..n)
        .map(|i| {
            let mut data = vec![0u8; st.symbols];
            let lo = i * st.symbols;
            let hi = (lo + st.symbols).min(p.bytes.len());
            data[..hi - lo].copy_from_slice(&p.bytes[lo..hi]);
            let last = i + 1 == n;
            StSrc { valid: true, data, sop: st.packets && i == 0, eop: st.packets && last, empty: if st.packets && last { (n * st.symbols - p.bytes.len()) as u32 } else { 0 }, channel: p.channel, error: p.errors[i] }
        })
        .collect()
}

#[derive(Clone, Debug)]
pub struct SourceCfg {
    pub st: StCfg,
    pub gen_cfg: GenCfg,
    /// percent of cycles in which the Source presents a beat when it could
    pub valid_pct: u32,
    /// the seed of the Source's own random choices (gaps)
    pub seed: u64,
    /// a defective Source: asserts `valid` without regard to the ready cycles (fault runs)
    pub ignore_ready: bool,
}

impl SourceCfg {
    pub fn new(st: StCfg) -> Self {
        SourceCfg { st, gen_cfg: GenCfg { seed: 1, n_packets: 100, len: (1, 40) }, valid_pct: 70, seed: 1, ignore_ready: false }
    }
}

pub struct Source {
    pub sig: StSrc,
    pub cfg: SourceCfg,
    gen_: PacketGen,
    rng: Rng,
    beats: VecDeque<StSrc>,
    trk: Tracker,
    pub sent_beats: u64,
    pub sent_packets: u32,
    finished_gen: bool,
}

impl Source {
    pub fn new(cfg: SourceCfg) -> Self {
        let gen_ = PacketGen::new(cfg.st.clone(), cfg.gen_cfg.clone());
        let rng = Rng::new(cfg.seed);
        let sig = StSrc { data: vec![0; cfg.st.symbols], ..Default::default() };
        Source { sig, cfg, gen_, rng, beats: VecDeque::new(), trk: Tracker::default(), sent_beats: 0, sent_packets: 0, finished_gen: false }
    }

    pub fn done(&self) -> bool {
        self.finished_gen && self.beats.is_empty() && !self.sig.valid
    }

    fn fill(&mut self) {
        if self.beats.is_empty()
            && !self.finished_gen
        {
            match self.gen_.next_packet() {
                Some(p) => {
                    self.beats.extend(beats_of(&self.cfg.st, &p));
                    self.sent_packets += 1;
                }
                None => self.finished_gen = true,
            }
        }
    }

    /// One edge: `ready` is what the Sink drove during the cycle that ends here.
    pub fn clock(&mut self, reset_n: bool, ready: bool) {
        let c = self.cfg.st.clone();
        if !reset_n {
            self.sig = StSrc { data: vec![0; c.symbols], ..Default::default() };
            self.trk = Tracker::default();
            return;
        }
        let (xfer, _) = self.trk.step(&c, ready, self.sig.valid);
        if self.sig.valid && xfer {
            self.beats.pop_front();
            self.sent_beats += 1;
            self.sig.valid = false;
        }
        // may the next cycle carry a beat?
        self.fill();
        if self.beats.is_empty() {
            self.sig.valid = false;
            return;
        }
        if self.sig.valid {
            return; // RL = 0: the beat waits for its transfer
        }
        // without backpressure and with readyLatency 0 valid may be asserted at any time (the transfer happens when the Sink is ready)
        let can = if !c.ready || c.ready_latency == 0 {
            true
        } else {
            // the cycle that follows is a ready cycle if `ready` was asserted `latency - 1` cycles ago, which the tracker knows now
            self.cfg.ignore_ready || self.trk_next_is_ready(&c)
        };
        if can && self.rng.pct(self.cfg.valid_pct) {
            self.sig = self.beats.front().cloned().expect("beat");
        } else {
            self.sig.valid = false;
        }
    }

    fn trk_next_is_ready(&self, c: &StCfg) -> bool {
        // history holds the current cycle last; the next cycle is a ready cycle when ready was high `latency - 1` cycles before the current one
        let n = self.trk.hist.len();
        let back = c.ready_latency as usize - 1;
        n > back && self.trk.hist[n - 1 - back]
    }
}

#[derive(Clone, Debug)]
pub struct SinkCfg {
    pub st: StCfg,
    pub gen_cfg: GenCfg,
    /// percent of cycles with `ready` asserted when the Sink has room
    pub ready_pct: u32,
    pub seed: u64,
}

impl SinkCfg {
    pub fn new(st: StCfg) -> Self {
        SinkCfg { st, gen_cfg: GenCfg { seed: 1, n_packets: 100, len: (1, 40) }, ready_pct: 60, seed: 2 }
    }
}

pub struct Sink {
    /// `ready` for the coming cycle
    pub ready: bool,
    pub cfg: SinkCfg,
    gen_: PacketGen,
    rng: Rng,
    exp: Option<(Packet, Vec<StSrc>, usize)>,
    trk: Tracker,
    pub errors: Vec<String>,
    pub packets: u32,
    pub beats: u64,
    cycle: u64,
}

impl Sink {
    pub fn new(cfg: SinkCfg) -> Self {
        let gen_ = PacketGen::new(cfg.st.clone(), cfg.gen_cfg.clone());
        let rng = Rng::new(cfg.seed);
        Sink { ready: false, cfg, gen_, rng, exp: None, trk: Tracker::default(), errors: Vec::new(), packets: 0, beats: 0, cycle: 0 }
    }

    pub fn done(&self) -> bool {
        self.packets >= self.cfg.gen_cfg.n_packets
    }

    fn expect_next(&mut self) -> bool {
        if self.exp.is_none() {
            match self.gen_.next_packet() {
                Some(p) => {
                    let b = beats_of(&self.cfg.st, &p);
                    self.exp = Some((p, b, 0));
                }
                None => return false,
            }
        }
        true
    }

    /// One edge: the Source's signals of the cycle that ends here.
    pub fn clock(&mut self, reset_n: bool, m: &StSrc) {
        let c = self.cfg.st.clone();
        if !reset_n {
            self.ready = false;
            self.trk = Tracker::default();
            return;
        }
        self.cycle += 1;
        let ready_now = self.ready;
        let (xfer, _) = self.trk.step(&c, ready_now, m.valid);
        if m.valid && xfer {
            self.beats += 1;
            if !self.expect_next() {
                self.errors.push(format!("cycle {}: a beat after the last expected packet", self.cycle));
            } else {
                let (p, b, i) = self.exp.take().expect("exp");
                let e = &b[i];
                let mut bad = Vec::new();
                if m.data != e.data && !(c.packets && m.eop && self.partial_ok(m, e)) {
                    bad.push("data");
                }
                if c.packets && (m.sop != e.sop || m.eop != e.eop) {
                    bad.push("sop/eop");
                }
                if c.packets && m.eop && m.empty != e.empty {
                    bad.push("empty");
                }
                if m.channel != e.channel {
                    bad.push("channel");
                }
                if m.error != e.error {
                    bad.push("error");
                }
                if !bad.is_empty() {
                    self.errors.push(format!("cycle {}: beat {} of packet {}: {} mismatch", self.cycle, i, self.packets, bad.join(", ")));
                }
                if i + 1 == b.len() {
                    self.packets += 1;
                } else {
                    self.exp = Some((p, b, i + 1));
                }
            }
        }
        // ready for the coming cycle (a Sink always has room: it consumes beats as they arrive)
        self.ready = self.rng.pct(self.cfg.ready_pct);
    }

    /// The empty symbols of the last beat are not defined: compare only the valid ones.
    fn partial_ok(&self, m: &StSrc, e: &StSrc) -> bool {
        let valid = self.cfg.st.symbols - e.empty as usize;
        m.data[..valid] == e.data[..valid]
    }
}

/// A Source, a Sink and the checker wired back to back.
pub struct Pair {
    pub src: Source,
    pub snk: Sink,
    pub ck: Checker,
    pub cycles: u64,
}

impl Pair {
    pub fn new(s: SourceCfg, k: SinkCfg) -> Self {
        let mut c = s.st.clone();
        c.timeout = 5000;
        Pair { src: Source::new(s), snk: Sink::new(k), ck: Checker::new(c), cycles: 0 }
    }

    pub fn step(&mut self, reset_n: bool) {
        let (m, ready) = (self.src.sig.clone(), self.snk.ready);
        self.ck.sample(reset_n, ready, &m, &StXf::default());
        self.src.clock(reset_n, ready);
        self.snk.clock(reset_n, &m);
        self.cycles += 1;
    }

    /// Run to completion; returns (finished, violations, sink errors).
    pub fn run(&mut self, max_cycles: u64) -> (bool, Vec<Violation>, Vec<String>) {
        for _ in 0..3 {
            self.step(false);
        }
        let mut fin = false;
        while self.cycles < max_cycles {
            self.step(true);
            if self.src.done() && self.snk.done() {
                fin = true;
                break;
            }
        }
        for _ in 0..4 {
            self.step(true);
        }
        self.ck.finish();
        (fin, self.ck.violations.clone(), self.snk.errors.clone())
    }
}
