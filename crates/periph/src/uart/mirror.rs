// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `Mirror16550`: a 16550 register model run in lock step with a device under test (an RTL 16550) on the same bus operations and the
//! same serial and modem inputs, as a checker for the software-visible behaviour: register reads, the INTRPT pin and its timing.
//!
//! The mirror is not a clock-accurate reference: the device and the model may differ by a few ticks of the 16x clock, so every
//! comparison of a *time* has the tolerance `tol` ("defined here"; the Carcilator host passes half a bit time, which is below the one
//! bit time that separates "one character minus the last stop bit" from "one character"). What it checks:
//! the value of every register read (IIR, LSR and MSR are rules; the others, RBR included, are plain mismatches reported through
//! [`Mirror16550::mismatches`]), the modem output pins, and the INTRPT pin against the model: a rise earlier than the model allows
//! while it holds a THRE interrupt back (the one-character-delay rule) is UART-S4, a pending interrupt that does not come within the
//! tolerance is UART-S5 (THRE) or UART-S6 (anything else).
//!
//! Use: call [`Mirror16550::write`] and [`Mirror16550::read_begin`] / [`Mirror16550::read_end`] for each bus operation (a read is
//! begun when it is issued, the model's value is fixed then, and ended when the device's data arrives), and
//! [`Mirror16550::observe`] on every evaluation with the pins and the device's INTRPT.

use super::checker::Rule;
use super::u16550::{Out16550, Pins16550, U16550};
use crate::{Ps, Violation};

type ModemPins = (bool, bool, bool, bool);

/// What the model reads at a register, with what is needed to classify a mismatch.
#[derive(Clone, Copy, Debug)]
pub struct Expected {
    pub addr: u8,
    pub dlab: bool,
    pub value: u8,
    thre_held: bool,
}

#[derive(Debug)]
pub struct Mirror16550 {
    pub model: U16550,
    /// Time tolerance (ps).
    pub tol: Ps,
    pub violations: Vec<Violation<Rule>>,
    /// Register or pin mismatches that are no rule (data, IER, LCR, divisor, modem output pins).
    pub mismatches: Vec<String>,
    /// Since when the INTRPT of the device and the model have differed.
    diff_since: Option<Ps>,
    diff_reported: bool,
    lcr: u8,
    pin_diff: Option<(Ps, ModemPins)>,
    pin_reported: bool,
}

impl Mirror16550 {
    pub fn new(clk_ps: Ps, tol: Ps) -> Mirror16550 {
        Mirror16550 {
            model: U16550::new(clk_ps),
            tol,
            violations: Vec::new(),
            mismatches: Vec::new(),
            diff_since: None,
            diff_reported: false,
            lcr: 0,
            pin_diff: None,
            pin_reported: false,
        }
    }

    fn v(&mut self, rule: Rule, t: Ps, msg: String) {
        self.violations.push(Violation { rule, t, msg });
    }

    fn drain_model(&mut self) {
        let mut mv = self.model.take_violations();
        self.violations.append(&mut mv);
    }

    /// A register write on the bus.
    pub fn write(&mut self, t: Ps, a: u8, v: u8) {
        if a & 7 == 3 {
            self.lcr = v;
        }
        self.model.write(t, a, v);
        self.drain_model();
    }

    /// A register read is issued at `t`: the model is read now (with its side effects).
    pub fn read_begin(&mut self, t: Ps, a: u8) -> Expected {
        let dlab = self.lcr & 0x80 != 0;
        let thre_held = a & 7 == 2 && self.model.thre_due().is_some_and(|d| d > t + self.tol);
        let value = self.model.read(t, a);
        self.drain_model();
        Expected { addr: a & 7, dlab, value, thre_held }
    }

    /// The device's data for a read begun with [`Mirror16550::read_begin`].
    pub fn read_end(&mut self, t: Ps, e: Expected, dut: u8) {
        if dut == e.value {
            return;
        }
        match (e.addr, e.dlab) {
            (2, _) => {
                if e.thre_held && dut & 0x0F == 0x02 {
                    self.v(Rule::ThreEarly, t, format!("IIR = {dut:#04x}: THRE interrupt reported while the model holds it back (model IIR {:#04x})", e.value));
                } else {
                    self.v(Rule::IntrIdentification, t, format!("IIR = {dut:#04x}, model {:#04x}", e.value));
                }
            }
            (5, _) => self.v(Rule::StatusRegisters, t, format!("LSR = {dut:#04x}, model {:#04x}", e.value)),
            (6, _) => self.v(Rule::StatusRegisters, t, format!("MSR = {dut:#04x}, model {:#04x}", e.value)),
            (a, d) => self.mismatches.push(format!("register {a} (DLAB {}) read {dut:#04x}, model {:#04x} at t={t} ps", u8::from(d), e.value)),
        }
    }

    /// Evaluate the model with the pins the device sees and compare INTRPT and the modem output pins at `t`.
    pub fn observe(&mut self, t: Ps, pins: Pins16550, dut_intr: bool, dut_out: Out16550) {
        let m = self.model.eval(t, pins);
        self.drain_model();
        let key = (dut_out.rts, dut_out.dtr, dut_out.out1, dut_out.out2);
        let mkey = (m.rts, m.dtr, m.out1, m.out2);
        if key == mkey {
            self.pin_diff = None;
            self.pin_reported = false;
        } else if self.pin_diff.map(|p| p.1) != Some(key) {
            self.pin_diff = Some((t, key));
            self.pin_reported = false;
        } else if let Some((s, _)) = self.pin_diff
            && t > s + self.tol
            && !self.pin_reported
        {
            self.pin_reported = true;
            self.mismatches.push(format!("modem outputs {key:?} differ from the model {mkey:?} at t={t} ps"));
        }
        if dut_intr == m.intr {
            self.diff_since = None;
            self.diff_reported = false;
            return;
        }
        let since = *self.diff_since.get_or_insert(t);
        if self.diff_reported {
            return;
        }
        if dut_intr {
            // the device raised INTRPT and the model has not
            if let Some(d) = self.model.thre_due()
                && d > t + self.tol
            {
                self.diff_reported = true;
                self.v(Rule::ThreEarly, t, format!("INTRPT raised {} ps before the model's THRE interrupt is due", d - t));
            } else if t > since + self.tol {
                self.diff_reported = true;
                self.v(Rule::IntrIdentification, t, "INTRPT raised with no enabled pending condition in the model".to_string());
            }
        } else if t > since + self.tol {
            self.diff_reported = true;
            let iir = self.model.iir_peek(t);
            if iir & 0x0F == 0x02 {
                self.v(Rule::ThreLate, t, format!("the THRE interrupt is pending since {since} ps and INTRPT is still LOW"));
            } else {
                self.v(Rule::IntrIdentification, t, format!("INTRPT LOW although the model has IIR {iir:#04x} pending since {since} ps"));
            }
        }
    }

    /// The earliest time the mirror wants an evaluation without an input change.
    pub fn wake(&self) -> Option<Ps> {
        self.model.wake()
    }

    /// Violations and mismatches taken (the caller reports them).
    pub fn take(&mut self) -> (Vec<Violation<Rule>>, Vec<String>) {
        (std::mem::take(&mut self.violations), std::mem::take(&mut self.mismatches))
    }
}
