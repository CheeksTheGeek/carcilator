// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Avalon-MM protocol checker: every rule of `docs/ref/avalon/rules.md` (Avalon-MM section) as a named [`Rule`] with its citation.
//!
//! Feed one sample per clock edge to [`Checker::sample`]: the Host's and Agent's signal values present at that edge.
//!
//! Vocabulary. A *command cycle* has `read` or `write` asserted. It is *accepted* when `waitrequest` is LOW, or (with
//! `waitrequestAllowance` N > 0) when it is one of the first N command cycles of a `waitrequest` HIGH run (Avalon 3.5.2). With N = 0 a
//! command that meets `waitrequest` is *held*: it is presented unchanged until accepted (Avalon 3.2, 3.5.1). A write burst of
//! `burstcount` n is n accepted write beats; a read burst is one accepted command answered by n `readdatavalid` beats.

use std::collections::VecDeque;
use std::fmt;

use super::*;

/// One Avalon-MM rule. IDs, citations and statements are in `docs/ref/avalon/rules.md`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    ReadAndWrite,
    HoldChange,
    CmdDropped,
    AllowanceExceeded,
    ByteenableGap,
    BurstcountZero,
    BurstcountTooLarge,
    BurstFieldsChange,
    ReadInsideWriteBurst,
    BurstBoundary,
    BeginBurstMisplaced,
    BeginBurstMissing,
    ReadDataValidExcess,
    ReadTooEarly,
    PendingReadsExceeded,
    WriteRespExcess,
    WriteRespTooEarly,
    PendingWritesExceeded,
    ResponseSameCycle,
    ReservedResponse,
    LockIdle,
    LockNotReleased,
    BurstNeedsPipeline,
    SignalNotConfigured,
    XCtl,
    XWait,
    XResp,
    Timeout,
    OutstandingAtEnd,
}

/// (rule, catalogue ID, citation)
const TABLE: &[(Rule, &str, &str)] = &[
    (Rule::ReadAndWrite, "CMD-1", "AV 3.2 (derived)"),
    (Rule::HoldChange, "WR-1", "AV 3.2 waitrequest, 3.5.1, 3.5.5.1"),
    (Rule::CmdDropped, "WR-2", "AV 3.2 waitrequest, 3.5.1"),
    (Rule::AllowanceExceeded, "WR-3", "AV 3.3 waitrequestAllowance, 3.5.2"),
    (Rule::ByteenableGap, "BE-1", "AV 3.2 byteenable"),
    (Rule::BurstcountZero, "BC-1", "AV 3.2 burstcount, 3.5.5"),
    (Rule::BurstcountTooLarge, "BC-2", "AV 3.2 burstcount"),
    (Rule::BurstFieldsChange, "BC-3", "AV 3.3 constantBurstBehavior, 3.5.5.1"),
    (Rule::ReadInsideWriteBurst, "BC-4", "AV 3.5.5.1"),
    (Rule::BurstBoundary, "BC-5", "AV 3.3 burstOnBurstBoundariesOnly"),
    (Rule::BeginBurstMisplaced, "BB-1", "AV 3.2 beginbursttransfer, 3.5.5.1"),
    (Rule::BeginBurstMissing, "BB-2", "AV 3.5.5 (beginbursttransfer on the first cycle of each burst)"),
    (Rule::ReadDataValidExcess, "RD-1", "AV 3.2 readdatavalid, 3.5.5.2"),
    (Rule::ReadTooEarly, "RD-2", "AV 3.2 readdatavalid, 3.3 minimumResponseLatency"),
    (Rule::PendingReadsExceeded, "RD-3", "AV 3.3 maximumPendingReadTransactions"),
    (Rule::WriteRespExcess, "WRV-1", "AV 3.2 writeresponsevalid, 3.5.6"),
    (Rule::WriteRespTooEarly, "WRV-2", "AV 3.2 writeresponsevalid, 3.3 minimumResponseLatency"),
    (Rule::PendingWritesExceeded, "WRV-3", "AV 3.3 maximumPendingWriteTransactions"),
    (Rule::ResponseSameCycle, "RSP-1", "AV 3.5.6.2"),
    (Rule::ReservedResponse, "RSP-2", "AV 3.2 response"),
    (Rule::LockIdle, "LK-1", "AV 3.2 lock"),
    (Rule::LockNotReleased, "LK-2", "AV 3.2 lock"),
    (Rule::BurstNeedsPipeline, "CF-1", "AV 3.5.5"),
    (Rule::SignalNotConfigured, "CF-2", "AV 3.2 (derived)"),
    (Rule::XCtl, "X-1", "AV 3.2 (derived)"),
    (Rule::XWait, "X-2", "AV 3.2 waitrequest (derived)"),
    (Rule::XResp, "X-3", "AV 3.2 readdata, readdatavalid, response (derived)"),
    (Rule::Timeout, "SYS-1", "hygiene"),
    (Rule::OutstandingAtEnd, "SYS-2", "hygiene"),
];

