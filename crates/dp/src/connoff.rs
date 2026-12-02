// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CONNECTED_OFF power state of a DP sink (DP2 5.2.5.1.2, 5.2.5.1.2.1, 5.2.5.1.2.2; CONNECTED_OFF_ENTRY_REQUESTED, 02005h bit 4, Table 2-192 LINK_SERVICE_IRQ_VECTOR_ESI0).
//! The sink sets the bit and pulses IRQ_HPD to ask for the state. If the upstream device writes 1 to clear the bit within 1 s of the IRQ_HPD, the sink enters CONNECTED_OFF, which is
//! the OFF state with HPD kept asserted; otherwise the sink de-asserts HPD, clears the bit and is OFF (not CONNECTED_OFF). The rule is DP-W6. The 1 s timer cannot run in a symbol-clock testbench (one simulated
//! second of link time); the E2E run is the dual-mode testbench with a 1 us clock (`rtl/dp_ref/dp_dm.sv` role 2, README section 35).

use crate::rules::Rule;

/// The timeout of the request (DP2 5.2.5.1.2.1).
pub const TIMEOUT_PS: u64 = 1_000_000_000_000;
/// How late after the 1 s the sink may take to de-assert HPD (defined here: the specification gives no tolerance, an implementation needs some clock).
pub const SLACK_PS: u64 = 10_000_000_000;

#[derive(Default)]
pub struct ConnOff {
    pub viol: Vec<(Rule, String)>,
    t_req: Option<u64>,
    cleared: bool,
    hpd: bool,
    gone: bool,
    /// Entries into CONNECTED_OFF and requests that timed out into OFF.
    pub entered: u64,
    pub timed_out: u64,
}

impl ConnOff {
    pub fn new() -> ConnOff {
        ConnOff { hpd: true, ..Default::default() }
    }

    fn v(&mut self, m: String) {
        if !crate::mutation::off(Rule::ConnectedOff.id()) {
            self.viol.push((Rule::ConnectedOff, m));
        }
    }

    /// The sink set CONNECTED_OFF_ENTRY_REQUESTED and started the IRQ_HPD pulse at `t`.
    pub fn request(&mut self, t: u64) {
        self.t_req = Some(t);
        self.cleared = false;
    }

    /// The upstream device wrote 1 to clear the bit at `t`.
    pub fn upstream_clear(&mut self, t: u64) {
        let Some(t0) = self.t_req else { return };
        if self.cleared {
            return;
        }
        if t <= t0 + crate::mutation::limu("W6_timeout_ps", TIMEOUT_PS) {
            self.cleared = true;
            self.entered += 1;
        }
    }

    /// The upstream device was disconnected: the sink leaves CONNECTED_OFF for OFF (5.2.5.1.2.2).
    pub fn upstream_gone(&mut self) {
        self.gone = true;
    }

    /// HPD of the sink changed at `t`.
    pub fn hpd(&mut self, t: u64, level: bool) {
        let was = std::mem::replace(&mut self.hpd, level);
        if !was || level {
            return;
        }
        // HPD fell
        match self.t_req {
            Some(t0) if self.cleared && !self.gone => {
                self.v(format!("HPD de-asserted at {t} ps in CONNECTED_OFF (requested at {t0} ps, the bit cleared in time): the state keeps HPD asserted"));
            }
            Some(t0) if !self.cleared => {
                let due = t0 + crate::mutation::limu("W6_timeout_ps", TIMEOUT_PS);
                if t < due {
                    self.v(format!("HPD de-asserted {} ps after the request, before the upstream device's 1 s ended", t - t0));
                } else if t > due + crate::mutation::limu("W6_slack_ps", SLACK_PS) {
                    self.v(format!("HPD de-asserted {} ps after the 1 s timeout", t - due));
                } else {
                    self.timed_out += 1;
                }
                self.t_req = None;
            }
            _ => {}
        }
    }

    /// End of the run at `t`: a request the upstream device did not clear must have taken the sink to OFF by now.
    pub fn finish(&mut self, t: u64) {
        if let Some(t0) = self.t_req
            && !self.cleared
            && self.hpd
            && t > t0 + crate::mutation::limu("W6_timeout_ps", TIMEOUT_PS) + crate::mutation::limu("W6_slack_ps", SLACK_PS)
        {
            self.v(format!("the request of {t0} ps was not cleared within 1 s and HPD is still asserted at {t} ps"));
        }
    }
}
