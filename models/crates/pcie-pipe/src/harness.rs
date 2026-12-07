// SPDX-License-Identifier: GPL-3.0-or-later
//! The self-test bench: reference MAC <-> PHY model (partner behind it) with a checker on every lane.

use crate::mac::{MacCfg, MacFaults, RefMac};
use crate::partner;
use crate::phy::{Phy, PhyCfg, PhyFaults};
use crate::pipe::*;
use crate::rules::{CheckCfg, Checker, LinkChecker, Violation};

pub struct Bench {
    pub mac: RefMac,
    pub phy: Phy,
    pub chk: Vec<Checker>,
    pub link: LinkChecker,
    ph: Vec<PhySigs>,
    m_reg: Vec<MacSigs>,
    pub cycles: u64,
    /// Words delivered to the MAC with a non-zero RxStatus (cycle, lane, the PHY's signals).
    pub status_log: Vec<(u64, usize, PhySigs)>,
}

impl Bench {
    pub fn new(max_rate: u8, lanes: usize, mf: MacFaults, pf: PhyFaults, skp_adjust: i8) -> Self {
        let mut mc = MacCfg::new(lanes, max_rate);
        mc.faults = mf;
        let mut pc = PhyCfg::new(lanes, 500);
        pc.faults = pf;
        pc.skp_adjust = skp_adjust;
        Bench::with_cfg(mc, pc)
    }

    /// A bench with the given MAC and PHY configurations (width, PCLK, lanes, faults); the checkers use the PHY's PCLK.
    pub fn with_cfg(mc: MacCfg, pc: PhyCfg) -> Self {
        let (max_rate, lanes) = (mc.max_rate, mc.lanes);
        let pclk = pc.pclk_mhz;
        let async_power = pc.async_power;
        let phy = Phy::new(pc, partner::endpoint(1, lanes as u32, max_rate >= 1));
        let chk = (0..lanes).map(|l| Checker::new(CheckCfg { async_power, ..CheckCfg::new(pclk, 1, l) })).collect();
        Bench {
            mac: RefMac::new(mc),
            phy,
            chk,
            link: LinkChecker::new(),
            ph: vec![PhySigs { phy_status: true, rx_elec_idle: true, rx_standby_status: true, ..Default::default() }; lanes],
            m_reg: vec![MacSigs::default(); lanes],
            cycles: 0,
            status_log: Vec::new(),
        }
    }

    /// One PCLK edge: the MAC samples the PHY's registered outputs, the PHY samples the MAC's registered outputs, both update; the
    /// checker sees the wires of the cycle (both registered at this edge).
    fn edge(&mut self) {
        let m = self.mac.step(&self.ph);
        let ph = self.phy.tick(&self.m_reg);
        for (l, c) in self.chk.iter_mut().enumerate() {
            c.step(&m[l], &ph[l]);
        }
        self.link.step(&m);
        for (l, p) in ph.iter().enumerate() {
            if p.rx_valid && p.rx_status != 0 && self.status_log.len() < 100_000 {
                self.status_log.push((self.cycles, l, *p));
            }
        }
        self.m_reg = m;
        self.ph = ph;
    }

    /// Run until the MAC's memory test is done, or `max` PCLKs. Returns whether it finished.
    pub fn run(&mut self, max: u64) -> bool {
        for _ in 0..max {
            self.cycles += 1;
            self.edge();
            if self.mac.finished() {
                // a few more cycles so trailing completions are seen
                for _ in 0..64 {
                    self.edge();
                }
                return true;
            }
        }
        false
    }

    /// Keep going for `n` more PCLKs (the link sits in L0).
    pub fn run_more(&mut self, n: u64) {
        for _ in 0..n {
            self.cycles += 1;
            self.edge();
        }
    }

    pub fn violations(&self) -> Vec<Violation> {
        self.chk.iter().flat_map(|c| c.violations.iter().cloned()).chain(self.link.violations.iter().cloned()).collect()
    }

    pub fn rules(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.violations().iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }
}
