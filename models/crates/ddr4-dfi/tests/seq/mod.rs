// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DFI cycle list builder shared by the catalogue gate and the boundary tests: a link, a list of controller cycles and PHY cycles.
#![allow(dead_code)]

#[allow(unused_imports)]
use ddr4_dfi::dfi::{Cmd, CtlCycle, MAX_PH, PhyCycle};
use ddr4_dfi::{DfiCfg, DfiChecker};
use std::collections::BTreeSet;

pub const WL: u32 = 12;
pub const RL: u32 = 18;
/// tphy_wrlat of the 1:4 link: WL + tctrl_delay - wr_path = WL - 1
pub const TW: usize = 11;

pub fn cfg() -> DfiCfg {
    DfiCfg::new(4, 8, WL, RL)
}

/// A list of DFI cycles (what the controller and the PHY drove), legal and idle until a case edits it.
pub struct Seq {
    pub cfg: DfiCfg,
    pub c: Vec<CtlCycle>,
    pub r: Vec<PhyCycle>,
}

impl Seq {
    pub fn new(n: usize) -> Seq {
        Seq::with_ranks(n, 1)
    }
    pub fn with_ranks(n: usize, ranks: usize) -> Seq {
        let cfg = cfg().with_ranks(ranks);
        let mut s = Seq {
            cfg,
            c: vec![CtlCycle::idle(true, true); n],
            r: vec![PhyCycle::default(); n],
        };
        for i in 0..n {
            s.c[i].init_start = true;
            s.r[i].init_complete = i >= 2;
        }
        s
    }
    pub fn cmd(&mut self, g: usize, cmd: Cmd) {
        self.c[g / 4].ph[g % 4].cmd = cmd;
    }
    pub fn wr_en(&mut self, g: usize) {
        let p = &mut self.c[g / 4].ph[g % 4];
        p.wrdata_en = true;
        p.wrdata_cs = 1;
    }
    pub fn rd_en(&mut self, g: usize) {
        let p = &mut self.c[g / 4].ph[g % 4];
        p.rddata_en = true;
        p.rddata_cs = 1;
    }
    pub fn rd_en_on(&mut self, g: usize, cs: u8) {
        let p = &mut self.c[g / 4].ph[g % 4];
        p.rddata_en = true;
        p.rddata_cs = cs;
    }
    pub fn valid(&mut self, g: usize) {
        self.r[g / 4].ph[g % 4].rddata_valid = true;
    }
    /// A legal write at `g`: command, enables at +tphy_wrlat for BL/2 clocks.
    pub fn write(&mut self, g: usize) {
        self.cmd(g, Cmd::wr(0, 0, 8, false));
        for i in 0..4 {
            self.wr_en(g + TW + i);
        }
    }
    pub fn read(&mut self, g: usize) {
        self.cmd(g, Cmd::rd(0, 0, 8, false));
        for i in 0..4 {
            self.rd_en(g + RL as usize + i);
            self.valid(g + RL as usize + i + self.cfg.timing.tphy_rdlat as usize);
        }
    }
    /// This case on a link with a modified configuration.
    pub fn cfg_mut(mut self, f: impl FnOnce(&mut DfiCfg)) -> Seq {
        f(&mut self.cfg);
        self
    }
    pub fn run(&self) -> BTreeSet<&'static str> {
        let mut chk = DfiChecker::new(self.cfg);
        let mut got = BTreeSet::new();
        for (c, r) in self.c.iter().zip(&self.r) {
            for v in chk.check(c, r) {
                got.insert(v.rule);
            }
        }
        got
    }
}

