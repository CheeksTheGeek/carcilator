// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The closed loop of the controller ([`Lpddr4Mc`]) on a DFI link: the DFI LPDDR4 PHY of `crates/dfi-phy` ([`dfi_phy::lpddr4::Lpddr4Phy`], which owns the pin waveform and
//! the `lpddr4::Device`) and the generic DFI checker of `crates/dfi` watching the wire. One [`Link::tick`] is one DFI clock.

use crate::ctrl::{Lpddr4Mc, McConfig};
use dfi::{Checker, Violation as DfiViolation};
use dfi_phy::lpddr4::{Lpddr4Phy, classify};
use dfi_phy::DfiOut;
use lpddr4::Violation;

pub struct Link {
    pub phy: Lpddr4Phy,
    pub mc: Lpddr4Mc,
    pub chk: Checker,
    last: DfiOut,
    /// DFI clocks run.
    pub cycles: u64,
}

impl Link {
    /// Controller + PHY + checker at the DFI ratio 1:2 (two memory clocks per DFI clock).
    pub fn new(cfg: McConfig) -> Link {
        Link::with_ratio(cfg, 2)
    }

    /// As [`Link::new`] at the DFI ratio 1:`r` (1 or 2).
    pub fn with_ratio(cfg: McConfig, r: usize) -> Link {
        assert_eq!(cfg.cfg.channels, 1, "the controller drives one channel");
        let phy = Lpddr4Phy::new(cfg.cfg.clone(), r);
        let link = phy.link();
        let mut mc = Lpddr4Mc::new(cfg);
        mc.set_link(&link);
        let chk = Checker::new(link, Box::new(classify)).expect("link configuration");
        Link { phy, mc, chk, last: DfiOut::default(), cycles: 0 }
    }

    /// One DFI clock of the closed loop.
    pub fn tick(&mut self) {
        let d = self.mc.step_dfi(&self.last);
        let o = self.phy.step(&d);
        self.chk.step(&d.mc, &o.phy);
        self.last = o;
        self.cycles += 1;
    }

    /// Memory clocks per DFI clock.
    pub fn ratio(&self) -> usize {
        self.phy.ratio()
    }

    /// Device checker violations so far.
    pub fn violations(&self) -> Vec<Violation> {
        self.phy.device_violations()
    }

    /// The distinct device rules reported, sorted.
    pub fn rules(&self) -> Vec<lpddr4::Rule> {
        let mut r: Vec<lpddr4::Rule> = self.phy.device_violations().iter().map(|v| v.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    /// DFI checker violations so far.
    pub fn dfi_violations(&self) -> Vec<DfiViolation> {
        self.chk.violations().to_vec()
    }

    /// The distinct DFI rule ids reported.
    pub fn dfi_rules(&self) -> std::collections::BTreeSet<&'static str> {
        self.chk.violations().iter().map(|v| v.rule).collect()
    }

    /// Reads whose burst did not show exactly 16 beats (answered with zeros).
    pub fn short_reads(&self) -> u64 {
        self.phy.short_reads
    }
}
