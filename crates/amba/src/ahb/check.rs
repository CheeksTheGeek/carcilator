// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The AHB protocol checker: every rule of `docs/ref/ahb/rules.md` as a named [`Rule`] with its citation.
//!
//! One sample per clock edge ([`Checker::sample`]): the Manager's signals and the bus response (`HREADY` etc. after the multiplexor)
//! present at that edge. Evaluation points:
//!
//! * reset, X/Z, response and wait-state rules run on every sample (wait-state rules compare with the previous cycle);
//! * address-phase rules run when the address phase is *accepted* (`HREADY` HIGH at the edge), against the burst state built from
//!   earlier accepted phases;
//! * a transfer's data phase completes at the first edge with `HREADY` HIGH after its address phase was accepted.
//!
//! The checker is passive and direction agnostic: a violation by either side is reported alike.

use std::fmt;

use super::addr;
use super::*;

/// One AHB rule. IDs, applicability and sources are in `docs/ref/ahb/rules.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    TransNotIdleInReset,
    ReadyLowInReset,
    SeqOutsideBurst,
    BusyOutsideBurst,
    FixedBurstEarlyEnd,
    WriteChange,
    SizeChange,
    BurstChange,
    ProtChange,
    NonsecChange,
    SeqAddress,
    BusyAddress,
    Unaligned,
    SizeExceedsBus,
    Cross1K,
    HprotInvalid,
    WaitTransChange,
    WaitAddrChange,
    WaitCtlChange,
    WdataUnstable,
    ErrorSingleCycle,
    ErrorIncomplete,
    IdleBusyResponse,
    ExclBurstType,
    ExclMultiBeat,
    ExclAlign,
    ExclOutstanding,
    ExokayNotReady,
    ExokayNonExcl,
    ExokayWithError,
    ExokayNoReservation,
    LockedRegion,
    LockedMasterChange,
    XTrans,
    XAddr,
    XReady,
    XResp,
    XCtl,
    XWdata,
    XRdata,
    CfgDataWidth,
    Timeout,
    OutstandingAtEnd,
}

/// (rule, catalogue ID, citation)
const TABLE: &[(Rule, &str, &str)] = &[
    (Rule::TransNotIdleInReset, "RST-1", "C 7.1.2"),
    (Rule::ReadyLowInReset, "RST-2", "C 7.1.2"),
    (Rule::SeqOutsideBurst, "TT-1", "C 3.2, 3.6"),
    (Rule::BusyOutsideBurst, "TT-2", "C 3.2, 3.6.1"),
    (Rule::FixedBurstEarlyEnd, "TT-3", "C 3.6.1, 3.6.2"),
    (Rule::WriteChange, "CT-1", "C 2.2, 3.2"),
    (Rule::SizeChange, "CT-2", "C 3.4"),
    (Rule::BurstChange, "CT-3", "C 3.2, 3.6"),
    (Rule::ProtChange, "CT-4", "C 3.8"),
    (Rule::NonsecChange, "CT-5", "C 3.10"),
    (Rule::SeqAddress, "AD-1", "C 3.2, 3.6"),
    (Rule::BusyAddress, "AD-2", "C 3.2"),
    (Rule::Unaligned, "AD-3", "C 3.6"),
    (Rule::SizeExceedsBus, "AD-4", "C 3.4, 6.3.3"),
    (Rule::Cross1K, "AD-5", "C 3.6, 4.2"),
    (Rule::HprotInvalid, "AD-6", "C 3.9 Table 3-7, 2.2"),
    (Rule::WaitTransChange, "WT-1", "C 3.7.1"),
    (Rule::WaitAddrChange, "WT-2", "C 3.7.2"),
    (Rule::WaitCtlChange, "WT-3", "C 3.7, 11.2 (derived for control signals)"),
    (Rule::WdataUnstable, "WT-4", "C 6.1.1, 3.5, 11.2"),
    (Rule::ErrorSingleCycle, "RS-1", "C 5.1.3"),
    (Rule::ErrorIncomplete, "RS-2", "C 5.1.3"),
    (Rule::IdleBusyResponse, "RS-3", "C 3.2 Table 3-1, 5.1.2"),
    (Rule::ExclBurstType, "EX-1", "C 10.4"),
    (Rule::ExclMultiBeat, "EX-2", "C 10.4"),
    (Rule::ExclAlign, "EX-3", "C 10.4"),
    (Rule::ExclOutstanding, "EX-4", "C 10.4"),
    (Rule::ExokayNotReady, "EX-5", "C 10.3.1"),
    (Rule::ExokayNonExcl, "EX-6", "C 10.3.1"),
    (Rule::ExokayWithError, "EX-7", "C 10.3.1"),
    (Rule::ExokayNoReservation, "EX-8", "C 10.1, 10.4 (derived)"),
    (Rule::LockedRegion, "LK-1", "C 3.3"),
    (Rule::LockedMasterChange, "LK-2", "C 3.3; A2 3.11.5 (derived)"),
    (Rule::XTrans, "X-1", "hygiene (C 8.2)"),
    (Rule::XAddr, "X-2", "hygiene (C 8.2)"),
    (Rule::XReady, "X-3", "hygiene (C 8.2)"),
    (Rule::XResp, "X-4", "hygiene (C 8.2)"),
    (Rule::XCtl, "X-5", "hygiene (C 8.2)"),
    (Rule::XWdata, "X-6", "hygiene (C 8.2)"),
    (Rule::XRdata, "X-7", "hygiene (C 8.2)"),
    (Rule::CfgDataWidth, "CF-1", "C 2.2, 6.3"),
    (Rule::Timeout, "SYS-1", "hygiene"),
    (Rule::OutstandingAtEnd, "SYS-2", "hygiene"),
];

