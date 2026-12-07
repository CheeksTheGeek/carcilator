// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TileLink link protocol checker: every normative rule of `docs/ref/tilelink/rules.md` as a named [`Rule`] with its citation.
//!
//! Feed one [`Link`] per clock edge to [`Checker::sample`]. Vocabulary: a *beat* is exchanged when `valid` and `ready` are both HIGH; a
//! *message* is one beat, or a burst of `2^size / w` beats when it carries data; a burst is *in progress* from its first accepted beat to
//! its last. Requests are registered when their first beat is accepted (a response may be presented in the same cycle, not before).
//! Permissions (TL-C) are tracked per cache block from the messages on the link, whose master side is one caching agent.

use std::collections::BTreeMap;
use std::fmt;

use crate::types::*;

/// One TileLink rule. IDs, citations and statements are in `docs/ref/tilelink/rules.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    ValidInReset,
    ResetTooShort,
    BurstControlChange,
    ChannelNotInLevel,
    AOpcode,
    AParam,
    AAlign,
    ASizeRange,
    AMaskInactive,
    AMaskActive,
    ACorruptReserved,
    ASourceInflight,
    BSizeRange,
    BParam,
    BAlign,
    BMask,
    BProbeInflight,
    BCorruptReserved,
    COpcode,
    CParam,
    CAlign,
    ProbeAckMatch,
    PermTransition,
    ReleaseInflight,
    CCorruptReserved,
    DOpcode,
    DParam,
    ResponseNoRequest,
    ResponseMismatch,
    DCorruptReserved,
    DeniedNeedsCorrupt,
    SinkInflight,
    GrantInsufficient,
    AcquireFromState,
    GrantAckMismatch,
    UpdateRespOpcode,
    UpdateRespSize,
    XValid,
    XPayload,
    XReady,
    Timeout,
    OutstandingAtEnd,
}

/// (rule, catalogue ID, citation)
const TABLE: &[(Rule, &str, &str)] = &[
    (Rule::ValidInReset, "H-1", "TL 3.2.2"),
    (Rule::ResetTooShort, "H-2", "TL 3.2.2"),
    (Rule::BurstControlChange, "H-3", "TL 4.1, 7.3"),
    (Rule::ChannelNotInLevel, "H-4", "TL 1.1, 3.4 - 3.7 (channels B, C, E are TL-C only)"),
    (Rule::AOpcode, "A-1", "TL 5.2 Table 5.3, 6.1, 7.1, 8.2"),
    (Rule::AParam, "A-2", "TL 6.2, 7.2 Tables 7.3 / 7.5 / 7.7, 8.3.1, 8.3.2"),
    (Rule::AAlign, "A-3", "TL 4.6, 6.2.1"),
    (Rule::ASizeRange, "A-4", "TL 6.2.1, 5.3"),
    (Rule::AMaskInactive, "A-5", "TL 4.6"),
    (Rule::AMaskActive, "A-6", "TL 4.6, 6.2.2, 6.2.3"),
    (Rule::ACorruptReserved, "A-7", "TL 6.2.1, 7.2.3, 8.3.1"),
    (Rule::ASourceInflight, "A-8", "TL 5.4"),
    (Rule::BSizeRange, "B-1", "TL 5.3, 8.3.3"),
    (Rule::BParam, "B-2", "TL 8.3.3, 8.3.4"),
    (Rule::BAlign, "B-3", "TL 4.6, 8.3.3"),
    (Rule::BMask, "B-4", "TL 4.6, 8.3.3, 8.4"),
    (Rule::BProbeInflight, "B-5", "TL 5.4"),
    (Rule::BCorruptReserved, "B-6", "TL 8.3.3, 8.3.4"),
    (Rule::COpcode, "C-1", "TL 5.2 Table 5.3, 8.2"),
    (Rule::CParam, "C-2", "TL 8.3.5, 8.3.6, 8.3.10, 8.3.11"),
    (Rule::CAlign, "C-3", "TL 4.6, 8.3.5"),
    (Rule::ProbeAckMatch, "C-4", "TL 5.4 Table 5.4, 8.3.5"),
    (Rule::PermTransition, "C-5", "TL 8.1.4 Table 8.3, 8.3.5, 8.3.10"),
    (Rule::ReleaseInflight, "C-6", "TL 5.4"),
    (Rule::CCorruptReserved, "C-7", "TL 8.3.5, 8.3.10"),
    (Rule::DOpcode, "D-1", "TL 5.2 Table 5.3, 6.1, 7.1, 8.2"),
    (Rule::DParam, "D-2", "TL 6.2.4, 6.2.5, 7.2.4, 8.3.7, 8.3.12"),
    (Rule::ResponseNoRequest, "D-3", "TL 4.3, 5.4"),
    (Rule::ResponseMismatch, "D-4", "TL 5.2 Table 5.3, 5.4, 6.2.4, 6.2.5"),
    (Rule::DCorruptReserved, "D-5", "TL 6.2.4, 7.2.4, 8.3.7"),
    (Rule::DeniedNeedsCorrupt, "D-6", "TL 4.5, 6.2.5"),
    (Rule::SinkInflight, "D-7", "TL 5.4"),
    (Rule::GrantInsufficient, "D-8", "TL 8.3.7, 8.3.8"),
    (Rule::AcquireFromState, "P-1", "TL 8.1.4 Table 8.3, 8.3.1"),
    (Rule::GrantAckMismatch, "E-1", "TL 5.4 Table 5.4, 8.3.9"),
    (Rule::UpdateRespOpcode, "U-1", "TL 8.4.1 - 8.4.9, 8.3.5, 5.2 Table 5.3"),
    (Rule::UpdateRespSize, "U-2", "TL 8.4.4, 8.4.5, 8.4.9, 8.3.5"),
    (Rule::XValid, "X-1", "TL 4.1 (derived)"),
    (Rule::XPayload, "X-2", "TL 4.1 (derived)"),
    (Rule::XReady, "X-3", "TL 4.1 (derived)"),
    (Rule::Timeout, "SYS-1", "hygiene"),
    (Rule::OutstandingAtEnd, "SYS-2", "hygiene"),
];

