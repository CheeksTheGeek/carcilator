// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The AXI protocol checker: every normative rule of `docs/ref/axi/rules.md` as a named [`Rule`] with its citation.
//!
//! Feed one sample per clock edge to [`Checker::sample`]: the Manager's and Subordinate's signal values present at that edge
//! (what each side's registers drove during the cycle that ends at the edge). Evaluation points:
//!
//! * reset, stability, X/Z and VALID-dependency rules run on every sample (rules about a VALID, such as `BVALID` before
//!   `WLAST`, are judged against the handshakes of *earlier* edges: a response cannot depend combinationally on the request
//!   it answers);
//! * request rules run when an AW or AR handshake completes;
//! * write data is buffered until its address is known (data may lead the address) and checked against the address then;
//! * response rules run on the cycle the response VALID is seen (B, R) and at the handshake.
//!
//! The checker is passive and direction agnostic: a violation by either side is reported alike.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use crate::addr::{self, Atop, atomic_read_beats, decode_atop};
use crate::types::*;

/// One protocol rule. IDs, protocol applicability and sources are in `docs/ref/axi/rules.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    ValidLowInReset,
    ValidAfterResetEdge,
    ValidDrop,
    PayloadStable,
    XValid,
    XReady,
    XPayload,
    XData,
    BurstReserved,
    SizeExceedsBus,
    WrapLen,
    WrapAlign,
    Axi3LenField,
    FixedLen,
    Cross4K,
    Axi3LockReserved,
    CacheReserved,
    CacheAxi3Alloc,
    RegionPer4K,
    ExclAlign,
    ExclPow2,
    ExclMax128,
    ExclLen16,
    ExclWriteBeforeReadDone,
    BExokayNonExcl,
    RExokayNonExcl,
    RExclMix,
    LockedIdMismatch,
    LockedStartOutstanding,
    WlastMismatch,
    WstrbLanes,
    WidMismatch,
    WriteInterleave,
    WriteDataNoAddr,
    BBeforeWlast,
    BBeforeAw,
    BUnexpected,
    RUnexpected,
    RLastMismatch,
    RBeforeAr,
    RInterleaveDisabled,
    AtopReserved,
    AtopSize,
    AtopAlign,
    AtopBurst,
    AtopLenSize,
    AtopStrb,
    AtopIdNonAtomic,
    AtopIdDup,
    AtopLock,
    AtopReadBeats,
    UnqOutstanding,
    UnqReuse,
    UnqRespMismatch,
    LiteLen,
    LiteSize,
    LiteLock,
    LiteCache,
    LiteExokay,
    LiteId,
    LiteWidth,
    Timeout,
    OutstandingAtEnd,
}

