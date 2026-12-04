// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SD Express interface detection at the SD side (Physical Layer 9.10 Section 3.7, Figures 3-23 to 3-25, Table 3-13): the sideband
//! handshake of PCIe training (VDD2 / VDD3 power valid, CLKREQ# asserted by the card, REFCLK stable, PERST# de-asserted by the host) and the
//! rules on the shared SD pins in PCIe mode. The model is time driven (`eval(t_ps, ..)`), so every limit is exact in ps. The PCIe link
//! itself is outside the SD specification.

use crate::rules::Rule;
use periph::Violation;
use periph::{NS, Ps, US};

use crate::mutation::{lim, rule_off};

/// The sideband and SD pins the monitor sees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SxPins {
    /// VDD2 or VDD3 on (power valid).
    pub vdd23: bool,
    /// PERST# level (high = inactive).
    pub perst_n: bool,
    /// CLKREQ# level (low = asserted by the card).
    pub clkreq_n: bool,
    /// REFCLK stable.
    pub refclk_ok: bool,
    /// SD CLK toggling (the host provides a clock).
    pub sd_clk: bool,
    /// The card drives CMD, DAT0 or DAT1.
    pub card_drive: bool,
}

#[derive(Default)]
pub struct SxMon {
    pub v: Vec<Violation<Rule>>,
    prev: SxPins,
    started: bool,
    t_pv: Option<Ps>,
    t_ref: Option<Ps>,
    reported_pv: bool,
    reported_clk: bool,
    reported_drv: bool,
}

impl SxMon {
    pub fn new() -> SxMon {
        SxMon::default()
    }

    fn viol(&mut self, rule: Rule, t: Ps, msg: String) {
        if !rule_off(rule.id()) {
            self.v.push(Violation { rule, t, msg });
        }
    }

    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.v.iter().map(|x| x.rule.id()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    pub fn pcie_mode(p: &SxPins) -> bool {
        p.vdd23 && p.perst_n
    }

    pub fn eval(&mut self, t: Ps, p: &SxPins) {
        let q = if self.started { self.prev } else { SxPins { perst_n: false, clkreq_n: true, ..SxPins::default() } };
        self.started = true;
        if p.vdd23 && !q.vdd23 {
            self.t_pv = Some(t);
            self.reported_pv = false;
        }
        if !p.vdd23 {
            self.t_pv = None;
            self.t_ref = None;
            self.reported_clk = false;
            self.reported_drv = false;
        }
        if p.refclk_ok && !q.refclk_ok {
            self.t_ref = Some(t);
        }
        if !p.refclk_ok {
            self.t_ref = None;
        }
        // TPVCRL: CLKREQ# asserted within 1 ms of power valid
        if let Some(pv) = self.t_pv
            && p.clkreq_n && !self.reported_pv && t.saturating_sub(pv) > lim("tpvcrl", 1_000 * US) {
                self.reported_pv = true;
                self.viol(Rule::PvCrl, t, format!("CLKREQ# not asserted {} ps after power valid", t - pv));
            }
        // TPERST-CLK: REFCLK stable for 100 us before PERST# goes inactive
        if p.perst_n && !q.perst_n && p.vdd23 {
            match self.t_ref {
                Some(r) if t - r >= lim("tperst_clk", 100 * US) => {}
                Some(r) => self.viol(Rule::PerstClk, t, format!("REFCLK stable only {} ps before PERST# inactive", t - r)),
                None => self.viol(Rule::PerstClk, t, "PERST# inactive without a stable REFCLK".into()),
            }
        }
        if Self::pcie_mode(p) {
            if p.sd_clk && !self.reported_clk {
                self.reported_clk = true;
                self.viol(Rule::PcieSdClk, t, "SD CLK provided in PCIe mode".into());
            }
            if p.card_drive && !self.reported_drv {
                self.reported_drv = true;
                self.viol(Rule::PcieDrive, t, "the card drives an SD line in PCIe mode".into());
            }
        }
        self.prev = *p;
    }
}

macro_rules! sx_faults {
    ($($v:ident => ($name:literal, $side:literal, $rule:ident)),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum SxFault { None, $($v),* }
        impl SxFault {
            pub const ALL: &'static [SxFault] = &[$(SxFault::$v),*];
            pub fn name(self) -> &'static str { match self { SxFault::None => "none", $(SxFault::$v => $name),* } }
            pub fn side(self) -> &'static str { match self { SxFault::None => "", $(SxFault::$v => $side),* } }
            pub fn rule(self) -> Option<Rule> { match self { SxFault::None => None, $(SxFault::$v => Some(Rule::$rule)),* } }
            pub fn parse(s: &str) -> Option<SxFault> { match s { "none" => Some(SxFault::None), $($name => Some(SxFault::$v),)* _ => None } }
        }
    };
}

sx_faults! {
    ClkreqLate => ("clkreq_late", "card", PvCrl),
    RefclkShort => ("refclk_short", "host", PerstClk),
    SdClkInPcie => ("sdclk_in_pcie", "host", PcieSdClk),
    CardDrives => ("card_drives", "card", PcieDrive),
}

/// The card side of the sideband: CLKREQ# `delay` after power valid, nothing driven on the SD pins in PCIe mode.
pub struct SxCard {
    pub fault: SxFault,
    /// Power valid to CLKREQ# (defined here: 400 us, inside TPVCRL).
    pub delay: Ps,
    t_pv: Option<Ps>,
}

impl SxCard {
    pub fn new(fault: SxFault) -> SxCard {
        SxCard { fault, delay: 400 * US, t_pv: None }
    }

