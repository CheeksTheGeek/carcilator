// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! AMBA APB2 / APB3 / APB4 / APB5: signal bundles, the protocol checker (every rule of `docs/ref/apb/rules.md` as a named
//! [`Rule`] with its citation), a Requester (the bridge side, random traffic with a shadow-memory scoreboard) and a Completer
//! (memory with wait states, error injection, `PWAKEUP` gating).
//!
//! Cycle contract (as `types.rs`): a model's registered drive for the coming cycle is `model.sig`; `model.clock(reset_n, &other.sig)`
//! consumes the other side's value at the edge and computes the next drive; [`Checker::sample`] is shown both at the same edge.

use std::collections::VecDeque;
use std::fmt;

use crate::mem::Memory;
use crate::types::Rng;

/// APB version (`docs/ref/apb/README.md`): APB2 has no `PREADY` / `PSLVERR`, APB3 adds them, APB4 adds `PPROT` / `PSTRB`, APB5 adds
/// wake-up, user signals and `PNSE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Version {
    Apb2,
    Apb3,
    Apb4,
    Apb5,
}

/// Interface configuration.
#[derive(Clone, Debug)]
pub struct ApbCfg {
    pub version: Version,
    /// Data bus width in bytes: 1, 2 or 4.
    pub data_bytes: usize,
    pub addr_bits: u32,
    /// `PWAKEUP` present (APB5).
    pub wakeup: bool,
    /// `PNSE` present (APB5, Issue E).
    pub pnse: bool,
    pub user_req_bits: u32,
    pub user_data_bits: u32,
    pub user_resp_bits: u32,
    /// `PPROT` present (set by the version, may be turned off to model an APB4+ interface without it).
    pub pprot: bool,
    /// Watchdog in cycles (0 = off), rule SYS-1.
    pub timeout: u32,
}

impl ApbCfg {
    pub fn new(version: Version, data_bytes: usize) -> Self {
        ApbCfg { version, data_bytes, addr_bits: 32, wakeup: false, pnse: false, user_req_bits: 0, user_data_bits: 0, user_resp_bits: 0, pprot: version >= Version::Apb4, timeout: 0 }
    }
    pub fn has_ready(&self) -> bool {
        self.version >= Version::Apb3
    }
    pub fn has_slverr(&self) -> bool {
        self.version >= Version::Apb3
    }
    pub fn has_strb(&self) -> bool {
        self.version >= Version::Apb4
    }
    pub fn lane_mask(&self) -> u8 {
        ((1u16 << self.data_bytes) - 1) as u8
    }
    pub fn data_mask(&self) -> u32 {
        if self.data_bytes >= 4 { u32::MAX } else { (1u32 << (8 * self.data_bytes)) - 1 }
    }
}

/// The signals the Requester drives (single `PSEL`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApbM {
    pub psel: bool,
    pub penable: bool,
    pub pwrite: bool,
    pub paddr: u64,
    pub pwdata: u32,
    pub pstrb: u8,
    pub pprot: u8,
    pub pnse: bool,
    pub pwakeup: bool,
    pub pauser: u64,
    pub pwuser: u64,
}

/// The signals the Completer drives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApbS {
    pub pready: bool,
    pub prdata: u32,
    pub pslverr: bool,
    pub pruser: u64,
    pub pbuser: u64,
}

/// X/Z flags of the signals (four-state simulators).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ApbXf {
    /// `PSEL` is X/Z
    pub sel: bool,
    /// `PENABLE` is X/Z
    pub enable: bool,
    pub ready: bool,
    /// address / control / (write) data driven by the Requester
    pub ctl: bool,
    pub wdata: bool,
    pub rdata: bool,
    pub err: bool,
}

/// One APB rule. IDs, versions and sources are in `docs/ref/apb/rules.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    ResetNotIdle,
    EnableWithoutSel,
    SetupNotOneCycle,
    AccessNoSetup,
    AccessAbandoned,
    PaddrChange,
    PwriteChange,
    PwdataChange,
    PstrbChange,
    PprotChange,
    PauserChange,
    PwuserChange,
    WakeupDropped,
    PstrbOnRead,
    DataWidth,
    FeatureVersion,
    PnseNeedsPprot,
    XSel,
    XReady,
    XCtl,
    XRdata,
    XErr,
    Timeout,
    OutstandingAtEnd,
}