/// (rule, catalogue ID, citation)
const TABLE: &[(Rule, &str, &str)] = &[
    (Rule::ValidLowInReset, "RST-1", "H A3.1.2"),
    (Rule::ValidAfterResetEdge, "RST-2", "H A3.1.2 Fig A3-1"),
    (Rule::ValidDrop, "HS-1", "H A3.2.1, A3.2.2; L A2.3"),
    (Rule::PayloadStable, "HS-2", "H A3.2.1; L A2.3"),
    (Rule::XValid, "HS-3", "hygiene"),
    (Rule::XReady, "HS-4", "hygiene"),
    (Rule::XPayload, "HS-5", "hygiene"),
    (Rule::XData, "HS-6", "hygiene"),
    (Rule::BurstReserved, "REQ-1", "H Table A3-3; L Table A3.9"),
    (Rule::SizeExceedsBus, "REQ-2", "H A3.4.1; L A3.1.1"),
    (Rule::WrapLen, "REQ-3", "H A3.4.1; L A3.1.2, A3.1.4"),
    (Rule::WrapAlign, "REQ-4", "H A3.4.1; L A3.1.4"),
    (Rule::Axi3LenField, "REQ-5", "H A3.4.1"),
    (Rule::FixedLen, "REQ-6", "H A3.4.1; L A3.1.2"),
    (Rule::Cross4K, "REQ-7", "H A3.4.1; L A3.1, A3.1.3"),
    (Rule::Axi3LockReserved, "REQ-8", "H Table A7-1"),
    (Rule::CacheReserved, "REQ-9", "H A4.4, Table A4-5"),
    (Rule::CacheAxi3Alloc, "REQ-10", "H A4.2"),
    (Rule::RegionPer4K, "REQ-11", "H A8.2.1"),
    (Rule::ExclAlign, "EX-1", "H A7.2.4; L A6.3.3"),
    (Rule::ExclPow2, "EX-2", "H A7.2.4; L A6.3.3"),
    (Rule::ExclMax128, "EX-3", "H A7.2.4; L A6.3.3"),
    (Rule::ExclLen16, "EX-4", "H A7.2.4; L A6.3.3"),
    (Rule::ExclWriteBeforeReadDone, "EX-5", "H A7.2.2; L A6.3.2"),
    (Rule::BExokayNonExcl, "EX-6", "H A3.4.5, A7.2.5"),
    (Rule::RExokayNonExcl, "EX-7", "H A3.4.5, A7.2.5"),
    (Rule::RExclMix, "EX-8", "H A7.2.5; L A6.3.4"),
    (Rule::LockedIdMismatch, "LK-1", "H A7.3"),
    (Rule::LockedStartOutstanding, "LK-2", "H A7.3"),
    (Rule::WlastMismatch, "W-1", "H A3.2.2, A3.4.1"),
    (Rule::WstrbLanes, "W-2", "H A3.4.4; L A3.2.1"),
    (Rule::WidMismatch, "W-3", "H Table A5-1; E A5.3"),
    (Rule::WriteInterleave, "W-4", "E A5.3.3"),
    (Rule::WriteDataNoAddr, "W-5", "H A3.3"),
    (Rule::BBeforeWlast, "B-1", "H A3.3.1"),
    (Rule::BBeforeAw, "B-2", "H A3.3.1, A3.3.2"),
    (Rule::BUnexpected, "B-3", "H A5.2; L A5.5"),
    (Rule::RUnexpected, "R-1", "H A5.2.1; L A5.6"),
    (Rule::RLastMismatch, "R-2", "H A3.2.2, A3.4.1"),
    (Rule::RBeforeAr, "R-3", "H A3.3.1"),
    (Rule::RInterleaveDisabled, "R-4", "H E1.12; L A5.6.1"),
    (Rule::AtopReserved, "AT-1", "H Table E1-2; L A6.4.6"),
    (Rule::AtopSize, "AT-2", "H E1.1.3; L A6.4.3"),
    (Rule::AtopAlign, "AT-3", "H E1.1.3; L A6.4.3"),
    (Rule::AtopBurst, "AT-4", "H E1.1.3; L A6.4.3"),
    (Rule::AtopLenSize, "AT-5", "H E1.1.3; L A6.4.3"),
    (Rule::AtopStrb, "AT-6", "H E1.1.3; L A6.4.3"),
    (Rule::AtopIdNonAtomic, "AT-7", "H E1.1.4; L A6.4.4"),
    (Rule::AtopIdDup, "AT-8", "H E1.1.4; L A6.4.4"),
    (Rule::AtopLock, "AT-9", "H E1.1.5; L A6.4.5"),
    (Rule::AtopReadBeats, "AT-10", "H E1.1.7, E1.1.8; L A6.4.7"),
    (Rule::UnqOutstanding, "UQ-1", "H E1.13; L A5.2"),
    (Rule::UnqReuse, "UQ-2", "H E1.13; L A5.2"),
    (Rule::UnqRespMismatch, "UQ-3", "H E1.13; L A5.2"),
    (Rule::LiteLen, "LT-1", "H B1.1; C2.1"),
    (Rule::LiteSize, "LT-2", "H B1.1.1, B1.1.2"),
    (Rule::LiteLock, "LT-3", "H B1.1.1"),
    (Rule::LiteCache, "LT-4", "H B1.1.1"),
    (Rule::LiteExokay, "LT-5", "H B1.1.1; C2.1"),
    (Rule::LiteId, "LT-6", "H B1.1.4"),
    (Rule::LiteWidth, "LT-7", "H B1.1.2"),
    (Rule::Timeout, "SYS-1", "hygiene"),
    (Rule::OutstandingAtEnd, "SYS-2", "hygiene"),
];

impl Rule {
    /// Every rule, in catalogue order.
    pub fn all() -> impl Iterator<Item = Rule> {
        TABLE.iter().map(|t| t.0)
    }
    /// The stable catalogue ID (`docs/ref/axi/rules.md`), e.g. `"REQ-7"`.
    pub fn id(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.1).unwrap_or("?")
    }
    /// The specification citation (`H` = IHI0022 H.c, `L` = Issue L, `E` = Issue E).
    pub fn cite(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.2).unwrap_or("?")
    }
}

/// One reported violation.
#[derive(Clone, Debug)]
pub struct Violation {
    /// Sample number (1-based) at which it was detected.
    pub cycle: u64,
    pub rule: Rule,
    pub chan: Option<Chan>,
    pub msg: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AXI {} {:?} ({}) at cycle {}", self.rule.id(), self.rule, self.rule.cite(), self.cycle)?;
        if let Some(c) = self.chan {
            write!(f, " on {c:?}")?;
        }
        write!(f, ": {}", self.msg)
    }
}

/// Handshake and stall counters (positive tests assert backpressure was exercised in both directions).
#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub hs: [u64; 5],
    /// cycles with VALID and not READY
    pub valid_stall: [u64; 5],
    /// cycles with READY and not VALID
    pub ready_idle: [u64; 5],
    /// cycles with VALID low in the middle of nothing: used to show VALID gaps (idle cycles between handshakes of one channel)
    pub idle: [u64; 5],
    pub samples: u64,
}

