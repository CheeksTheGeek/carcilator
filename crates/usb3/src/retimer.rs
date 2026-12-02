// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A re-timer's Polling.SpeedDetect exit (USB 3.2 Appendix E.3.4.1): when it starts Polling.RxEQ for SuperSpeed operation, by revision (ECNs *Re-timer tPollingSCDLFPSTimeout Timer Update*
//! and *Retimer tPollingSCDLFPSTimeout timer*). The re-timer has two ports (0 = the one facing the downstream port, 1 = the one facing the upstream port); the events are the ones the
//! text names. `due` is the twin of the text (the instant the exit is due), `RetimerChecker` rule `U3-R1` compares the instant a re-timer is seen to start Polling.RxEQ (TSEQ on its
//! transmitters) with it. The models of this crate have no re-timer in the link; the twin and its checker are the digital content of the two ECNs.

use crate::rev::{Ecn, Rev};
use crate::rules::Rule;
use periph::Violation;

/// tPollingSCDLFPSTimeout (Table 7-12): 60 us, in ps.
pub const T_SCD_LFPS_PS: u64 = 60_000_000;
/// The time a re-timer has to act on the exit condition (ps; **defined here**: the text says "shall transition").
pub const SLACK_PS: u64 = 1_000_000;

/// What happened at the ports of a re-timer in Polling.SpeedDetect (times in ps; `None` = not yet).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpeedDetect {
    /// The SuperSpeed Polling.LFPS handshake completed at the receiver of this port.
    pub hs: [Option<u64>; 2],
    /// A successful SCD2 handshake at this port.
    pub scd2: [Option<u64>; 2],
    /// "Re-timer successfully observed on each port that at least four consecutive Polling.LFPS bursts are transmitted after receiving one": reached at this port.
    pub bursts: [Option<u64>; 2],
}

impl SpeedDetect {
    /// The instant Polling.RxEQ is due to start under revision `rev`, `None` while the exit condition cannot be met.
    ///
    /// R1.0 (E.3.4.1.1): one tPollingSCDLFPSTimeout timer "to monitor the absence of LFPS signal at both ports after the completion of the SuperSpeed Polling.LFPS handshake"
    /// (read here as: started when the handshake has completed at both receivers); exit on "the timeout of the tPollingSCDLFPSTimeout timer".
    /// The ECNs: a timer at each port started when the handshake completes at that port's receiver, the exit on "timeout ... on either one of the ports"; the update ECN also
    /// disables the timer "upon detecting successful SCD2 handshake" (before it expires).
    pub fn due(&self, rev: Rev) -> Option<u64> {
        let both_bursts = self.bursts[0].zip(self.bursts[1]).map(|(a, b)| a.max(b))?;
        let timer = rev.has(Ecn::RetimerPollTimer) || rev.has(Ecn::RetimerPollTimerUpdate);
        let expiry = if timer {
            let mut best: Option<u64> = None;
            for p in 0..2 {
                let Some(h) = self.hs[p] else { continue };
                let e = h + T_SCD_LFPS_PS;
                if rev.has(Ecn::RetimerPollTimerUpdate) && self.scd2[p].is_some_and(|s| s >= h && s <= e) {
                    continue; // the timer of this port was disabled by the SCD2 handshake
                }
                best = Some(best.map_or(e, |b: u64| b.min(e)));
            }
            best?
        } else {
            self.hs[0].zip(self.hs[1]).map(|(a, b)| a.max(b) + T_SCD_LFPS_PS)?
        };
        Some(expiry.max(both_bursts))
    }
}

/// Rule `U3-R1`: the instant a re-timer starts Polling.RxEQ.
pub struct RetimerChecker {
    rev: Rev,
    pub v: Vec<Violation<Rule>>,
}