/// (rule, catalogue ID, citation)
const TABLE: &[(Rule, &str, &str)] = &[
    (Rule::ResetNotIdle, "RST-1", "E 4.1 (derived)"),
    (Rule::EnableWithoutSel, "SM-1", "E 4.1"),
    (Rule::SetupNotOneCycle, "SM-2", "E 4.1"),
    (Rule::AccessNoSetup, "SM-3", "E 4.1"),
    (Rule::AccessAbandoned, "SM-4", "E 3.1.2, 4.1"),
    (Rule::PaddrChange, "ST-1", "E 3.1.2, 3.3.2, 4.1"),
    (Rule::PwriteChange, "ST-2", "E 3.1.2, 3.3.2, 4.1"),
    (Rule::PwdataChange, "ST-3", "E 3.1.2, 4.1"),
    (Rule::PstrbChange, "ST-4", "E 3.1.2, 4.1"),
    (Rule::PprotChange, "ST-5", "E 3.1.2, 3.3.2, 4.1"),
    (Rule::PauserChange, "ST-6", "E 3.8.2, 4.1"),
    (Rule::PwuserChange, "ST-7", "E 3.8.2, 4.1"),
    (Rule::WakeupDropped, "ST-8", "E 3.7.2"),
    (Rule::PstrbOnRead, "RS-1", "E 3.2"),
    (Rule::DataWidth, "CF-1", "E 2.1.2"),
    (Rule::FeatureVersion, "CF-2", "E 3.6.2, 3.7.1, 3.8.1"),
    (Rule::PnseNeedsPprot, "CF-3", "E 3.6.2"),
    (Rule::XSel, "X-1", "E A.1"),
    (Rule::XReady, "X-2", "E A.1"),
    (Rule::XCtl, "X-3", "E A.1"),
    (Rule::XRdata, "X-4", "E A.1"),
    (Rule::XErr, "X-5", "E A.1, 3.4"),
    (Rule::Timeout, "SYS-1", "hygiene"),
    (Rule::OutstandingAtEnd, "SYS-2", "hygiene"),
];

impl Rule {
    /// Every rule, in catalogue order.
    pub fn all() -> impl Iterator<Item = Rule> {
        TABLE.iter().map(|t| t.0)
    }
    /// The stable catalogue ID, e.g. `"SM-2"`.
    pub fn id(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.1).unwrap_or("?")
    }
    /// The specification citation (`E` = IHI0024 Issue E).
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
        write!(f, "APB {} {:?} ({}) at cycle {}: {}", self.rule.id(), self.rule, self.rule.cite(), self.cycle, self.msg)
    }
}

#[derive(Clone, Debug, Default)]
pub struct ApbStats {
    pub samples: u64,
    pub writes: u64,
    pub reads: u64,
    pub errors: u64,
    /// ACCESS cycles with `PREADY` LOW
    pub wait_cycles: u64,
    /// transfers that started directly after the previous one completed (SETUP right after ACCESS)
    pub back_to_back: u64,
}

pub struct Checker {
    cfg: ApbCfg,
    pub violations: Vec<Violation>,
    pub stats: ApbStats,
    cycle: u64,
    in_reset: bool,
    seen_reset: bool,
    prev: Option<(ApbM, ApbS)>,
    stall: u32,
    cfg_checked: bool,
}

impl Checker {
    pub fn new(cfg: ApbCfg) -> Self {
        Checker { cfg, violations: Vec::new(), stats: ApbStats::default(), cycle: 0, in_reset: true, seen_reset: false, prev: None, stall: 0, cfg_checked: false }
    }