struct Wt {
    req: Req,
    atop: Atop,
    excl: bool,
    total: u32,
    got: u32,
    lanes: Vec<(usize, usize)>,
    wlast_cycle: Option<u64>,
}

struct Rt {
    req: Req,
    excl: bool,
    atomic: bool,
    expected: u32,
    beats: u32,
    saw_okay: bool,
    saw_exokay: bool,
}

#[derive(Clone)]
struct PendW {
    beat: WBeat,
    cycle: u64,
}

pub struct Checker {
    cfg: Cfg,
    pub violations: Vec<Violation>,
    pub stats: Stats,
    cycle: u64,
    in_reset: bool,
    seen_reset: bool,
    prev: Option<(MgrSig, SubSig)>,
    writes: Vec<Wt>,
    reads: Vec<Rt>,
    wpend: VecDeque<PendW>,
    regions: BTreeMap<u64, u8>,
    lock_seq: Option<u32>,
    lite_id: Option<u32>,
    r_open: Option<u32>,
    stall: [u32; 5],
    quiet: u32,
    cfg_checked: bool,
}

fn pow2(x: u64) -> bool {
    x != 0 && x & (x - 1) == 0
}

impl Checker {
    pub fn new(cfg: Cfg) -> Self {
        Checker {
            cfg,
            violations: Vec::new(),
            stats: Stats::default(),
            cycle: 0,
            in_reset: true,
            seen_reset: false,
            prev: None,
            writes: Vec::new(),
            reads: Vec::new(),
            wpend: VecDeque::new(),
            regions: BTreeMap::new(),
            lock_seq: None,
            lite_id: None,
            r_open: None,
            stall: [0; 5],
            quiet: 0,
            cfg_checked: false,
        }
    }

    pub fn cfg(&self) -> &Cfg {
        &self.cfg
    }

    #[cfg_attr(feature = "mutation", track_caller)]
    fn v(&mut self, rule: Rule, chan: Option<Chan>, msg: impl Into<String>) {
        #[cfg(feature = "mutation")]
        if busmut::off(file!(), &rule, std::panic::Location::caller()) {
            return;
        }
        self.violations.push(Violation { cycle: self.cycle, rule, chan, msg: msg.into() });
    }

    /// True if any violation of `rule` was recorded.
    pub fn fired(&self, rule: Rule) -> bool {
        self.violations.iter().any(|v| v.rule == rule)
    }

    /// Transactions or write data still outstanding.
    pub fn outstanding(&self) -> usize {
        self.writes.len() + self.reads.len() + self.wpend.len()
    }

    /// End of test: report what is still outstanding (W-5, SYS-2).
    pub fn finish(&mut self) {
        if !self.wpend.is_empty() {
            let n = self.wpend.len();
            self.v(Rule::WriteDataNoAddr, Some(Chan::W), format!("{n} write data beat(s) never matched to an address"));
        }
        if !self.writes.is_empty() || !self.reads.is_empty() {
            let (w, r) = (self.writes.len(), self.reads.len());
            self.v(Rule::OutstandingAtEnd, None, format!("{w} write(s) and {r} read(s) outstanding at the end"));
        }
    }

    fn chan_idx(c: Chan) -> usize {
        c as usize
    }

    /// One clock edge. `reset_n` is `ARESETn` as sampled; `x` flags X/Z on the signals (all false in a two-state simulation).
    pub fn sample(&mut self, reset_n: bool, m: &MgrSig, s: &SubSig, x: &Xf) {
        crate::trace::note(&(reset_n, m, s));
        self.cycle += 1;
        self.stats.samples += 1;
        if !self.cfg_checked {
            self.cfg_checked = true;
            if self.cfg.proto == Proto::Axi4Lite && !matches!(self.cfg.data_bytes, 4 | 8) {
                let n = self.cfg.data_bytes * 8;
                self.v(Rule::LiteWidth, None, format!("AXI4-Lite data width is {n} bits, must be 32 or 64"));
            }
        }
        let valids = [m.awvalid, m.wvalid, s.bvalid, m.arvalid, s.rvalid];
        if !reset_n {
            for c in Chan::ALL {
                if valids[Self::chan_idx(c)] {
                    self.v(Rule::ValidLowInReset, Some(c), "VALID high while ARESETn is low");
                }
            }
            self.in_reset = true;
            self.seen_reset = true;
            self.writes.clear();
            self.reads.clear();
            self.wpend.clear();
            self.lock_seq = None;
            self.r_open = None;
            self.prev = None;
            self.stall = [0; 5];
            self.quiet = 0;
            return;
        }
        if self.in_reset {
            self.in_reset = false;
            if self.seen_reset {
                for c in Chan::ALL {
                    if valids[Self::chan_idx(c)] {
                        self.v(Rule::ValidAfterResetEdge, Some(c), "VALID high at the first edge sampling ARESETn high");
                    }
                }
            }
        }
        self.x_checks(m, s, x);
        self.stability(m, s);
        self.counters(m, s);
        self.pre_state_response_checks(m, s);
        // handshakes of this edge
        let aw_hs = m.awvalid && s.awready;
        let w_hs = m.wvalid && s.wready;
        let b_hs = s.bvalid && m.bready;
        let ar_hs = m.arvalid && s.arready;
        let r_hs = s.rvalid && m.rready;
        let mut activity = false;
        if aw_hs {
            activity = true;
            self.on_request(&m.aw, true);
        }
        if ar_hs {
            activity = true;
            self.on_request(&m.ar, false);
        }
        if w_hs {
            activity = true;
            self.wpend.push_back(PendW { beat: m.w.clone(), cycle: self.cycle });
        }
        self.bind_write_data();
        if b_hs {
            activity = true;
            self.on_b(&s.b);
        }
        if r_hs {
            activity = true;
            self.on_r(&s.r);
        }
        self.watchdog(m, s, activity);
        self.prev = Some((m.clone(), s.clone()));
    }

