// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A TL-C coherent system: N caching clients ([`crate::cache::Cache`]) on one coherent hub ([`crate::hub::Hub`]), one link checker per
//! link, and the golden scoreboard. Like `amba::ace_sys` / `amba::chi_sys`.
//!
//! Scoreboard (independent of the link checkers): the [`Golden`] holds the architecturally correct value of every word, updated at the
//! instant a store is performed; every load and every line received is compared against it; every cache state change is reported to
//! it and the single-writer / multiple-reader invariant and "every valid copy equals the golden line" are verified on the clients' real
//! states (never on the hub's directory). At the end every block is flushed: the memory (or the one dirty copy) must equal the golden.

use crate::cache::{Cache, CacheCfg, CacheFault, Golden, LINE_BYTES, WORDS};
use crate::check::{Checker, Violation};
use crate::hub::{Hub, HubCfg, HubFault};
use crate::types::*;

/// A protocol bug to inject (once, after warm-up).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Hub(HubFault),
    Cache(CacheFault),
}

#[derive(Clone, Debug)]
pub struct SysCfg {
    pub cfg: TlCfg,
    pub n_clients: usize,
    pub n_lines: usize,
    pub seed: u64,
    pub n_ops: u32,
    pub fault: Option<Fault>,
    /// cycles of warm-up before the fault is armed
    pub warm: u64,
    pub issue_pct: u32,
}

impl SysCfg {
    pub fn new(data_bytes: usize, n_clients: usize, n_lines: usize, seed: u64) -> Self {
        let mut cfg = TlCfg::new(Level::C, data_bytes);
        cfg.source_bits = 4;
        cfg.sink_bits = 3;
        SysCfg { cfg, n_clients, n_lines, seed, n_ops: 300, fault: None, warm: 300, issue_pct: 30 }
    }
}

pub struct TlSystem {
    pub cfg: SysCfg,
    pub caches: Vec<Cache>,
    pub hub: Hub,
    pub checkers: Vec<Checker>,
    pub golden: Golden,
    pub cycles: u64,
    armed: bool,
}

#[derive(Debug)]
pub struct SysReport {
    pub cycles: u64,
    pub finished: bool,
    pub violations: Vec<(usize, Violation)>,
    pub scoreboard: Vec<String>,
}

impl SysReport {
    pub fn clean(&self) -> bool {
        self.finished && self.violations.is_empty() && self.scoreboard.is_empty()
    }
}

impl TlSystem {
    pub fn new(cfg: SysCfg) -> Self {
        let golden = Golden::new(cfg.n_lines, cfg.n_clients);
        let caches = (0..cfg.n_clients)
            .map(|i| {
                let mut c = CacheCfg::new(cfg.cfg.clone(), i, cfg.n_lines);
                c.seed = cfg.seed * 31 + i as u64;
                c.n_ops = cfg.n_ops;
                c.issue_pct = cfg.issue_pct;
                if let Some(Fault::Cache(f)) = cfg.fault {
                    c.fault = Some(f);
                }
                Cache::new(c, golden.clone())
            })
            .collect();
        let mut hc = HubCfg::new(cfg.cfg.clone(), cfg.n_clients, cfg.n_lines);
        hc.seed = cfg.seed * 7 + 3;
        if let Some(Fault::Hub(f)) = cfg.fault {
            hc.fault = Some(f);
        }
        let mut lc = cfg.cfg.clone();
        lc.timeout = 5000;
        let checkers = (0..cfg.n_clients).map(|_| Checker::new(lc.clone())).collect();
        TlSystem { caches, hub: Hub::new(hc), checkers, golden, cycles: 0, armed: false, cfg }
    }

    pub fn step(&mut self, rst: bool) {
        let ms: Vec<MOut> = self.caches.iter().map(|c| c.out.clone()).collect();
        let ss: Vec<SOut> = self.hub.outs.clone();
        for i in 0..self.cfg.n_clients {
            let link = Link::of(&ms[i], &ss[i]);
            self.checkers[i].sample(rst, &link, &TlXf::default());
        }
        for i in 0..self.cfg.n_clients {
            self.caches[i].clock(rst, &ss[i]);
        }
        self.hub.clock(rst, &ms);
        self.cycles += 1;
        if !rst && !self.armed && self.cycles >= self.cfg.warm && self.cfg.fault.is_some() {
            self.armed = true;
            self.hub.arm_fault();
            for c in &mut self.caches {
                c.arm_fault();
            }
        }
    }

    pub fn done(&self) -> bool {
        self.caches.iter().all(Cache::done) && self.hub.idle()
    }

    /// Whether the injected fault was consumed.
    pub fn fault_consumed(&self) -> bool {
        self.hub.fault_done || self.caches.iter().any(|c| c.fault_done)
    }

    pub fn run(&mut self, max_cycles: u64) -> SysReport {
        for _ in 0..100 {
            self.step(true);
        }
        let mut finished = false;
        while self.cycles < max_cycles {
            self.step(false);
            if self.done() {
                finished = true;
                break;
            }
        }
        for _ in 0..8 {
            self.step(false);
        }
        for c in &mut self.checkers {
            c.finish();
        }
        let mut sb: Vec<String> = Vec::new();
        for (i, c) in self.caches.iter().enumerate() {
            sb.extend(c.errors.iter().cloned());
            let _ = i;
        }
        sb.extend(self.hub.errors.iter().cloned());
        if finished {
            sb.extend(self.flush_check());
        }
        let violations = self.checkers.iter().enumerate().flat_map(|(i, c)| c.violations.iter().map(move |v| (i, v.clone()))).collect();
        SysReport { cycles: self.cycles, finished, violations, scoreboard: sb }
    }

    /// Final check: for every block, memory (no dirty copy) or the dirty copy equals the golden; every client's view equals it.
    pub fn flush_check(&self) -> Vec<String> {
        let mut errs = Vec::new();
        for line in 0..self.cfg.n_lines {
            let g = self.golden.line(line);
            let dirty: Vec<usize> = (0..self.cfg.n_clients).filter(|&i| self.caches[i].dirty(line)).collect();
            if dirty.is_empty() {
                if self.hub.mem_line(line) != g {
                    let w = (0..WORDS).find(|&w| self.hub.mem_line(line)[w] != g[w]).unwrap_or(0);
                    errs.push(format!("line {line}: memory word {w} = {:#x}, golden {:#x} with no dirty copy", self.hub.mem_line(line)[w], g[w]));
                }
            } else if dirty.len() > 1 || self.caches[dirty[0]].line_data(line) != g {
                errs.push(format!("line {line}: dirty copies {dirty:?} differ from the golden line"));
            }
            for (i, c) in self.caches.iter().enumerate() {
                if c.perm(line) >= Perm::B && c.line_data(line) != g {
                    errs.push(format!("client {i}: line {line} copy differs from the golden line at the end"));
                }
                if self.hub.dir_perm(line, i) != c.perm(line) {
                    errs.push(format!("line {line}: directory has client {i} as {:?}, the client is {:?}", self.hub.dir_perm(line, i), c.perm(line)));
                }
            }
        }
        let _ = LINE_BYTES;
        errs
    }
}
