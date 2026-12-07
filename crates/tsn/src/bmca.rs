// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The best timeTransmitter clock algorithm of IEEE Std 802.1AS-2025 10.3: systemIdentity (10.3.2), synchronization tree priority vectors (10.3.4), the priority vector
//! calculations (10.3.5) and the PTP Port state assignment (10.3.6.1), as pure functions, and the checker of a design's decisions (`TSN-B*`).
//!
//! Every component of a priority vector is compared as an unsigned number, a lesser value is better and earlier components are more significant (10.3.4): the derived ordering of
//! the structures below is exactly that order.

use crate::mutation::lim;
use crate::rules::{BmcaRule, Log};

/// systemIdentity (10.3.2): priority1, clockClass, clockAccuracy, offsetScaledLogVariance, priority2, clockIdentity: 14 octets, most significant first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SystemId {
    pub priority1: u8,
    pub clock_class: u8,
    pub clock_accuracy: u8,
    pub log_variance: u16,
    pub priority2: u8,
    pub clock_id: [u8; 8],
}

impl SystemId {
    pub fn octets(&self) -> [u8; 14] {
        let mut o = [0u8; 14];
        o[0] = self.priority1;
        o[1] = self.clock_class;
        o[2] = self.clock_accuracy;
        o[3..5].copy_from_slice(&self.log_variance.to_be_bytes());
        o[5] = self.priority2;
        o[6..14].copy_from_slice(&self.clock_id);
        o
    }
    /// grandmaster-capable: priority1 below 255 (8.6.2.1, 10.3.2).
    pub fn gm_capable(&self) -> bool {
        self.priority1 < 255
    }
}

/// A synchronization tree priority vector (10.3.4): {rootSystemIdentity : stepsRemoved : sourcePortIdentity : receiving portNumber}.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PriorityVector {
    pub root: SystemId,
    pub steps: u16,
    pub src_clock: [u8; 8],
    pub src_port: u16,
    pub rx_port: u16,
}

impl PriorityVector {
    /// The 32 octets of the concatenation in the order of 10.3.4 (compared as one multi-octet number, 10.3.5 NOTE).
    pub fn octets(&self) -> [u8; 34] {
        let mut o = [0u8; 34];
        o[..14].copy_from_slice(&self.root.octets());
        o[14..16].copy_from_slice(&self.steps.to_be_bytes());
        o[16..24].copy_from_slice(&self.src_clock);
        o[24..26].copy_from_slice(&self.src_port.to_be_bytes());
        o[26..28].copy_from_slice(&self.rx_port.to_be_bytes());
        o
    }
    /// gmPathPriorityVector: one more step (10.3.5).
    pub fn gm_path(&self) -> PriorityVector {
        PriorityVector { steps: self.steps + 1, ..*self }
    }
}

/// Is `a` better than `b`: lexicographically less, with the grandmaster-capable root always better than a non-capable one (10.3.4).
pub fn better(a: &PriorityVector, b: &PriorityVector) -> bool {
    let (ca, cb) = (a.root.gm_capable(), b.root.gm_capable());
    if ca != cb {
        return ca;
    }
    a.octets() < b.octets()
}

/// 10.3.5: the messagePriorityVector replaces the portPriorityVector if it is better, or if it comes from the same timeTransmitter PTP Instance and Port as the current one.
pub fn supersedes(msg: &PriorityVector, port: &PriorityVector) -> bool {
    better(msg, port) || (msg.src_clock == port.src_clock && msg.src_port == port.src_port)
}

/// systemPriorityVector of a PTP Instance with systemIdentity `s`: {SS : 0 : {CS : 0} : 0}.
pub fn system_vector(s: SystemId) -> PriorityVector {
    PriorityVector { root: s, steps: 0, src_clock: s.clock_id, src_port: 0, rx_port: 0 }
}

/// The PTP Port states of 10.3.6.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortState {
    Disabled,
    TimeTransmitter,
    TimeReceiver,
    Passive,
}

/// One PTP Port of an instance: whether it is operational and asCapable and the portPriorityVector it holds from the Announce messages received (None: none yet).
#[derive(Clone, Copy, Debug)]
pub struct PortIn {
    pub operational: bool,
    pub as_capable: bool,
    pub received: Option<PriorityVector>,
}

/// The reference decisions of the BTCA for an instance with systemIdentity `sys` and the ports `ports` (port numbers 1, 2, ...): the gmPriorityVector, whether the instance is the root,
/// and the state of each port (10.3.5, 10.3.6.1).
pub fn decide(sys: SystemId, ports: &[PortIn]) -> (PriorityVector, bool, Vec<PortState>) {
    decide_with(sys, ports, &better)
}