    fn x_checks(&mut self, m: &MgrSig, s: &SubSig, x: &Xf) {
        let valids = [m.awvalid, m.wvalid, s.bvalid, m.arvalid, s.rvalid];
        for c in Chan::ALL {
            let xc = match c {
                Chan::Aw => x.aw,
                Chan::W => x.w,
                Chan::B => x.b,
                Chan::Ar => x.ar,
                Chan::R => x.r,
            };
            let valid = valids[Self::chan_idx(c)];
            if xc.valid {
                self.v(Rule::XValid, Some(c), "VALID is X/Z");
            }
            if valid && xc.ready {
                self.v(Rule::XReady, Some(c), "READY is X/Z while VALID is high");
            }
            if valid && xc.ctl {
                self.v(Rule::XPayload, Some(c), "control payload is X/Z while VALID is high");
            }
            if valid && xc.data {
                self.v(Rule::XData, Some(c), "active data byte is X/Z while VALID is high");
            }
        }
    }

    fn stability(&mut self, m: &MgrSig, s: &SubSig) {
        let Some((pm, ps)) = self.prev.clone() else { return };
        let chk = |this: &mut Self, c: Chan, pv: bool, pr: bool, cv: bool, same: bool| {
            if pv && !pr {
                if !cv {
                    this.v(Rule::ValidDrop, Some(c), "VALID deasserted before READY");
                } else if !same {
                    this.v(Rule::PayloadStable, Some(c), "payload changed while VALID was waiting for READY");
                }
            }
        };
        chk(self, Chan::Aw, pm.awvalid, ps.awready, m.awvalid, pm.aw == m.aw);
        chk(self, Chan::W, pm.wvalid, ps.wready, m.wvalid, pm.w == m.w);
        chk(self, Chan::B, ps.bvalid, pm.bready, s.bvalid, ps.b == s.b);
        chk(self, Chan::Ar, pm.arvalid, ps.arready, m.arvalid, pm.ar == m.ar);
        chk(self, Chan::R, ps.rvalid, pm.rready, s.rvalid, ps.r == s.r);
    }

    fn counters(&mut self, m: &MgrSig, s: &SubSig) {
        let pairs = [(m.awvalid, s.awready), (m.wvalid, s.wready), (s.bvalid, m.bready), (m.arvalid, s.arready), (s.rvalid, m.rready)];
        for (i, (v, r)) in pairs.into_iter().enumerate() {
            if v && r {
                self.stats.hs[i] += 1;
            }
            if v && !r {
                self.stats.valid_stall[i] += 1;
            }
            if r && !v {
                self.stats.ready_idle[i] += 1;
            }
            if !v {
                self.stats.idle[i] += 1;
            }
        }
    }

    fn watchdog(&mut self, m: &MgrSig, s: &SubSig, activity: bool) {
        let t = self.cfg.timeout;
        if t == 0 {
            return;
        }
        let pairs = [(m.awvalid, s.awready), (m.wvalid, s.wready), (s.bvalid, m.bready), (m.arvalid, s.arready), (s.rvalid, m.rready)];
        for (i, (v, r)) in pairs.into_iter().enumerate() {
            if v && !r {
                self.stall[i] += 1;
                if u64::from(self.stall[i]) == crate::lim("axi_timeout_chan", u64::from(t)) {
                    self.v(Rule::Timeout, Some(Chan::ALL[i]), format!("VALID waited {t} cycles for READY"));
                }
            } else {
                self.stall[i] = 0;
            }
        }
        if activity || self.outstanding() == 0 {
            self.quiet = 0;
        } else {
            self.quiet += 1;
            if u64::from(self.quiet) == crate::lim("axi_timeout_quiet", u64::from(t)) {
                self.v(Rule::Timeout, None, format!("{} transaction(s)/beat(s) outstanding with no handshake for {t} cycles", self.outstanding()));
            }
        }
    }

