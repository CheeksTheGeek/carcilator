// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JTAG checker: TCK / TMS / TDI / TDO timing relative to the TCK edges, and the observable TAP rules.
//!
//! The numbers of the T rules are "defined here" (the public primer states the edges, not times: TMS and TDI are sampled on the
//! rising edge of TCK, TDO changes on the falling edge, TI primer p. 3-5); they are parameters of [`CheckerCfg`]. The checker
//! follows the TAP state machine itself from the TMS values at the rising edges (it knows the state once five TMS-high clocks, or
//! TRST, have been seen) and judges the TDO levels against it.
//!
//! Same-instant policy (defined here): a TCK edge is processed before a TMS / TDI / TDO change at the same instant, so a TMS or TDI
//! change together with the rising edge has hold time 0.

use super::State;
use crate::{NS, Ps, Violation, rule_enum};

rule_enum! {
    /// A JTAG rule. `JTAG-T*` timing relative to TCK, `JTAG-S*` TAP behaviour seen at the pins.
    pub enum Rule {
        TmsSetup => ("JTAG-T1", "defined here (TI primer p. 3-5: TMS sampled on the rising TCK edge)", "TMS is stable at least tSU before the rising TCK edge"),
        TmsHold => ("JTAG-T2", "defined here (TI primer p. 3-5)", "TMS does not change within tH after the rising TCK edge"),
        TdiSetup => ("JTAG-T3", "defined here (TI primer p. 3-5: TDI sampled on the rising TCK edge)", "TDI is stable at least tSU before the rising TCK edge"),
        TdiHold => ("JTAG-T4", "defined here (TI primer p. 3-5)", "TDI does not change within tH after the rising TCK edge"),
        TdoDelay => ("JTAG-T5", "defined here (TI primer p. 3-5: TDO changes on the falling TCK edge)", "TDO (and its enable) change within tCO max after the falling TCK edge"),
        TdoOnTckHigh => ("JTAG-T6", "TI primer p. 3-5, p. 3-9: TDO changes on the falling edge", "TDO and its enable do not change while TCK is HIGH"),
        TckHigh => ("JTAG-T7", "defined here", "TCK stays HIGH at least tCH"),
        TckLow => ("JTAG-T8", "defined here", "TCK stays LOW at least tCL"),
        TdoEnable => ("JTAG-S1", "defined here (widely documented: TDO is driven only in Shift-DR and Shift-IR)", "TDO is driven exactly while the TAP is in Shift-DR or Shift-IR"),
        IrCapture01 => ("JTAG-S2", "TI primer p. 3-9: the two least significant IR bits capture 01", "the first two bits shifted out after Capture-IR are 1 then 0"),
        BypassDelay => ("JTAG-S3", "TI primer p. 3-11, 3-12: BYPASS (all ones) selects a one-bit register capturing 0", "with BYPASS loaded in every device TDO is 0 for the first N clocks of a DR scan and then TDI delayed by N clocks"),
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CheckerCfg {
    pub tsu_tms: Ps,
    pub th_tms: Ps,
    pub tsu_tdi: Ps,
    pub th_tdi: Ps,
    pub tco_max: Ps,
    pub tch_min: Ps,
    pub tcl_min: Ps,
    /// Total instruction register length of the chain (S3 decodes an all-ones IR from the last `ir_total` bits shifted in).
    pub ir_total: usize,
    /// Number of devices in the chain (the BYPASS delay).
    pub devices: usize,
}

impl CheckerCfg {
    pub fn new(ir_total: usize, devices: usize) -> CheckerCfg {
        CheckerCfg { tsu_tms: 5 * NS, th_tms: 5 * NS, tsu_tdi: 5 * NS, th_tdi: 5 * NS, tco_max: 10 * NS, tch_min: 10 * NS, tcl_min: 10 * NS, ir_total, devices }
    }
}

#[derive(Debug)]
pub struct Checker {
    pub cfg: CheckerCfg,
    tck: bool,
    tms: bool,
    tdi: bool,
    tdo: bool,
    oe: bool,
    init: bool,
    last_rise: Option<Ps>,
    last_fall: Option<Ps>,
    tms_change: Option<Ps>,
    tdi_change: Option<Ps>,
    state: Option<State>,
    ones: u32,
    after_capture_ir: bool,
    ir_k: u32,
    ir_bits: Vec<bool>,
    bypass: bool,
    dr_k: usize,
    tdi_hist: Vec<bool>,
    pub violations: Vec<Violation<Rule>>,
}

impl Checker {
    pub fn new(cfg: CheckerCfg) -> Checker {
        Checker {
            cfg,
            tck: false,
            tms: true,
            tdi: false,
            tdo: false,
            oe: false,
            init: false,
            last_rise: None,
            last_fall: None,
            tms_change: None,
            tdi_change: None,
            state: None,
            ones: 0,
            after_capture_ir: false,
            ir_k: 0,
            ir_bits: Vec::new(),
            bypass: false,
            dr_k: 0,
            tdi_hist: Vec::new(),
            violations: Vec::new(),
        }
    }

    fn v(&mut self, rule: Rule, t: Ps, msg: String) {
        self.violations.push(Violation { rule, t, msg });
    }

    pub fn take_violations(&mut self) -> Vec<Violation<Rule>> {
        std::mem::take(&mut self.violations)
    }

    /// The TAP state the checker believes the DUT is in (None until it has seen a reset).
    pub fn state(&self) -> Option<State> {
        self.state
    }

    /// Observe the pins at `t`.
    pub fn eval(&mut self, t: Ps, tck: bool, tms: bool, tdi: bool, tdo: bool, oe: bool) {
        if !self.init {
            self.init = true;
            self.tck = tck;
            self.tms = tms;
            self.tdi = tdi;
            self.tdo = tdo;
            self.oe = oe;
        }
        if tck != self.tck {
            if tck {
                self.rising(t);
            } else {
                self.falling(t);
            }
            self.tck = tck;
        }
        if tms != self.tms {
            self.tms = tms;
            self.tms_change = Some(t);
            self.hold(Rule::TmsHold, t, self.cfg.th_tms, "TMS");
        }
        if tdi != self.tdi {
            self.tdi = tdi;
            self.tdi_change = Some(t);
            self.hold(Rule::TdiHold, t, self.cfg.th_tdi, "TDI");
        }
        if tdo != self.tdo || oe != self.oe {
            let was = (self.tdo, self.oe);
            self.tdo = tdo;
            self.oe = oe;
            // a change of the value while the output is disabled is not observable
            if (oe || self.oe != was.1) && (tdo != was.0 || oe != was.1) {
                if self.tck {
                    self.v(Rule::TdoOnTckHigh, t, "TDO changed while TCK is HIGH".into());
                } else if let Some(f) = self.last_fall
                    && t.saturating_sub(f) > self.cfg.tco_max
                {
                    self.v(Rule::TdoDelay, t, format!("TDO changed {} ps after the falling edge > tCO max {} ps", t - f, self.cfg.tco_max));
                }
            }
        }
    }

    fn hold(&mut self, rule: Rule, t: Ps, min: Ps, what: &str) {
        if let Some(r) = self.last_rise
            && self.tck
            && t.saturating_sub(r) < min
        {
            self.v(rule, t, format!("{what} changed {} ps after the rising edge < tH {min} ps", t - r));
        }
    }

    fn rising(&mut self, t: Ps) {
        let cfg = self.cfg;
        if let Some(f) = self.last_fall
            && t.saturating_sub(f) < cfg.tcl_min
        {
            self.v(Rule::TckLow, t, format!("TCK LOW {} ps < {} ps", t - f, cfg.tcl_min));
        }
        if let Some(c) = self.tms_change
            && t.saturating_sub(c) < cfg.tsu_tms
        {
            self.v(Rule::TmsSetup, t, format!("TMS set up {} ps < {} ps", t - c, cfg.tsu_tms));
        }
        if let Some(c) = self.tdi_change
            && t.saturating_sub(c) < cfg.tsu_tdi
        {
            self.v(Rule::TdiSetup, t, format!("TDI set up {} ps < {} ps", t - c, cfg.tsu_tdi));
        }
        // the TDO level at this edge was driven for the state before the edge
        if let Some(s) = self.state {
            if self.oe != s.is_shift() {
                self.v(Rule::TdoEnable, t, format!("TDO enable {} in state {s:?}", self.oe));
            }
            self.rising_in_state(t, s);
        }
        self.last_rise = Some(t);
        // follow the state machine
        if self.tms {
            self.ones += 1;
            if self.ones >= 5 {
                self.state = Some(State::TestLogicReset);
            }
        } else {
            self.ones = 0;
        }
        if let Some(s) = self.state {
            let n = if self.ones >= 5 { State::TestLogicReset } else { s.next(self.tms) };
            self.enter(n, s);
            self.state = Some(n);
        } else if self.ones >= 5 {
            self.state = Some(State::TestLogicReset);
        }
    }

    fn rising_in_state(&mut self, t: Ps, s: State) {
        match s {
            State::ShiftIr => {
                if self.after_capture_ir && self.ir_k < 2 {
                    let want = self.ir_k == 0;
                    if self.tdo != want {
                        self.v(Rule::IrCapture01, t, format!("IR capture bit {} is {}, expected {}", self.ir_k, u8::from(self.tdo), u8::from(want)));
                    }
                    self.ir_k += 1;
                }
                self.ir_bits.push(self.tdi);
            }
            State::ShiftDr => {
                if self.bypass {
                    let n = self.cfg.devices;
                    let want = if self.dr_k < n { false } else { self.tdi_hist[self.dr_k - n] };
                    if self.tdo != want {
                        self.v(Rule::BypassDelay, t, format!("DR bit {}: TDO {} expected {}", self.dr_k, u8::from(self.tdo), u8::from(want)));
                    }
                }
                self.tdi_hist.push(self.tdi);
                self.dr_k += 1;
            }
            _ => {}
        }
    }

    /// Bookkeeping when the state changes from `from` to `to`.
    fn enter(&mut self, to: State, from: State) {
        match to {
            State::TestLogicReset => {
                self.bypass = false;
            }
            State::CaptureIr => {
                self.ir_bits.clear();
                self.after_capture_ir = false;
            }
            State::ShiftIr if from == State::CaptureIr => {
                self.after_capture_ir = true;
                self.ir_k = 0;
            }
            State::CaptureDr => {
                self.dr_k = 0;
                self.tdi_hist.clear();
            }
            State::UpdateIr => {
                let n = self.cfg.ir_total;
                self.bypass = self.ir_bits.len() >= n && self.ir_bits[self.ir_bits.len() - n..].iter().all(|b| *b);
            }
            _ => {}
        }
    }

    fn falling(&mut self, t: Ps) {
        let cfg = self.cfg;
        if let Some(r) = self.last_rise
            && t.saturating_sub(r) < cfg.tch_min
        {
            self.v(Rule::TckHigh, t, format!("TCK HIGH {} ps < {} ps", t - r, cfg.tch_min));
        }
        self.last_fall = Some(t);
    }
}