/// [`decide`] with the comparison `cmp` of a design under test: the decisions the design must have taken given the outcomes of its own comparisons (what `TSN-B1` judges separately).
pub fn decide_with(sys: SystemId, ports: &[PortIn], cmp: &dyn Fn(&PriorityVector, &PriorityVector) -> bool) -> (PriorityVector, bool, Vec<PortState>) {
    let sysv = system_vector(sys);
    let mut best = sysv;
    let mut best_port: Option<usize> = None;
    for (i, p) in ports.iter().enumerate() {
        if !(p.operational && p.as_capable) {
            continue;
        }
        if let Some(rv) = p.received {
            if rv.src_clock == sys.clock_id {
                continue; // a message from this instance itself is not a gmPathPriorityVector candidate (10.3.5)
            }
            let g = PriorityVector { rx_port: i as u16 + 1, ..rv.gm_path() };
            if cmp(&g, &best) {
                best = g;
                best_port = Some(i);
            }
        }
    }
    let is_root = best_port.is_none();
    let mut st = Vec::new();
    for (i, p) in ports.iter().enumerate() {
        st.push(if !(p.operational && p.as_capable) {
            PortState::Disabled
        } else if Some(i) == best_port {
            PortState::TimeReceiver
        } else {
            // the timeTransmitterPriorityVector of this port: the gm vector with this instance and port substituted (10.3.5)
            let tt = PriorityVector { src_clock: sys.clock_id, src_port: i as u16 + 1, rx_port: i as u16 + 1, ..best };
            match p.received {
                Some(rv) if !cmp(&tt, &rv) => PortState::Passive,
                _ => PortState::TimeTransmitter,
            }
        });
    }
    (best, is_root, st)
}

/// Judge a design's decisions against the reference (`TSN-B3`, `TSN-B4`).
pub fn check_decision(sys: SystemId, ports: &[PortIn], dut_gm: &PriorityVector, dut_states: &[PortState], log: &mut Log<BmcaRule>) {
    check_decision_with(sys, ports, &better, dut_gm, dut_states, log);
}

/// [`check_decision`] given the outcomes `cmp` of the design's own comparisons (`TSN-B3`, `TSN-B4` are judged on the decisions those outcomes lead to).
pub fn check_decision_with(sys: SystemId, ports: &[PortIn], cmp: &dyn Fn(&PriorityVector, &PriorityVector) -> bool, dut_gm: &PriorityVector, dut_states: &[PortState], log: &mut Log<BmcaRule>) {
    let (gm, _, st) = decide_with(sys, ports, cmp);
    if dut_gm.root != gm.root || i64::from(dut_gm.steps) != lim("B3.steps", i64::from(gm.steps)) {
        log.report(BmcaRule::Selection, 0, format!("the design selects root {:?} at {} steps, the algorithm of 10.3.5 gives {:?} at {}", dut_gm.root, dut_gm.steps, gm.root, gm.steps));
    }
    for (i, (d, w)) in dut_states.iter().zip(&st).enumerate() {
        if d != w {
            log.report(BmcaRule::PortState, 0, format!("port {} is {:?}, 10.3.6.1 gives {:?}", i + 1, d, w));
        }
    }
}

/// The Announce message fields a Port transmits must carry the first three components of its timeTransmitterPriorityVector (10.3.5; 10.6.3.2.2 .. 10.6.3.2.6): the grandmaster's
/// identity and the stepsRemoved of the transmitting instance (`TSN-B2`).
pub fn check_announce(sys: SystemId, ports: &[PortIn], port: usize, sent: &PriorityVector, log: &mut Log<BmcaRule>) {
    check_announce_with(sys, ports, &better, port, sent, log);
}

/// [`check_announce`] given the outcomes `cmp` of the design's own comparisons.
pub fn check_announce_with(sys: SystemId, ports: &[PortIn], cmp: &dyn Fn(&PriorityVector, &PriorityVector) -> bool, port: usize, sent: &PriorityVector, log: &mut Log<BmcaRule>) {
    let (gm, _, _) = decide_with(sys, ports, cmp);
    if sent.root != gm.root || i64::from(sent.steps) != lim("B2.steps", i64::from(gm.steps)) {
        log.report(BmcaRule::AnnounceFields, 0, format!("port {} announces root {:?} at {} steps, its timeTransmitterPriorityVector has {:?} at {}", port + 1, sent.root, sent.steps, gm.root, gm.steps));
    }
}

/// `TSN-B5`: announceReceiptTimeout (10.7.3.2): default 3, range 2 through 255; the time a time receiver port waits for an Announce is that many announce intervals.
pub fn check_announce_timeout(timeout: u32, log: &mut Log<BmcaRule>) -> Option<u64> {
    if !crate::within!(timeout, "B5", (2, 255)) {
        log.report(BmcaRule::AnnounceTimeout, 0, format!("announceReceiptTimeout {timeout} is outside 2 .. 255"));
        return None;
    }
    Some(u64::from(timeout))
}

/// The announce receipt timeout in ps for an interval 2^log_announce s.
pub fn announce_timeout_ps(timeout: u32, log_announce: i8) -> u64 {
    u64::from(timeout) * crate::gptp::interval_ps(log_announce)
}

/// Rule `TSN-B1`: the ordering of priority vectors: check a design's comparison function against the reference order on `cases` (pairs of vectors).
pub fn check_order(cases: &[(PriorityVector, PriorityVector)], dut_better: &dyn Fn(&PriorityVector, &PriorityVector) -> bool, log: &mut Log<BmcaRule>) {
    for (a, b) in cases {
        if dut_better(a, b) != better(a, b) && lim("B1.on", 1) == 1 {
            log.report(BmcaRule::VectorOrder, 0, format!("the design orders {a:?} against {b:?} differently from 10.3.4"));
        }
    }
}