    // ---- response VALID checks against the state before this edge

    fn pre_state_response_checks(&mut self, m: &MgrSig, s: &SubSig) {
        if s.bvalid {
            let b = &s.b;
            let pos = self.writes.iter().position(|w| w.req.id == b.id);
            match pos {
                None => {
                    let complete_waiting = self.wpend.iter().any(|p| p.beat.last);
                    if complete_waiting {
                        if self.cfg.proto.axi4plus() {
                            self.v(Rule::BBeforeAw, Some(Chan::B), format!("BVALID id {} before its write address handshake", b.id));
                        }
                    } else {
                        self.v(Rule::BUnexpected, Some(Chan::B), format!("BVALID id {} with no outstanding write", b.id));
                    }
                }
                Some(i) => {
                    let ok = self.writes[i].wlast_cycle.is_some_and(|c| c < self.cycle);
                    if !ok {
                        self.v(Rule::BBeforeWlast, Some(Chan::B), format!("BVALID id {} before the last write data beat was accepted", b.id));
                    }
                    let (excl, unq) = (self.writes[i].excl, self.writes[i].req.idunq);
                    if b.resp == EXOKAY && !excl {
                        self.v(Rule::BExokayNonExcl, Some(Chan::B), "EXOKAY for a write that is not exclusive");
                    }
                    if self.cfg.unique_id && b.idunq != unq {
                        self.v(Rule::UnqRespMismatch, Some(Chan::B), format!("BIDUNQ {} but AWIDUNQ was {}", b.idunq, unq));
                    }
                }
            }
            if b.resp == EXOKAY && self.cfg.proto.lite() {
                self.v(Rule::LiteExokay, Some(Chan::B), "EXOKAY on a Lite interface");
            }
        }
        if s.rvalid {
            let r = &s.r;
            let pos = self.reads.iter().position(|t| t.req.id == r.id);
            match pos {
                None => {
                    let same_edge = (m.arvalid && s.arready && m.ar.id == r.id) || (m.awvalid && s.awready && m.aw.id == r.id && decode_atop(m.aw.atop).has_read());
                    if same_edge {
                        self.v(Rule::RBeforeAr, Some(Chan::R), format!("RVALID id {} at the edge of its request handshake", r.id));
                    } else {
                        self.v(Rule::RUnexpected, Some(Chan::R), format!("RVALID id {} with no outstanding read", r.id));
                    }
                }
                Some(i) => {
                    let (excl, unq) = (self.reads[i].excl, self.reads[i].req.idunq);
                    if r.resp == EXOKAY && !excl {
                        self.v(Rule::RExokayNonExcl, Some(Chan::R), "EXOKAY for a read that is not exclusive");
                    }
                    if self.cfg.unique_id && r.idunq != unq {
                        self.v(Rule::UnqRespMismatch, Some(Chan::R), format!("RIDUNQ {} but ARIDUNQ was {}", r.idunq, unq));
                    }
                }
            }
            if r.resp == EXOKAY && self.cfg.proto.lite() {
                self.v(Rule::LiteExokay, Some(Chan::R), "EXOKAY on a Lite interface");
            }
            if !self.cfg.read_interleave && self.r_open.is_some_and(|id| id != r.id) {
                self.v(Rule::RInterleaveDisabled, Some(Chan::R), format!("read burst id {:?} interleaved with id {}", self.r_open, r.id));
            }
        }
    }

    // ---- requests

    fn on_request(&mut self, r: &Req, write: bool) {
        let chan = if write { Chan::Aw } else { Chan::Ar };
        let atop = if write && self.cfg.atomics && !self.cfg.proto.lite() { decode_atop(r.atop) } else { Atop::None };
        let excl = !self.cfg.proto.lite() && if self.cfg.proto == Proto::Axi3 { r.lock == 1 } else { r.lock & 1 != 0 };
        self.request_rules(r, chan, atop, excl);
        self.id_rules(r, chan, atop);
        if write {
            let lanes = if atop.is_atomic() {
                (1..=r.beats()).map(|n| addr::atomic_window(r, n, self.cfg.data_bytes)).collect()
            } else if self.cfg.proto.lite() {
                vec![(0, self.cfg.data_bytes - 1)]
            } else {
                addr::req_lanes(r, self.cfg.data_bytes)
            };
            self.writes.push(Wt { req: r.clone(), atop, excl, total: r.beats(), got: 0, lanes, wlast_cycle: None });
            if atop.has_read() {
                let expected = atomic_read_beats(atop, r);
                self.reads.push(Rt { req: r.clone(), excl: false, atomic: true, expected, beats: 0, saw_okay: false, saw_exokay: false });
            }
        } else {
            self.reads.push(Rt { req: r.clone(), excl, atomic: false, expected: r.beats(), beats: 0, saw_okay: false, saw_exokay: false });
        }
    }