impl Rule {
    /// Every rule, in catalogue order.
    pub fn all() -> impl Iterator<Item = Rule> {
        TABLE.iter().map(|t| t.0)
    }
    /// The stable catalogue ID, e.g. `"A-3"`.
    pub fn id(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.1).unwrap_or("?")
    }
    /// The specification citation (`TL` = TileLink Specification 1.8.0).
    pub fn cite(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.2).unwrap_or("?")
    }
}

/// One reported violation.
#[derive(Clone, Debug)]
pub struct Violation {
    pub cycle: u64,
    pub rule: Rule,
    pub msg: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "TL {} {:?} ({}) at cycle {}: {}", self.rule.id(), self.rule, self.rule.cite(), self.cycle, self.msg)
    }
}

#[derive(Clone, Debug, Default)]
pub struct TlStats {
    pub samples: u64,
    /// accepted messages per channel (A, B, C, D, E)
    pub messages: [u64; 5],
    /// accepted bursts (messages of more than one beat) per channel
    pub bursts: [u64; 5],
    pub stall_cycles: [u64; 5],
    pub max_inflight: u64,
    /// responses that arrived in a different order than their requests
    pub reordered: u64,
    pub denied: u64,
    pub corrupt_beats: u64,
    pub atomics: u64,
    pub hints: u64,
    pub grants: u64,
    pub probes: u64,
    pub releases: u64,
}

#[derive(Clone, Debug)]
struct Req {
    opcode: u8,
    param: u8,
    size: u8,
    address: u64,
    seq: u64,
}

struct BurstSt {
    beat0: Beat,
    left: u32,
}

pub struct Checker {
    cfg: TlCfg,
    pub violations: Vec<Violation>,
    pub stats: TlStats,
    cycle: u64,
    rst_samples: u32,
    in_reset: bool,
    seen_reset: bool,
    burst: [Option<BurstSt>; 5],
    a_inflight: BTreeMap<u32, Req>,
    c_inflight: BTreeMap<u32, Req>,
    /// Probes and update requests sent on B and not yet answered on C: (source, address) -> (opcode, size)
    b_inflight: BTreeMap<(u32, u64), (u8, u8)>,
    /// Grants sent and not yet acknowledged: sink -> (source, block)
    grants: BTreeMap<u32, u32>,
    /// permissions per (caching agent, block)
    perm: BTreeMap<(u32, u64), Perm>,
    seq: u64,
    next_resp_seq: u64,
    stall: u32,
}