    /// Returns (CLKREQ# level, the card drives an SD line).
    pub fn eval(&mut self, t: Ps, vdd23: bool, perst_n: bool) -> (bool, bool) {
        if vdd23 && self.t_pv.is_none() {
            self.t_pv = Some(t);
        }
        if !vdd23 {
            self.t_pv = None;
        }
        let d = if self.fault == SxFault::ClkreqLate { 1_000 * US + 100 * US } else { self.delay };
        let clkreq_n = !self.t_pv.is_some_and(|p| t >= p + d);
        let drive = self.fault == SxFault::CardDrives && vdd23 && perst_n;
        (clkreq_n, drive)
    }
}

/// The host side: power on, wait for CLKREQ#, start REFCLK, de-assert PERST# after TPERST-CLK, stay in PCIe mode, power off.
pub struct SxHost {
    pub fault: SxFault,
    t0: Ps,
    t_clkreq: Option<Ps>,
    pub done: bool,
}

impl SxHost {
    pub fn new(fault: SxFault) -> SxHost {
        SxHost { fault, t0: 10 * US, t_clkreq: None, done: false }
    }

    /// Returns the pins the host drives: (vdd23, perst_n, refclk_ok, sd_clk).
    pub fn eval(&mut self, t: Ps, clkreq_n: bool) -> (bool, bool, bool, bool) {
        if t < self.t0 {
            return (false, false, false, false);
        }
        if !clkreq_n && self.t_clkreq.is_none() {
            self.t_clkreq = Some(t);
        }
        let Some(c) = self.t_clkreq else {
            // the host waits up to TPVCRL = 1 ms, then gives up (the card stays in SD mode)
            if t > self.t0 + 1_000 * US + 500 * US {
                self.done = true;
            }
            return (true, false, false, false);
        };
        let r = c + 20 * US;
        let gap = if self.fault == SxFault::RefclkShort { 50 * US } else { 100 * US };
        let p = r + gap;
        let end = p + 600 * US;
        let refclk = t >= r;
        let perst_n = t >= p;
        let sd_clk = self.fault == SxFault::SdClkInPcie && t >= p + 200 * US && t < p + 300 * US && (t / (100 * NS)).is_multiple_of(2);
        if t >= end {
            self.done = true;
            return (false, false, false, false);
        }
        (true, perst_n, refclk, sd_clk)
    }
}

/// Run the sideband handshake on a 1 us bench; returns the monitor.
pub fn run(host_fault: SxFault, card_fault: SxFault) -> SxMon {
    let mut h = SxHost::new(host_fault);
    let mut c = SxCard::new(card_fault);
    let mut m = SxMon::new();
    let mut clkreq_n = true;
    let mut t: Ps = 0;
    while !h.done && t < 5_000 * US {
        let (vdd, perst, refclk, sdclk) = h.eval(t, clkreq_n);
        let drive;
        (clkreq_n, drive) = c.eval(t, vdd, perst);
        m.eval(t, &SxPins { vdd23: vdd, perst_n: perst, clkreq_n, refclk_ok: refclk, sd_clk: sdclk, card_drive: drive });
        t += US;
    }
    m
}
