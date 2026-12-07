// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Avalon Streaming Credit interface (AV 22.3 chapter 6): configuration, signal bundles, the protocol checker (every rule of
//! `docs/ref/avalon/rules.md`, Credit section, as a named [`Rule`]), a credit Source and a credit Sink.
//!
//! A credit connection moves data from a Source to a Sink and credits back: the Sink sends `update` with a `credit` value (the number of
//! transactions it can additionally accept), the Source may assert `valid` only while it holds credit, and may give one credit back with
//! `return_credit`. There is no `ready`: a Sink must accept data when it has outstanding credits (6.2.2).
//!
//! Wire-level accounting (what the checker and the models share). `outstanding` is the credit the Sink has handed out and the Source has neither
//! used nor returned: it grows by `credit` in a cycle with `update` and shrinks by one for every `valid` cycle and every `return_credit`.
//! Delays between the two sides only make the Source's own count smaller than `outstanding`, so a Source that sends without `outstanding` > 0
//! is wrong whatever the delay. Credits become usable the cycle AFTER the `update` cycle ("the source cannot start the data transfer in the same
//! cycle it receives credits", 6.2.2), so a cycle's `update` is added after the cycle's `valid` and `return_credit` were checked.
//!
//! Cycle contract: the same as every model of this crate: `model.sig` is the registered drive for the coming cycle, `model.clock(reset_n, ..)`
//! consumes what the other side drove during the cycle that ends here.

use std::collections::VecDeque;
use std::fmt;

use amba::types::Rng;

use crate::st::{GenCfg, PacketGen, StCfg, StSrc, beats_of};

/// Interface configuration.
#[derive(Clone, Debug)]
pub struct CrCfg {
    /// symbols, packets (`startofpacket` / `endofpacket` / `empty`) and the other `data` side of the interface; `ready` is not part of it
    pub st: StCfg,
    /// `maxCredit` (1 ..= 256)
    pub max_credit: u32,
    /// Watchdog in cycles (0 = off), rule CSYS-1
    pub timeout: u32,
}

impl CrCfg {
    pub fn new(symbols: usize, max_credit: u32) -> Self {
        let mut st = StCfg::new(symbols);
        st.ready = false;
        CrCfg { st, max_credit, timeout: 0 }
    }
    /// Width of `credit`: ceil(log2(maxCredit + 1)) (Table 20).
    pub fn credit_bits(&self) -> u32 {
        32 - self.max_credit.leading_zeros()
    }
}

/// What the Source drives: the data beat (`valid`, `data`, `sop`, `eop`, `empty`) and `return_credit`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrSrc {
    pub beat: StSrc,
    pub return_credit: bool,
}

/// What the Sink drives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrSnk {
    pub update: bool,
    pub credit: u32,
}

/// X/Z flags (four-state simulators).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CrXf {
    pub valid: bool,
    pub update: bool,
    pub return_credit: bool,
    /// `credit` while `update` is asserted
    pub credit: bool,
    /// the payload while `valid` is asserted
    pub payload: bool,
}

// ---------------------------------------------------------------------------------------------------------------------
// Checker

/// One credit-interface rule. IDs, citations and statements are in `docs/ref/avalon/rules.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    ValidWithoutCredit,
    CreditOverflow,
    UpdateWithData,
    ReturnWithoutCredit,
    CreditRange,
    XUnknown,
    Timeout,
}

/// (rule, catalogue ID, citation)
const TABLE: &[(Rule, &str, &str)] = &[
    (Rule::ValidWithoutCredit, "CR-1", "AV 6.2 valid, 6.2.2"),
    (Rule::CreditOverflow, "CR-2", "AV 6.2.2 (credits are cumulative), Table 21 maxCredit"),
    (Rule::UpdateWithData, "CR-3", "AV 6.2.2"),
    (Rule::ReturnWithoutCredit, "CR-4", "AV 6.2 return_credit, 6.2.3"),
    (Rule::CreditRange, "CR-5", "AV 6.2 credit, Table 21 maxCredit"),
    (Rule::XUnknown, "CR-6", "AV 6.2 valid, update, return_credit, credit (derived)"),
    (Rule::Timeout, "CSYS-1", "hygiene"),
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
        write!(f, "AVCR {} {:?} ({}) at cycle {}: {}", self.rule.id(), self.rule, self.rule.cite(), self.cycle, self.msg)
    }
}

#[derive(Clone, Debug, Default)]
pub struct CrStats {
    pub samples: u64,
    pub beats: u64,
    pub updates: u64,
    pub credits_granted: u64,
    pub returned: u64,
    /// most credit outstanding at once
    pub max_outstanding: u64,
    /// cycles in which the Source held no credit
    pub starved_cycles: u64,
}

pub struct Checker {
    cfg: CrCfg,
    pub violations: Vec<Violation>,
    pub stats: CrStats,
    cycle: u64,
    outstanding: u64,
    idle: u32,
}

impl Checker {
    pub fn new(cfg: CrCfg) -> Self {
        Checker { cfg, violations: Vec::new(), stats: CrStats::default(), cycle: 0, outstanding: 0, idle: 0 }
    }