    fn request_rules(&mut self, r: &Req, chan: Chan, atop: Atop, excl: bool) {
        let cfg = self.cfg.clone();
        let nb = addr::nbytes(r.size);
        let beats = r.beats();
        let total = nb * u64::from(beats);
        if cfg.proto.lite() {
            if r.len != 0 {
                self.v(Rule::LiteLen, Some(chan), format!("AxLEN {} in a Lite interface", r.len));
            }
            if cfg.proto == Proto::Axi4Lite && r.size != cfg.full_size() {
                self.v(Rule::LiteSize, Some(chan), format!("AxSIZE {} is not the bus width", r.size));
            }
            if cfg.proto == Proto::Axi5Lite && nb > crate::lim("axi_size_bus_lite", cfg.data_bytes as u64) {
                self.v(Rule::SizeExceedsBus, Some(chan), format!("AxSIZE {} wider than the bus", r.size));
            }
            if r.lock != 0 {
                self.v(Rule::LiteLock, Some(chan), "AxLOCK set in a Lite interface");
            }
            if cfg.proto == Proto::Axi4Lite && r.cache != 0 {
                self.v(Rule::LiteCache, Some(chan), format!("AxCACHE {:#x} in AXI4-Lite", r.cache));
            }
            if cfg.proto == Proto::Axi4Lite {
                match self.lite_id {
                    None => self.lite_id = Some(r.id),
                    Some(id) if id != r.id => self.v(Rule::LiteId, Some(chan), format!("AXI4-Lite ID {} differs from the fixed ID {id}", r.id)),
                    _ => {}
                }
            }
            return;
        }
        if r.burst == 3 {
            self.v(Rule::BurstReserved, Some(chan), "AxBURST is the reserved 0b11");
        }
        if nb > crate::lim("axi_size_bus", cfg.data_bytes as u64) {
            self.v(Rule::SizeExceedsBus, Some(chan), format!("{nb} bytes per beat on a {}-byte bus", cfg.data_bytes));
        }
        let compare = atop == Atop::Compare;
        if cfg.proto == Proto::Axi3 {
            if r.len >> crate::lim("axi3_len_shift", 4) != 0 {
                self.v(Rule::Axi3LenField, Some(chan), format!("AxLEN {:#x} has bits [7:4] set in AXI3", r.len));
            }
        } else if r.burst == FIXED && u64::from(beats) > crate::lim("axi_fixed_len", 16) {
            self.v(Rule::FixedLen, Some(chan), format!("FIXED burst of {beats} beats"));
        }
        if r.burst == WRAP {
            if !matches!(beats, 2 | 4 | 8 | 16) && !(compare && beats == 1) {
                self.v(Rule::WrapLen, Some(chan), format!("WRAP burst of {beats} beats"));
            }
            if !r.addr.is_multiple_of(nb) && !compare {
                self.v(Rule::WrapAlign, Some(chan), format!("WRAP start {:#x} not aligned to {nb}", r.addr));
            }
        }
        if r.burst != 3 && (addr::crosses(r, crate::lim("axi_4k", 4096)) || addr::crosses(r, crate::lim("axi_max_txn", u64::from(cfg.max_txn_bytes)))) {
            self.v(Rule::Cross4K, Some(chan), format!("burst at {:#x} size {nb} x {beats} crosses a boundary", r.addr));
        }
        if cfg.proto == Proto::Axi3 {
            if r.lock == 3 {
                self.v(Rule::Axi3LockReserved, Some(chan), "AxLOCK is the reserved 0b11");
            }
            if r.cache & 0b1100 != 0 && r.cache & 0b10 == 0 {
                self.v(Rule::CacheAxi3Alloc, Some(chan), format!("AxCACHE {:#x}: allocate without cacheable", r.cache));
            }
        } else if !matches!(r.cache, 0 | 1 | 2 | 3 | 6 | 7 | 0xa | 0xb | 0xe | 0xf) {
            self.v(Rule::CacheReserved, Some(chan), format!("AxCACHE {:#x} is reserved", r.cache));
        }
        if cfg.proto != Proto::Axi3 {
            let page = r.addr >> crate::lim("axi_region_shift", 12);
            match self.regions.get(&page) {
                Some(&g) if g != r.region => self.v(Rule::RegionPer4K, Some(chan), format!("AxREGION {} in 4 KB page {page:#x} that already used {g}", r.region)),
                None => {
                    self.regions.insert(page, r.region);
                }
                _ => {}
            }
        }
        if excl {
            if !r.addr.is_multiple_of(total) {
                self.v(Rule::ExclAlign, Some(chan), format!("exclusive access at {:#x} not aligned to {total}", r.addr));
            }
            if !pow2(total) {
                self.v(Rule::ExclPow2, Some(chan), format!("exclusive access of {total} bytes"));
            }
            if total > crate::lim("axi_excl_max", 128) {
                self.v(Rule::ExclMax128, Some(chan), format!("exclusive access of {total} bytes"));
            }
            if u64::from(beats) > crate::lim("axi_excl_beats", 16) {
                self.v(Rule::ExclLen16, Some(chan), format!("exclusive access of {beats} beats"));
            }
            if chan == Chan::Aw && self.reads.iter().any(|t| t.excl && t.req.id == r.id) {
                self.v(Rule::ExclWriteBeforeReadDone, Some(chan), format!("exclusive write id {} while its exclusive read is outstanding", r.id));
            }
        }
        if cfg.proto == Proto::Axi3 && (r.lock == 2 || self.lock_seq.is_some()) {
            match self.lock_seq {
                None => {
                    if self.outstanding() > 0 {
                        self.v(Rule::LockedStartOutstanding, Some(chan), "locked sequence starts with transactions outstanding");
                    }
                    self.lock_seq = Some(r.id);
                }
                Some(id) => {
                    if id != r.id {
                        self.v(Rule::LockedIdMismatch, Some(chan), format!("locked sequence id {id} then id {}", r.id));
                    }
                    if r.lock != 2 {
                        self.lock_seq = None;
                    }
                }
            }
        }
        if cfg.atomics && chan == Chan::Aw {
            self.atomic_rules(r, atop, total);
        }
    }

