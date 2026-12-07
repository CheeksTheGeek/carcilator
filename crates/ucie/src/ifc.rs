// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The RDI and FDI interface checkers (UCIe 4.0 chapter 10): state status arcs (Figure 10-6, Table 10-4), the Reset to Active entry rule, the data transfer gating
//! (`lp_irdy`, `pl_trdy`), PM entry, and the Rx_active_req / Rx_active_sts handshake of FDI. One `Sample` is the state of the interface signals in one interface clock
//! (the modules sample at every tick; the checker looks at changes).
//!
//! The stall handshake (`pl_stallreq` / `lp_stallack`, 10.3.2) is judged on both interfaces: its four phases (UC-RD6 / UC-FD4) and its use before the status leaves Active
//! (UC-RD7 on RDI for Retrain, PM, LinkReset and Disabled; UC-FD5 on FDI for the PM states).
//!
//! Scope: dynamic clock gating handshakes (`pl_clk_req`, `lp_wake_req`), `pl_flit_cancel`, the sideband wires and vendor-defined signals are not modelled (README section 8): the
//! models keep their clocks always on, so there is nothing to gate (10.3.4 describes the handshakes of an implementation that does gate).

use crate::mutation::{limu, off};
use crate::rules::Rule;
use periph::rules::Violation;

/// Interface state encodings (`pl_state_sts` / `lp_state_req`, Table 10-1).
pub const RESET: u8 = 0;
pub const ACTIVE: u8 = 1;
pub const PMNAK: u8 = 3;
pub const L1: u8 = 4;
pub const L2: u8 = 8;
pub const LINKRESET: u8 = 9;
pub const LINKERROR: u8 = 10;
pub const RETRAIN: u8 = 11;
pub const DISABLED: u8 = 12;

/// "A few clocks" of lp_irdy after a LinkError to Reset transition (10.1.3 says only "a few clocks ... de-asserted eventually"): 8 clocks, defined here.
pub const IRDY_LE_CLOCKS: u64 = 8;

/// Which interface the samples belong to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Rdi,
    Fdi,
}

/// The signals of one clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sample {
    /// `lp_state_req`.
    pub req: u8,
    /// `pl_state_sts`.
    pub sts: u8,
    pub irdy: bool,
    pub trdy: bool,
    /// FDI: `pl_rx_active_req` / `lp_rx_active_sts`.
    pub rx_req: bool,
    pub rx_sts: bool,
    /// RDI: `pl_stallreq` / `lp_stallack` (the stall handshake of 10.3.3.7; the die models keep both low).
    pub stallreq: bool,
    pub stallack: bool,
}

/// Is `a -> b` an arc of the state machine of Figure 10-6 (any state to LinkError, Reset only through its own exits)?
pub fn arc_ok(a: u8, b: u8) -> bool {
    if a == b {
        return true;
    }
    if b == LINKERROR {
        return a != LINKERROR;
    }
    matches!(
        (a, b),
        (RESET, ACTIVE)
            | (RESET, LINKRESET)
            | (RESET, DISABLED)
            | (ACTIVE, PMNAK)
            | (ACTIVE, RETRAIN)
            | (ACTIVE, L1)
            | (ACTIVE, L2)
            | (ACTIVE, LINKRESET)
            | (ACTIVE, DISABLED)
            | (PMNAK, ACTIVE)
            | (PMNAK, RETRAIN)
            | (PMNAK, LINKRESET)
            | (PMNAK, DISABLED)
            | (RETRAIN, ACTIVE)
            | (RETRAIN, LINKRESET)
            | (RETRAIN, DISABLED)
            | (L1, RETRAIN)
            | (L1, ACTIVE)
            | (L1, LINKRESET)
            | (L1, DISABLED)
            | (L2, RESET)
            | (L2, LINKRESET)
            | (L2, DISABLED)
            | (LINKRESET, RESET)
            | (LINKRESET, DISABLED)
            | (DISABLED, RESET)
            | (LINKERROR, RESET)
    )
}

/// The checker of one interface.
pub struct IfcChecker {
    pub kind: Kind,
    prev: Option<Sample>,
    nop_seen: bool,
    active_req_after_nop: bool,
    rx_both_seen: bool,
    rx_req_t: Option<u64>,
    /// `lp_stallack` rose in a stall handshake since the status last changed.
    stall_acked: bool,
    /// Clocks spent in Reset since the status came from LinkError (0: not in such a Reset).
    since_le: u64,
    t: u64,
    pub v: Vec<Violation<Rule>>,
    pub changes: u64,
    /// Stall handshakes seen (lp_stallack rising while pl_stallreq is high).
    pub stalls: u64,
}

impl IfcChecker {
    pub fn new(kind: Kind) -> IfcChecker {
        IfcChecker { kind, prev: None, nop_seen: false, active_req_after_nop: false, rx_both_seen: false, rx_req_t: None, stall_acked: false, since_le: 0, t: 0, v: Vec::new(), changes: 0, stalls: 0 }
    }

    fn report(&mut self, rule: Rule, msg: String) {
        if off(rule.id()) {
            return;
        }
        if self.v.iter().filter(|x| x.rule == rule).count() < 4 {
            self.v.push(Violation { rule, t: self.t * crate::pins::TICK_PS, msg });
        }
    }

