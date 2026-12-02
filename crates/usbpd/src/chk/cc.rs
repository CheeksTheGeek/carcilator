// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Type-C rules of the checker (rules `UPD-C*`).

use super::{Checker, Class, Key, limu};
use crate::cc::{MS, PinDrive, Ps, Term, US};
use crate::ev::Side;
use crate::rules::Rule;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Src,
    Snk,
    Gap,
    Other,
}

#[derive(Default)]
pub(crate) struct CcSt {
    seen_term: bool,
    open_since: Option<Ps>,
    lp_rd_since: Option<Ps>,
    dut_rp_since: Option<Ps>,
    phase: Option<(Phase, Ps)>,
    last_src_start: Option<Ps>,
    src_dur: Option<Ps>,
    snk_seen: bool,
}

fn phase_of(t: Option<Term>) -> Phase {
    match t {
        Some(Term::Rp(_)) => Phase::Src,
        Some(Term::Rd) => Phase::Snk,
        Some(Term::Open) => Phase::Gap,
        _ => Phase::Other,
    }
}

impl Checker {
    fn dut_term(&self, pin: usize) -> Option<Term> {
        self.drive[Side::Dut.idx()][pin].term()
    }

    fn lp_term_conn(&self) -> Option<Term> {
        self.drive[Side::Lp.idx()][self.cfg.cable.b_pin].term()
    }

    /// The time since which the Source (the DUT) senses Rd on its connected pin.
    fn src_sees_rd_since(&self) -> Option<Ps> {
        match (self.cc.lp_rd_since, self.cc.dut_rp_since) {
            (Some(a), Some(b)) => Some(a.max(b)),
            _ => None,
        }
    }

    pub(crate) fn cc_pin(&mut self, t: Ps, pin: usize, prev: PinDrive, d: PinDrive) {
        if !d.defined() && (prev.defined() || prev != d) {
            self.flag(Rule::PinDefined, t, format!("CC{} controls {:?}", pin + 1, d));
        }
        match self.cfg.class {
            Class::Sink if d.rp != 0 && prev.rp == 0 => self.flag(Rule::SinkOnlyRd, t, format!("Rp on CC{} of a Sink", pin + 1)),
            Class::Source if (d.rd && !prev.rd) || (d.ra && !prev.ra) => self.flag(Rule::SourceOnlyRp, t, format!("Rd / Ra on CC{} of a Source", pin + 1)),
            _ => {}
        }
        let a = self.cfg.cable.a_pin;
        // the gap between two terminations
        let all_open = (0..2).all(|p| self.dut_term(p) == Some(Term::Open) && !self.drive[Side::Dut.idx()][p].oe);
        if all_open {
            if self.cc.open_since.is_none() && self.cc.seen_term {
                self.cc.open_since = Some(t);
            }
        } else {
            self.cc.seen_term = true;
            if let Some(s) = self.cc.open_since.take() {
                let gap = t - s;
                let min = if self.vconn_at(Side::Dut, s) { limu("tErrorRecoveryVconn_ms", 240) } else { limu("tErrorRecovery_ms", 25) } * MS;
                if gap > limu("tDRPTransition_us", 1000) * US && gap < min {
                    self.flag(Rule::RoleGap, t, format!("no termination for {} us", gap / US));
                }
            }
        }
        // the DRP toggle
        if self.cfg.class == Class::Drp && pin == 0 {
            let ph = phase_of(self.dut_term(0));
            if ph == Phase::Other {
                return;
            }
            match self.cc.phase {
                Some((p0, s0)) if p0 == ph => {
                    let _ = s0;
                }
                Some((p0, s0)) => {
                    let dur = t - s0;
                    let lp_conn = self.lp_term_conn().is_some_and(|x| x != Term::Open);
                    if dur > limu("tDRP_max_ms", 100) * MS && matches!(p0, Phase::Src | Phase::Snk) {
                        if lp_conn {
                            self.cc.last_src_start = None;
                            self.cc.snk_seen = false;
                        } else {
                            self.flag(Rule::DrpPeriod, t, format!("a DRP phase of {} ms without a partner", dur / MS));
                        }
                    }
                    if p0 == Phase::Src {
                        self.cc.src_dur = Some(dur);
                    }
                    if p0 == Phase::Snk {
                        self.cc.snk_seen = true;
                    }
                    if ph == Phase::Src {
                        if let (Some(prev), true) = (self.cc.last_src_start, self.cc.snk_seen) {
                            let period = t - prev;
                            if period < limu("tDRP_min_ms", 50) * MS || period > limu("tDRP_max_ms", 100) * MS {
                                self.flag(Rule::DrpPeriod, t, format!("tDRP is {} us", period / US));
                            } else if let Some(sd) = self.cc.src_dur {
                                if sd * 100 < limu("dcSRC_min_pct", 30) * period || sd * 100 > limu("dcSRC_max_pct", 70) * period {
                                    self.flag(Rule::DrpDuty, t, format!("dcSRC.DRP is {} %", sd * 100 / period));
                                }
                            }
                        }
                        self.cc.last_src_start = Some(t);
                        self.cc.snk_seen = false;
                    }
                    self.cc.phase = Some((ph, t));
                }
                None => self.cc.phase = Some((ph, t)),
            }
            if matches!(ph, Phase::Gap) {
                // a gap does not start a new phase for the period; keep the previous source start
            }
        }
        // Rp of the DUT on its connected pin
        if pin == a {
            let was = matches!(prev.rp, 1..=3);
            let is = matches!(d.rp, 1..=3);
            if is && !was {
                self.cc.dut_rp_since = Some(t);
                self.arm_vbus_on(t);
            } else if !is && was {
                self.cc.dut_rp_since = None;
                self.cancel(Key::VbusOn);
            }
        }
    }