impl RetimerChecker {
    pub fn new(rev: Rev) -> RetimerChecker {
        RetimerChecker { rev, v: Vec::new() }
    }
    pub fn rule_set(&self) -> Vec<&'static str> {
        let mut s: Vec<&'static str> = self.v.iter().map(|v| v.rule.id()).collect();
        s.sort_unstable();
        s.dedup();
        s
    }
    /// The re-timer started Polling.RxEQ at `t` (`None`: it has not by the end of the observation, `end`).
    pub fn observe(&mut self, log: &SpeedDetect, rx_eq: Option<u64>, end: u64) {
        let due = log.due(self.rev);
        match (due, rx_eq) {
            (Some(d), Some(t)) if t + SLACK_PS < d => self.v.push(Violation { rule: Rule::RetimerExit, t, msg: format!("Polling.RxEQ {} ns before the exit condition holds ({} ns)", (d - t) / 1000, d / 1000) }),
            (Some(d), Some(t)) if t > d + SLACK_PS => self.v.push(Violation { rule: Rule::RetimerExit, t, msg: format!("Polling.RxEQ {} ns after the exit condition held", (t - d) / 1000) }),
            (Some(d), None) if end > d + SLACK_PS => self.v.push(Violation { rule: Rule::RetimerExit, t: end, msg: format!("no Polling.RxEQ {} ns after the exit condition held", (end - d) / 1000) }),
            (None, Some(t)) => self.v.push(Violation { rule: Rule::RetimerExit, t, msg: "Polling.RxEQ although the exit condition does not hold".into() }),
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------
// A re-timer in the line of a testbench (README 13). **Defined here**: a Gen 1 re-timer at symbol level between two ports, which sits in the line as two wires; in Polling.SpeedDetect it
// forwards the LFPS only (E.3.4.1), watches the Polling.LFPS bursts at its receivers, and when its exit condition holds (E.3.4.1.2) it starts Polling.RxEQ: it transmits the TSEQ ordered sets
// of 6.4 on both transmitters (E.3.4.3.1) and then forwards the received symbols decoded and encoded again with its own running disparity (E.3.4.4, E.3.12.1: the 8b domain). A burst is
// "Polling.LFPS" when it lasts 0.5 .. 1.5 us (Table 6-29: tBurst 0.6 .. 1.4 us) and bursts are consecutive when they start at most 15 us apart (tRepeat 6 .. 14 us).

use crate::checker::{Encoder, LineItem};
use crate::code::{Dec, Rd, SUB, decode};
use crate::mac::Item;
use crate::code::COM;
use crate::sym::{D10_2, Sym, TSEQ_BODY};
use std::collections::VecDeque;

const BURST_MIN_PS: u64 = 500_000;
const BURST_MAX_PS: u64 = 1_500_000;
const REPEAT_MAX_PS: u64 = 15_000_000;

fn is_lfps(i: LineItem) -> bool {
    matches!(i, LineItem::Lfps | LineItem::Lfps1 | LineItem::LfpsBoth)
}

/// A completed Polling.LFPS burst.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Burst {
    pub start: u64,
    pub end: u64,
    /// Consecutive bursts up to and including this one.
    pub consec: u32,
}

/// Burst detector over a stream of per-tick samples.
#[derive(Clone, Copy, Debug, Default)]
pub struct BurstDet {
    in_run: bool,
    start: u64,
    prev_start: Option<u64>,
    consec: u32,
}

impl BurstDet {
    pub fn step(&mut self, t: u64, lfps: bool) -> Option<Burst> {
        if lfps {
            if !self.in_run {
                self.in_run = true;
                self.start = t;
            }
            return None;
        }
        if !self.in_run {
            return None;
        }
        self.in_run = false;
        let len = t - self.start;
        if !(BURST_MIN_PS..=BURST_MAX_PS).contains(&len) {
            self.consec = 0;
            self.prev_start = None;
            return None;
        }
        self.consec = if self.prev_start.is_some_and(|p| self.start - p <= REPEAT_MAX_PS) { self.consec + 1 } else { 1 };
        self.prev_start = Some(self.start);
        Some(Burst { start: self.start, end: t, consec: self.consec })
    }
}

/// What the ports of a re-timer saw: the `SpeedDetect` log of the checker rule and the first non-LFPS symbol on a transmitter (the start of Polling.RxEQ).
#[derive(Clone, Copy, Debug, Default)]
pub struct Observer {
    rx: [BurstDet; 2],
    tx: [BurstDet; 2],
    first_rx: [Option<u64>; 2],
    pub log: SpeedDetect,
    pub rx_eq: Option<u64>,
}

impl Observer {
    /// One sample of the two receivers and of the two transmitters (port 0 faces the downstream port, port 1 the upstream port).
    pub fn step(&mut self, t: u64, rx: [LineItem; 2], tx: [LineItem; 2]) {
        for p in 0..2 {
            if let Some(b) = self.rx[p].step(t, is_lfps(rx[p])) {
                self.first_rx[p].get_or_insert(b.start);
                if b.consec >= 2 {
                    self.log.hs[p].get_or_insert(b.end);
                }
            }
            if let Some(b) = self.tx[p].step(t, is_lfps(tx[p]))
                && b.consec >= 4
                && self.first_rx[p].is_some_and(|f| b.start > f)
            {
                self.log.bursts[p].get_or_insert(b.end);
            }
            if self.rx_eq.is_none() && !is_lfps(tx[p]) && tx[p] != LineItem::Idle {
                self.rx_eq = Some(t);
            }
        }
    }
}

/// Which text the re-timer implements: the ECN timer (a timer per port, the exit on either one's timeout) or the R1.0 one (one timer started when the handshake completed at both receivers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RtMode {
    PerPort,
    Single,
}

