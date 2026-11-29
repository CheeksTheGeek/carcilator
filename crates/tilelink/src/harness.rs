// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! An uncached Master, a Slave and the link checker wired back to back: the model-to-model run the tests use. The same `clock`
//! functions are what the Carcilator foreign modules call.

use crate::check::{Checker, Violation};
use crate::master::{Master, MasterCfg};
use crate::slave::{Slave, SlaveCfg};
use crate::types::*;

pub struct Pair {
    pub mgr: Master,
    pub sub: Slave,
    pub ck: Checker,
    pub cycles: u64,
}

#[derive(Debug)]
pub struct Report {
    pub cycles: u64,
    pub violations: Vec<Violation>,
    pub scoreboard: Vec<String>,
    pub finished: bool,
    pub memory_mismatch: Option<u64>,
}

impl Report {
    pub fn clean(&self) -> bool {
        self.finished && self.violations.is_empty() && self.scoreboard.is_empty() && self.memory_mismatch.is_none()
    }
}

impl Pair {
    pub fn new(m: MasterCfg, s: SlaveCfg) -> Self {
        let mut c = s.cfg.clone();
        c.timeout = 2000;
        Pair { mgr: Master::new(m), sub: Slave::new(s), ck: Checker::new(c), cycles: 0 }
    }

    pub fn step(&mut self, rst: bool) {
        let link = Link::of(&self.mgr.out, &self.sub.out);
        self.ck.sample(rst, &link, &TlXf::default());
        let (m, s) = (self.mgr.out.clone(), self.sub.out.clone());
        self.mgr.clock(rst, &s);
        self.sub.clock(rst, &m);
        self.cycles += 1;
    }

    /// Reset for `reset_cycles` (at least 100 for the reset rules), then run until done.
    pub fn run(&mut self, reset_cycles: u32, max_cycles: u64) -> Report {
        for _ in 0..reset_cycles {
            self.step(true);
        }
        let mut finished = false;
        while self.cycles < max_cycles {
            self.step(false);
            if self.mgr.done() && self.sub.idle() {
                finished = true;
                break;
            }
        }
        for _ in 0..4 {
            self.step(false);
        }
        self.ck.finish();
        let mut mismatch = None;
        let (lo, hi) = (self.mgr.cfg.addr_lo, self.mgr.cfg.addr_hi);
        for a in lo..hi {
            if self.sub.mem.read_byte(a) != self.mgr.shadow().read_byte(a) {
                mismatch = Some(a);
                break;
            }
        }
        Report { cycles: self.cycles, violations: self.ck.violations.clone(), scoreboard: self.mgr.errors.clone(), finished, memory_mismatch: mismatch }
    }
}
