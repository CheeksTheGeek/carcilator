// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! A pair of `Port`s on a wire, stepped by the line time of the generation in force.
#![allow(dead_code)]
use usb4_ll::line::*;
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::port::*;
use usb4_ll::skew::SkewLine;
use usb4_ll::lane_rt::{LaneRt, LaneRtChk};
pub mod traffic;
pub mod cross;

pub struct Pair {
    pub a: Port,
    pub b: Port,
    pub t: u64,
    pub pa: Pins,
    pub pb: Pins,
    /// Optional hook applied to what A sends to B / B sends to A.
    pub tap: Option<Box<dyn FnMut(u64, usize, &mut Pins)>>,
    pub chk: Checker,
    /// Applied to what the checker sees only (the Ports see the clean line): a local fault that does not cascade.
    pub obs_tap: Option<Box<dyn FnMut(u64, usize, &mut Pins)>>,
    /// Lane skew of the line: `skew[0]` delays what A sends to B, `skew[1]` what B sends to A (the checker sees the pins at the transmitter, before the skew).
    pub skew: [SkewLine; 2],
    /// Line errors injected after the checker's observation point (at the transmitter): `line_tap(t, dir, pins)` returns true when it changed the pins, which tells the checker
    /// that the receiving Port has a cause to restart (`Checker::note_line_error`).
    pub line_tap: Option<Box<dyn FnMut(u64, usize, &mut Pins) -> bool>>,
    /// What `line_tap` injects is an uncorrectable RS-FEC block (`Checker::note_line_unc`) and not just an anomaly.
    pub line_unc: bool,
    /// On-board Re-timers between A and B (index 0 next to A) and their observers.
    pub rts: Vec<LaneRt>,
    pub rtchk: Vec<LaneRtChk>,
}

impl Pair {
    pub fn new(ca: Cfg, cb: Cfg) -> Pair {
        let pms = Some([ca.ll.pm_secondary, cb.ll.pm_secondary]);
        let mut a = Port::new(ca);
        let mut b = Port::new(cb);
        a.start(0);
        b.start(0);
        let cc = CheckCfg { tscale: a.cfg.tscale, a_is_dfp: a.cfg.dfp, cable_gen3: a.cfg.cable_gen3, cable_gen4: a.cfg.cable_gen4, cable_asym: a.cfg.cable_asym, tol: 2 * 1094, pms, ..CheckCfg::default() };
        Pair { a, b, t: 0, pa: Pins::IDLE, pb: Pins::IDLE, tap: None, chk: Checker::new(cc), obs_tap: None, skew: [SkewLine::none(), SkewLine::none()], line_tap: None, line_unc: false, rts: Vec::new(), rtchk: Vec::new() }
    }

    /// Put `n` on-board Re-timers of generation `spd` between the Ports (`faults[i]` for Re-timer `i`, `lanes` lanes per direction); the Ports and the checker know about them.
    pub fn with_retimers(mut self, spd: Gen, n: usize, lanes: usize, faults: &[u32]) -> Pair {
        for k in 1..=n {
            let rt = LaneRt::new(spd, k, n, lanes, faults.get(k - 1).copied().unwrap_or(0));
            let mut chk = LaneRtChk::new(spd, &rt, lanes);
            let mut rt = rt;
            rt.set_tscale(self.a.cfg.tscale);
            chk.set_tscale(self.a.cfg.tscale);
            self.rtchk.push(chk);
            self.rts.push(rt);
        }
        self.a.cfg.retimers = n as u8;
        self.b.cfg.retimers = n as u8;
        self.chk.cfg.retimers = n as u8;
        self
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
        // the sideband Transactions an asymmetric transition forwards through the Re-timers (LT_SwitchRx2Tx, LT_SwitchAck)
        for lt in [std::mem::take(&mut self.a.lt_log), std::mem::take(&mut self.b.lt_log)].concat() {
            for rt in self.rts.iter_mut() {
                rt.on_lt(lt.0, lt.1);
            }
            for c in self.rtchk.iter_mut() {
                c.on_lt(lt.0, lt.1);
            }
        }
        let (pa_prev, pb_prev) = (self.pa, self.pb);
        let mut na = self.a.step(self.t, &pb_prev);
        let mut nb = self.b.step(self.t, &pa_prev);
        if let Some(h) = self.tap.as_mut() {
            h(self.t, 0, &mut na);
            h(self.t, 1, &mut nb);
        }
        let (mut oa, mut ob) = (na, nb);
        if let Some(h) = self.obs_tap.as_mut() {
            h(self.t, 0, &mut oa);
            h(self.t, 1, &mut ob);
        }
        self.chk.feed(self.t, &oa, &ob);
        let (mut xa, mut xb) = (na, nb);
        let n = self.rts.len();
        for i in 0..n {
            let o = self.rts[i].push(self.t, 0, &xa);
            self.rtchk[i].feed(self.t, 0, &xa, &o);
            xa = o;
        }
        for i in (0..n).rev() {
            let o = self.rts[i].push(self.t, 1, &xb);
            self.rtchk[i].feed(self.t, 1, &xb, &o);
            xb = o;
        }
        self.pa = self.skew[0].push(&xa);
        self.pb = self.skew[1].push(&xb);
        self.chk.feed_arrival(self.t, &self.pb, &self.pa);
        if let Some(h) = self.line_tap.as_mut() {
            if h(self.t, 0, &mut self.pa) {
                self.chk.note_line_error(0, self.t);
                if self.line_unc {
                    self.chk.note_line_unc(0, self.t);
                }
            }
            if h(self.t, 1, &mut self.pb) {
                self.chk.note_line_error(1, self.t);
                if self.line_unc {
                    self.chk.note_line_unc(1, self.t);
                }
            }
        }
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

/// A Gen 4 link of two Ports (two lanes): A enters CL0s (TX) `a_delay` after CL0 and exits `a_exit` later; B has an entry delay of `b_delay` (None: it stays in CL0s (RX)).
pub fn gen4_lp(a_delay: Option<u64>, a_exit: Option<u64>, b_delay: Option<u64>, fa: u32, fb: u32) -> Pair {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
        c.lanes = 2;
        c.ll.cl1_enable = true;
        c.ll.cl2_enable = true;
        c.ll.cl0s_enable = true;
    }
    a.clx_delay = a_delay;
    a.clx_exit_delay = a_exit;
    b.clx_delay = b_delay;
    a.fault = fa;
    b.fault = fb;
    Pair::new(a, b)
}