    fn atomic_rules(&mut self, r: &Req, atop: Atop, total: u64) {
        if atop == Atop::Reserved {
            self.v(Rule::AtopReserved, Some(Chan::Aw), format!("AWATOP {:#04x} is reserved", r.atop));
            return;
        }
        if !atop.is_atomic() {
            return;
        }
        let compare = atop == Atop::Compare;
        if r.lock != 0 {
            self.v(Rule::AtopLock, Some(Chan::Aw), "AWLOCK set on an atomic");
        }
        let size_ok = if compare { matches!(total, 2 | 4 | 8 | 16 | 32) } else { matches!(total, 1 | 2 | 4 | 8) };
        if !size_ok {
            self.v(Rule::AtopSize, Some(Chan::Aw), format!("atomic outbound data of {total} bytes"));
            return;
        }
        let unit = if compare { total / 2 } else { total };
        if !r.addr.is_multiple_of(unit) {
            self.v(Rule::AtopAlign, Some(Chan::Aw), format!("atomic address {:#x} not aligned to {unit}", r.addr));
        }
        let want = if compare {
            let base = (r.addr / total) * total;
            if r.addr - base < total / 2 { INCR } else { WRAP }
        } else {
            INCR
        };
        if r.burst != want {
            self.v(Rule::AtopBurst, Some(Chan::Aw), format!("atomic burst {} but {} is required here", r.burst, want));
        }
        if r.beats() > 1 && r.size != self.cfg.full_size() {
            self.v(Rule::AtopLenSize, Some(Chan::Aw), "atomic with more than one beat must use the full bus width");
        }
    }

    fn id_rules(&mut self, r: &Req, chan: Chan, atop: Atop) {
        let write = chan == Chan::Aw;
        if self.cfg.atomics && !self.cfg.proto.lite() {
            // atomic vs non-atomic outstanding IDs (AW and AR channels), and atomic vs atomic
            let atomic_out = |s: &Self| s.writes.iter().filter(|w| w.atop.is_atomic() && w.req.id == r.id).count() + s.reads.iter().filter(|t| t.atomic && t.req.id == r.id && !s.writes.iter().any(|w| w.atop.is_atomic() && w.req.id == r.id)).count();
            if atop.is_atomic() {
                let non_atomic = self.writes.iter().any(|w| !w.atop.is_atomic() && w.req.id == r.id) || self.reads.iter().any(|t| !t.atomic && t.req.id == r.id);
                if non_atomic {
                    self.v(Rule::AtopIdNonAtomic, Some(chan), format!("atomic id {} used by an outstanding non-atomic transaction", r.id));
                }
                if atomic_out(self) > 0 {
                    self.v(Rule::AtopIdDup, Some(chan), format!("atomic id {} used by another outstanding atomic", r.id));
                }
            } else if atomic_out(self) > 0 {
                self.v(Rule::AtopIdNonAtomic, Some(chan), format!("non-atomic id {} used by an outstanding atomic", r.id));
            }
        }
        if self.cfg.unique_id {
            let (n_same, any_unq) = if write {
                (self.writes.iter().filter(|w| w.req.id == r.id).count(), self.writes.iter().any(|w| w.req.id == r.id && w.req.idunq))
            } else {
                (self.reads.iter().filter(|t| t.req.id == r.id && !t.atomic).count(), self.reads.iter().any(|t| t.req.id == r.id && t.req.idunq && !t.atomic))
            };
            if r.idunq && n_same > 0 {
                self.v(Rule::UnqOutstanding, Some(chan), format!("IDUNQ asserted with id {} outstanding", r.id));
            }
            if any_unq {
                self.v(Rule::UnqReuse, Some(chan), format!("id {} reused while an IDUNQ transaction is outstanding", r.id));
            }
        }
    }