    fn arm_vbus_on(&mut self, t: Ps) {
        if self.cfg.class == Class::Sink || self.cc_exempt() {
            return;
        }
        if let Some(s) = self.src_sees_rd_since() {
            if self.vbus_at(Side::Dut, t) == 0 {
                let due = s + (limu("tCCDebounce_max_ms", 200) + limu("tVBUSON_ms", 275)) * MS;
                self.expect(Key::VbusOn, due, 0, Rule::VbusOn, "no VBUS within tCCDebounce + tVBUSON of the Sink's Rd");
            }
        }
    }

    pub(crate) fn cc_exempt(&self) -> bool {
        self.pe_hr_active() || self.pe_prs_active() || self.pe_frs_active()
    }

    pub(crate) fn cc_lp_pin(&mut self, t: Ps, pin: usize, prev: PinDrive, d: PinDrive) {
        if pin != self.cfg.cable.b_pin {
            return;
        }
        let was = prev.term() == Some(Term::Rd);
        let is = d.term() == Some(Term::Rd);
        if is && !was {
            self.cc.lp_rd_since = Some(t);
            self.arm_vbus_on(t);
        } else if !is && was {
            self.cc.lp_rd_since = None;
            self.cancel(Key::VbusOn);
            if self.cfg.class != Class::Sink && !self.cc_exempt() {
                if self.vbus_at(Side::Dut, t) > crate::typec::t::VSAFE0V_MAX_MV {
                    let due = t + (limu("tSRCDisconnect_ms", 20) + limu("tVBUSOFF_ms", 650)) * MS;
                    self.expect(Key::VbusOff, due, 0, Rule::VbusOff, "VBUS not at vSafe0V within tSRCDisconnect + tVBUSOFF of the Sink's Rd being gone");
                }
                if self.vconn_at(Side::Dut, t) {
                    let due = t + (limu("tSRCDisconnect_ms", 20) + limu("tVCONNOFF_ms", 35)) * MS;
                    self.expect(Key::VconnOff, due, 0, Rule::VconnOff, "VCONN still supplied tSRCDisconnect + tVCONNOFF after the Sink's Rd is gone");
                }
            }
        }
    }

    pub(crate) fn cc_vbus(&mut self, t: Ps, prev: u32, mv: u32) {
        let lo = crate::typec::t::VSAFE0V_MAX_MV;
        if prev <= lo && mv > lo && !self.cc_exempt() && self.cfg.class != Class::Sink && self.dut_connected_rp() {
            let a = self.cfg.cable.a_pin;
            let ra_ra = self.lp_term_conn() == Some(Term::Ra) && self.cfg.cable.plug_ra;
            let _ = a;
            if ra_ra {
                self.flag(Rule::RaRaNoAttach, t, "VBUS applied with Ra on both CC pins");
            } else {
                match self.src_sees_rd_since() {
                    None => self.flag(Rule::NoVbusUnattached, t, "VBUS applied without Rd on the connected CC pin"),
                    Some(s) if t < s + limu("tCCDebounce_min_ms", 100) * MS => {
                        self.flag(Rule::AttachDebounce, t, format!("VBUS {} ms after Rd appeared", (t - s) / MS));
                    }
                    _ => {}
                }
            }
        }
        if mv >= crate::typec::t::VSAFE5V_MIN_MV && prev < crate::typec::t::VSAFE5V_MIN_MV {
            self.cancel(Key::VbusOn);
            if self.cfg.vconn_required && self.cfg.class != Class::Sink && !self.vconn_at(Side::Dut, t) && !self.cc_exempt_vconn() && !self.pe_prs_active() && !self.pe_frs_active() {
                self.expect(Key::VconnOn, t + limu("tVCONNON_ms_x1000", 2000) * US, 0, Rule::VconnOn, "VCONN not supplied within tVCONNON of vSafe5V");
            }
        }
        if mv <= lo {
            self.cancel(Key::VbusOff);
        }
    }

    fn cc_exempt_vconn(&self) -> bool {
        self.pe_vconn_swap_active()
    }

    fn dut_connected_rp(&self) -> bool {
        matches!(self.dut_term(self.cfg.cable.a_pin), Some(Term::Rp(_)))
    }

    pub(crate) fn cc_vconn(&mut self, t: Ps, pin: usize, on: bool) {
        if on {
            if pin == self.cfg.cable.a_pin {
                self.flag(Rule::VconnPin, t, "VCONN supplied on the connected CC pin");
            }
            self.cancel(Key::VconnOn);
        } else if !(0..2).any(|p| p != pin && self.vconn_at_pin(Side::Dut, p, t)) {
            self.cancel(Key::VconnOff);
        }
    }

    fn vconn_at_pin(&self, side: Side, pin: usize, t: Ps) -> bool {
        self.vconn_hist_pin(side, pin).iter().rev().find(|e| e.0 <= t).is_some_and(|e| e.1)
    }

    pub(crate) fn cc_finish(&mut self, _t_end: Ps) {}
}