    pub fn cfg(&self) -> &CrCfg {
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

    /// Credit still outstanding.
    pub fn outstanding(&self) -> u64 {
        self.outstanding
    }

    /// End of test (nothing to check: credit is not a transaction that can be left open; a Sink that never hands credit back shows as CSYS-1).
    pub fn finish(&mut self) {}

    /// One clock edge: the signals of the cycle that ends here.
    pub fn sample(&mut self, reset_n: bool, src: &CrSrc, snk: &CrSnk, x: &CrXf) {
        self.cycle += 1;
        self.stats.samples += 1;
        if !reset_n {
            self.outstanding = 0;
            self.idle = 0;
            return;
        }
        let max = u64::from(self.cfg.max_credit);
        if x.valid || x.update || x.return_credit || (snk.update && x.credit) || (src.beat.valid && x.payload) {
            self.v(Rule::XUnknown, "valid, update, return_credit, credit or the payload of a transfer is X/Z");
        }
        let before = self.outstanding;
        if src.beat.valid {
            self.stats.beats += 1;
            if before == 0 {
                self.v(Rule::ValidWithoutCredit, "valid asserted while the Source holds no credit");
            } else {
                self.outstanding -= 1;
            }
        }
        if src.return_credit {
            self.stats.returned += 1;
            if self.outstanding == 0 {
                self.v(Rule::ReturnWithoutCredit, "return_credit asserted while the Source holds no credit");
            } else {
                self.outstanding -= 1;
            }
        }
        if snk.update {
            self.stats.updates += 1;
            if u64::from(snk.credit) > crate::lim("cr_max", max) {
                self.v(Rule::CreditRange, format!("credit value {} exceeds maxCredit {}", snk.credit, max));
            }
            if src.beat.valid && before == crate::lim("cr_max_update", max) {
                self.v(Rule::UpdateWithData, "update asserted in the cycle that carries data while maxCredit credits were outstanding");
            }
            self.outstanding += u64::from(snk.credit);
            self.stats.credits_granted += u64::from(snk.credit);
            if self.outstanding > crate::lim("cr_max_overflow", max) {
                self.v(Rule::CreditOverflow, format!("{} credits outstanding after the update, maxCredit is {}", self.outstanding, max));
            }
        }
        self.stats.max_outstanding = self.stats.max_outstanding.max(self.outstanding);
        if before == 0 && !snk.update {
            self.stats.starved_cycles += 1;
        }
        if self.cfg.timeout > 0 {
            if src.beat.valid || snk.update {
                self.idle = 0;
            } else {
                self.idle += 1;
                if u64::from(self.idle) == crate::lim("cr_timeout", u64::from(self.cfg.timeout)) {
                    self.v(Rule::Timeout, format!("no data and no update for {} cycles", self.idle));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Source

#[derive(Clone, Debug)]
pub struct SourceCfg {
    pub cr: CrCfg,
    pub gen_cfg: GenCfg,
    pub seed: u64,
    /// percent of cycles with `valid` when the Source holds credit and has data
    pub valid_pct: u32,
    /// percent of idle cycles in which the Source gives one credit back (it holds more than one)
    pub return_pct: u32,
}

impl SourceCfg {
    pub fn new(cr: CrCfg) -> Self {
        SourceCfg { cr, gen_cfg: GenCfg { seed: 1, n_packets: 100, len: (1, 40) }, seed: 1, valid_pct: 80, return_pct: 3 }
    }
}

pub struct Source {
    pub sig: CrSrc,
    pub cfg: SourceCfg,
    gen_: PacketGen,
    rng: Rng,
    beats: VecDeque<StSrc>,
    /// credit held (counted when `update` was seen, spent when `valid` / `return_credit` is driven)
    pub credits: u32,
    pub sent_beats: u64,
    pub returned: u64,
    finished_gen: bool,
}

impl Source {
    pub fn new(cfg: SourceCfg) -> Self {
        let gen_ = PacketGen::new(cfg.cr.st.clone(), cfg.gen_cfg.clone());
        let rng = Rng::new(cfg.seed);
        let sig = CrSrc { beat: StSrc { data: vec![0; cfg.cr.st.symbols], ..Default::default() }, return_credit: false };
        Source { sig, cfg, gen_, rng, beats: VecDeque::new(), credits: 0, sent_beats: 0, returned: 0, finished_gen: false }
    }

    pub fn done(&self) -> bool {
        self.finished_gen && self.beats.is_empty() && !self.sig.beat.valid
    }

    fn fill(&mut self) {
        if self.beats.is_empty() && !self.finished_gen {
            match self.gen_.next_packet() {
                Some(p) => self.beats.extend(beats_of(&self.cfg.cr.st, &p)),
                None => self.finished_gen = true,
            }
        }
    }

    /// One edge: `k` is what the Sink drove during the cycle that ends here.
    pub fn clock(&mut self, reset_n: bool, k: &CrSnk) {
        let symbols = self.cfg.cr.st.symbols;
        if !reset_n {
            self.sig = CrSrc { beat: StSrc { data: vec![0; symbols], ..Default::default() }, return_credit: false };
            self.credits = 0;
            return;
        }
        if k.update {
            self.credits += k.credit;
        }
        self.sig.beat.valid = false;
        self.sig.return_credit = false;
        self.fill();
        // credit seen at this edge was handed out during the cycle that ends here, so a beat driven now is in a later cycle: legal
        if !self.beats.is_empty() && self.credits > 0 && self.rng.pct(self.cfg.valid_pct) {
            self.sig.beat = self.beats.pop_front().expect("beat");
            self.credits -= 1;
            self.sent_beats += 1;
        } else if self.credits > 1 && self.rng.pct(self.cfg.return_pct) {
            self.sig.return_credit = true;
            self.credits -= 1;
            self.returned += 1;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Sink

#[derive(Clone, Debug)]
pub struct SinkCfg {
    pub cr: CrCfg,
    pub gen_cfg: GenCfg,
    pub seed: u64,
    /// percent of cycles in which the Sink pops one transaction from its buffer
    pub pop_pct: u32,
    /// percent of cycles in which the Sink sends the credit it has freed
    pub update_pct: u32,
}

impl SinkCfg {
    pub fn new(cr: CrCfg) -> Self {
        SinkCfg { cr, gen_cfg: GenCfg { seed: 1, n_packets: 100, len: (1, 40) }, seed: 2, pop_pct: 50, update_pct: 70 }
    }
}

/// A Sink with a buffer of `maxCredit` transactions: data is accepted whenever it arrives (credits guarantee room), popped at random, and the credit
/// freed by a pop (or by a `return_credit`) is handed back with `update`. Data is checked against the packet stream the Source generates.
pub struct Sink {
    pub sig: CrSnk,
    pub cfg: SinkCfg,
    inner: crate::st::Sink,
    rng: Rng,
    buf: u32,
    /// credit freed and not yet handed out
    free: u32,
    pub errors: Vec<String>,
    pub received: u64,
    pub max_buffered: u32,
}

impl Sink {
    pub fn new(cfg: SinkCfg) -> Self {
        let mut sc = crate::st::SinkCfg::new(cfg.cr.st.clone());
        sc.gen_cfg = cfg.gen_cfg.clone();
        let rng = Rng::new(cfg.seed);
        Sink { sig: CrSnk::default(), inner: crate::st::Sink::new(sc), rng, buf: 0, free: cfg.cr.max_credit, cfg, errors: Vec::new(), received: 0, max_buffered: 0 }
    }

    pub fn done(&self) -> bool {
        self.inner.done()
    }

    pub fn packets(&self) -> u32 {
        self.inner.packets
    }

    /// One edge: `m` is what the Source drove during the cycle that ends here.
    pub fn clock(&mut self, reset_n: bool, m: &CrSrc) {
        if !reset_n {
            self.sig = CrSnk::default();
            self.buf = 0;
            self.free = self.cfg.cr.max_credit;
            self.inner.clock(false, &m.beat);
            return;
        }
        self.inner.clock(true, &m.beat);
        self.errors.clone_from(&self.inner.errors);
        if m.beat.valid {
            self.buf += 1;
            self.received += 1;
            self.max_buffered = self.max_buffered.max(self.buf);
        }
        if m.return_credit {
            self.free += 1;
        }
        if self.buf > 0 && self.rng.pct(self.cfg.pop_pct) {
            self.buf -= 1;
            self.free += 1;
        }
        self.sig.update = false;
        self.sig.credit = 0;
        if self.free > 0 && self.rng.pct(self.cfg.update_pct) {
            self.sig = CrSnk { update: true, credit: self.free };
            self.free = 0;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Harness

/// A Source, a Sink and the checker wired back to back.
pub struct Pair {
    pub src: Source,
    pub snk: Sink,
    pub ck: Checker,
}

impl Pair {
    pub fn new(s: SourceCfg, k: SinkCfg) -> Self {
        let ck = Checker::new(s.cr.clone());
        Pair { src: Source::new(s), snk: Sink::new(k), ck }
    }

    pub fn step(&mut self, reset_n: bool) {
        let (s, k) = (self.src.sig.clone(), self.snk.sig.clone());
        self.ck.sample(reset_n, &s, &k, &CrXf::default());
        self.src.clock(reset_n, &k);
        self.snk.clock(reset_n, &s);
    }

    /// Run until the Sink has every packet (or `max_cycles`); returns (finished, violations, scoreboard errors).
    pub fn run(&mut self, max_cycles: u64) -> (bool, Vec<Violation>, Vec<String>) {
        for c in 0..max_cycles {
            self.step(c >= 3);
            if c > 3 && self.snk.done() && self.src.done() {
                for _ in 0..4 {
                    self.step(true);
                }
                break;
            }
        }
        self.ck.finish();
        (self.snk.done(), self.ck.violations.clone(), self.snk.errors.clone())
    }
}