impl Rule {
    /// Every rule, in catalogue order.
    pub fn all() -> impl Iterator<Item = Rule> {
        TABLE.iter().map(|t| t.0)
    }
    /// The stable catalogue ID, e.g. `"WR-2"`.
    pub fn id(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.1).unwrap_or("?")
    }
    /// The specification citation (`AV` = Avalon Interface Specifications 22.3).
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
        write!(f, "AVM {} {:?} ({}) at cycle {}: {}", self.rule.id(), self.rule, self.rule.cite(), self.cycle, self.msg)
    }
}

#[derive(Clone, Debug, Default)]
pub struct AvmStats {
    pub samples: u64,
    pub reads: u64,
    pub writes: u64,
    pub write_beats: u64,
    pub read_beats: u64,
    pub bursts: u64,
    /// cycles with a command and `waitrequest` HIGH
    pub wait_cycles: u64,
    /// command cycles accepted while `waitrequest` was HIGH (allowance)
    pub allowance_transfers: u64,
    pub max_pending_reads: u64,
    pub write_responses: u64,
    pub errors: u64,
    pub locked_cmds: u64,
}

struct PendRead {
    at: u64,
    left: u32,
}

pub struct Checker {
    cfg: AvmCfg,
    pub violations: Vec<Violation>,
    pub stats: AvmStats,
    cycle: u64,
    prev: Option<AvM>,
    held: bool,
    run: u32,
    wb_left: u32,
    wb_first: (u64, u32),
    reads: VecDeque<PendRead>,
    writes: VecDeque<u64>,
    lock_open: bool,
    stall: u32,
    cfg_checked: bool,
}

impl Checker {
    pub fn new(cfg: AvmCfg) -> Self {
        Checker { cfg, violations: Vec::new(), stats: AvmStats::default(), cycle: 0, prev: None, held: false, run: 0, wb_left: 0, wb_first: (0, 0), reads: VecDeque::new(), writes: VecDeque::new(), lock_open: false, stall: 0, cfg_checked: false }
    }

