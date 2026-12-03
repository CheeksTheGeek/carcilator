// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Fast Role Swap rules of the checker (`UPD-F1 .. UPD-F9`, USB PD R3.3 chapter 10, 7.31.14). Digital interface "defined here": the FRS signal is the strong CC driver held low
//! (`oe` with `tx` low, no bit transition) for tFRSwapTx; the partner sees it as the line level `Lo`. The Initial Source stops supplying VBUS when it signals (its `Vbus` event goes to 0)
//! and the New Source supplies vSafe5V within tSrcFRSwap.

use super::{Checker, Frame, Frs, Key, limu};
use crate::cc::{MS, Ps, Term, US};
use crate::ev::Side;
use crate::rules::Rule;
use crate::typec::t as tc;

/// vSafe5V (max), mV.
const VSAFE5V_MAX_MV: u32 = 5500;

impl Checker {
    /// The bus voltage (the larger of what both sides supply) at `t`.
    fn bus_at(&self, t: Ps) -> u32 {
        self.vbus_at(Side::Dut, t).max(self.vbus_at(Side::Lp, t))
    }

    /// The time since which the bus has been at or below vSafe5V (max), at `t` (`None`: it is above).
    fn bus_low_since(&self, t: Ps) -> Option<Ps> {
        if self.bus_at(t) > VSAFE5V_MAX_MV {
            return None;
        }
        let mut times: Vec<Ps> = self.vbus_hist.iter().flat_map(|h| h.iter().map(|e| e.0)).filter(|&x| x <= t).collect();
        times.sort_unstable();
        let mut since = 0;
        for &x in times.iter().rev() {
            if self.bus_at(x) > VSAFE5V_MAX_MV {
                break;
            }
            since = x;
        }
        // the event that made it low is the last one above
        Some(since)
    }

    /// The time since which `side` has supplied at least `mv` at `t`.
    fn vbus_ge_since(&self, side: Side, mv: u32, t: Ps) -> Option<Ps> {
        if self.vbus_at(side, t) < mv {
            return None;
        }
        let h = &self.vbus_hist[side.idx()];
        let mut since = 0;
        for e in h.iter().rev().filter(|e| e.0 <= t) {
            if e.1 < mv {
                break;
            }
            since = e.0;
        }
        Some(since)
    }

    pub(crate) fn frs_signal(&mut self, side: Side, start: Ps, release: Ps) {
        self.init_roles();
        let d = release.saturating_sub(start);
        if side == Side::Dut && (d < limu("tFRSwapTx_min_us", 60) * US || d > limu("tFRSwapTx_max_us", 120) * US) {
            self.flag(Rule::FrsSignal, start, format!("FRS signal of {} ns", d / 1000));
        }
        self.pe.frs = Some(Frs { new_sink: side, start, accept_gc: None, new_sink_ps_rdy_gc: None });
        if side == Side::Dut {
            // the Initial Source (the DUT) waits for FR_Swap; no FR_Swap within tFRSResponse: ErrorRecovery
            self.pe.frs_t0 = Some(start);
            self.expect(Key::FrsResp, start + (limu("tFRSResponse_ms", 50) + limu("tInitiateErrorRecovery_ms", 15)) * MS, 0, Rule::FrsResponse, "no FR_Swap within tFRSResponse and no ErrorRecovery");
        } else {
            // the Initial Sink (the DUT) detects the signal (tFRSwapRx) and sends FR_Swap within tFRSwapInit; it supplies vSafe5V within tSrcFRSwap
            let det = start + limu("tFRSwapRx_max_us", 50) * US;
            self.expect(Key::FrsInit, det + limu("tFRSwapInit_ms", 15) * MS, 2 * MS, Rule::FrsInit, "no FR_Swap within tFRSwapInit of the FRS signal");
            if let Some(low) = self.bus_low_since(start) {
                let from = low.max(start);
                let due = from + limu("tSrcFRSwap_us", 150) * US;
                // the supply may have started while the signal was still being sent (the events come before the frame)
                match self.vbus_ge_since(Side::Dut, tc::VSAFE5V_MIN_MV, release) {
                    Some(ts) if ts >= start => {
                        if ts > due {
                            self.flag(Rule::FrsVbus, ts, format!("vSafe5V {} us after the due time", (ts - due) / US));
                        }
                    }
                    _ => self.expect(Key::FrsVbus, due, 2 * MS, Rule::FrsVbus, "no vSafe5V within tSrcFRSwap of the FRS signal"),
                }
            }
        }
    }

    /// The DUT sends FR_Swap.
    pub(crate) fn frs_dut_fr_swap(&mut self, f: &Frame) {
        match self.pe.frs {
            Some(fr) if fr.new_sink == Side::Lp && f.start >= fr.start => {
                if let Some(o) = self.resolve(Key::FrsInit) {
                    if f.end > o.due {
                        self.flag(o.rule, f.end, format!("FR_Swap ended {} us after the due time", (f.end - o.due) / US));
                    }
                }
            }
            _ => self.flag(Rule::FrsUnsolicited, f.start, "FR_Swap without an FRS signal of the partner"),
        }
    }

    /// The LP's FR_Swap (the DUT is the Initial Source) was acknowledged by the DUT.
    pub(crate) fn frs_lp_fr_swap(&mut self, end: Ps) {
        if let Some(fr) = self.pe.frs {
            if fr.new_sink == Side::Dut && end <= fr.start + limu("tFRSResponse_ms", 50) * MS {
                self.cancel(Key::FrsResp);
            }
        }
    }