    pub fn rule_ids(&self) -> Vec<&'static str> {
        let mut r: Vec<&'static str> = self.v.iter().map(|x| x.rule.id()).collect();
        r.sort_unstable();
        r.dedup();
        r
    }

    fn rules(&self) -> (Rule, Rule) {
        match self.kind {
            Kind::Rdi => (Rule::RdState, Rule::RdEntry),
            Kind::Fdi => (Rule::FdState, Rule::FdEntry),
        }
    }

    /// One clock of the interface.
    pub fn sample(&mut self, s: Sample) {
        self.t += 1;
        let (r_state, r_entry) = self.rules();
        let prev = self.prev.unwrap_or(Sample { sts: RESET, ..Sample::default() });
        if s.sts == RESET {
            // NOP then Active on the request while in Reset (10.3.3.1 rule 1)
            if s.req == RESET {
                self.nop_seen = true;
                self.active_req_after_nop = false;
            } else if s.req == ACTIVE && self.nop_seen {
                self.active_req_after_nop = true;
            }
        }
        self.stall_rules(&prev, &s);
        if s.sts != prev.sts {
            self.changes += 1;
            if !arc_ok(prev.sts, s.sts) {
                self.report(r_state, format!("{:?}: pl_state_sts {} -> {}", self.kind, prev.sts, s.sts));
            }
            if prev.sts == RESET && s.sts == ACTIVE && self.kind == Kind::Rdi && !self.active_req_after_nop {
                self.report(r_entry, format!("{:?}: Reset -> Active without NOP then Active request", self.kind));
            }
            if self.kind == Kind::Rdi && matches!(s.sts, L1 | L2) && s.req != s.sts {
                self.report(Rule::RdPm, format!("{:?}: entered {} while lp_state_req is {}", self.kind, s.sts, s.req));
            }
            if prev.sts == RESET && s.sts == ACTIVE && self.kind == Kind::Fdi && !self.rx_both_seen {
                self.report(Rule::FdEntry, "FDI Active without the Rx_active handshake".into());
            }
            if s.sts == RESET {
                self.nop_seen = false;
                self.active_req_after_nop = false;
                self.rx_both_seen = false;
            }
        }
        if self.kind == Kind::Rdi {
            // LinkError -> Reset: lp_irdy may stay asserted "for a few clocks" (10.1.3, lp_irdy row); "a few" is IRDY_LE_CLOCKS clocks, defined here
            if s.sts == RESET {
                self.since_le = if prev.sts == LINKERROR { 1 } else if self.since_le > 0 { self.since_le + 1 } else { 0 };
            } else {
                self.since_le = 0;
            }
            if s.irdy && s.sts == RESET && !(self.since_le >= 1 && self.since_le <= limu("irdy_le_clocks", IRDY_LE_CLOCKS)) {
                self.report(Rule::RdIrdy, "lp_irdy while Reset".into());
            }
            // pl_trdy only in Active or during the pl_stallreq / lp_stallack handshake of a LinkError status (10.1.3, pl_trdy row)
            if s.trdy && s.sts != ACTIVE && !(s.sts == LINKERROR && s.stallreq && !s.stallack) {
                self.report(Rule::RdTrdy, format!("pl_trdy while pl_state_sts is {}", s.sts));
            }
        } else {
            // Rx_active_req / Rx_active_sts (10.2.7)
            if s.rx_req && !prev.rx_req {
                self.rx_req_t = Some(self.t);
            }
            if s.rx_sts && !prev.rx_sts && (!s.rx_req || self.rx_req_t.is_none_or(|t0| self.t <= t0)) {
                self.report(Rule::FdRxActive, "lp_rx_active_sts rose without (or in the clock of) pl_rx_active_req".into());
            }
            if !s.rx_req && prev.rx_req && !prev.rx_sts {
                self.report(Rule::FdRxActive, "pl_rx_active_req fell while lp_rx_active_sts was low".into());
            }
            if s.rx_req && s.rx_sts {
                self.rx_both_seen = true;
            }
        }
        self.prev = Some(s);
    }

    /// The stall handshake (10.3.2): the four phases, and its use before the status leaves Active.
    fn stall_rules(&mut self, prev: &Sample, s: &Sample) {
        let (r_proto, r_use) = match self.kind {
            Kind::Rdi => (Rule::RdStall, Rule::RdStallUse),
            Kind::Fdi => (Rule::FdStall, Rule::FdStallUse),
        };
        let bad = |what: &str, me: &mut IfcChecker| me.report(r_proto, format!("{:?}: {what}", me.kind));
        if s.stallreq && !prev.stallreq && prev.stallack {
            bad("pl_stallreq rose while lp_stallack was asserted", self);
        }
        if !s.stallreq && prev.stallreq && !prev.stallack && s.sts != RESET {
            bad("pl_stallreq fell while lp_stallack was low", self);
        }
        if s.stallack && !prev.stallack && !s.stallreq {
            bad("lp_stallack rose while pl_stallreq was low", self);
        }
        if !s.stallack && prev.stallack && s.stallreq && s.sts != RESET {
            bad("lp_stallack fell while pl_stallreq was still asserted", self);
        }
        if self.kind == Kind::Rdi && s.stallack && s.irdy {
            bad("lp_irdy while lp_stallack is asserted", self);
        }
        if s.stallack && s.stallreq {
            self.stall_acked = true;
            if !prev.stallack {
                self.stalls += 1;
            }
        }
        if s.sts != prev.sts {
            let exit = prev.sts == ACTIVE
                && match self.kind {
                    Kind::Rdi => matches!(s.sts, RETRAIN | L1 | L2 | LINKRESET | DISABLED),
                    Kind::Fdi => matches!(s.sts, L1 | L2),
                };
            if exit && !self.stall_acked {
                self.report(r_use, format!("{:?}: pl_state_sts {} -> {} without a stall handshake", self.kind, prev.sts, s.sts));
            }
            self.stall_acked = false;
        }
    }
}