fn block(cfg: &TlCfg, a: u64) -> u64 {
    a >> cfg.block_log2
}

impl Checker {
    pub fn new(cfg: TlCfg) -> Self {
        Checker { cfg, violations: Vec::new(), stats: TlStats::default(), cycle: 0, rst_samples: 0, in_reset: true, seen_reset: false, burst: [None, None, None, None, None], a_inflight: BTreeMap::new(), c_inflight: BTreeMap::new(), b_inflight: BTreeMap::new(), grants: BTreeMap::new(), perm: BTreeMap::new(), seq: 0, next_resp_seq: 0, stall: 0 }
    }

    pub fn cfg(&self) -> &TlCfg {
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

    /// The tracked permissions of the master on the block of `addr` (TL-C).
    pub fn perm_of(&self, addr: u64) -> Perm {
        self.perm_of_agent(0, addr)
    }

    /// The tracked permissions of caching agent `agent` (`TlCfg::agent`) on the block of `addr`.
    pub fn perm_of_agent(&self, agent: u32, addr: u64) -> Perm {
        self.perm.get(&(agent, block(&self.cfg, addr))).copied().unwrap_or(Perm::N)
    }

    pub fn inflight(&self) -> usize {
        self.a_inflight.len() + self.c_inflight.len() + self.b_inflight.len() + self.grants.len()
    }

    /// End of test: requests without responses, an unacknowledged Grant, a burst cut short (SYS-2).
    pub fn finish(&mut self) {
        if self.inflight() > 0 || self.burst.iter().any(|b| b.is_some()) {
            let m = format!("{} A, {} C, {} B, {} Grant(s) still outstanding", self.a_inflight.len(), self.c_inflight.len(), self.b_inflight.len(), self.grants.len());
            self.v(Rule::OutstandingAtEnd, m);
        }
    }

    fn clear(&mut self) {
        self.burst = [None, None, None, None, None];
        self.a_inflight.clear();
        self.c_inflight.clear();
        self.b_inflight.clear();
        self.grants.clear();
        self.perm.clear();
        self.stall = 0;
    }

    /// One clock edge. `rst` is `reset` as sampled (HIGH = reset).
    pub fn sample(&mut self, rst: bool, l: &Link, x: &TlXf) {
        if amba::trace::on() {
            amba::trace::note(&(rst, l.digest()));
        }
        self.cycle += 1;
        self.stats.samples += 1;
        if rst {
            // the first reset sample shows the drive of the cycle before the reset edge
            if u64::from(self.rst_samples) >= crate::lim("reset_first_sample", 1) && Chan::ALL.iter().any(|&c| l.ch(c).valid) {
                self.v(Rule::ValidInReset, "valid asserted while reset is asserted");
            }
            self.rst_samples += 1;
            self.in_reset = true;
            self.seen_reset = true;
            self.clear();
            return;
        }
        if self.in_reset && self.seen_reset {
            if u64::from(self.rst_samples) < crate::lim("rst_min", 100) {
                self.v(Rule::ResetTooShort, format!("reset was asserted for {} cycles, valid must be LOW for at least 100", self.rst_samples));
            }
            if Chan::ALL.iter().any(|&c| l.ch(c).valid) {
                self.v(Rule::ValidInReset, "valid asserted at the first edge after reset");
            }
        }
        self.in_reset = false;
        self.rst_samples = 0;
        let mut progress = false;
        for c in [Chan::A, Chan::B, Chan::C, Chan::D, Chan::E] {
            progress |= self.channel(c, l.ch(c), x.ch[c.idx()]);
        }
        self.stats.max_inflight = self.stats.max_inflight.max(self.inflight() as u64);
        if self.inflight() > 0 && !progress {
            self.stall += 1;
            if self.cfg.timeout > 0 && u64::from(self.stall) == crate::lim("timeout", u64::from(self.cfg.timeout)) + 1 {
                self.v(Rule::Timeout, format!("no beat exchanged for {} cycles with operations outstanding", self.cfg.timeout));
            }
        } else {
            self.stall = 0;
        }
    }

    // -----------------------------------------------------------------------------------------------------------------------------

    /// One channel at one edge; returns true when a beat was exchanged.
    fn channel(&mut self, c: Chan, ch: &Ch, x: ChX) -> bool {
        if x.valid {
            self.v(Rule::XValid, format!("channel {c:?} valid is X/Z"));
        }
        if x.ready {
            self.v(Rule::XReady, format!("channel {c:?} ready is X/Z"));
        }
        if !ch.valid {
            return false;
        }
        if x.payload {
            self.v(Rule::XPayload, format!("channel {c:?}: a beat field is X/Z while valid is HIGH"));
        }
        if self.cfg.level != Level::C && matches!(c, Chan::B | Chan::C | Chan::E) {
            self.v(Rule::ChannelNotInLevel, format!("channel {c:?} used on a {:?} link", self.cfg.level));
        }
        let b = &ch.beat;
        let first = self.burst[c.idx()].is_none();
        if let Some(bs) = &self.burst[c.idx()] {
            let h = &bs.beat0;
            if h.opcode != b.opcode || h.param != b.param || h.size != b.size || h.source != b.source || h.address != b.address || h.sink != b.sink || h.denied != b.denied {
                let m = format!("control signals changed inside a burst (opcode {} -> {}, param {} -> {}, address {:#x} -> {:#x})", h.opcode, b.opcode, h.param, b.param, h.address, b.address);
                self.v(Rule::BurstControlChange, m);
            }
        } else {
            self.legal(c, b);
        }
        self.beat_checks(c, b);
        if !ch.ready {
            self.stats.stall_cycles[c.idx()] += 1;
            return false;
        }
        // accepted
        let n = self.cfg.beats(b.size, has_data(c, b.opcode));
        if first {
            self.first_accept(c, b);
            if n > 1 {
                self.burst[c.idx()] = Some(BurstSt { beat0: b.clone(), left: n - 1 });
                self.stats.bursts[c.idx()] += 1;
            } else {
                self.complete(c, b);
            }
        } else {
            let done = {
                let bs = self.burst[c.idx()].as_mut().expect("burst");
                bs.left -= 1;
                bs.left == 0
            };
            if done {
                let bs = self.burst[c.idx()].take().expect("burst");
                self.complete(c, &bs.beat0);
            }
        }
        true
    }

    /// Legality of the first beat of a message: opcode, parameter, alignment, size, reserved fields.
    fn legal(&mut self, c: Chan, b: &Beat) {
        let cfg = self.cfg.clone();
        let level = cfg.level;
        match c {
            Chan::A | Chan::B => {
                // channel B carries any of the eight opcodes (Probe, and the TL-UL / TL-UH messages of the update protocol, 8.4); A is level limited
                let ok = match (c, level) {
                    (Chan::A, Level::Ul) => matches!(b.opcode, A_PUT_FULL | A_PUT_PARTIAL | A_GET),
                    (Chan::A, Level::Uh) => b.opcode <= A_INTENT,
                    _ => true,
                };
                if !ok {
                    self.v(Rule::AOpcode, format!("opcode {} is not legal on channel A of a {level:?} link", b.opcode));
                }
                let pmax = match b.opcode {
                    A_ARITH => ARITH_ADD,
                    A_LOGIC => LOGIC_SWAP,
                    A_INTENT => 1,
                    A_ACQUIRE_BLOCK | A_ACQUIRE_PERM => 2,
                    _ => 0,
                };
                if u64::from(b.param) > crate::lim("pmax_ab", u64::from(pmax)) {
                    self.v(if c == Chan::A { Rule::AParam } else { Rule::BParam }, format!("param {} of opcode {} is out of range (max {pmax})", b.param, b.opcode));
                }
                if b.address & ((1u64 << b.size) - 1) != 0 {
                    self.v(if c == Chan::A { Rule::AAlign } else { Rule::BAlign }, format!("address {:#x} is not aligned to size {}", b.address, b.size));
                }
                if c == Chan::A && u64::from(b.size) > crate::lim("a_max_size", u64::from(cfg.max_size)) {
                    self.v(Rule::ASizeRange, format!("size {} exceeds the link maximum {}", b.size, cfg.max_size));
                }
                if c == Chan::B && u64::from(b.size) > crate::lim("b_max_size", u64::from(cfg.max_size)) {
                    self.v(Rule::BSizeRange, format!("size {} exceeds the link maximum {}", b.size, cfg.max_size));
                }
                if c == Chan::A && u64::from(b.size) > crate::lim("ul_single_beat", u64::from(cfg.log2w())) && level == Level::Ul {
                    self.v(Rule::ASizeRange, "TL-UL messages are single beat");
                }
                if !has_data(c, b.opcode) && b.corrupt {
                    self.v(if c == Chan::A { Rule::ACorruptReserved } else { Rule::BCorruptReserved }, "corrupt asserted on a message without data");
                }
            }
            Chan::C => {
                let ok = matches!(b.opcode, C_ACCESS_ACK | C_ACCESS_ACK_DATA | C_HINT_ACK | C_PROBE_ACK | C_PROBE_ACK_DATA | C_RELEASE | C_RELEASE_DATA);
                if !ok {
                    self.v(Rule::COpcode, format!("opcode {} is not legal on channel C", b.opcode));
                }
                let pmax = if matches!(b.opcode, C_PROBE_ACK | C_PROBE_ACK_DATA | C_RELEASE | C_RELEASE_DATA) { REPORT_NTON } else { 0 };
                if u64::from(b.param) > crate::lim("pmax_c", u64::from(pmax)) {
                    self.v(Rule::CParam, format!("param {} of opcode {} is out of range (max {pmax})", b.param, b.opcode));
                }
                if b.address & ((1u64 << b.size) - 1) != 0 {
                    self.v(Rule::CAlign, format!("address {:#x} is not aligned to size {}", b.address, b.size));
                }
                if !has_data(c, b.opcode) && b.corrupt {
                    self.v(Rule::CCorruptReserved, "corrupt asserted on a message without data");
                }
            }
            Chan::D => {
                let ok = match level {
                    Level::Ul => matches!(b.opcode, D_ACCESS_ACK | D_ACCESS_ACK_DATA),
                    Level::Uh => matches!(b.opcode, D_ACCESS_ACK | D_ACCESS_ACK_DATA | D_HINT_ACK),
                    Level::C => matches!(b.opcode, D_ACCESS_ACK | D_ACCESS_ACK_DATA | D_HINT_ACK | D_GRANT | D_GRANT_DATA | D_RELEASE_ACK),
                };
                if !ok {
                    self.v(Rule::DOpcode, format!("opcode {} is not legal on channel D of a {level:?} link", b.opcode));
                }
                let pmax = if matches!(b.opcode, D_GRANT | D_GRANT_DATA) { CAP_TON } else { 0 };
                if u64::from(b.param) > crate::lim("pmax_d", u64::from(pmax)) {
                    self.v(Rule::DParam, format!("param {} of opcode {} is out of range (max {pmax})", b.param, b.opcode));
                }
                if !has_data(c, b.opcode) && b.corrupt {
                    self.v(Rule::DCorruptReserved, "corrupt asserted on a message without data");
                }
                self.response_lookup(b);
            }
            Chan::E => {}
        }
    }

    /// First beat of a response on D: it answers an inflight request of the right kind and size.
    fn response_lookup(&mut self, b: &Beat) {
        if b.opcode == D_RELEASE_ACK {
            match self.c_inflight.get(&b.source).cloned() {
                None => self.v(Rule::ResponseNoRequest, format!("ReleaseAck for source {} without a Release", b.source)),
                Some(r) => {
                    if r.size != b.size {
                        self.v(Rule::ResponseMismatch, format!("ReleaseAck size {} does not match the Release size {}", b.size, r.size));
                    }
                }
            }
            return;
        }
        let Some(r) = self.a_inflight.get(&b.source).cloned() else {
            self.v(Rule::ResponseNoRequest, format!("response opcode {} for source {} without a request", b.opcode, b.source));
            return;
        };
        let want: &[u8] = match r.opcode {
            A_PUT_FULL | A_PUT_PARTIAL => &[D_ACCESS_ACK],
            A_ARITH | A_LOGIC | A_GET => &[D_ACCESS_ACK_DATA],
            A_INTENT => &[D_HINT_ACK],
            A_ACQUIRE_BLOCK => &[D_GRANT, D_GRANT_DATA],
            _ => &[D_GRANT],
        };
        if !want.contains(&b.opcode) {
            self.v(Rule::ResponseMismatch, format!("opcode {} answers request opcode {}: expected one of {want:?}", b.opcode, r.opcode));
        }
        if r.size != b.size {
            self.v(Rule::ResponseMismatch, format!("response size {} does not match the request size {}", b.size, r.size));
        }
        if matches!(b.opcode, D_GRANT | D_GRANT_DATA) && !b.denied {
            let need = match r.param {
                GROW_NTOB => Perm::B,
                _ => Perm::T,
            };
            if let Some(got) = Perm::cap(b.param)
                && got < need
            {
                self.v(Rule::GrantInsufficient, format!("Grant cap {got:?} is below the {need:?} the Acquire asked for"));
            }
        }
    }

    /// Per-beat checks: mask (A, B) and corrupt / denied (D).
    fn beat_checks(&mut self, c: Chan, b: &Beat) {
        let cfg = self.cfg.clone();
        if matches!(c, Chan::A | Chan::B) {
            let active = cfg.active(b.address, b.size);
            let (inactive, active_rule) = if c == Chan::A { (Rule::AMaskInactive, Rule::AMaskActive) } else { (Rule::BMask, Rule::BMask) };
            if b.mask & !active != 0 {
                self.v(inactive, format!("mask {:#x} has bits outside the active lanes {:#x}", b.mask, active));
            }
            let partial = b.opcode == A_PUT_PARTIAL;
            if !partial && b.mask & active != active {
                self.v(active_rule, format!("mask {:#x} does not cover the active lanes {:#x} (opcode {})", b.mask, active, b.opcode));
            }
        }
        if c == Chan::D && has_data(c, b.opcode) && b.denied && !b.corrupt {
            self.v(Rule::DeniedNeedsCorrupt, "a denied response with data must mark every beat corrupt");
        }
        if b.corrupt && has_data(c, b.opcode) {
            self.stats.corrupt_beats += 1;
        }
    }

    fn first_accept(&mut self, c: Chan, b: &Beat) {
        match c {
            Chan::A => {
                self.seq += 1;
                if self.a_inflight.contains_key(&b.source) {
                    self.v(Rule::ASourceInflight, format!("source {} is already inflight", b.source));
                }
                self.a_inflight.insert(b.source, Req { opcode: b.opcode, param: b.param, size: b.size, address: b.address, seq: self.seq });
                match b.opcode {
                    A_ARITH | A_LOGIC => self.stats.atomics += 1,
                    A_INTENT => self.stats.hints += 1,
                    A_ACQUIRE_BLOCK | A_ACQUIRE_PERM => {
                        if let Some((from, _)) = Perm::grow(b.param) {
                            let ag = self.cfg.agent(b.source);
                            let have = self.perm_of_agent(ag, b.address);
                            // a Probe of the block still unanswered on C may already have changed the master's state (A and C are unordered)
                            let probing = self.b_inflight.keys().any(|(s, a)| self.cfg.agent(*s) == ag && block(&self.cfg, *a) == block(&self.cfg, b.address));
                            // behind a network (`agent_shift` set) a ProbeAck or Release of the agent may overtake its Acquire: the block may be held less than the Acquire assumed
                            let behind_network = self.cfg.agent_shift < 32;
                            if (from != have && !(behind_network && from > have)) && !probing {
                                self.v(Rule::AcquireFromState, format!("Acquire {} assumes the block is {from:?}, it is {have:?}", b.param));
                            }
                        }
                    }
                    _ => {}
                }
            }
            Chan::B => {
                if self.b_inflight.insert((b.source, b.address), (b.opcode, b.size)).is_some() {
                    self.v(Rule::BProbeInflight, format!("a Probe of source {} address {:#x} is already inflight", b.source, b.address));
                }
                self.stats.probes += 1;
            }
            Chan::C => match b.opcode {
                C_PROBE_ACK | C_PROBE_ACK_DATA | C_ACCESS_ACK | C_ACCESS_ACK_DATA | C_HINT_ACK => {
                    match self.b_inflight.remove(&(b.source, b.address)) {
                        None => self.v(Rule::ProbeAckMatch, format!("response opcode {} for source {} address {:#x} without a Probe", b.opcode, b.source, b.address)),
                        Some((req_op, req_size)) => {
                            let want: &[u8] = match req_op {
                                B_PROBE_BLOCK | B_PROBE_PERM => &[C_PROBE_ACK, C_PROBE_ACK_DATA],
                                A_PUT_FULL | A_PUT_PARTIAL => &[C_ACCESS_ACK],
                                A_ARITH | A_LOGIC | A_GET => &[C_ACCESS_ACK_DATA],
                                _ => &[C_HINT_ACK],
                            };
                            if !want.contains(&b.opcode) {
                                self.v(Rule::UpdateRespOpcode, format!("C opcode {} answers the B request opcode {}: expected one of {want:?}", b.opcode, req_op));
                            }
                            if b.size != req_size {
                                self.v(Rule::UpdateRespSize, format!("C size {} does not match the B request size {req_size}", b.size));
                            }
                        }
                    }
                    if matches!(b.opcode, C_PROBE_ACK | C_PROBE_ACK_DATA) {
                        self.transition(b);
                    }
                }
                _ => {
                    self.seq += 1;
                    if self.c_inflight.contains_key(&b.source) {
                        self.v(Rule::ReleaseInflight, format!("Release source {} is already inflight", b.source));
                    }
                    self.c_inflight.insert(b.source, Req { opcode: b.opcode, param: b.param, size: b.size, address: b.address, seq: self.seq });
                    self.stats.releases += 1;
                    self.transition(b);
                }
            },
            Chan::D => {
                if matches!(b.opcode, D_GRANT | D_GRANT_DATA) && self.grants.contains_key(&b.sink) {
                    self.v(Rule::SinkInflight, format!("Grant sink {} is already awaiting its GrantAck", b.sink));
                }
                if b.denied {
                    self.stats.denied += 1;
                }
                // response order statistics
                let seq = if b.opcode == D_RELEASE_ACK { self.c_inflight.get(&b.source).map(|r| r.seq) } else { self.a_inflight.get(&b.source).map(|r| r.seq) };
                if let Some(s) = seq {
                    if s < self.next_resp_seq {
                        self.stats.reordered += 1;
                    }
                    self.next_resp_seq = self.next_resp_seq.max(s);
                }
            }
            Chan::E => {
                if self.grants.remove(&b.sink).is_none() {
                    self.v(Rule::GrantAckMismatch, format!("GrantAck for sink {} that no Grant is waiting on", b.sink));
                }
            }
        }
    }

    /// Permission change of a ProbeAck / Release: the "from" state must be what the link has granted.
    fn transition(&mut self, b: &Beat) {
        let Some((from, to)) = Perm::shrink_or_report(b.param) else { return };
        let ag = self.cfg.agent(b.source);
        let have = self.perm_of_agent(ag, b.address);
        if from != have {
            self.v(Rule::PermTransition, format!("param {} reports the block as {from:?}, the link has it as {have:?}", b.param));
        }
        let key = (ag, block(&self.cfg, b.address));
        if to == Perm::N {
            self.perm.remove(&key);
        } else {
            self.perm.insert(key, to);
        }
    }

    /// Last beat of a message accepted.
    fn complete(&mut self, c: Chan, b: &Beat) {
        self.stats.messages[c.idx()] += 1;
        if c == Chan::D {
            if b.opcode == D_RELEASE_ACK {
                self.c_inflight.remove(&b.source);
            } else if let Some(r) = self.a_inflight.remove(&b.source)
                && matches!(b.opcode, D_GRANT | D_GRANT_DATA)
            {
                self.stats.grants += 1;
                self.grants.insert(b.sink, b.source);
                if !b.denied
                    && let Some(p) = Perm::cap(b.param)
                {
                    let key = (self.cfg.agent(b.source), block(&self.cfg, r.address));
                    if p == Perm::N {
                        self.perm.remove(&key);
                    } else {
                        self.perm.insert(key, p);
                    }
                }
            }
        }
    }
}