    pub fn cfg(&self) -> &AvmCfg {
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

    /// End of test: commands without their responses, a write burst or a lock sequence left open (SYS-2, LK-2).
    pub fn finish(&mut self) {
        if self.held || !self.reads.is_empty() || !self.writes.is_empty() || self.wb_left > 0 {
            self.v(Rule::OutstandingAtEnd, "a command or its response is still outstanding at the end");
        }
        if self.lock_open {
            self.v(Rule::LockNotReleased, "a locked sequence was never finished");
        }
    }

    fn clear(&mut self) {
        self.prev = None;
        self.held = false;
        self.run = 0;
        self.wb_left = 0;
        self.reads.clear();
        self.writes.clear();
        self.lock_open = false;
        self.stall = 0;
    }

    /// One clock edge. `reset_n` is the reset as sampled (LOW = reset).
    pub fn sample(&mut self, reset_n: bool, m: &AvM, s: &AvS, x: &AvXf) {
        amba::trace::note(&(reset_n, m, s));
        self.cycle += 1;
        self.stats.samples += 1;
        if !self.cfg_checked {
            self.cfg_checked = true;
            if self.cfg.burst_bits > 0 && !(self.cfg.rdv && self.cfg.waitrequest) {
                self.v(Rule::BurstNeedsPipeline, "a bursting interface needs waitrequest and readdatavalid");
            }
        }
        if !reset_n {
            self.clear();
            return;
        }
        let cfg = self.cfg.clone();
        let cmd = m.read || m.write;
        if x.read || x.write || (cmd && x.ctl) || (m.write && x.writedata) {
            self.v(Rule::XCtl, "read / write / address / byteenable / burstcount / write data is X/Z");
        }
        if cfg.waitrequest && x.waitrequest && cmd {
            self.v(Rule::XWait, "waitrequest is X/Z while a command is presented");
        }
        if m.read && m.write {
            self.v(Rule::ReadAndWrite, "read and write asserted in the same cycle");
        }
        if cmd && cfg.byteenable && m.byteenable != 0 {
            let tz = m.byteenable.trailing_zeros();
            let run = m.byteenable >> tz;
            if run & (run + 1) != 0 {
                self.v(Rule::ByteenableGap, format!("byteenable {:#x} has non-adjacent lanes", m.byteenable));
            }
        }
        // hold while the command is not accepted
        if self.held && let Some(p) = self.prev.clone() {
            if !cmd || m.read != p.read || m.write != p.write {
                self.v(Rule::CmdDropped, "read / write deasserted or changed while waitrequest was asserted");
            } else {
                let mut ch = Vec::new();
                if m.address != p.address {
                    ch.push("address");
                }
                if cfg.byteenable && m.byteenable != p.byteenable {
                    ch.push("byteenable");
                }
                if m.write && m.writedata != p.writedata {
                    ch.push("writedata");
                }
                if cfg.burst_bits > 0 && m.burstcount != p.burstcount {
                    ch.push("burstcount");
                }
                if cfg.lock && m.lock != p.lock {
                    ch.push("lock");
                }
                if !ch.is_empty() {
                    self.v(Rule::HoldChange, format!("{} changed while waitrequest was asserted", ch.join(", ")));
                }
            }
        }
        // acceptance
        let wr = cfg.waitrequest && s.waitrequest;
        if wr {
            if cmd {
                self.run += 1;
                self.stats.wait_cycles += 1;
            }
        } else {
            self.run = 0;
        }
        let mut accepted = cmd && (!wr || (cfg.allowance > 0 && u64::from(self.run) <= crate::lim("mm_allowance", u64::from(cfg.allowance))));
        if wr && cmd && cfg.allowance > 0 && u64::from(self.run) > crate::lim("mm_allowance", u64::from(cfg.allowance)) {
            self.v(Rule::AllowanceExceeded, format!("command cycle {} of a waitrequest run, waitrequestAllowance is {}", self.run, cfg.allowance));
            accepted = false;
        }
        if accepted && wr {
            self.stats.allowance_transfers += 1;
        }
        // burst framing and beginbursttransfer
        let new_burst_cycle = cmd && !self.held && (m.read || self.wb_left == 0);
        if m.beginbursttransfer && !new_burst_cycle {
            self.v(Rule::BeginBurstMisplaced, "beginbursttransfer asserted outside the first cycle of a burst");
        }
        let bc = if cfg.burst_bits > 0 { m.burstcount } else { 1 };
        if cfg.beginburst && new_burst_cycle && u64::from(bc) > crate::lim("mm_beginburst_gt1", 1) && !m.beginbursttransfer {
            self.v(Rule::BeginBurstMissing, "first cycle of a burst without beginbursttransfer");
        }
        if m.read && self.wb_left > 0 {
            self.v(Rule::ReadInsideWriteBurst, "read command inside a write burst");
        }
        if accepted {
            let first = m.read || self.wb_left == 0;
            if first {
                if cfg.burst_bits > 0 {
                    if m.burstcount == 0 {
                        self.v(Rule::BurstcountZero, "burstcount is 0");
                    }
                    if u64::from(m.burstcount) > crate::lim("mm_max_burst", u64::from(cfg.max_burst())) {
                        self.v(Rule::BurstcountTooLarge, format!("burstcount {} exceeds the maximum {}", m.burstcount, cfg.max_burst()));
                    }
                    if cfg.burst_boundary && u64::from(m.burstcount) > crate::lim("mm_burst_one", 1) && !m.address.is_multiple_of(u64::from(cfg.max_burst())) {
                        self.v(Rule::BurstBoundary, format!("burst at word address {:#x} does not start on a {}-word boundary", m.address, cfg.max_burst()));
                    }
                }
                if bc > 1 {
                    self.stats.bursts += 1;
                }
                if cfg.lock {
                    self.lock_open = m.lock;
                    if m.lock {
                        self.stats.locked_cmds += 1;
                    }
                }
            }
            if m.write {
                self.stats.write_beats += 1;
                if self.wb_left == 0 {
                    self.wb_left = bc.max(1);
                    self.wb_first = (m.address, m.burstcount);
                } else if cfg.constant_burst && (m.address != self.wb_first.0 || m.burstcount != self.wb_first.1) {
                    self.v(Rule::BurstFieldsChange, "address / burstcount changed inside a write burst (constantBurstBehavior)");
                }
                self.wb_left -= 1;
                if self.wb_left == 0 {
                    self.stats.writes += 1;
                    if cfg.wrv {
                        self.writes.push_back(self.cycle);
                        if cfg.max_pending_writes > 0 && self.writes.len() as u64 > crate::lim("mm_max_pending_writes", u64::from(cfg.max_pending_writes)) {
                            self.v(Rule::PendingWritesExceeded, format!("{} write responses pending, maximumPendingWriteTransactions is {}", self.writes.len(), cfg.max_pending_writes));
                        }
                    }
                }
            } else {
                self.stats.reads += 1;
                if cfg.rdv {
                    self.reads.push_back(PendRead { at: self.cycle, left: bc.max(1) });
                    self.stats.max_pending_reads = self.stats.max_pending_reads.max(self.reads.len() as u64);
                    if self.reads.len() as u64 > crate::lim("mm_max_pending_reads", u64::from(cfg.max_pending_reads)) {
                        self.v(Rule::PendingReadsExceeded, format!("{} read commands pending, maximumPendingReadTransactions is {}", self.reads.len(), cfg.max_pending_reads));
                    }
                }
            }
        }
        // responses
        if s.readdatavalid && s.writeresponsevalid {
            self.v(Rule::ResponseSameCycle, "readdatavalid and writeresponsevalid in the same cycle");
        }
        if s.readdatavalid {
            if !cfg.rdv {
                self.v(Rule::SignalNotConfigured, "readdatavalid on an interface without it");
            } else if let Some(f) = self.reads.front_mut() {
                if f.at + crate::lim("mm_min_resp_latency_rd", u64::from(cfg.min_resp_latency)) > self.cycle {
                    let at = f.at;
                    self.v(Rule::ReadTooEarly, format!("response {} cycle(s) after the command, minimumResponseLatency is {}", self.cycle - at, cfg.min_resp_latency));
                }
                let f = self.reads.front_mut().expect("front");
                f.left -= 1;
                if f.left == 0 {
                    self.reads.pop_front();
                }
                self.stats.read_beats += 1;
            } else {
                self.v(Rule::ReadDataValidExcess, "readdatavalid with no read beat outstanding");
            }
            if cfg.response && s.response != RESP_OKAY {
                self.stats.errors += 1;
            }
        }
        if s.writeresponsevalid {
            if !cfg.wrv {
                self.v(Rule::SignalNotConfigured, "writeresponsevalid on an interface without it");
            } else if let Some(&at) = self.writes.front() {
                if at + crate::lim("mm_min_resp_latency_wr", u64::from(cfg.min_resp_latency)) > self.cycle {
                    self.v(Rule::WriteRespTooEarly, format!("write response {} cycle(s) after the last beat, minimumResponseLatency is {}", self.cycle - at, cfg.min_resp_latency));
                }
                self.writes.pop_front();
                self.stats.write_responses += 1;
            } else {
                self.v(Rule::WriteRespExcess, "writeresponsevalid with no write command outstanding");
            }
            if cfg.response && s.response != RESP_OKAY {
                self.stats.errors += 1;
            }
        }
        if (s.readdatavalid || s.writeresponsevalid) && cfg.response && s.response == RESP_RESERVED {
            self.v(Rule::ReservedResponse, "response 01 is reserved");
        }
        if (cfg.rdv && x.rdv) || (cfg.wrv && x.wrv) || ((s.readdatavalid || s.writeresponsevalid) && x.response && cfg.response) || (s.readdatavalid && x.readdata) {
            self.v(Rule::XResp, "readdatavalid / writeresponsevalid / readdata / response is X/Z when it is used");
        }
        if cfg.lock && m.lock && !cmd && !self.lock_open {
            self.v(Rule::LockIdle, "lock asserted with no command and no locked sequence open");
        }
        self.held = cmd && wr && cfg.allowance == 0;
        // watchdog
        let busy = self.held || !self.reads.is_empty() || !self.writes.is_empty();
        if busy && !(accepted || s.readdatavalid || s.writeresponsevalid) {
            self.stall += 1;
            if cfg.timeout > 0 && u64::from(self.stall) == crate::lim("mm_timeout", u64::from(cfg.timeout)) + 1 {
                self.v(Rule::Timeout, format!("no progress for {} cycles", cfg.timeout));
            }
        } else {
            self.stall = 0;
        }
        self.prev = Some(m.clone());
    }
}
