// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The credit-based shaper transmission selection algorithm (IEEE Std 802.1Q-2022 8.6.8.2, bandwidth parameters 34.3, Annex L) in exact integer arithmetic, and the configuration
//! rules `TSN-C2` .. `TSN-C5` (with the managed objects of Qdx-2024).
//!
//! Credit is held in scaled picobits: a slope in bits per second times a time in picoseconds is a number of 10^-12 bits, and the scale is the GateOpenTime of the queue
//! (so that the idleSlope of 8.6.8.2 d), `operIdleSlope x OperCycleTime / GateOpenTime`, stays exact). With no gate control list the scale is 1.

use crate::mutation::lim;
use crate::rules::{CbsRule, Log};
use periph::Ps;

/// One credit-based shaper queue.
#[derive(Clone, Debug)]
pub struct Cbs {
    /// scaled picobits gained per ps while idle with the gate open: operIdleSlope x OperCycleTime
    up: i128,
    /// scaled picobits per ps while transmitting: operIdleSlope x OperCycleTime - portTransmitRate x GateOpenTime
    down: i128,
    /// credit in scaled picobits
    pub credit: i128,
    pub transmit: bool,
    pub gate_open: bool,
    pub nonempty: bool,
    /// a preemptable frame of this queue was interrupted and is waiting in the MAC (8.6.8.2 f))
    pub interrupted: bool,
    pub last: Ps,
    scale: i128,
}

impl Cbs {
    /// `idle_bps` is operIdleSlope(N), `rate_bps` portTransmitRate; `cycle` and `open` are OperCycleTime and GateOpenTime in ps for a queue with a gate control list, or 1 and 1.
    pub fn new(rate_bps: u64, idle_bps: u64, cycle: Ps, open: Ps) -> Cbs {
        let (c, o) = (cycle.max(1) as i128, open.max(1) as i128);
        let up = idle_bps as i128 * c;
        Cbs { up, down: up - rate_bps as i128 * o, credit: 0, transmit: false, gate_open: true, nonempty: false, interrupted: false, last: 0, scale: o }
    }

    /// The credit in bits as a rational `(numerator, denominator)`.
    pub fn credit_bits(&self) -> (i128, i128) {
        (self.credit, 1_000_000_000_000 * self.scale)
    }

    /// Integrate from `self.last` to `t` with the current flags (8.6.8.2 f): credit rises at idleSlope while not transmitting with the gate open, falls at sendSlope while transmitting,
    /// and a positive credit of an empty, idle, open queue is set to zero).
    pub fn advance(&mut self, t: Ps) {
        if t <= self.last {
            return;
        }
        let dt = (t - self.last) as i128;
        self.last = t;
        if self.transmit {
            self.credit += self.down * dt;
        } else if self.gate_open {
            if !self.nonempty && !self.interrupted {
                self.credit = if self.credit > 0 { 0 } else { (self.credit + self.up * dt).min(0) };
            } else {
                self.credit += self.up * dt;
            }
        }
        // a positive credit with nothing queued is zeroed "at any time": also at the end of a transmission handled by set()
    }

    /// Set the flags at time `t` (after integrating to `t`) and apply the zeroing rule at that instant.
    pub fn set(&mut self, t: Ps, transmit: Option<bool>, gate_open: Option<bool>, nonempty: Option<bool>) {
        self.advance(t);
        if let Some(v) = transmit {
            self.transmit = v;
        }
        if let Some(v) = gate_open {
            self.gate_open = v;
        }
        if let Some(v) = nonempty {
            self.nonempty = v;
        }
        if !self.nonempty && !self.interrupted && !self.transmit && self.gate_open && self.credit > 0 {
            self.credit = 0;
        }
    }

    /// Compare the credit with `num / den` bits: Less, Equal or Greater.
    pub fn credit_cmp(&self, num: i128, den: i128) -> std::cmp::Ordering {
        // credit_sp / (10^12 x scale) against num / den
        (self.credit * den).cmp(&(num * 1_000_000_000_000 * self.scale))
    }

    /// transmitAllowed (8.6.8.2 h).
    pub fn allowed(&self) -> bool {
        self.credit >= lim("C1.credit_min", 0) as i128
    }

    /// The time after which credit is zero or positive, with the flags as they are (queue not empty, gate open, not transmitting); None when it never rises.
    pub fn wait_for_allowed(&self) -> Option<Ps> {
        if self.credit >= 0 {
            return Some(0);
        }
        if self.up <= 0 {
            return None;
        }
        Some(((-self.credit) as u128).div_ceil(self.up as u128) as Ps)
    }
}

