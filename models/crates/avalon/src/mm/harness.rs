// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A Host, an Agent and the checker wired back to back: the model-to-model run the tests use. The same `clock` functions are what the
//! Carcilator foreign modules call.

use super::*;

pub struct Pair {
    pub host: Host,
    pub agent: Agent,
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
    pub fn new(h: HostCfg, a: AgentCfg) -> Self {
        let mut c = a.cfg.clone();
        c.timeout = 2000;
        Pair { host: Host::new(h), agent: Agent::new(a), ck: Checker::new(c), cycles: 0 }
    }

    pub fn step(&mut self, reset_n: bool) {
        let m = self.host.sig.clone();
        let s = self.agent.sig.clone();
        self.ck.sample(reset_n, &m, &s, &AvXf::default());
        self.host.clock(reset_n, &s);
        self.agent.clock(reset_n, &m);
        self.cycles += 1;
    }

    pub fn run(&mut self, reset_cycles: u32, max_cycles: u64) -> Report {
        for _ in 0..reset_cycles {
            self.step(false);
        }
        let mut finished = false;
        while self.cycles < max_cycles {
            self.step(true);
            if self.host.done() && self.agent.idle() {
                finished = true;
                break;
            }
        }
        for _ in 0..4 {
            self.step(true);
        }
        self.ck.finish();
        let nb = self.agent.cfg.cfg.data_bytes as u64;
        let mut mismatch = None;
        if self.host.cfg.err.is_empty() {
            for a in self.host.cfg.addr_lo * nb..(self.host.cfg.addr_hi + 64) * nb {
                if self.agent.mem.read_byte(a) != self.host.shadow().read_byte(a) {
                    mismatch = Some(a);
                    break;
                }
            }
        }
        Report { cycles: self.cycles, violations: self.ck.violations.clone(), scoreboard: self.host.errors.clone(), finished, memory_mismatch: mismatch }
    }
}