impl Rule {
    /// Every rule, in catalogue order.
    pub fn all() -> impl Iterator<Item = Rule> {
        TABLE.iter().map(|t| t.0)
    }
    /// The stable catalogue ID, e.g. `"AD-5"`.
    pub fn id(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.1).unwrap_or("?")
    }
    /// The specification citation (`C` = IHI0033 Issue C, `A2` = IHI0011A).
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
        write!(f, "AHB {} {:?} ({}) at cycle {}: {}", self.rule.id(), self.rule, self.rule.cite(), self.cycle, self.msg)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub samples: u64,
    /// completed non-IDLE/BUSY transfers (data phases that finished)
    pub transfers: u64,
    pub writes: u64,
    pub reads: u64,
    /// bursts started, by HBURST
    pub bursts: [u64; 8],
    pub busy: u64,
    pub idle: u64,
    /// cycles with HREADY LOW
    pub wait_cycles: u64,
    pub errors: u64,
    pub excl_ok: u64,
    pub excl_fail: u64,
    /// accepted transfers with HMASTLOCK
    pub locked: u64,
    /// IDLE to NONSEQ / BUSY to SEQ changes taken while HREADY was LOW (C 3.7.1)
    pub wait_type_changes: u64,
    /// address changes during IDLE while HREADY was LOW
    pub idle_addr_changes: u64,
    /// IDLE issued as the cancel during an ERROR response
    pub error_cancels: u64,
}

#[derive(Clone, Debug)]
struct Burst {
    kind: u8,
    size: u8,
    write: bool,
    prot: u8,
    nonsec: bool,
    excl: bool,
    beats: Option<u32>,
    done: u32,
    start: u64,
    next: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Xfer {
    addr: u64,
    write: bool,
    size: u8,
    burst: u8,
    excl: bool,
    master: u32,
    prot: u8,
    nonsec: bool,
}

pub struct Checker {
    cfg: AhbCfg,
    pub violations: Vec<Violation>,
    pub stats: Stats,
    cycle: u64,
    in_reset: bool,
    seen_reset: bool,
    prev: Option<(AhbM, AhbS)>,
    burst: Option<Burst>,
    dp: Option<Xfer>,
    resv: Vec<Xfer>,
    lock: Option<(Option<u32>, Option<Option<usize>>)>,
    stall: u32,
    cfg_checked: bool,
}

impl Checker {
    pub fn new(cfg: AhbCfg) -> Self {
        Checker { cfg, violations: Vec::new(), stats: Stats::default(), cycle: 0, in_reset: true, seen_reset: false, prev: None, burst: None, dp: None, resv: Vec::new(), lock: None, stall: 0, cfg_checked: false }
    }