    // ---- write data

    fn bind_write_data(&mut self) {
        let has_wid = self.cfg.proto == Proto::Axi3;
        let depth = self.cfg.write_interleave_depth.max(1);
        while let Some(front) = self.wpend.front() {
            let id = front.beat.id;
            let owner = if has_wid && depth > 1 {
                self.writes.iter().position(|w| w.req.id == id && w.got < w.total)
            } else {
                self.writes.iter().position(|w| w.got < w.total)
            };
            let Some(oi) = owner else { break };
            let p = self.wpend.pop_front().expect("front exists");
            if has_wid && depth <= 1 && self.writes[oi].req.id != p.beat.id {
                let want = self.writes[oi].req.id;
                self.v(Rule::WidMismatch, Some(Chan::W), format!("WID {} but the write data in progress belongs to AWID {want}", p.beat.id));
            }
            if has_wid && depth > 1 && self.writes[oi].got == 0 {
                let open = self.writes.iter().filter(|w| w.got > 0 && w.got < w.total).count() as u32;
                if u64::from(open) >= crate::lim("axi3_wil_depth", u64::from(depth)) {
                    self.v(Rule::WriteInterleave, Some(Chan::W), format!("a write burst starts while {open} are interleaved (depth {depth})"));
                }
            }
            self.on_w_beat(oi, &p.beat, p.cycle);
        }
    }

    fn on_w_beat(&mut self, oi: usize, b: &WBeat, hs_cycle: u64) {
        let (n, total, atop) = {
            let w = &self.writes[oi];
            (w.got + 1, w.total, w.atop)
        };
        let last_expected = n == total;
        if b.last != last_expected {
            let id = self.writes[oi].req.id;
            self.v(Rule::WlastMismatch, Some(Chan::W), format!("WLAST {} on beat {n} of {total} (id {id})", b.last));
        }
        let (lo, hi) = self.writes[oi].lanes[(n - 1) as usize];
        let mask = addr::lane_mask(lo, hi) & self.cfg.strb_mask();
        if atop.is_atomic() {
            if b.strb & self.cfg.strb_mask() != mask {
                self.v(Rule::AtopStrb, Some(Chan::W), format!("atomic beat {n}: WSTRB {:#x}, the data window is {:#x}", b.strb, mask));
            }
        } else if b.strb & !mask != 0 {
            self.v(Rule::WstrbLanes, Some(Chan::W), format!("beat {n}: WSTRB {:#x} outside lanes {lo}..={hi}", b.strb));
        }
        let w = &mut self.writes[oi];
        w.got = n;
        if n == total {
            w.wlast_cycle = Some(hs_cycle);
        }
    }

    // ---- responses

    fn on_b(&mut self, b: &BResp) {
        if let Some(i) = self.writes.iter().position(|w| w.req.id == b.id) {
            self.writes.remove(i);
        }
    }

    fn on_r(&mut self, r: &RBeat) {
        let Some(i) = self.reads.iter().position(|t| t.req.id == r.id) else { return };
        let t = &mut self.reads[i];
        t.beats += 1;
        let last_expected = t.beats >= t.expected;
        let (atomic, beats, expected) = (t.atomic, t.beats, t.expected);
        if r.last != last_expected {
            if atomic {
                self.v(Rule::AtopReadBeats, Some(Chan::R), format!("atomic read beat {beats} of {expected}: RLAST {}", r.last));
            } else {
                self.v(Rule::RLastMismatch, Some(Chan::R), format!("read beat {beats} of {expected}: RLAST {}", r.last));
            }
        }
        let t = &mut self.reads[i];
        if t.excl {
            let bad = (r.resp == EXOKAY && t.saw_okay) || (r.resp == OKAY && t.saw_exokay);
            t.saw_okay |= r.resp == OKAY;
            t.saw_exokay |= r.resp == EXOKAY;
            if bad {
                self.v(Rule::RExclMix, Some(Chan::R), "exclusive read mixes OKAY and EXOKAY beats");
            }
        }
        if last_expected || r.last {
            self.reads.remove(i);
            if self.r_open == Some(r.id) {
                self.r_open = None;
            }
        } else {
            self.r_open = Some(r.id);
        }
    }
}