    pub fn cfg(&self) -> &ApbCfg {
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

    fn ready(&self, s: &ApbS) -> bool {
        !self.cfg.has_ready() || s.pready
    }

    /// End of test: a transfer still in progress (SYS-2).
    pub fn finish(&mut self) {
        if let Some((m, s)) = self.prev.clone() {
            let (setup, access) = (m.psel && !m.penable, m.psel && m.penable);
            if setup || (access && !self.ready(&s)) {
                self.v(Rule::OutstandingAtEnd, "a transfer is still in progress at the end");
            }
        }
    }

    /// One clock edge. `reset_n` is `PRESETn` as sampled.
    pub fn sample(&mut self, reset_n: bool, m: &ApbM, s: &ApbS, x: &ApbXf) {
        crate::trace::note(&(reset_n, m, s));
        self.cycle += 1;
        self.stats.samples += 1;
        if !self.cfg_checked {
            self.cfg_checked = true;
            let c = self.cfg.clone();
            if !matches!(c.data_bytes, 1 | 2 | 4) {
                self.v(Rule::DataWidth, format!("data width is {} bits, must be 8, 16 or 32", c.data_bytes * 8));
            }
            if c.version != Version::Apb5 && (c.wakeup || c.pnse || c.user_req_bits + c.user_data_bits + c.user_resp_bits > 0) {
                self.v(Rule::FeatureVersion, "PWAKEUP / PNSE / user signals configured on a pre-APB5 interface");
            }
            if c.pnse && !c.pprot {
                self.v(Rule::PnseNeedsPprot, "PNSE present without PPROT");
            }
        }
        if !reset_n {
            if m.psel || m.penable {
                self.v(Rule::ResetNotIdle, "PSEL or PENABLE HIGH while PRESETn is LOW");
            }
            self.in_reset = true;
            self.seen_reset = true;
            self.prev = None;
            self.stall = 0;
            return;
        }
        if self.in_reset && self.seen_reset && (m.psel || m.penable) {
            self.v(Rule::ResetNotIdle, "PSEL or PENABLE HIGH at the first edge after reset");
        }
        self.in_reset = false;
        if x.sel || (m.psel && x.enable) {
            self.v(Rule::XSel, "PSEL is X/Z, or PENABLE is X/Z while PSEL is HIGH");
        }
        let (setup, access) = (m.psel && !m.penable, m.psel && m.penable);
        let ready = self.ready(s);
        let complete = access && ready;
        if m.penable && !m.psel {
            self.v(Rule::EnableWithoutSel, "PENABLE HIGH with PSEL LOW");
        }
        if access && x.ready && self.cfg.has_ready() {
            self.v(Rule::XReady, "PREADY is X/Z in an ACCESS cycle");
        }
        if m.psel && (x.ctl || (m.pwrite && x.wdata)) {
            self.v(Rule::XCtl, "address / control / write data is X/Z while PSEL is HIGH");
        }
        if complete && !m.pwrite && x.rdata {
            self.v(Rule::XRdata, "PRDATA is X/Z at the end of a read");
        }
        if complete && x.err && self.cfg.has_slverr() {
            self.v(Rule::XErr, "PSLVERR is X/Z at the end of a transfer");
        }
        if self.cfg.has_strb() && m.psel && !m.pwrite && m.pstrb != 0 {
            self.v(Rule::PstrbOnRead, format!("PSTRB = {:#x} on a read", m.pstrb));
        }
        if let Some((pm, ps)) = self.prev.clone() {
            let p_setup = pm.psel && !pm.penable;
            let p_access = pm.psel && pm.penable;
            let p_ready = self.ready(&ps);
            let p_busy = p_setup || (p_access && !p_ready);
            if p_setup && !access {
                self.v(Rule::SetupNotOneCycle, "the cycle after SETUP is not an ACCESS cycle");
            }
            if p_access && !p_ready && !access {
                self.v(Rule::AccessAbandoned, "PSEL or PENABLE dropped while PREADY was LOW");
            }
            if access && !p_busy {
                self.v(Rule::AccessNoSetup, "PENABLE rose without a SETUP cycle");
            }
            if p_busy && access {
                if pm.paddr != m.paddr {
                    self.v(Rule::PaddrChange, format!("PADDR {:#x} -> {:#x}", pm.paddr, m.paddr));
                }
                if pm.pwrite != m.pwrite {
                    self.v(Rule::PwriteChange, "PWRITE changed");
                }
                if m.pwrite && pm.pwdata != m.pwdata {
                    self.v(Rule::PwdataChange, format!("PWDATA {:#x} -> {:#x}", pm.pwdata, m.pwdata));
                }
                if self.cfg.has_strb() && pm.pstrb != m.pstrb {
                    self.v(Rule::PstrbChange, "PSTRB changed");
                }
                if self.cfg.has_strb() && (pm.pprot != m.pprot || (self.cfg.pnse && pm.pnse != m.pnse)) {
                    self.v(Rule::PprotChange, "PPROT / PNSE changed");
                }
                if self.cfg.user_req_bits > 0 && pm.pauser != m.pauser {
                    self.v(Rule::PauserChange, "PAUSER changed");
                }
                if self.cfg.user_data_bits > 0 && m.pwrite && pm.pwuser != m.pwuser {
                    self.v(Rule::PwuserChange, "PWUSER changed");
                }
            }
            if self.cfg.wakeup && pm.psel && pm.pwakeup && !(p_access && p_ready) && !m.pwakeup {
                self.v(Rule::WakeupDropped, "PWAKEUP dropped before PREADY");
            }
            if setup && p_access && p_ready {
                self.stats.back_to_back += 1;
            }
        }
        if access && !ready {
            self.stats.wait_cycles += 1;
            self.stall += 1;
            if self.cfg.timeout > 0 && u64::from(self.stall) == crate::lim("apb_timeout", u64::from(self.cfg.timeout)) + 1 {
                self.v(Rule::Timeout, format!("ACCESS phase longer than {} cycles", self.cfg.timeout));
            }
        } else {
            self.stall = 0;
        }
        if complete {
            if m.pwrite {
                self.stats.writes += 1;
            } else {
                self.stats.reads += 1;
            }
            if self.cfg.has_slverr() && s.pslverr {
                self.stats.errors += 1;
            }
        }
        self.prev = Some((m.clone(), s.clone()));
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Requester

/// One transfer to perform.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApbOp {
    pub write: bool,
    pub addr: u64,
    pub data: u32,
    /// write strobes (APB4+; ignored below, where every lane is written)
    pub strb: u8,
    pub prot: u8,
    pub nse: bool,
    pub auser: u64,
    pub wuser: u64,
    /// idle cycles before the SETUP cycle (0 = start right after the previous transfer)
    pub gap: u32,
}

/// An address window whose accesses the Completer answers with `PSLVERR` (the Requester's scoreboard expects it).
#[derive(Clone, Debug)]
pub struct ErrWin {
    pub lo: u64,
    pub hi: u64,
    pub read: bool,
    pub write: bool,
}

pub fn err_for(win: &[ErrWin], addr: u64, write: bool) -> bool {
    win.iter().any(|w| addr >= w.lo && addr < w.hi && if write { w.write } else { w.read })
}

#[derive(Clone, Debug)]
pub struct ReqCfg {
    pub cfg: ApbCfg,
    pub seed: u64,
    /// random transfers to generate (scripted ones queued with [`Requester::push`] come first)
    pub n_ops: u32,
    pub addr_lo: u64,
    pub addr_hi: u64,
    pub write_pct: u32,
    /// percent of transfers started directly after the previous one
    pub b2b_pct: u32,
    /// maximum idle cycles when not back to back
    pub gap_max: u32,
    /// `PWAKEUP` rises this many cycles before `PSEL` (0 = same cycle)
    pub wake_lead: u32,
    /// percent: `PWAKEUP` pulses with no transfer (permitted, E 3.7.2)
    pub wake_idle_pct: u32,
    pub err: Vec<ErrWin>,
    /// stop with a failure when not done after this many cycles
    pub max_cycles: u64,
}

impl ReqCfg {
    pub fn new(cfg: ApbCfg) -> Self {
        ReqCfg { cfg, seed: 1, n_ops: 100, addr_lo: 0, addr_hi: 0x1000, write_pct: 50, b2b_pct: 30, gap_max: 3, wake_lead: 1, wake_idle_pct: 10, err: Vec::new(), max_cycles: 2_000_000 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum St {
    Idle,
    Setup,
    Access,
}

#[derive(Clone, Debug, Default)]
pub struct ReqStats {
    pub writes: u64,
    pub reads: u64,
    pub errors: u64,
    pub sparse_writes: u64,
    pub b2b: u64,
}

pub struct Requester {
    pub sig: ApbM,
    pub cfg: ReqCfg,
    rng: Rng,
    st: St,
    cur: Option<ApbOp>,
    queue: VecDeque<ApbOp>,
    next: Option<ApbOp>,
    generated: u32,
    gap: u32,
    shadow: Memory,
    pub errors: Vec<String>,
    pub stats: ReqStats,
    pub cycle: u64,
}

impl Requester {
    pub fn new(cfg: ReqCfg) -> Self {
        let rng = Rng::new(cfg.seed);
        Requester { sig: ApbM::default(), cfg, rng, st: St::Idle, cur: None, queue: VecDeque::new(), next: None, generated: 0, gap: 0, shadow: Memory::new(), errors: Vec::new(), stats: ReqStats::default(), cycle: 0 }
    }

    /// Queue a scripted transfer (performed before any random ones).
    pub fn push(&mut self, op: ApbOp) {
        self.queue.push_back(op);
    }

    pub fn shadow(&self) -> &Memory {
        &self.shadow
    }

    fn has_work(&self) -> bool {
        self.next.is_some() || !self.queue.is_empty() || self.generated < self.cfg.n_ops
    }

    pub fn done(&self) -> bool {
        !self.has_work() && self.cur.is_none() && self.st == St::Idle
    }

    fn gen_op(&mut self) -> ApbOp {
        let c = self.cfg.cfg.clone();
        let w = c.data_bytes as u64;
        let span = ((self.cfg.addr_hi - self.cfg.addr_lo) / w).max(1);
        let write = self.rng.pct(self.cfg.write_pct);
        let addr = self.cfg.addr_lo + self.rng.below(span) * w;
        let data = (self.rng.next_u64() as u32) & c.data_mask();
        let strb = if c.has_strb() && write {
            match self.rng.below(4) {
                0 => c.lane_mask(),
                _ => (self.rng.below(u64::from(c.lane_mask())) as u8) + 1,
            }
        } else {
            0
        };
        let ub = |bits: u32, r: &mut Rng| if bits == 0 { 0 } else { r.next_u64() & (u64::MAX >> (64 - bits.min(64))) };
        let b2b = self.rng.pct(self.cfg.b2b_pct);
        let gap = if b2b { 0 } else { self.rng.below(u64::from(self.cfg.gap_max) + 1) as u32 };
        ApbOp {
            write,
            addr,
            data,
            strb,
            prot: if c.pprot { self.rng.below(8) as u8 } else { 0 },
            nse: c.pnse && self.rng.pct(50),
            auser: ub(c.user_req_bits, &mut self.rng),
            wuser: ub(c.user_data_bits, &mut self.rng),
            gap,
        }
    }

    fn ensure_next(&mut self) {
        if self.next.is_none() {
            if let Some(o) = self.queue.pop_front() {
                self.next = Some(o);
            } else if self.generated < self.cfg.n_ops {
                self.generated += 1;
                self.next = Some(self.gen_op());
            }
        }
    }

    fn start(&mut self) {
        self.ensure_next();
        let Some(op) = self.next.take() else { return };
        let c = &self.cfg.cfg;
        self.sig.psel = true;
        self.sig.penable = false;
        self.sig.pwrite = op.write;
        self.sig.paddr = op.addr;
        self.sig.pwdata = if op.write { op.data & c.data_mask() } else { 0 };
        self.sig.pstrb = if c.has_strb() && op.write { op.strb & c.lane_mask() } else { 0 };
        self.sig.pprot = if c.pprot { op.prot } else { 0 };
        self.sig.pnse = c.pnse && op.nse;
        self.sig.pauser = op.auser;
        self.sig.pwuser = if op.write { op.wuser } else { 0 };
        self.cur = Some(op);
        self.st = St::Setup;
    }

    fn complete(&mut self, s: &ApbS) {
        let Some(op) = self.cur.take() else { return };
        let c = self.cfg.cfg.clone();
        let expect_err = c.has_slverr() && err_for(&self.cfg.err, op.addr, op.write);
        let got_err = c.has_slverr() && s.pslverr;
        if expect_err != got_err {
            self.errors.push(format!("cycle {}: {} {:#x}: PSLVERR = {got_err}, expected {expect_err}", self.cycle, if op.write { "write" } else { "read" }, op.addr));
        }
        if got_err {
            self.stats.errors += 1;
        }
        let mask = if c.has_strb() { op.strb & c.lane_mask() } else { c.lane_mask() };
        if op.write {
            self.stats.writes += 1;
            if mask != c.lane_mask() {
                self.stats.sparse_writes += 1;
            }
            if !expect_err {
                for l in 0..c.data_bytes {
                    if mask >> l & 1 != 0 {
                        self.shadow.write_byte(op.addr + l as u64, (op.data >> (8 * l)) as u8);
                    }
                }
            }
        } else {
            self.stats.reads += 1;
            if !expect_err {
                let mut want = 0u32;
                for l in 0..c.data_bytes {
                    want |= u32::from(self.shadow.read_byte(op.addr + l as u64)) << (8 * l);
                }
                if s.prdata & c.data_mask() != want {
                    self.errors.push(format!("cycle {}: read {:#x}: got {:#x}, expected {:#x}", self.cycle, op.addr, s.prdata & c.data_mask(), want));
                }
            }
        }
    }

    pub fn clock(&mut self, reset_n: bool, s: &ApbS) {
        if !reset_n {
            self.sig = ApbM::default();
            self.st = St::Idle;
            self.cur = None;
            self.gap = 0;
            return;
        }
        self.cycle += 1;
        let wake = self.cfg.cfg.wakeup;
        let lead = self.cfg.wake_lead;
        match self.st {
            St::Setup => {
                self.sig.penable = true;
                self.st = St::Access;
            }
            St::Access => {
                if self.cfg.cfg.has_ready() && !s.pready {
                    return;
                }
                self.complete(s);
                self.st = St::Idle;
                self.sig.psel = false;
                self.sig.penable = false;
                self.ensure_next();
                match self.next.as_ref().map(|o| o.gap) {
                    Some(0) => {
                        self.stats.b2b += 1;
                        self.start();
                    }
                    Some(g) => {
                        self.gap = g;
                        if wake && g > lead {
                            self.sig.pwakeup = false;
                        }
                    }
                    None => self.sig.pwakeup = false,
                }
            }
            St::Idle => {
                self.ensure_next();
                let work = self.next.is_some();
                if wake {
                    if work && self.gap <= lead {
                        self.sig.pwakeup = true;
                    } else if self.sig.pwakeup {
                        if self.rng.pct(50) {
                            self.sig.pwakeup = false;
                        }
                    } else if self.rng.pct(self.cfg.wake_idle_pct) {
                        // a pulse without a transfer is permitted (E 3.7.2)
                        self.sig.pwakeup = true;
                    }
                }
                if !work {
                    return;
                }
                if self.gap > 0 {
                    self.gap -= 1;
                    return;
                }
                self.start();
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Completer

#[derive(Clone, Debug)]
pub struct CmpCfg {
    pub cfg: ApbCfg,
    pub seed: u64,
    /// wait states per transfer, uniform in `lo..=hi` (forced 0 without `PREADY`)
    pub waits: (u32, u32),
    pub err: Vec<ErrWin>,
    /// drive random `PREADY` while `PENABLE` is LOW and random `PSLVERR` outside the completing cycle (both permitted)
    pub noise: bool,
    /// keep `PREADY` LOW until `PWAKEUP` has been seen (E 3.7.2)
    pub wait_wakeup: bool,
    pub mem_base: u64,
    /// read data returned for a transfer with `PSLVERR` (a Completer may drive anything, E 3.4)
    pub err_rdata: u32,
}

impl CmpCfg {
    pub fn new(cfg: ApbCfg) -> Self {
        CmpCfg { cfg, seed: 1, waits: (0, 0), err: Vec::new(), noise: false, wait_wakeup: false, mem_base: 0, err_rdata: 0 }
    }
}

pub struct Completer {
    pub sig: ApbS,
    pub cfg: CmpCfg,
    pub mem: Memory,
    rng: Rng,
    countdown: u32,
    woken: bool,
}

impl Completer {
    pub fn new(cfg: CmpCfg) -> Self {
        let rng = Rng::new(cfg.seed);
        let sig = ApbS { pready: true, ..Default::default() };
        Completer { sig, cfg, mem: Memory::new(), rng, countdown: 0, woken: false }
    }

    pub fn idle(&self) -> bool {
        self.countdown == 0
    }

    fn word(&self, addr: u64) -> u32 {
        let c = &self.cfg.cfg;
        let a = (addr - self.cfg.mem_base) & !(c.data_bytes as u64 - 1);
        (0..c.data_bytes).fold(0u32, |v, l| v | u32::from(self.mem.read_byte(a + l as u64)) << (8 * l))
    }

    pub fn clock(&mut self, reset_n: bool, m: &ApbM) {
        let c = self.cfg.cfg.clone();
        if !reset_n {
            self.sig = ApbS { pready: true, ..Default::default() };
            self.countdown = 0;
            self.woken = false;
            return;
        }
        let noise = self.cfg.noise;
        let user_mask = |b: u32| if b == 0 { 0 } else { u64::MAX >> (64 - b.min(64)) };
        let (setup, access) = (m.psel && !m.penable, m.psel && m.penable);
        if m.pwakeup {
            self.woken = true;
        }
        let completing = access && (!c.has_ready() || self.sig.pready);
        if completing {
            let err = c.has_slverr() && err_for(&self.cfg.err, m.paddr, m.pwrite);
            if m.pwrite && !err {
                let a = (m.paddr - self.cfg.mem_base) & !(c.data_bytes as u64 - 1);
                let mask = if c.has_strb() { m.pstrb & c.lane_mask() } else { c.lane_mask() };
                for l in 0..c.data_bytes {
                    if mask >> l & 1 != 0 {
                        self.mem.write_byte(a + l as u64, (m.pwdata >> (8 * l)) as u8);
                    }
                }
            }
            self.woken = false;
        }
        // next cycle's drive
        let mut s = ApbS { pready: true, ..Default::default() };
        if setup || (access && c.has_ready() && !self.sig.pready) {
            if setup {
                let (lo, hi) = if c.has_ready() { self.cfg.waits } else { (0, 0) };
                self.countdown = self.rng.range(u64::from(lo), u64::from(hi.max(lo))) as u32;
            } else if self.countdown > 0 {
                self.countdown -= 1;
            }
            let blocked = self.cfg.wait_wakeup && c.wakeup && !self.woken;
            s.pready = !blocked && self.countdown == 0;
            let err = c.has_slverr() && err_for(&self.cfg.err, m.paddr, m.pwrite);
            if s.pready {
                s.pslverr = err;
                if !m.pwrite {
                    s.prdata = if err { self.cfg.err_rdata } else { self.word(m.paddr) };
                }
                s.pruser = self.rng.next_u64() & user_mask(c.user_data_bits);
                s.pbuser = self.rng.next_u64() & user_mask(c.user_resp_bits);
            }
        } else if noise && c.has_ready() {
            // PREADY may take any value while PENABLE is LOW; PSLVERR is only valid in the completing cycle
            s.pready = self.rng.pct(50);
            s.pslverr = c.has_slverr() && self.rng.pct(50);
            s.prdata = self.rng.next_u64() as u32 & c.data_mask();
        }
        self.sig = s;
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Harness

/// A Requester, a Completer and the checker wired back to back.
pub struct Pair {
    pub req: Requester,
    pub cmp: Completer,
    pub ck: Checker,
    pub cycles: u64,
}

#[derive(Debug)]
pub struct Report {
    pub cycles: u64,
    pub violations: Vec<Violation>,
    pub scoreboard: Vec<String>,
    pub finished: bool,
    pub memory_mismatch: Option<u64>,
}

impl Report {
    pub fn clean(&self) -> bool {
        self.finished && self.violations.is_empty() && self.scoreboard.is_empty() && self.memory_mismatch.is_none()
    }
}

impl Pair {
    pub fn new(r: ReqCfg, c: CmpCfg) -> Self {
        let mut cc = c.cfg.clone();
        cc.timeout = 2000;
        Pair { req: Requester::new(r), cmp: Completer::new(c), ck: Checker::new(cc), cycles: 0 }
    }

    pub fn step(&mut self, reset_n: bool) {
        let m = self.req.sig.clone();
        let s = self.cmp.sig.clone();
        self.ck.sample(reset_n, &m, &s, &ApbXf::default());
        self.req.clock(reset_n, &s);
        self.cmp.clock(reset_n, &m);
        self.cycles += 1;
    }

    pub fn run(&mut self, reset_cycles: u32, max_cycles: u64) -> Report {
        for _ in 0..reset_cycles {
            self.step(false);
        }
        let mut finished = false;
        while self.cycles < max_cycles {
            self.step(true);
            if self.req.done() {
                finished = true;
                break;
            }
        }
        for _ in 0..4 {
            self.step(true);
        }
        self.ck.finish();
        let mut mismatch = None;
        if self.cmp.cfg.err.is_empty() {
            let (lo, hi) = (self.req.cfg.addr_lo, self.req.cfg.addr_hi);
            for a in lo..hi {
                if self.cmp.mem.read_byte(a - self.cmp.cfg.mem_base) != self.req.shadow().read_byte(a) {
                    mismatch = Some(a);
                    break;
                }
            }
        }
        Report { cycles: self.cycles, violations: self.ck.violations.clone(), scoreboard: self.req.errors.clone(), finished, memory_mismatch: mismatch }
    }
}
