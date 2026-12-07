// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CONNECTED_OFF power state of a DP sink (DP2 5.2.5.1.2, 5.2.5.1.2.1, 5.2.5.1.2.2; CONNECTED_OFF_ENTRY_REQUESTED, 02005h bit 4, Table 2-192 LINK_SERVICE_IRQ_VECTOR_ESI0).
//! The sink sets the bit and generates an IRQ_HPD pulse to ask for the state. If the upstream device writes 1 to clear the bit within 1 s of the IRQ_HPD, the sink enters CONNECTED_OFF, which
//! is the OFF state with HPD kept asserted; otherwise the sink de-asserts HPD, clears the bit and is OFF (not CONNECTED_OFF). The rule is DP-W6.
//!
//! The checker is driven by what is on the wires: HPD edges (`hpd`: a low pulse of at most 2 ms is an IRQ_HPD, a longer low is a de-assertion, DP2 3.3 / Table 3-4) and the AUX
//! transactions (`aux`: a read of 02005h that returns bit 4 set, a write of 1 to bit 4 that the sink acknowledged). The request and the clear are DPCD accesses over the AUX_CH, not wires.
//! The 1 s timer cannot run in a symbol-clock testbench (one simulated second of link time); the E2E run is the dual-mode testbench with a 0.5 us clock
//! (`rtl/dp_ref/dp_dm.sv` role 2, README section 35).

use crate::aux::{Rep, Req};
use crate::rules::Rule;

/// The timeout of the request (DP2 5.2.5.1.2.1).
pub const TIMEOUT_PS: u64 = 1_000_000_000_000;
/// How late after the 1 s the sink may take to de-assert HPD (defined here: the specification gives no tolerance, an implementation needs some clock).
pub const SLACK_PS: u64 = 10_000_000_000;
/// An HPD low pulse longer than this is a de-assertion, not an IRQ_HPD (DP2 Table 3-4: IRQ_HPD 0.5 .. 1 ms, a disconnect is HPD low for more than 2 ms).
pub const DISC_PS: u64 = 2_000_000_000;
/// DPCD address of LINK_SERVICE_IRQ_VECTOR_ESI0 (Table 2-192) and the bit CONNECTED_OFF_ENTRY_REQUESTED.
pub const ESI0: u32 = 0x02005;
pub const ENTRY_REQUESTED: u8 = 0x10;

#[derive(Default)]
pub struct ConnOff {
    pub viol: Vec<(Rule, String)>,
    /// Start of the IRQ_HPD pulse that asked for the state.
    t_irq: Option<u64>,
    cleared: bool,
    hpd: bool,
    fell: Option<u64>,
    gone: bool,
    /// Entries into CONNECTED_OFF and requests that timed out into OFF.
    pub entered: u64,
    pub timed_out: u64,
    /// Reads of the request bit that returned 1 / and the clears that the sink acknowledged.
    pub bit_reads: u64,
    pub clears: u64,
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

    /// Start of the IRQ_HPD pulse the request is judged from, once it ended.
    pub fn irq_at(&self) -> Option<u64> {
        self.t_irq
    }

    /// The upstream device was disconnected: the sink leaves CONNECTED_OFF for OFF (5.2.5.1.2.2).
    pub fn upstream_gone(&mut self) {
        self.gone = true;
    }

    /// HPD of the sink changed at `t`.
    pub fn hpd(&mut self, t: u64, level: bool) {
        self.tick(t);
        let was = std::mem::replace(&mut self.hpd, level);
        if was == level {
            return;
        }
        if !level {
            self.fell = Some(t);
            return;
        }
        // HPD rose: a low of at most 2 ms was an IRQ_HPD (the first one that the request is judged from)
        if let Some(tf) = self.fell.take()
            && self.t_irq.is_none()
            && t - tf <= crate::mutation::limu("W6_disc_ps", DISC_PS)
        {
            self.t_irq = Some(tf);
        }
    }

    /// Time passes: an HPD that has been low for more than 2 ms was de-asserted (at the time it fell).
    pub fn tick(&mut self, t: u64) {
        if let Some(tf) = self.fell
            && !self.hpd
            && t - tf > crate::mutation::limu("W6_disc_ps", DISC_PS)
        {
            self.fell = None;
            self.deasserted(tf);
        }
    }

    fn deasserted(&mut self, tf: u64) {
        let Some(t0) = self.t_irq else { return };
        if self.cleared && !self.gone {
            self.v(format!("HPD de-asserted at {tf} ps in CONNECTED_OFF (IRQ_HPD at {t0} ps, the bit cleared in time): the state keeps HPD asserted"));
        } else if !self.cleared {
            let due = t0 + crate::mutation::limu("W6_timeout_ps", TIMEOUT_PS);
            if tf < due {
                self.v(format!("HPD de-asserted {} ps after the IRQ_HPD, before the upstream device's 1 s ended", tf - t0));
            } else if tf > due + crate::mutation::limu("W6_slack_ps", SLACK_PS) {
                self.v(format!("HPD de-asserted {} ps after the 1 s timeout", tf - due));
            } else {
                self.timed_out += 1;
            }
            self.t_irq = None;
        }
    }

    /// A completed AUX transaction: the request (it ended at `t`) and the sink's reply.
    pub fn aux(&mut self, t: u64, req: &Req, rep: &Rep) {
        self.tick(t);
        if !req.is_native() || rep.native != 0 || req.count() != 1 || req.addr != ESI0 {
            return;
        }
        if req.is_write() {
            // write 1 to bit 4: clear the request
            if req.data.first().is_some_and(|b| b & ENTRY_REQUESTED != 0)
                && let Some(t0) = self.t_irq
                && !self.cleared
                && t <= t0 + crate::mutation::limu("W6_timeout_ps", TIMEOUT_PS)
            {
                self.cleared = true;
                self.entered += 1;
                self.clears += 1;
            }
        } else if req.is_read() && rep.data.first().is_some_and(|b| b & ENTRY_REQUESTED != 0) {
            self.bit_reads += 1;
            if self.cleared {
                self.v(format!("ESI0 read at {t} ps returns CONNECTED_OFF_ENTRY_REQUESTED = 1 after the upstream device wrote 1 to clear it"));
            }
        }
    }

    /// End of the run at `t`: a request the upstream device did not clear must have taken the sink to OFF by now.
    pub fn finish(&mut self, t: u64) {
        self.tick(t);
        if let Some(t0) = self.t_irq
            && !self.cleared
            && self.hpd
            && t > t0 + crate::mutation::limu("W6_timeout_ps", TIMEOUT_PS) + crate::mutation::limu("W6_slack_ps", SLACK_PS)
        {
            self.v(format!("the IRQ_HPD of {t0} ps was not answered within 1 s and HPD is still asserted at {t} ps"));
        }
    }
}
