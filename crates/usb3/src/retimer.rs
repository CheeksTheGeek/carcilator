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