    /// The Accept of an FR_Swap was acknowledged at `t` (`by_dut`: the DUT sent the Accept, it is the New Sink).
    pub(crate) fn frs_accept(&mut self, t: Ps, by_dut: bool) {
        let Some(mut fr) = self.pe.frs else { return };
        fr.accept_gc = Some(t);
        self.pe.frs = Some(fr);
        if by_dut {
            let from = self.bus_low_since(t).map_or(t, |l| l.max(t));
            self.expect(Key::Frs5V, from + limu("tFRSwap5V_ms", 15) * MS, 2 * MS, Rule::Frs5V, "no PS_RDY within tFRSwap5V of the Accept");
        }
    }

    /// The New Sink's PS_RDY of the LP was acknowledged by the DUT (the DUT is the New Source) at `t`.
    pub(crate) fn frs_lp_ps_rdy(&mut self, t: Ps) {
        let Some(mut fr) = self.pe.frs else { return };
        if fr.new_sink != Side::Lp {
            return;
        }
        fr.new_sink_ps_rdy_gc = Some(t);
        self.pe.frs = Some(fr);
        self.pe.roles[Side::Lp.idx()].pr_src = false;
        let from = self.vbus_ge_since(Side::Dut, tc::VSAFE5V_MIN_MV, t).map_or(t, |v| v.max(t));
        self.expect(Key::FrsComplete, from + limu("tFRSwapComplete_ms", 15) * MS, 2 * MS, Rule::FrsComplete, "no PS_RDY within tFRSwapComplete of the New Sink's PS_RDY");
    }

    /// The DUT sends PS_RDY during a Fast Role Swap. Returns whether it was part of one.
    pub(crate) fn frs_dut_ps_rdy(&mut self, f: &Frame) -> bool {
        let Some(fr) = self.pe.frs else { return false };
        let a = self.cfg.cable.a_pin;
        if fr.new_sink == Side::Dut {
            if let Some(o) = self.resolve(Key::Frs5V) {
                if f.start > o.due {
                    self.flag(o.rule, f.start, format!("PS_RDY {} us after the due time", (f.start - o.due) / US));
                }
            }
            if self.term_at(Side::Dut, a, f.start) != Some(Term::Rd) {
                self.flag(Rule::FrsRd, f.start, "the New Sink sends PS_RDY while its termination is not Rd");
            }
            self.pe.roles[Side::Dut.idx()].pr_src = false;
            true
        } else if fr.new_sink_ps_rdy_gc.is_some() {
            if let Some(o) = self.resolve(Key::FrsComplete) {
                if f.start > o.due {
                    self.flag(o.rule, f.start, format!("PS_RDY {} us after the due time", (f.start - o.due) / US));
                }
            }
            if !matches!(self.term_at(Side::Dut, a, f.start), Some(Term::Rp(_))) {
                self.flag(Rule::FrsRp, f.start, "the New Source sends PS_RDY while its termination is not Rp");
            }
            self.pe.roles[Side::Dut.idx()].pr_src = true;
            true
        } else {
            false
        }
    }

    /// The DUT's PS_RDY was acknowledged: the Fast Role Swap is over once the New Source's PS_RDY is acknowledged.
    pub(crate) fn frs_dut_ps_rdy_acked(&mut self, t: Ps) {
        if let Some(fr) = self.pe.frs {
            if fr.new_sink == Side::Lp && fr.new_sink_ps_rdy_gc.is_some() {
                self.pe.prs_caps_gc = Some(t);
                self.pe.frs = None;
            }
        }
    }

    /// The LP's PS_RDY as the New Source was acknowledged by the DUT (the DUT is the New Sink).
    pub(crate) fn frs_lp_new_source_ps_rdy(&mut self) -> bool {
        match self.pe.frs {
            Some(fr) if fr.new_sink == Side::Dut && fr.accept_gc.is_some() => {
                self.pe.roles[Side::Lp.idx()].pr_src = true;
                self.pe.frs = None;
                true
            }
            _ => false,
        }
    }

    /// A Vbus event of the DUT while an FRS obligation waits for vSafe5V.
    pub(crate) fn frs_dut_vbus(&mut self, t: Ps, mv: u32) {
        if mv >= tc::VSAFE5V_MIN_MV {
            if let Some(o) = self.resolve(Key::FrsVbus) {
                if t > o.due {
                    self.flag(o.rule, t, format!("vSafe5V {} us after the due time", (t - o.due) / US));
                }
            }
        }
    }

    /// The DUT (Initial Source) removed its terminations: ErrorRecovery after the FRS response timer.
    pub(crate) fn frs_dut_open(&mut self, t: Ps) {
        if let (Some(o), Some(t0)) = (self.resolve(Key::FrsResp), self.pe.frs_t0) {
            if t < t0 + limu("tFRSResponse_ms", 50) * MS {
                self.flag(o.rule, t, format!("ErrorRecovery {} ms after the FRS signal, before tFRSResponse", t.saturating_sub(t0) / MS));
            } else if t > o.due {
                self.flag(o.rule, t, format!("ErrorRecovery {} ms after the FRS signal, after tFRSResponse + tInitiateErrorRecovery", (t - t0) / MS));
            }
        }
    }
}
