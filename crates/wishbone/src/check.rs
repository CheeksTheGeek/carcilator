// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Wishbone B4 protocol checker: every rule of `docs/ref/wishbone/rules.md` as a named [`Rule`] with its citation.
//!
//! Feed one sample per clock edge to [`Checker::sample`]: the Master's and Slave's signal values present at that edge (what each
//! side's registers drove during the cycle that ends at the edge).
//!
//! Vocabulary. A *request* is a cycle with `CYC` and `STB`. In standard mode it is *accepted* (the beat completes) in the cycle where
//! it meets `ACK`, `ERR` or `RTY`; in pipelined mode it is accepted in the cycle where `STALL` is LOW, and answered later. A request
//! that is presented but not accepted is *held*: it must be presented unchanged until it is accepted.

use std::collections::VecDeque;
use std::fmt;

use crate::types::*;

/// One Wishbone rule. IDs, citations and statements are in `docs/ref/wishbone/rules.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    ResetNotNegated,
    StbWithoutCyc,
    CycDroppedEarly,
    StbDroppedEarly,
    RequestChange,
    MultipleTerm,
    TermWithoutStb,
    UnsupportedTerm,
    CycDropOutstanding,
    AckWithoutRequest,
    ReservedCti,
    ConstBurstBreak,
    IncBurstBreak,
    BurstNotEnded,
    BteChange,
    CycleTagChange,
    DataWidth,
    BteNeedsCti,
    XCycStb,
    XCtl,
    XTerm,
    XRdat,
    XStall,
    Timeout,
    OutstandingAtEnd,
    LockWithoutCyc,
    LockInterrupted,
    TermToNonOwner,
    RouteMismatch,
    GrantNotExclusive,
}

/// (rule, catalogue ID, citation)
const TABLE: &[(Rule, &str, &str)] = &[
    (Rule::ResetNotNegated, "RST-1", "B4 RULE 3.20, 3.00"),
    (Rule::StbWithoutCyc, "CYC-1", "B4 RULE 3.25"),
    (Rule::CycDroppedEarly, "CYC-2", "B4 RULE 3.25 (derived)"),
    (Rule::StbDroppedEarly, "STB-1", "B4 3.1.3.1, 3.1.3.2 (derived)"),
    (Rule::RequestChange, "STB-2", "B4 RULE 3.60 (derived)"),
    (Rule::MultipleTerm, "TM-1", "B4 RULE 3.45"),
    (Rule::TermWithoutStb, "TM-2", "B4 RULE 3.35, 3.50, 3.30, PERMISSION 4.15"),
    (Rule::UnsupportedTerm, "TM-3", "B4 RULE 3.40"),
    (Rule::CycDropOutstanding, "PIPE-1", "B4 3.1.3.2"),
    (Rule::AckWithoutRequest, "PIPE-2", "B4 3.1.3.2"),
    (Rule::ReservedCti, "CTI-1", "B4 Table 4-2, RULE 4.05, 4.10"),
    (Rule::ConstBurstBreak, "CTI-2", "B4 RULE 4.35"),
    (Rule::IncBurstBreak, "CTI-3", "B4 RULE 4.40"),
    (Rule::BurstNotEnded, "CTI-4", "B4 RULE 4.30"),
    (Rule::BteChange, "CTI-5", "B4 RULE 4.40"),
    (Rule::CycleTagChange, "TG-1", "B4 Table 3-1, RULE 3.70"),
    (Rule::DataWidth, "CF-1", "B4 RULE 3.90, 3.95, 3.100, 3.105, 3.1010"),
    (Rule::BteNeedsCti, "CF-2", "B4 RULE 4.20"),
    (Rule::XCycStb, "X-1", "B4 RULE 3.20, 3.25"),
    (Rule::XCtl, "X-2", "B4 RULE 3.60"),
    (Rule::XTerm, "X-3", "B4 RULE 3.35, 3.45"),
    (Rule::XRdat, "X-4", "B4 RULE 3.65"),
    (Rule::XStall, "X-5", "B4 RULE 3.57, 3.58"),
    (Rule::Timeout, "SYS-1", "hygiene"),
    (Rule::OutstandingAtEnd, "SYS-2", "hygiene"),
    (Rule::LockWithoutCyc, "LCK-1", "B4 2.2 LOCK_O, CYC_O (derived)"),
    (Rule::LockInterrupted, "ARB-1", "B4 2.2 LOCK_O, LOCK_I"),
    (Rule::TermToNonOwner, "ARB-2", "B4 8.2.3, 8.2.4 (derived)"),
    (Rule::RouteMismatch, "ARB-3", "B4 8.2.3, 8.2.4 (derived)"),
    (Rule::GrantNotExclusive, "ARB-4", "B4 8.2.3, 8.2.4"),
];

