// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `RcdBench`: a script of host pin events replayed against an `Rcd` and an `RcdMon` with the shell's output delay (`q <= #(dly) core`).

use super::host::{Host, PinEv};
use super::model::{ChIn, Rcd, RcdCfg, RcdIn, RcdOut};
use super::mon::RcdMon;
use super::rules::RcdRule;
use ddr5::Bits;

pub struct RcdBench {
    pub dut: Rcd,
    pub mon: RcdMon,
    pub pins: RcdIn,
    pub core: RcdOut,
    pub delayed: RcdOut,
    pend: Vec<(i64, RcdOut)>,
    /// every change of the core outputs: (time, outputs)
    pub core_log: Vec<(i64, RcdOut)>,
    pub t_end: i64,
    pub dut_findings: Vec<(RcdRule, i64, String)>,
    pub mon_findings: Vec<(RcdRule, i64, String)>,
}

impl RcdBench {
    pub fn new(cfg: RcdCfg) -> RcdBench {
        let mut dut = Rcd::new(cfg);
        let pins = RcdIn::RESET;
        let core = dut.eval(0, &pins);
        RcdBench { dut, mon: RcdMon::new(cfg), pins, core, delayed: core, pend: Vec::new(), core_log: Vec::new(), t_end: 0, dut_findings: Vec::new(), mon_findings: Vec::new() }
    }

    fn apply(p: &mut RcdIn, e: PinEv) {
        match e {
            PinEv::Clk(b) => p.dck = Bits::bit(b),
            PinEv::Drst(b) => p.drst_n = Bits::bit(b),
            PinEv::Cs { c, low } => p.ch[c].dcs_n = Bits::known(!u32::from(low) & 3),
            PinEv::Dca { c, v } => p.ch[c].dca = v,
            PinEv::Dpar { c, v } => p.ch[c].dpar = v,
            PinEv::DerrIn(b) => p.derror_in_n = Bits::bit(!b),
            PinEv::Sb { .. } => {}
        }
        let _ = ChIn::IDLE;
    }

    fn step(&mut self, t: i64) {
        let o = self.dut.eval(t, &self.pins);
        for f in self.dut.take_findings() {
            self.dut_findings.push((f.rule, f.t_ps, f.msg));
        }
        if o != self.core {
            self.core = o;
            self.core_log.push((t, o));
            self.pend.push((t + o.dly_ps, o));
        }
    }

    fn observe(&mut self, t: i64) {
        self.mon.observe(t, &self.pins, &self.core, &self.delayed);
        for f in self.mon.take_findings() {
            self.mon_findings.push((f.rule, f.t_ps, f.msg));
        }
    }

    /// Replay a script (events of equal time apply in order, the DUT is evaluated after each); delayed outputs appear at their times.
    pub fn run(&mut self, script: &[(i64, PinEv)]) {
        let mut i = 0;
        loop {
            let next_pin = script.get(i).map(|e| e.0);
            let next_del = self.pend.iter().map(|p| p.0).min();
            let t = match (next_pin, next_del) {
                (None, None) => break,
                (Some(a), None) => a,
                (None, Some(b)) => b,
                (Some(a), Some(b)) => a.min(b),
            };
            // delayed outputs due at t first (they were launched earlier)
            let mut due: Vec<(i64, RcdOut)> = Vec::new();
            self.pend.retain(|p| {
                if p.0 == t {
                    due.push(*p);
                    false
                } else {
                    true
                }
            });
            if let Some(l) = due.last() {
                self.delayed = l.1;
                self.observe(t);
            }
            while i < script.len() && script[i].0 == t {
                if let PinEv::Sb { c, rw, op } = script[i].1 {
                    self.mon.flush(t);
                    self.dut.sb_write(t, c, rw, op);
                    self.mon.sb_write(t, c, rw, op);
                }
                Self::apply(&mut self.pins, script[i].1);
                self.step(t);
                self.observe(t);
                i += 1;
            }
            self.t_end = t;
        }
        self.mon.finish(self.t_end + 1);
        for f in self.mon.take_findings() {
            self.mon_findings.push((f.rule, f.t_ps, f.msg));
        }
    }

    pub fn run_host(&mut self, h: &Host) {
        let s = h.sorted();
        self.run(&s);
    }

    /// First `n` findings of each side, one line each.
    pub fn summary(&self, n: usize) -> String {
        let mut s = format!("dut {} findings, mon {} findings\n", self.dut_findings.len(), self.mon_findings.len());
        let mut counts: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
        for f in self.dut_findings.iter().chain(self.mon_findings.iter()) {
            *counts.entry(f.0.id()).or_default() += 1;
        }
        s += &format!("  by rule: {counts:?}\n");
        for f in self.dut_findings.iter().take(n) {
            s += &format!("  DUT {} t={} {}\n", f.0.id(), f.1, f.2);
        }
        for f in self.mon_findings.iter().take(n) {
            s += &format!("  MON {} t={} {}\n", f.0.id(), f.1, f.2);
        }
        s
    }

    /// All distinct rule IDs found by the DUT (host-side rules) and by the monitor (output rules).
    pub fn rules(&self) -> Vec<RcdRule> {
        let mut v: Vec<RcdRule> = self.dut_findings.iter().map(|f| f.0).chain(self.mon_findings.iter().map(|f| f.0)).collect();
        v.sort();
        v.dedup();
        v
    }
}