    pub fn cfg(&self) -> &AhbCfg {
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

    /// End of test: a data phase or a fixed-length burst still unfinished (SYS-2).
    pub fn finish(&mut self) {
        if self.dp.is_some() {
            self.v(Rule::OutstandingAtEnd, "a data phase is still in progress at the end");
        }
        if self.burst.as_ref().is_some_and(|b| b.beats.is_some_and(|n| b.done < n)) {
            self.v(Rule::OutstandingAtEnd, "a fixed-length burst is unfinished at the end");
        }
    }

    fn reset_state(&mut self) {
        self.prev = None;
        self.burst = None;
        self.dp = None;
        self.resv.clear();
        self.lock = None;
        self.stall = 0;
    }

    /// One clock edge. `reset_n` is `HRESETn` as sampled; `s` is the bus view (multiplexor output).
    pub fn sample(&mut self, reset_n: bool, m: &AhbM, s: &AhbS, x: &AhbXf) {
        crate::trace::note(&(reset_n, m, s));
        self.cycle += 1;
        self.stats.samples += 1;
        if !self.cfg_checked {
            self.cfg_checked = true;
            let b = self.cfg.data_bytes;
            if !(b.is_power_of_two() && b as u64 <= crate::lim("ahb_max_bytes", 128)) {
                self.v(Rule::CfgDataWidth, format!("data bus is {} bits", b * 8));
            }
        }
        if !reset_n {
            if m.htrans != IDLE {
                self.v(Rule::TransNotIdleInReset, format!("HTRANS = {} during reset", m.htrans));
            }
            if !s.hready {
                self.v(Rule::ReadyLowInReset, "HREADY LOW during reset");
            }
            self.in_reset = true;
            self.seen_reset = true;
            self.reset_state();
            return;
        }
        self.in_reset = false;
        let _ = self.seen_reset;
        if x.trans {
            self.v(Rule::XTrans, "HTRANS is X/Z");
        }
        if x.addr {
            self.v(Rule::XAddr, "HADDR is X/Z");
        }
        if x.ready {
            self.v(Rule::XReady, "HREADY is X/Z");
        }
        if x.resp {
            self.v(Rule::XResp, "HRESP is X/Z");
        }
        if x.ctl && m.htrans != IDLE {
            self.v(Rule::XCtl, "a control signal is X/Z in a non-IDLE transfer");
        }
        let prev = self.prev.take();
        let prev_err1 = prev.as_ref().is_some_and(|(_, ps)| ps.hresp && !ps.hready);

        // ---- response rules
        if s.hresp && s.hready && !prev_err1 {
            self.v(Rule::ErrorSingleCycle, "HRESP ERROR with HREADY HIGH without a preceding first ERROR cycle");
        }
        if prev_err1 && !(s.hresp && s.hready) {
            self.v(Rule::ErrorIncomplete, "the cycle after the first ERROR cycle is not ERROR with HREADY HIGH");
        }
        if self.dp.is_none() && (!s.hready || s.hresp) {
            self.v(Rule::IdleBusyResponse, format!("HREADY = {}, HRESP = {} with no transfer in its data phase", u8::from(s.hready), u8::from(s.hresp)));
        }
        if self.cfg.excl {
            if s.hexokay && !s.hready {
                self.v(Rule::ExokayNotReady, "HEXOKAY HIGH with HREADY LOW");
            }
            if s.hexokay && s.hresp {
                self.v(Rule::ExokayWithError, "HEXOKAY HIGH with HRESP ERROR");
            }
            if s.hexokay && s.hready && !self.dp.as_ref().is_some_and(|d| d.excl) {
                self.v(Rule::ExokayNonExcl, "HEXOKAY HIGH in response to a non-exclusive transfer");
            }
        }

        // ---- wait-state rules (the previous cycle had HREADY LOW)
        if let Some((pm, ps)) = prev.as_ref()
            && !ps.hready
        {
            self.stats.wait_cycles += 1;
            if !prev_err1 {
                let (pt, ct) = (pm.htrans, m.htrans);
                let incr_undef = pm.hburst == INCR;
                let allowed = pt == ct || (pt == IDLE && ct == NONSEQ) || (pt == BUSY && ct == SEQ) || (pt == BUSY && incr_undef);
                if !allowed {
                    self.v(Rule::WaitTransChange, format!("HTRANS {pt} -> {ct} while HREADY was LOW"));
                } else if pt != ct {
                    self.stats.wait_type_changes += 1;
                }
                let free = pt == IDLE || (pt == BUSY && incr_undef && ct != SEQ);
                if !free && pm.haddr != m.haddr {
                    self.v(Rule::WaitAddrChange, format!("HADDR {:#x} -> {:#x} while HREADY was LOW", pm.haddr, m.haddr));
                }
                if free && pt == IDLE && pm.haddr != m.haddr {
                    self.stats.idle_addr_changes += 1;
                }
                let ctl = |a: &AhbM| (a.hwrite, a.hsize, a.hburst, a.hprot, a.hmastlock, a.hnonsec, a.hexcl, a.hmaster, a.hauser);
                if !free && ctl(pm) != ctl(m) {
                    self.v(Rule::WaitCtlChange, "a control signal changed while HREADY was LOW");
                }
            }
            if let Some(d) = self.dp.clone()
                && d.write
            {
                let (lo, hi) = addr::lanes(d.addr, d.size, self.cfg.data_bytes, self.cfg.endian);
                let diff = (lo..=hi).any(|l| pm.wbyte(l) != m.wbyte(l));
                let strb_diff = self.cfg.write_strobes && (pm.hwstrb ^ m.hwstrb) & addr::lane_mask(d.addr, d.size, self.cfg.data_bytes, self.cfg.endian) != 0;
                if diff || strb_diff || (self.cfg.user_data_bits > 0 && pm.hwuser != m.hwuser) {
                    self.v(Rule::WdataUnstable, "HWDATA / HWSTRB / HWUSER changed in a write data phase while HREADY was LOW");
                }
            }
        }
        if !s.hready {
            self.stall += 1;
            if self.cfg.timeout > 0 && u64::from(self.stall) == crate::lim("ahb_timeout", u64::from(self.cfg.timeout)) + 1 {
                self.v(Rule::Timeout, format!("HREADY LOW for more than {} cycles", self.cfg.timeout));
            }
        } else {
            self.stall = 0;
        }

        // ---- the data phase completes
        if s.hready {
            if let Some(d) = self.dp.clone() {
                self.complete(&d, s, x);
            }
            self.accept(m, prev_err1);
        }
        self.prev = Some((m.clone(), s.clone()));
    }

    fn complete(&mut self, d: &Xfer, s: &AhbS, x: &AhbXf) {
        self.stats.transfers += 1;
        if d.write {
            self.stats.writes += 1;
        } else {
            self.stats.reads += 1;
        }
        if s.hresp {
            self.stats.errors += 1;
        }
        if d.write && x.wdata {
            self.v(Rule::XWdata, "HWDATA of an active lane is X/Z in a completing write");
        }
        if !d.write && !s.hresp && x.rdata {
            self.v(Rule::XRdata, "HRDATA of an active lane is X/Z in a completing read");
        }
        if d.excl && self.cfg.excl && !s.hresp {
            if d.write {
                let found = self.resv.iter().position(|r| r.master == d.master && r.addr == d.addr && r.size == d.size && r.prot == d.prot && r.burst == d.burst && r.nonsec == d.nonsec);
                if s.hexokay {
                    self.stats.excl_ok += 1;
                    if found.is_none() {
                        self.v(Rule::ExokayNoReservation, format!("exclusive write to {:#x} succeeded without a matching successful exclusive read", d.addr));
                    }
                } else {
                    self.stats.excl_fail += 1;
                }
                self.resv.retain(|r| r.master != d.master);
            } else if s.hexokay {
                self.stats.excl_ok += 1;
                self.resv.retain(|r| r.master != d.master);
                self.resv.push(d.clone());
            } else {
                self.stats.excl_fail += 1;
            }
        }
    }

    /// The address phase present at an edge with HREADY HIGH is accepted.
    fn accept(&mut self, m: &AhbM, prev_err1: bool) {
        let excl = self.cfg.excl && m.hexcl;
        match m.htrans {
            IDLE => {
                self.stats.idle += 1;
                if let Some(b) = &self.burst
                    && b.beats.is_some_and(|n| b.done < n)
                {
                    if prev_err1 {
                        self.stats.error_cancels += 1;
                    } else {
                        let msg = format!("{} burst abandoned after {} of {} beats by IDLE", addr::burst_name(b.kind), b.done, b.beats.unwrap_or(0));
                        self.v(Rule::FixedBurstEarlyEnd, msg);
                    }
                }
                self.burst = None;
            }
            BUSY => {
                self.stats.busy += 1;
                match self.burst.clone() {
                    None => self.v(Rule::BusyOutsideBurst, "BUSY with no burst in progress"),
                    Some(b) => {
                        self.same_ctl(&b, m);
                        if m.haddr != b.next {
                            self.v(Rule::BusyAddress, format!("BUSY address {:#x}, next beat is {:#x}", m.haddr, b.next));
                        }
                        if b.excl {
                            self.v(Rule::ExclMultiBeat, "BUSY in an exclusive transfer");
                        }
                    }
                }
            }
            NONSEQ => {
                if let Some(b) = &self.burst
                    && b.beats.is_some_and(|n| b.done < n)
                {
                    let msg = format!("{} burst abandoned after {} of {} beats by NONSEQ", addr::burst_name(b.kind), b.done, b.beats.unwrap_or(0));
                    self.v(Rule::FixedBurstEarlyEnd, msg);
                }
                let size = addr::size_bytes(m.hsize);
                if m.haddr & (size - 1) != 0 {
                    self.v(Rule::Unaligned, format!("{:#x} is not aligned to {} bytes", m.haddr, size));
                }
                if size > crate::lim("ahb_size_bus", self.cfg.data_bytes as u64) {
                    self.v(Rule::SizeExceedsBus, format!("HSIZE {} exceeds the {}-byte bus", m.hsize, self.cfg.data_bytes));
                }
                let beats = addr::beats(m.hburst);
                if let Some(n) = beats
                    && addr::is_incr(m.hburst)
                    && addr::crosses_1k(m.haddr, m.hsize, n)
                {
                    self.v(Rule::Cross1K, format!("{} of {} bytes from {:#x} crosses a 1KB boundary", addr::burst_name(m.hburst), size, m.haddr));
                }
                if !addr::hprot_valid(m.hprot, self.cfg.ext_mem) {
                    self.v(Rule::HprotInvalid, format!("HPROT {:#x} is not a permitted combination", m.hprot));
                }
                if excl {
                    if !matches!(m.hburst, SINGLE | INCR) {
                        self.v(Rule::ExclBurstType, format!("exclusive transfer with {}", addr::burst_name(m.hburst)));
                    }
                    if m.haddr & (size - 1) != 0 {
                        self.v(Rule::ExclAlign, format!("exclusive transfer {:#x} not aligned to {} bytes", m.haddr, size));
                    }
                    if self.dp.as_ref().is_some_and(|d| d.excl && d.master == m.hmaster) {
                        self.v(Rule::ExclOutstanding, "exclusive address phase while the data phase of an earlier exclusive transfer is in progress");
                    }
                }
                self.stats.bursts[(m.hburst & 7) as usize] += 1;
                self.burst = Some(Burst { kind: m.hburst, size: m.hsize, write: m.hwrite, prot: m.hprot, nonsec: m.hnonsec, excl, beats, done: 1, start: m.haddr, next: addr::next_addr(m.haddr, m.hsize, m.hburst) });
                if beats == Some(1) {
                    self.burst = None;
                }
            }
            _ => {
                match self.burst.clone() {
                    None => self.v(Rule::SeqOutsideBurst, "SEQ with no burst in progress"),
                    Some(b) => {
                        self.same_ctl(&b, m);
                        if m.haddr != b.next {
                            self.v(Rule::SeqAddress, format!("SEQ address {:#x}, expected {:#x}", m.haddr, b.next));
                        }
                        if m.haddr & (addr::size_bytes(b.size) - 1) != 0 {
                            self.v(Rule::Unaligned, format!("{:#x} is not aligned", m.haddr));
                        }
                        if b.kind == INCR && b.start >> crate::lim("ahb_1k_shift", 10) != m.haddr >> crate::lim("ahb_1k_shift", 10) {
                            self.v(Rule::Cross1K, format!("INCR burst from {:#x} reached {:#x}, across a 1KB boundary", b.start, m.haddr));
                        }
                        if b.excl || (self.cfg.excl && m.hexcl) {
                            self.v(Rule::ExclMultiBeat, "SEQ in an exclusive transfer");
                        }
                        let done = b.done + 1;
                        let finished = b.beats.is_some_and(|n| done >= n);
                        self.burst = if finished { None } else { Some(Burst { done, next: addr::next_addr(m.haddr, b.size, b.kind), ..b }) };
                    }
                }
            }
        }
        // locked sequences
        if m.hmastlock {
            if m.htrans >= NONSEQ {
                self.stats.locked += 1;
                let region = self.cfg.region_of(m.haddr);
                let (mut lm, mut lr) = self.lock.unwrap_or((None, None));
                if self.cfg.hmaster_bits > 0 {
                    match lm {
                        None => lm = Some(m.hmaster),
                        Some(h) if h != m.hmaster => self.v(Rule::LockedMasterChange, format!("HMASTER {h} -> {} inside a locked sequence", m.hmaster)),
                        _ => {}
                    }
                }
                if !self.cfg.regions.is_empty() {
                    match lr {
                        None => lr = Some(region),
                        Some(r) if r != region => self.v(Rule::LockedRegion, format!("locked sequence leaves region {r:?} for {region:?} at {:#x}", m.haddr)),
                        _ => {}
                    }
                }
                self.lock = Some((lm, lr));
            } else if self.lock.is_none() {
                self.lock = Some((None, None));
            }
        } else {
            self.lock = None;
        }
        self.dp = if m.htrans >= NONSEQ { Some(Xfer { addr: m.haddr, write: m.hwrite, size: m.hsize, burst: m.hburst, excl, master: m.hmaster, prot: m.hprot, nonsec: m.hnonsec }) } else { None };
    }

    fn same_ctl(&mut self, b: &Burst, m: &AhbM) {
        if m.hwrite != b.write {
            self.v(Rule::WriteChange, "HWRITE changed inside a burst");
        }
        if m.hsize != b.size {
            self.v(Rule::SizeChange, "HSIZE changed inside a burst");
        }
        if m.hburst != b.kind {
            self.v(Rule::BurstChange, "HBURST changed inside a burst");
        }
        if m.hprot != b.prot {
            self.v(Rule::ProtChange, "HPROT changed inside a burst");
        }
        if self.cfg.secure && m.hnonsec != b.nonsec {
            self.v(Rule::NonsecChange, "HNONSEC changed inside a burst");
        }
    }
}