/// Defects of the re-timer (fault runs of rule `U3-R1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RtFault {
    None,
    /// Polling.RxEQ 30 us after the handshake instead of 60.
    Early,
    /// Polling.RxEQ 75 us after the handshake instead of 60.
    Late,
}

struct Dir {
    rd: Rd,
    free: bool,
    enc: Encoder,
    tseq: VecDeque<Sym>,
}

/// The re-timer.
pub struct ReTimer {
    mode: RtMode,
    fault: RtFault,
    tseq_sets: u32,
    obs: Observer,
    open: Option<u64>,
    /// Per transmitter: what is received from the other port, decoded and encoded again.
    dir: [Dir; 2],
}

impl ReTimer {
    pub fn new(mode: RtMode, fault: RtFault, tseq_sets: u32) -> ReTimer {
        let d = || Dir { rd: Rd::Minus, free: true, enc: Encoder::default(), tseq: VecDeque::new() };
        ReTimer { mode, fault, tseq_sets, obs: Observer::default(), open: None, dir: [d(), d()] }
    }
    pub fn log(&self) -> SpeedDetect {
        self.obs.log
    }
    pub fn open_at(&self) -> Option<u64> {
        self.open
    }
    fn timer_ps(&self) -> u64 {
        match self.fault {
            RtFault::None => T_SCD_LFPS_PS,
            RtFault::Early => 30_000_000,
            RtFault::Late => 75_000_000,
        }
    }
    fn exit_time(&self) -> Option<u64> {
        let l = &self.obs.log;
        let bursts = l.bursts[0].zip(l.bursts[1]).map(|(a, b)| a.max(b))?;
        let t = self.timer_ps();
        let expiry = match self.mode {
            RtMode::PerPort => l.hs[0].into_iter().chain(l.hs[1]).map(|h| h + t).min()?,
            RtMode::Single => l.hs[0].zip(l.hs[1]).map(|(a, b)| a.max(b) + t)?,
        };
        Some(expiry.max(bursts))
    }
    /// One tick: what the two receivers see in, what the two transmitters put out.
    pub fn step(&mut self, t: u64, rx: [LineItem; 2]) -> [LineItem; 2] {
        // the previous tick's outputs are what the observer pairs with this tick's inputs: keep it simple and observe inputs with the outputs of this tick below
        if self.open.is_none()
            && let Some(x) = self.exit_time()
            && t >= x
        {
            self.open = Some(t);
            for d in self.dir.iter_mut() {
                d.tseq.clear();
                for _ in 0..self.tseq_sets {
                    d.tseq.push_back(Sym::k(COM));
                    d.tseq.extend(TSEQ_BODY.iter().map(|&b| Sym::d(b)));
                    d.tseq.extend(std::iter::repeat_n(Sym::d(D10_2), 16));
                }
            }
        }
        let mut out = [LineItem::Idle; 2];
        for p in 0..2 {
            // transmitter `p` sends what receiver `1 - p` receives
            let src = rx[1 - p];
            out[p] = if self.open.is_none() {
                if is_lfps(src) { LineItem::Lfps } else { LineItem::Idle }
            } else {
                let d = &mut self.dir[p];
                if let Some(s) = d.tseq.pop_front() {
                    d.free = true;
                    d.enc.enc(Item::Sym(s))
                } else {
                    match src {
                        LineItem::Code(g) => {
                            let (mut dec, mut rd) = decode(g, d.rd);
                            if d.free && !matches!(dec, Dec::Ok { .. }) {
                                let other = if d.rd == Rd::Minus { Rd::Plus } else { Rd::Minus };
                                let (d2, r2) = decode(g, other);
                                if matches!(d2, Dec::Ok { .. }) {
                                    dec = d2;
                                    rd = r2;
                                }
                            }
                            d.free = false;
                            d.rd = rd;
                            let s = match dec {
                                Dec::Ok { d, k } | Dec::Disp { d, k } => Sym { d, k },
                                Dec::Invalid => Sym { d: SUB, k: true },
                            };
                            d.enc.enc(Item::Sym(s))
                        }
                        other => {
                            d.free = true;
                            other
                        }
                    }
                }
            };
        }
        self.obs.step(t, rx, out);
        out
    }
}
