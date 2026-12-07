// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Model-to-model runs: a Manager and a Subordinate ([`Pair`]), a Manager behind a decoder / multiplexor ([`System`]), several
//! Managers behind an arbiter ([`MultiSystem`]); each with the protocol checker on the Manager side. The same `clock` functions are
//! what the Carcilator foreign modules call.

use super::check::{Checker, Violation};
use super::ic::{Bus, MultiBus};
use super::mgr::{Manager, MgrCfg};
use super::sub::{SubCfg, Subordinate};
use super::*;

/// What a finished run reports.
#[derive(Debug)]
pub struct Report {
    pub cycles: u64,
    pub violations: Vec<Violation>,
    pub scoreboard: Vec<String>,
    pub finished: bool,
}

impl Report {
    pub fn clean(&self) -> bool {
        self.finished && self.violations.is_empty() && self.scoreboard.is_empty()
    }
}

/// One Manager, one Subordinate (HSEL tied HIGH, HREADY = HREADYOUT) and the checker.
pub struct Pair {
    pub mgr: Manager,
    pub sub: Subordinate,
    pub ck: Checker,
    pub cycles: u64,
}

impl Pair {
    pub fn new(m: MgrCfg, s: SubCfg) -> Self {
        let mut c = s.cfg.clone();
        c.timeout = 2000;
        Pair { mgr: Manager::new(m), sub: Subordinate::new(s), ck: Checker::new(c), cycles: 0 }
    }

    pub fn step(&mut self, reset_n: bool) {
        let m = self.mgr.sig.clone();
        let s = self.sub.sig.clone();
        self.ck.sample(reset_n, &m, &s, &AhbXf::default());
        self.mgr.clock(reset_n, &s);
        self.sub.clock(reset_n, &m, true, s.hready);
        self.cycles += 1;
    }

    pub fn run(&mut self, reset_cycles: u32, max_cycles: u64) -> Report {
        for _ in 0..reset_cycles {
            self.step(false);
        }
        let mut finished = false;
        while self.cycles < max_cycles {
            self.step(true);
            if self.mgr.done() && self.sub.idle() {
                finished = true;
                break;
            }
        }
        for _ in 0..4 {
            self.step(true);
        }
        self.ck.finish();
        let mut scoreboard = self.mgr.errors.clone();
        // the Subordinate memory equals the shadow wherever the Manager wrote (no error window configured)
        if self.sub.cfg.err.is_empty() && self.mgr.cfg.unmapped_pct == 0 && self.sub.cfg.mem_size == 0 {
            let (lo, hi) = (self.mgr.cfg.addr_lo, self.mgr.cfg.addr_hi);
            if let Some(a) = (lo..hi).find(|&a| self.sub.mem.read_byte(a) != self.mgr.shadow().read_byte(a)) {
                scoreboard.push(format!("memory mismatch at {a:#x}"));
            }
        }
        Report { cycles: self.cycles, violations: self.ck.violations.clone(), scoreboard, finished }
    }
}

/// One Manager behind a [`Bus`] (decoder, multiplexor, default Subordinate) and the checker.
pub struct System {
    pub mgr: Manager,
    pub bus: Bus,
    pub ck: Checker,
    pub cycles: u64,
}

impl System {
    pub fn new(m: MgrCfg, bus: Bus) -> Self {
        let mut c = m.cfg.clone();
        c.timeout = 2000;
        Self { mgr: Manager::new(m), bus, ck: Checker::new(c), cycles: 0 }
    }

    pub fn step(&mut self, reset_n: bool) {
        let m = self.mgr.sig.clone();
        let s = self.bus.view();
        self.ck.sample(reset_n, &m, &s, &AhbXf::default());
        self.mgr.clock(reset_n, &s);
        self.bus.clock(reset_n, &m);
        self.cycles += 1;
    }

    pub fn run(&mut self, max_cycles: u64) -> Report {
        for _ in 0..3 {
            self.step(false);
        }
        let mut finished = false;
        while self.cycles < max_cycles {
            self.step(true);
            if self.mgr.done() && self.bus.idle() {
                finished = true;
                break;
            }
        }
        for _ in 0..4 {
            self.step(true);
        }
        self.ck.finish();
        Report { cycles: self.cycles, violations: self.ck.violations.clone(), scoreboard: self.mgr.errors.clone(), finished }
    }
}

/// N Managers behind a [`MultiBus`] and the checker on the muxed stream.
pub struct MultiSystem {
    pub mb: MultiBus,
    pub ck: Checker,
    pub cycles: u64,
}

impl MultiSystem {
    pub fn new(mb: MultiBus, cfg: &AhbCfg) -> Self {
        let mut c = cfg.clone();
        c.timeout = 2000;
        MultiSystem { mb, ck: Checker::new(c), cycles: 0 }
    }

    pub fn step(&mut self, reset_n: bool) {
        let m = self.mb.sig.clone();
        let s = self.mb.bus.view();
        self.ck.sample(reset_n, &m, &s, &AhbXf::default());
        self.mb.clock(reset_n);
        self.cycles += 1;
    }

    pub fn run(&mut self, max_cycles: u64) -> Report {
        for _ in 0..3 {
            self.step(false);
        }
        let mut finished = false;
        while self.cycles < max_cycles {
            self.step(true);
            if self.mb.done() {
                finished = true;
                break;
            }
        }
        for _ in 0..4 {
            self.step(true);
        }
        self.ck.finish();
        let scoreboard = self.mb.mgrs.iter().enumerate().flat_map(|(i, m)| m.errors.iter().map(move |e| format!("manager {i}: {e}"))).collect();
        Report { cycles: self.cycles, violations: self.ck.violations.clone(), scoreboard, finished }
    }
}