/// The configuration of the credit-based shaper classes of a Port (Qdx-2024 cbsa-parameter-table, 12.20.1, 34.3).
#[derive(Clone, Debug)]
pub struct CbsPortCfg {
    pub rate_bps: u64,
    /// per traffic class: `Some(operIdleSlope)` for a credit-based shaper class, `None` for strict priority
    pub idle: [Option<u64>; 8],
    /// per traffic class: maxFrameSize and maxInterferenceSize in bits (Annex L), 0 = not configured
    pub max_frame_bits: [u64; 8],
    pub max_interf_bits: [u64; 8],
    /// per traffic class: deltaBandwidth in percent of portTransmitRate (34.3.1) and lockClassBandwidth (34.3.2)
    pub delta_pct: [u64; 8],
    pub lock: [bool; 8],
    /// the declared sendSlope per class (None: derived)
    pub send_slope: [Option<i64>; 8],
}

impl CbsPortCfg {
    /// The rules `TSN-C2` .. `TSN-C5` (the numbers are exact integers: no floating point).
    pub fn check(&self, log: &mut Log<CbsRule>) {
        let mut any_sp = false;
        let mut seen_cbs = false; // scanning from the highest class down: a strict priority class above a CBS class breaks C4
        let mut bad_order = false;
        for tc in (0..8).rev() {
            match self.idle[tc] {
                Some(_) => {
                    if any_sp {
                        bad_order = true;
                    }
                    seen_cbs = true;
                }
                None => any_sp = true,
            }
        }
        let n_cbs = self.idle.iter().flatten().count();
        if n_cbs > 0 && (bad_order || !any_sp) {
            log.report(CbsRule::ClassOrder, 0, "credit-based shaper classes are not all above the strict priority classes, or no strict priority class exists".into());
        }
        let _ = seen_cbs;
        for tc in 0..8 {
            let Some(idle) = self.idle[tc] else { continue };
            if idle as i128 > lim("C2.idle_max", self.rate_bps as i64) as i128 {
                log.report(CbsRule::IdleSlopeMax, 0, format!("class {tc}: idleSlope {idle} exceeds portTransmitRate {}", self.rate_bps));
            }
            if let Some(s) = self.send_slope[tc] {
                if i128::from(s) != i128::from(idle) - i128::from(self.rate_bps) + lim("C3.send_delta", 0) as i128 {
                    log.report(CbsRule::SendSlope, 0, format!("class {tc}: sendSlope {s} is not idleSlope {idle} - portTransmitRate {}", self.rate_bps));
                }
            }
        }
        // C5: for a class N with lock false: sum over classes >= N with lock false of operIdleSlope <= sum of their deltaBandwidth% of the rate (34.3.1);
        // with lock true: operIdleSlope(N) <= deltaBandwidth(N)% (34.3.2)
        for tc in 0..8 {
            let Some(idle) = self.idle[tc] else { continue };
            let lim_bps: u128;
            let used: u128;
            if self.lock[tc] {
                lim_bps = u128::from(self.rate_bps) * u128::from(self.delta_pct[tc]) / 100;
                used = u128::from(idle);
            } else {
                let mut d = 0u128;
                let mut u = 0u128;
                for h in tc..8 {
                    if !self.lock[h] {
                        d += u128::from(self.delta_pct[h]);
                        u += u128::from(self.idle[h].unwrap_or(0));
                    }
                }
                lim_bps = u128::from(self.rate_bps) * d / 100;
                used = u;
            }
            if used as i128 > lim("C5.reservable", lim_bps as i64) as i128 {
                log.report(CbsRule::Reservable, 0, format!("class {tc}: reserved {used} b/s exceeds the reservable {lim_bps} b/s"));
            }
        }
    }
}

impl CbsPortCfg {
    /// `TSN-C6`: with a gate control list the idleSlope of a queue is operIdleSlope x OperCycleTime / GateOpenTime (8.6.8.2 d)) and "can never exceed portTransmitRate".
    pub fn check_gated(&self, tc: usize, cycle: Ps, open: Ps, log: &mut Log<CbsRule>) {
        let Some(idle) = self.idle[tc] else { return };
        if open == 0 {
            log.report(CbsRule::GatedSlope, 0, format!("class {tc}: a credit-based shaper queue whose gate is never open"));
            return;
        }
        let eff_num = i128::from(idle) * cycle as i128;
        let lim_num = i128::from(lim("C6.rate", self.rate_bps as i64)) * open as i128;
        if eff_num > lim_num {
            log.report(CbsRule::GatedSlope, 0, format!("class {tc}: idleSlope {idle} x {cycle} / {open} exceeds portTransmitRate {}", self.rate_bps));
        }
    }
}

/// loCredit of Equation (L-2) in bits: maxFrameSize (bits) x sendSlope / portTransmitRate, as a rational (numerator over rate).
pub fn lo_credit(max_frame_bits: u64, idle_bps: u64, rate_bps: u64) -> (i128, i128) {
    (i128::from(max_frame_bits) * (i128::from(idle_bps) - i128::from(rate_bps)), i128::from(rate_bps))
}

/// hiCredit of Equation (L-3) in bits: maxInterferenceSize (bits) x idleSlope / portTransmitRate.
pub fn hi_credit(max_interference_bits: u64, idle_bps: u64, rate_bps: u64) -> (i128, i128) {
    (i128::from(max_interference_bits) * i128::from(idle_bps), i128::from(rate_bps))
}
