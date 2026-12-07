// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A Manager model, a Subordinate model and the protocol checker wired back to back: the model-to-model run the tests and the
//! Carcilator end-to-end test use. The same `clock` functions are what the Carcilator foreign modules call.

use crate::check::{Checker, Violation};
use crate::mgr::{Manager, MgrCfg};
use crate::sub::{SubCfg, Subordinate};
use crate::types::*;

pub struct Pair {
    pub mgr: Manager,
    pub sub: Subordinate,
    pub ck: Checker,
    pub cycles: u64,
}

/// What a finished run reports.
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
    pub fn new(m: MgrCfg, s: SubCfg) -> Self {
        let mut ccfg = s.cfg.clone();
        ccfg.timeout = 2000;
        Pair { mgr: Manager::new(m), sub: Subordinate::new(s), ck: Checker::new(ccfg), cycles: 0 }
    }

    /// One clock edge.
    pub fn step(&mut self, reset_n: bool) {
        let m = self.mgr.sig.clone();
        let s = self.sub.sig.clone();
        self.ck.sample(reset_n, &m, &s, &Xf::default());
        self.mgr.clock(reset_n, &s);
        self.sub.clock(reset_n, &m);
        self.cycles += 1;
    }

    /// Reset for `reset_cycles`, then run until the Manager is done and the Subordinate idle (or `max_cycles`).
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
        // a few idle cycles so late responses / handshakes show up
        for _ in 0..4 {
            self.step(true);
        }
        self.ck.finish();
        // the Subordinate's memory must equal the Manager's shadow over everything the Manager touched
        let mut mismatch = None;
        if self.sub.cfg.err.is_empty() {
            let (lo, hi) = (self.mgr.cfg.addr_lo, self.mgr.cfg.addr_hi);
            let mut a = lo;
            while a < hi {
                if self.sub.mem.read_byte(a) != self.mgr.shadow().read_byte(a) {
                    mismatch = Some(a);
                    break;
                }
                a += 1;
            }
        }
        Report { cycles: self.cycles, violations: self.ck.violations.clone(), scoreboard: self.mgr.errors.clone(), finished, memory_mismatch: mismatch }
    }
}