impl Rule {
    /// Every rule, in catalogue order.
    pub fn all() -> impl Iterator<Item = Rule> {
        TABLE.iter().map(|t| t.0)
    }
    /// The stable catalogue ID, e.g. `"CTI-2"`.
    pub fn id(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.1).unwrap_or("?")
    }
    /// The specification citation.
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
        write!(f, "WB {} {:?} ({}) at cycle {}: {}", self.rule.id(), self.rule, self.rule.cite(), self.cycle, self.msg)
    }
}

#[derive(Clone, Debug, Default)]
pub struct WbStats {
    pub samples: u64,
    pub writes: u64,
    pub reads: u64,
    pub errors: u64,
    pub retries: u64,
    /// cycles with a request presented and not accepted
    pub wait_cycles: u64,
    /// beats of CTI burst cycles
    pub burst_beats: u64,
    /// responses given while `STB` was LOW (anticipated acknowledges, registered feedback)
    pub anticipated: u64,
    /// most requests outstanding (pipelined)
    pub max_outstanding: u64,
}

/// One interconnect sample for [`Checker::sample_ic`]: the masters' drives, what each master sees back, what each slave sees, and the grant
/// of each slave as a bit mask over the masters (a shared bus has one owner: the same mask for every slave).
pub struct IcSample<'a> {
    pub masters: &'a [WbM],
    pub to_masters: &'a [WbS],
    pub slaves: &'a [WbM],
    pub grant: &'a [u32],
    /// shared bus (one master on the bus at a time) instead of a crossbar
    pub shared: bool,
}

pub struct Checker {
    cfg: WbCfg,
    pub violations: Vec<Violation>,
    pub stats: WbStats,
    cycle: u64,
    in_reset: bool,
    seen_reset: bool,
    reset_samples: u32,
    prev: Option<(WbM, WbS)>,
    /// previous sample's request was presented and not accepted
    held: bool,
    /// pipelined: requests accepted and not yet answered (direction of each)
    outq: VecDeque<bool>,
    /// the last accepted beat of a CTI burst that is still open
    last: Option<WbM>,
    stall: u32,
    cfg_checked: bool,
    /// per slave: the master that held a locked, started cycle at the previous interconnect sample
    ic_lock: Vec<Option<usize>>,
}

impl Checker {
    pub fn new(cfg: WbCfg) -> Self {
        Checker { cfg, violations: Vec::new(), stats: WbStats::default(), cycle: 0, in_reset: true, seen_reset: false, reset_samples: 0, prev: None, held: false, outq: VecDeque::new(), last: None, stall: 0, cfg_checked: false, ic_lock: Vec::new() }
    }

