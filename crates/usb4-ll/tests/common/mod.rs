// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A pair of `Port`s on a wire, stepped by the line time of the generation in force.
#![allow(dead_code)]
use usb4_ll::line::*;
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::port::*;

pub struct Pair {
    pub a: Port,
    pub b: Port,
    pub t: u64,
    pub pa: Pins,
    pub pb: Pins,
    /// Optional hook applied to what A sends to B / B sends to A.
    pub tap: Option<Box<dyn FnMut(u64, usize, &mut Pins)>>,
    pub chk: Checker,
}

impl Pair {
    pub fn new(ca: Cfg, cb: Cfg) -> Pair {
        let mut a = Port::new(ca);
        let mut b = Port::new(cb);
        a.start(0);
        b.start(0);
        let cc = CheckCfg { tscale: a.cfg.tscale, a_is_dfp: a.cfg.dfp, cable_gen3: a.cfg.cable_gen3, cable_gen4: a.cfg.cable_gen4, cable_asym: a.cfg.cable_asym, tol: 4 * 6600, ..CheckCfg::default() };
        Pair { a, b, t: 0, pa: Pins::IDLE, pb: Pins::IDLE, tap: None, chk: Checker::new(cc) }
    }

    pub fn default_cfgs(tscale: u64) -> (Cfg, Cfg) {
        let mut a = Cfg::default();
        a.dfp = true;
        a.tscale = tscale;
        let mut b = Cfg::default();
        b.dfp = false;
        b.tscale = tscale;
        (a, b)
    }

    pub fn step(&mut self) {
        let (pa_prev, pb_prev) = (self.pa, self.pb);
        let mut na = self.a.step(self.t, &pb_prev);
        let mut nb = self.b.step(self.t, &pa_prev);
        if let Some(h) = self.tap.as_mut() {
            h(self.t, 0, &mut na);
            h(self.t, 1, &mut nb);
        }
        self.chk.feed(self.t, &na, &nb);
        self.pa = na;
        self.pb = nb;
        self.t += self.a.tick_ps().min(self.b.tick_ps());
    }

    pub fn run_until(&mut self, mut f: impl FnMut(&Pair) -> bool, max_ps: u64) -> bool {
        let end = self.t + max_ps;
        while self.t < end {
            self.step();
            if f(self) {
                return true;
            }
        }
        false
    }

    pub fn dump(&self) -> String {
        let mut s = String::new();
        for (n, p) in [("A", &self.a), ("B", &self.b)] {
            for (t, m) in p.log.iter() {
                s.push_str(&format!("{n} {:>12} ns {m}\n", t / 1000));
            }
            s.push_str(&format!("{n} phase={:?} lanes={:?}\n", p.phase, p.lane.iter().map(|l| (l.st, l.sub, l.sent, l.run)).collect::<Vec<_>>()));
        }
        s
    }
}

impl Pair {
    pub fn violations(&self) -> String {
        self.chk.violations().iter().map(|v| format!("{} t={} {}\n", v.rule.id(), v.t, v.msg)).collect()
    }
}