    pub fn cfg(&self) -> &WbCfg {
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

    /// End of test: a request or response still outstanding (SYS-2).
    pub fn finish(&mut self) {
        if self.held || !self.outq.is_empty() {
            self.v(Rule::OutstandingAtEnd, "a request is still outstanding at the end");
        }
    }

    fn clear(&mut self) {
        self.prev = None;
        self.held = false;
        self.outq.clear();
        self.last = None;
        self.stall = 0;
    }

    /// One clock edge of a multi-master interconnect (shared bus or crossbar), checked on a dedicated `Checker` instance (its cycle counter
    /// counts these samples). See [`IcSample`].
    pub fn sample_ic(&mut self, s: &IcSample<'_>) {
        self.cycle += 1;
        let n = s.masters.len();
        if self.ic_lock.len() != s.grant.len() {
            self.ic_lock = vec![None; s.grant.len()];
        }
        // ARB-4: one master per slave (and, on a shared bus, one master on the whole bus)
        for (j, &g) in s.grant.iter().enumerate() {
            if u64::from(g.count_ones()) > crate::lim("arb_one_master", 1) {
                self.v(Rule::GrantNotExclusive, format!("slave {j}: masters {g:#b} are granted at the same time"));
            }
        }
        if s.shared && s.grant.iter().any(|&g| g != s.grant[0]) {
            self.v(Rule::GrantNotExclusive, format!("shared bus: different masters granted to different slaves ({:?})", s.grant));
        }
        for (j, sl) in s.slaves.iter().enumerate() {
            let owner = (0..n).find(|&i| s.grant[j] >> i & 1 != 0);
            // ARB-3: a request reaches a slave only from its granted master, unchanged
            if sl.cyc {
                match owner {
                    None => self.v(Rule::RouteMismatch, format!("slave {j} sees CYC without a granted master")),
                    Some(o) => {
                        let m = &s.masters[o];
                        if sl.stb && (!m.cyc || !m.stb || sl.we != m.we || sl.adr != m.adr || sl.sel != m.sel || (sl.we && sl.dat != m.dat)) {
                            self.v(Rule::RouteMismatch, format!("slave {j}: request differs from granted master {o}'s (adr {:#x} vs {:#x}, we {} vs {})", sl.adr, m.adr, sl.we, m.we));
                        }
                    }
                }
            }
            // ARB-1: a locked cycle that has started keeps its grant until LOCK or CYC is negated
            if let Some(o) = self.ic_lock[j]
                && s.masters[o].cyc
                && s.masters[o].lock
                && owner != Some(o)
            {
                self.v(Rule::LockInterrupted, format!("slave {j}: master {o} holds LOCK_O in its cycle but the grant moved to {owner:?}"));
            }
            self.ic_lock[j] = owner.filter(|&o| s.masters[o].cyc && s.masters[o].lock && s.masters[o].stb);
        }
        // ARB-2: a termination reaches only a granted master
        for i in 0..n {
            let granted = s.grant.iter().any(|g| g >> i & 1 != 0);
            if s.to_masters[i].term() && s.masters[i].cyc && !granted {
                self.v(Rule::TermToNonOwner, format!("master {i} receives ACK/ERR/RTY without a grant"));
            }
        }
    }

    /// One clock edge. `rst` is `RST_I` as sampled (HIGH = reset).
    pub fn sample(&mut self, rst: bool, m: &WbM, s: &WbS, x: &WbXf) {
        amba::trace::note(&(rst, m, s));
        self.cycle += 1;
        self.stats.samples += 1;
        if !self.cfg_checked {
            self.cfg_checked = true;
            if !matches!(self.cfg.data_bytes, 1 | 2 | 4 | 8) {
                self.v(Rule::DataWidth, format!("data width is {} bits, must be 8, 16, 32 or 64", self.cfg.data_bytes * 8));
            }
        }
        if rst {
            // the first reset sample shows the drive of the cycle before the reset edge; later ones must show negated outputs
            if u64::from(self.reset_samples) >= crate::lim("reset_first_sample", 1) && (m.cyc || m.stb) {
                self.v(Rule::ResetNotNegated, "CYC_O or STB_O asserted while RST_I is asserted");
            }
            self.reset_samples += 1;
            self.in_reset = true;
            self.seen_reset = true;
            self.clear();
            return;
        }
        if self.in_reset && self.seen_reset && (m.cyc || m.stb) {
            self.v(Rule::ResetNotNegated, "CYC_O or STB_O asserted at the first edge after reset");
        }
        self.in_reset = false;
        self.reset_samples = 0;
        if m.lock && !m.cyc {
            self.v(Rule::LockWithoutCyc, "LOCK_O asserted while CYC_O is negated");
        }
        let pipelined = self.cfg.pipelined;
        let (cyc, stb) = (m.cyc, m.stb);
        let req = cyc && stb;
        let term = s.term();
        if x.cyc || x.stb {
            self.v(Rule::XCycStb, "CYC_O or STB_O is X/Z");
        }
        if req && x.ctl || (req && m.we && x.wdat) {
            self.v(Rule::XCtl, "ADR / WE / SEL / CTI / BTE / tag / write data is X/Z while STB_O is asserted");
        }
        if cyc && x.term {
            self.v(Rule::XTerm, "ACK / ERR / RTY is X/Z while CYC_O is asserted");
        }
        if pipelined && req && x.stall {
            self.v(Rule::XStall, "STALL_I is X/Z while a request is presented");
        }
        if stb && !cyc {
            self.v(Rule::StbWithoutCyc, "STB_O asserted without CYC_O");
        }
        if u32::from(s.ack) + u32::from(s.err) + u32::from(s.rty) > crate::lim("one_term", 1) as u32 {
            self.v(Rule::MultipleTerm, format!("more than one of ACK/ERR/RTY asserted (ack={} err={} rty={})", s.ack, s.err, s.rty));
        }
        if (s.err && !self.cfg.err) || (s.rty && !self.cfg.rty) {
            self.v(Rule::UnsupportedTerm, "ERR or RTY asserted on an interface without it");
        }
        if m.bte != 0 && !self.cfg.cti && req {
            self.v(Rule::BteNeedsCti, "BTE without CTI");
        }
        // acceptance and termination of this cycle
        let acc = if pipelined { req && !s.stall } else { req && term };
        if let Some((pm, _)) = self.prev.clone() {
            if pm.cyc && !cyc {
                if pipelined && !self.outq.is_empty() {
                    self.v(Rule::CycDropOutstanding, format!("CYC_O negated with {} request(s) unanswered", self.outq.len()));
                }
                if self.last.is_some() {
                    self.v(Rule::BurstNotEnded, "CYC_O negated inside a CTI burst (no End-of-Burst beat)");
                }
                self.outq.clear();
                self.last = None;
            }
            if pm.cyc && cyc && pm.tgc != m.tgc {
                self.v(Rule::CycleTagChange, "TGC_O changed during the cycle");
            }
            if self.held {
                if !cyc {
                    self.v(Rule::CycDroppedEarly, "CYC_O negated while a request was not yet accepted");
                } else if !stb {
                    self.v(Rule::StbDroppedEarly, "STB_O negated while a request was not yet accepted");
                } else {
                    let mut ch = Vec::new();
                    if pm.adr != m.adr || pm.tga != m.tga {
                        ch.push("ADR/TGA");
                    }
                    if pm.we != m.we {
                        ch.push("WE");
                    }
                    if pm.sel != m.sel {
                        ch.push("SEL");
                    }
                    if m.we && (pm.dat != m.dat || pm.tgd != m.tgd) {
                        ch.push("DAT/TGD");
                    }
                    if self.cfg.cti && (pm.cti != m.cti || pm.bte != m.bte) {
                        ch.push("CTI/BTE");
                    }
                    if !ch.is_empty() {
                        self.v(Rule::RequestChange, format!("{} changed before the request was accepted", ch.join(", ")));
                    }
                }
            }
        }
        // burst sequencing: the first cycle of a new request against the last accepted burst beat
        if self.cfg.cti && req {
            if (crate::lim("cti_res_lo", 3)..=crate::lim("cti_res_hi", 6)).contains(&u64::from(m.cti)) {
                self.v(Rule::ReservedCti, format!("CTI_O = {:#05b} is reserved", m.cti));
            }
            if !self.held && let Some(l) = self.last.clone() {
                let ok_type = if l.cti == CTI_CONST { matches!(m.cti, CTI_CONST | CTI_EOB) } else { matches!(m.cti, CTI_INC | CTI_EOB) };
                if !ok_type {
                    self.v(Rule::BurstNotEnded, format!("burst of CTI {} continues with CTI {} (End-of-Burst required)", l.cti, m.cti));
                }
                if l.cti == CTI_CONST {
                    if m.we != l.we || m.sel != l.sel || m.adr != l.adr {
                        self.v(Rule::ConstBurstBreak, format!("constant address burst continues with a different WE/SEL/ADR ({:#x} -> {:#x})", l.adr, m.adr));
                    }
                } else {
                    if m.we != l.we || m.sel != l.sel || m.adr != next_adr(l.adr, l.bte) {
                        self.v(Rule::IncBurstBreak, format!("incrementing burst: ADR {:#x} after {:#x} (BTE {}), expected {:#x}", m.adr, l.adr, l.bte, next_adr(l.adr, l.bte)));
                    }
                    if m.cti == CTI_INC && m.bte != l.bte {
                        self.v(Rule::BteChange, "BTE_O changed inside an incrementing burst");
                    }
                }
            }
        }
        // responses
        if pipelined {
            let n = self.outq.len() as u64 + u64::from(acc);
            if term && n == 0 {
                self.v(Rule::AckWithoutRequest, "a response with no request outstanding");
            }
            if acc {
                self.outq.push_back(m.we);
                self.stats.max_outstanding = self.stats.max_outstanding.max(self.outq.len() as u64);
            }
            if term && let Some(w) = self.outq.pop_front() {
                self.finish_xfer(w, s, x);
            }
            if s.err || s.rty {
                self.outq.clear();
                self.last = None;
            }
        } else {
            if term && !req {
                let anticipated = self.cfg.cti && cyc && self.last.is_some();
                if anticipated {
                    self.stats.anticipated += 1;
                } else {
                    self.v(Rule::TermWithoutStb, "ACK / ERR / RTY asserted without CYC_I and STB_I");
                }
            }
            if acc {
                self.finish_xfer(m.we, s, x);
            }
        }
        if acc && self.cfg.cti {
            if matches!(m.cti, CTI_CONST | CTI_INC) && !(s.err || s.rty) {
                self.last = Some(m.clone());
                self.stats.burst_beats += 1;
            } else {
                if m.cti == CTI_EOB {
                    self.stats.burst_beats += 1;
                }
                self.last = None;
            }
        }
        if s.err || s.rty {
            self.last = None;
        }
        self.held = req && !acc && !(s.err || s.rty);
        if self.held {
            self.stats.wait_cycles += 1;
        }
        let busy = self.held || (pipelined && !self.outq.is_empty());
        if busy && !(acc || term) {
            self.stall += 1;
            if self.cfg.timeout > 0 && u64::from(self.stall) == crate::lim("timeout", u64::from(self.cfg.timeout)) + 1 {
                self.v(Rule::Timeout, format!("no progress for {} cycles", self.cfg.timeout));
            }
        } else {
            self.stall = 0;
        }
        self.prev = Some((m.clone(), s.clone()));
    }

    fn finish_xfer(&mut self, we: bool, s: &WbS, x: &WbXf) {
        if s.err {
            self.stats.errors += 1;
        } else if s.rty {
            self.stats.retries += 1;
        } else if we {
            self.stats.writes += 1;
        } else {
            self.stats.reads += 1;
            if x.rdat {
                self.v(Rule::XRdat, "DAT_I is X/Z at the end of a read");
            }
        }
    }
}
