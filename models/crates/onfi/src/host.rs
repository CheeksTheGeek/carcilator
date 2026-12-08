// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A pin-level host for the tests and the Rust E2E stimulus, plus [`Sim`] (device + checker on one bus).
//!
//! Every timing gap of the host is derived from the table limits of the current interface / mode, and any one gap can be moved by
//! a [`Knobs`] entry (picoseconds, keyed by the checker rule that gap belongs to). With no knob the host is exactly at every
//! limit, so a clean run proves the at-limit cases; a knob of -1 puts one gap one picosecond inside its limit. When a negative
//! knob cannot be applied without also breaking another gap, the host records the other rules in `shadow` (the tests either
//! assert the set or document the shadowing).

use crate::Ps;
use crate::cfg::Cfg;
use crate::checker::{Checker, ChkCfg, Rule};
use crate::device::Device;
use crate::pins::{PinsIn, PinsOut};
use crate::spec::{Iface, Timing};
use std::collections::BTreeMap;

pub struct Sim {
    pub dev: Device,
    pub chk: Checker,
    pub pins: PinsIn,
    pub out: PinsOut,
    pub now: Ps,
}

impl Sim {
    pub fn new(cfg: Cfg, chk: ChkCfg) -> Sim {
        let mut dev = Device::new(cfg);
        dev.host_period = chk.host_period;
        Sim { dev, chk: Checker::new(chk), pins: PinsIn::default(), out: PinsOut::default(), now: 0 }
    }

    fn step(&mut self, t: Ps) {
        self.out = self.dev.eval(t, &self.pins);
        self.chk.eval(t, &self.pins, &self.out);
        self.now = t;
    }

    /// Evaluate at every device / checker deadline up to and including `t`.
    pub fn advance(&mut self, t: Ps) {
        loop {
            let w = [self.dev.wake(self.now), self.chk.wake(self.now)].into_iter().flatten().filter(|&x| x <= t).min();
            match w {
                Some(w) if w > self.now => self.step(w),
                _ => break,
            }
        }
        if t > self.now || self.now == 0 {
            self.step(t);
        }
    }

    /// Apply a pin change at time `t` (`t` >= now).
    pub fn set(&mut self, t: Ps, f: impl FnOnce(&mut PinsIn)) {
        assert!(t >= self.now, "time went backwards: {t} < {}", self.now);
        self.advance_before(t);
        f(&mut self.pins);
        self.step(t);
    }

    fn advance_before(&mut self, t: Ps) {
        loop {
            let w = [self.dev.wake(self.now), self.chk.wake(self.now)].into_iter().flatten().filter(|&x| x < t).min();
            match w {
                Some(w) if w > self.now => self.step(w),
                _ => break,
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Knobs(pub BTreeMap<Rule, i64>);

impl Knobs {
    pub fn with(mut self, r: Rule, d: i64) -> Knobs {
        self.0.insert(r, d);
        self
    }
    pub fn get(&self, r: Rule) -> i64 {
        self.0.get(&r).copied().unwrap_or(0)
    }
    pub fn has(&self, r: Rule) -> bool {
        self.0.contains_key(&r)
    }
    pub fn any(&self) -> bool {
        !self.0.is_empty()
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Cycle {
    Cmd,
    Addr,
    Din,
}

pub struct Host {
    pub sim: Sim,
    pub k: Knobs,
    parked: Knobs,
    pub tim: Timing,
    pub iface: Iface,
    pub mode: u32,
    /// Stretch the RE_n low pulse to tREA so the sampled byte is valid (off for knob runs).
    pub stretch: bool,
    /// Fault injection: unknown DQ bits on every latched cycle / do not release DQ before a read.
    pub inj_dq_x: u8,
    pub no_release: bool,
    /// Fault injection: the control pins are unknown while CE_n is low (mask of `PinsIn::ctl_x`).
    pub inj_ctl_x: u8,
    pub shadow: Vec<Rule>,
    /// Pending CE_n fall: placed relative to the first latch edge by that cycle.
    pub(crate) ce_pending: bool,
    pub(crate) we_rise: Option<Ps>,
    pub(crate) re_rise: Option<Ps>,
    pub(crate) re_fall: Option<Ps>,
    pub(crate) last_confirm: Option<Ps>,
    /// WE_n rise of the Rtt2 data cycle of an ODT Configure until the next cycle (tODT) and the data cycles counted so far
    pub(crate) odt_end: Option<Ps>,
    pub(crate) odt_cnt: u32,
    pub(crate) addr_rise: Option<Ps>,
    pub(crate) last_kind: Option<Cycle>,
    pub(crate) wp_chg: Option<Ps>,
    pub(crate) ce_fall_t: Option<Ps>,
    pub(crate) last_in_edge: Option<Ps>,
    pub(crate) dqs_low: bool,
    pub(crate) ce_long: bool,
    pub(crate) cle_fall: Option<Ps>,
    pub(crate) ale_fall: Option<Ps>,
    pub(crate) itc: Option<Ps>,
    pub(crate) ce_rise: Option<Ps>,
    /// NV-DDR clock generator and cycle bookkeeping (host_nvddr.rs)
    pub nv_per: Option<Ps>,
    pub nv_clk_max: bool,
    pub cad_slow: bool,
    /// Land the next latency-targeted rising edge exactly on its target by stretching the preceding cycles by a few ps each.
    pub nv_exact: bool,
    pub(crate) nv_lens: std::collections::VecDeque<Ps>,
    pub(crate) nv_next: Ps,
    pub(crate) nv_cnt: u32,
    pub(crate) nv_run: bool,
    pub(crate) nv_rises: Vec<Ps>,
    pub(crate) nv_prev: Option<Ps>,
    pub(crate) nv_ca: Option<Ps>,
    pub(crate) nv_wr_low: bool,
    pub t: Ps,
    pub(crate) last_op: u8,
    /// The target's tCCS as configured (a copy: the checker's own value may be mutated under the mutation driver)
    pub tccs: Ps,
    /// Time of the last time the host released DQ
    pub sampled: Vec<u8>,
    q: Vec<(Ps, u64, Box<dyn FnOnce(&mut PinsIn)>)>,
    qn: u64,
}

pub(crate) fn pick(c: &[(i128, Rule)], k: &Knobs, floor: i128) -> (i128, Vec<Rule>) {
    // all candidates with their knob applied; forced = negative knob
    let vals: Vec<(i128, Rule)> = c.iter().map(|&(v, r)| (v + k.get(r) as i128, r)).collect();
    // a negative knob only bites when its constraint is the binding one (not already in the past)
    let forced: Vec<&(i128, Rule)> = vals.iter().zip(c).filter(|(v, o)| k.get(o.1) < 0 && v.0 >= floor).map(|(v, _)| v).collect();
    if forced.is_empty() {
        (vals.iter().map(|v| v.0).max().unwrap_or(0), vec![])
    } else {
        let f = forced.iter().map(|v| v.0).min().unwrap();
        let shadow = vals.iter().filter(|v| v.0 > f && !forced.iter().any(|x| x.1 == v.1)).map(|v| v.1).collect();
        (f, shadow)
    }
}

impl Host {
    pub fn new(cfg: Cfg, chk: ChkCfg, k: Knobs) -> Host {
        let tim = Timing::new(chk.iface, chk.mode);
        let (iface, mode) = (chk.iface, chk.mode);
        let tccs = chk.tccs;
        let sim = Sim::new(cfg, chk);
        Host {
            sim,
            k,
            parked: Knobs::default(),
            tim,
            iface,
            mode,
            stretch: true,
            inj_dq_x: 0,
            no_release: false,
            inj_ctl_x: 0,
            shadow: Vec::new(),
            ce_pending: false,
            we_rise: None,
            re_rise: None,
            re_fall: None,
            last_confirm: None,
            odt_end: None,
            odt_cnt: 0,
            addr_rise: None,
            last_kind: None,
            wp_chg: None,
            ce_fall_t: None,
            last_in_edge: None,
            dqs_low: false,
            ce_long: false,
            cle_fall: None,
            ale_fall: None,
            itc: None,
            ce_rise: None,
            nv_per: None,
            nv_clk_max: false,
            cad_slow: false,
            nv_exact: false,
            nv_lens: Default::default(),
            nv_next: 0,
            nv_cnt: 0,
            nv_run: false,
            nv_rises: Vec::new(),
            nv_prev: None,
            nv_ca: None,
            nv_wr_low: false,
            t: 1_000_000,
            last_op: 0,
            tccs,
            sampled: Vec::new(),
            q: Vec::new(),
            qn: 0,
        }
    }

    /// Queue a pin change; applied in time order before any later direct `sim.set` / `advance`.
    pub(crate) fn put(&mut self, t: Ps, f: Box<dyn FnOnce(&mut PinsIn)>) {
        self.qn += 1;
        self.q.push((t, self.qn, f));
    }

    /// Apply queued changes with time <= `t` (in order).
    fn flush_to(&mut self, t: Ps) {
        self.q.sort_by_key(|e| (e.0, e.1));
        while !self.q.is_empty() && self.q[0].0 <= t {
            let (at, _, f) = self.q.remove(0);
            let at = at.max(self.sim.now);
            self.sim.set(at, f);
        }
    }

    /// Flush everything still queued (call before reading violations).
    pub fn finish(&mut self) {
        if let Some(mx) = self.q.iter().map(|e| e.0).max() {
            self.nv_clk_to(mx);
        }
        self.flush_to(Ps::MAX);
    }

    /// Flush, then run 10 us more so every armed deadline is judged.
    pub fn settle(&mut self) {
        self.finish();
        let t = self.sim.now + 10_000_000;
        self.nv_clk_to(t);
        self.finish();
        self.sim.advance(t);
    }

    pub(crate) fn sset(&mut self, t: Ps, f: impl FnOnce(&mut PinsIn) + 'static) {
        self.nv_clk_to(t);
        self.flush_to(t);
        let t = t.max(self.sim.now);
        self.sim.set(t, f);
    }

    pub(crate) fn sadv(&mut self, t: Ps) {
        self.nv_clk_to(t);
        self.flush_to(t);
        self.sim.advance(t);
    }

    /// Suspend the knobs (the scenario runs a preamble at exact limits) ...
    pub fn park(&mut self) {
        self.parked = std::mem::take(&mut self.k);
    }

    /// ... and bring them back for the cycle under test.
    pub fn unpark(&mut self) {
        self.k = std::mem::take(&mut self.parked);
    }

    pub fn violations(&self) -> Vec<Rule> {
        self.sim.chk.violations().iter().map(|v| v.rule).collect()
    }

    pub fn rules_seen(&self) -> Vec<Rule> {
        let mut v = self.violations();
        v.sort();
        v.dedup();
        v
    }

    pub(crate) fn m(&self, n: &str) -> i128 {
        self.tim.min(n) as i128
    }

    pub(crate) fn conf(&mut self, c: &[(i128, Rule)]) -> Ps {
        let (v, s) = pick(c, &self.k, self.t.max(self.sim.now) as i128);
        self.shadow.extend(s);
        v.max(self.t as i128).max(self.sim.now as i128) as Ps
    }

    /// Select the target (CE_n falls with the next latch edge).
    pub fn ce_low(&mut self) {
        self.ce_pending = true;
    }

    /// Select the target now (CE_n falls at the earliest legal time; the next cycle waits tCS).
    pub fn ce_low_now(&mut self) {
        let need = self.ce_rise.map(|c| c + self.tim.min("tCEH")).unwrap_or(0).max(self.t).max(self.sim.now);
        if self.iface == Iface::NvDdr {
            self.nv_start(need);
        }
        self.sset(need, |p| p.ce_n = false);
        self.ce_fall_t = Some(need);
        self.ce_long = self.ce_rise.is_some_and(|c| need - c > 1_000_000);
        self.ce_pending = false;
        self.t = need + self.tim.min("tCS");
    }

    pub fn ce_high(&mut self) {
        let t = self.t.max(self.we_rise.unwrap_or(0) + self.m("tCH") as Ps).max(self.re_rise.unwrap_or(0));
        let kk = self.k.get(Rule::Tch) as i128;
        let mut t = (t as i128 + kk).max(self.we_rise.unwrap_or(0) as i128) as Ps;
        if self.iface == Iface::NvDdr {
            // CE_n holds tCH (+ knob) after the LATEST CLK rising edge (idle edges included)
            let tch = self.m("tCH");
            loop {
                self.nv_clk_to(t);
                let last = self.nv_rises.iter().copied().filter(|&r| r <= t).max();
                match last {
                    Some(r) if Some(r) > self.we_rise && ((t - r) as i128) < tch + kk => t = (r as i128 + tch + kk).max(0) as Ps,
                    _ => break,
                }
            }
        }
        let t = t.max(self.sim.now);
        self.sset(t, |p| {
            p.ce_n = true;
        });
        self.ce_rise = Some(t);
        self.t = t;
        self.ce_pending = false;
        self.nv_run = false;
        self.nv_prev = None;
        self.nv_ca = None;
        self.we_rise = None;
        self.re_rise = None;
        self.re_fall = None;
    }

    pub fn idle(&mut self, d: Ps) {
        self.t += d;
        let t = self.t;
        self.sadv(t);
    }

    pub fn wp(&mut self, level: bool) {
        let t = self.t;
        self.sset(t, move |p| p.wp_n = level);
        self.wp_chg = Some(t);
        self.t = t + 1000;
    }

    /// One SDR latch cycle.
    pub fn cycle(&mut self, kind: Cycle, v: u8) {
        if self.iface == Iface::NvDdr {
            return self.cycle_nvddr(kind, v);
        }
        let tim = self.tim.clone();
        let m = |n: &str| tim.min(n) as i128;
        let p = self.we_rise.map(|x| x as i128);
        let first = self.ce_pending;
        let ddr = self.iface != Iface::Sdr;
        let (n_cls, n_clh, n_als, n_alh, n_ds, n_dh) = if ddr { ("tCALS", "tCALH", "tCALS", "tCALH", "tCAS", "tCAH") } else { ("tCLS", "tCLH", "tALS", "tALH", "tDS", "tDH") };
        // WE_n fall
        let mut fc: Vec<(i128, Rule)> = Vec::new();
        if let Some(p) = p {
            fc.push((p + m("tWH"), Rule::Twh));
        }
        if let Some(r) = self.re_rise {
            fc.push((r as i128 + m("tRHW"), Rule::Trhw));
        }
        if let Some(c) = self.last_confirm {
            fc.push((c as i128 + tim.max("tWB") as i128, Rule::Twb));
        }
        if let Some(w) = self.wp_chg {
            fc.push((w as i128 + m("tWW"), Rule::Tww));
        }
        if let Some(i) = self.itc {
            fc.push((i as i128 + tim.max("tITC") as i128, Rule::Titc));
        }
        if let (Cycle::Din, Some(Cycle::Addr), Some(a)) = (kind, self.last_kind, self.addr_rise) {
            fc.push((a as i128 + m("tADL"), Rule::Tadl));
        }
        if let (Cycle::Cmd, Some(e)) = (kind, self.last_in_edge) {
            fc.push((e as i128 + m("tWPSTH"), Rule::Twpsth));
        }
        if let (Some(o), Iface::Sdr) = (self.odt_end.take(), self.iface) {
            // ODT Configure: 40 ns from the Rtt2 data cycle to the next cycle (ONFI 5.2 6.25)
            fc.push((o as i128 + 40_000, Rule::Todt));
        }
        // setup of the control levels before the rise, placed backwards: ensure the fall is late enough that CE_n fall (tCS) fits
        let ce_fall_floor = self.ce_rise.map(|c| c as i128 + m("tCEH") + self.k.get(Rule::Tceh) as i128).unwrap_or(0);
        let f0 = self.conf(&fc);
        // rise
        let long_ce = first && self.ce_rise.is_some_and(|c| self.t > c + 1_000_000);
        let (tcs, kcs) = if long_ce && matches!(kind, Cycle::Din) && !ddr { (m("tCS3"), self.k.get(Rule::Tcs3) as i128) } else { (m("tCS"), self.k.get(Rule::Tcs) as i128) };
        let mut rc: Vec<(i128, Rule)> = vec![(f0 as i128 + m("tWP"), Rule::Twp)];
        if let Some(p) = p {
            rc.push((p + m("tWC"), Rule::Twc));
        }
        let (r0, _) = pick(&rc.iter().map(|&(v, r)| (v - self.k.get(r) as i128, r)).collect::<Vec<_>>(), &Knobs::default(), 0);
        // legal minimal rise r0 (no knobs); knobs then move their own gap
        let mut r = r0;
        let mut f = f0 as i128;
        let kwp = self.k.get(Rule::Twp) as i128;
        let kwc = self.k.get(Rule::Twc) as i128;
        let rk = p.unwrap_or(r) + m("tWC") + kwc;
        if kwc != 0 && rk - m("tWP") >= f {
            // only a cycle that directly follows the previous latch edge can have its cycle time moved
            r = rk;
            f = f.max(r - m("tWP"));
        } else if kwp < 0 {
            f = r - m("tWP") - kwp;
        } else if kwp > 0 {
            r += kwp;
        }
        if first {
            // CE_n falls tCS before the rise (CLE / ALE / DQ drive timing is placed relative to the rise too)
            let cs = tcs + kcs;
            let need = ce_fall_floor + 0;
            let cs_fall = r - cs;
            if cs_fall < need.max(self.t as i128) {
                r = need.max(self.t as i128) + cs;
                f = f.max(r - m("tWP"));
            }
        }
        // the control / data setups are placed backwards from the rise: leave room for the longest one after the current time
        let setup_max = m(n_cls).max(m(n_als)).max(m(n_ds));
        let (mut r, mut f) = (r, f);
        let floor_t = self.sim.now as i128;
        if !self.k.any() || kcs == 0 {
            if r - setup_max < floor_t {
                r = floor_t + setup_max;
                f = f.max(r - m("tWP"));
            }
        }
        let f = f.max(self.t as i128).max(self.sim.now as i128) as Ps;
        let r = r.max(f as i128 + 1) as Ps;
        // setup edges before the rise
        let tcls = m(n_cls) + self.k.get(Rule::Tcls) as i128;
        let tals = m(n_als) + self.k.get(Rule::Tals) as i128;
        let tds = m(n_ds) + self.k.get(Rule::Tds) as i128;
        let (cle, ale) = match kind {
            Cycle::Cmd => (true, false),
            Cycle::Addr => (false, true),
            Cycle::Din => (false, false),
        };
        let mut ev: Vec<(Ps, Box<dyn FnOnce(&mut PinsIn)>)> = Vec::new();
        if first {
            let cs = (r as i128 - tcs - kcs).max(0) as Ps;
            ev.push((cs, Box::new(|p: &mut PinsIn| p.ce_n = false)));
            self.ce_pending = false;
            self.ce_fall_t = Some(cs);
            self.ce_long = self.ce_rise.is_some_and(|c| cs - c > 1_000_000);
        }
        let ts = |x: i128| x.max(0) as Ps;
        // CLE / ALE: raised tCLS / tALS before the rise; (for data cycles they were already low since the previous hold ended)
        let mut cle_rise_t = ts(r as i128 - tcls);
        if let (true, Some(e)) = (cle, self.last_in_edge) {
            // burst exit: CLE rises tWPST after the last DQS edge (a knob moves exactly this gap)
            if self.k.has(Rule::Twpst) {
                cle_rise_t = ts(e as i128 + m("tWPST") + self.k.get(Rule::Twpst) as i128);
            }
        }
        if cle {
            ev.push((cle_rise_t, Box::new(|p| p.cle = true)));
        }
        if ale {
            ev.push((ts(r as i128 - tals), Box::new(|p| p.ale = true)));
        }
        let inj = self.inj_dq_x;
        ev.push((ts(r as i128 - tds), Box::new(move |p| {
            p.dq = v;
            p.dq_x = inj;
            p.host_dq_oe = true;
        })));
        let cx = self.inj_ctl_x;
        ev.push((f, Box::new(move |p| {
            p.we_n = false;
            p.ctl_x = cx;
        })));
        ev.push((r, Box::new(|p| p.we_n = true)));
        // holds
        let hcle = r as i128 + m(n_clh) + self.k.get(Rule::Tclh) as i128;
        let hale = r as i128 + m(n_alh) + self.k.get(Rule::Talh) as i128;
        let hdq = r as i128 + m(n_dh) + self.k.get(Rule::Tdh) as i128;
        if cle {
            ev.push((ts(hcle), Box::new(|p| p.cle = false)));
            self.cle_fall = Some(ts(hcle));
        }
        if ale {
            ev.push((ts(hale), Box::new(|p| p.ale = false)));
            self.ale_fall = Some(ts(hale));
        }
        ev.push((ts(hdq), Box::new(|p| p.dq_x = 0xFF)));
        if self.dqs_low {
            // DQS returns high before the idle state: tDBS before the CLE / ALE fall
            let hl = if cle { hcle } else { hale };
            let td = m("tDBS") + self.k.get(Rule::Tdbs) as i128;
            ev.push((ts(hl - td), Box::new(|p| p.dqs = true)));
            self.dqs_low = false;
            self.last_in_edge = None;
        }
        // DQ stays driven (with the value) until the hold; then it floats until the next cycle drives it again
        ev.sort_by_key(|e| e.0);
        let end = ev.last().map(|e| e.0).unwrap_or(r);
        for (t, f) in ev {
            self.put(t, f);
        }
        let _ = end;
        self.we_rise = Some(r);
        self.t = r;
        self.last_kind = Some(kind);
        if matches!(kind, Cycle::Addr) {
            self.addr_rise = Some(r);
        }
        if let (Cycle::Din, 0xE2, Iface::Sdr) = (kind, self.last_op, self.iface) {
            self.odt_cnt += 1;
            if self.odt_cnt == 4 {
                self.odt_end = Some(r);
            }
        }
        if let Cycle::Cmd = kind {
            self.last_op = v;
            self.odt_cnt = 0;
            if matches!(v, 0x30 | 0x31 | 0x32 | 0x35 | 0x3F | 0x10 | 0x11 | 0x15 | 0xD0 | 0xD1 | 0xFF | 0xFC | 0xFA) {
                self.last_confirm = Some(r);
            }
        }
        // (ZQ calibration starts at its LUN address cycle)
        if matches!(kind, Cycle::Addr) && matches!(self.last_op, 0xEC | 0xEE | 0xD9 | 0xF9) {
            self.last_confirm = Some(r);
        }
        self.re_rise = None;
    }

    pub fn cmd(&mut self, op: u8) {
        self.cycle(Cycle::Cmd, op)
    }

    pub fn addr(&mut self, b: u8) {
        self.cycle(Cycle::Addr, b)
    }

    pub fn din(&mut self, b: u8) {
        self.cycle(Cycle::Din, b)
    }

    /// Release DQ (before the target drives it) at the earliest legal moment.
    pub(crate) fn release_dq(&mut self) {
        if self.no_release {
            return;
        }
        let dh = if self.iface == Iface::Sdr { "tDH" } else { "tCAH" };
        let t = self.t.max(self.we_rise.unwrap_or(0) + self.tim.min(dh)).max(self.sim.now);
        self.sset(t, |p| {
            p.host_dq_oe = false;
            p.dq_x = 0xFF;
        });
        self.t = t;
    }

    /// Wait until R/B_n is high (the simulation jumps to the device's busy end; a host with the R/B_n pin sees the same instant).
    pub fn wait_ready(&mut self) {
        self.finish();
        if let Some(b) = self.sim.dev.nand.busy
            && b.rise > self.sim.now
        {
            self.nv_clk_to(b.rise);
            self.finish();
            self.sim.advance(b.rise);
        }
        self.t = self.t.max(self.sim.now);
    }

    /// Read `n` bytes. The caller has issued the command / address cycles; this waits tWHR / tRR as needed.
    pub fn dout(&mut self, n: usize) -> Vec<u8> {
        if self.iface != Iface::Sdr {
            return self.dout_ddr2(n);
        }
        self.release_dq();
        let tim = self.tim.clone();
        let m = |s: &str| tim.min(s) as i128;
        let mut out = Vec::new();
        for i in 0..n {
            let mut fc: Vec<(i128, Rule)> = Vec::new();
            if let Some(f) = self.re_fall {
                fc.push((f as i128 + m("tRC"), Rule::Trc));
            }
            if let Some(r) = self.re_rise {
                fc.push((r as i128 + m("tREH"), Rule::Treh));
            }
            if i == 0 && self.ce_pending {
                // CE_n falls just before the first RE_n fall (no latch edge in between)
                let need = self.ce_rise.map(|c| c as i128 + m("tCEH") + self.k.get(Rule::Tceh) as i128).unwrap_or(0).max(self.t as i128).max(self.sim.now as i128) as Ps;
                self.sset(need, |p| p.ce_n = false);
                self.t = need;
                self.ce_pending = false;
                self.ce_fall_t = Some(need);
                self.ce_long = self.ce_rise.is_some_and(|c| need - c > 1_000_000);
            }
            if i == 0
                && let Some(c) = self.ce_fall_t
            {
                let n = if self.last_op == 0x90 && self.ce_long { "tCR2 (Read ID)" } else if self.ce_long { "tCR2" } else { "tCR" };
                fc.push((c as i128 + m(n), if self.ce_long { Rule::Tcr2 } else { Rule::Tcr }));
            }
            if i == 0 {
                if let Some(w) = self.we_rise {
                    match self.last_op {
                        0x70 | 0x78 | 0x90 => fc.push((w as i128 + m("tWHR"), Rule::Twhr)),
                        0xE0 => fc.push((w as i128 + self.tccs as i128, Rule::Tccs)),
                        _ => {}
                    }
                }
                if let Some(c) = self.cle_fall {
                    fc.push((c as i128 + m("tCLR"), Rule::Tclr));
                }
                if let Some(a) = self.ale_fall {
                    fc.push((a as i128 + m("tAR"), Rule::Tar));
                }
                if let Some(rb) = self.sim.chk.s_rb_rise() {
                    fc.push((rb as i128 + m("tRR"), Rule::Trr));
                }
            }
            let (f, s) = pick(&fc, &self.k, self.t.max(self.sim.now) as i128);
            self.shadow.extend(s);
            let f = f.max(self.t as i128).max(self.sim.now as i128) as Ps;
            let edo = tim.min("tRC") < 30_000;
            let width = if self.stretch && !edo { tim.min("tRP").max(tim.max("tREA")) } else { tim.min("tRP") } as i128 + self.k.get(Rule::Trp) as i128;
            let kreh = self.k.get(Rule::Treh) as i128;
            let width = if kreh < 0 { width.max(m("tRC") - m("tREH") - kreh) } else { width };
            let r = f + width.max(1) as Ps;
            self.sset(f, |p| p.re_n = false);
            // sample tREA after the fall (data is valid by then): before the rise when the pulse is long enough, else after it (EDO)
            let ts = f + tim.max("tREA");
            if ts <= r {
                let tt = ts.max(self.sim.now);
                self.sadv(tt);
                out.push(if self.sim.out.dq_x == 0 { self.sim.out.dq } else { 0xEE });
                self.sset(r, |p| p.re_n = true);
            } else {
                self.sset(r, |p| p.re_n = true);
                let tt = ts.max(self.sim.now);
                self.sadv(tt);
                out.push(if self.sim.out.dq_x == 0 { self.sim.out.dq } else { 0xEE });
            }
            self.re_fall = Some(f);
            self.re_rise = Some(r);
            self.t = r.max(self.sim.now.min(r + 1_000_000));
            self.t = r;
        }
        self.sampled.extend(&out);
        out
    }

    /// Reset, status, ID, features helpers.
    pub fn reset(&mut self, op: u8) {
        self.cmd(op);
        self.wait_ready();
    }

    pub fn status(&mut self) -> u8 {
        self.cmd(0x70);
        self.dout(1)[0]
    }

    pub fn read_id(&mut self, a: u8, n: usize) -> Vec<u8> {
        self.cmd(0x90);
        self.addr(a);
        self.dout(n)
    }

    pub fn set_features(&mut self, fa: u8, p: [u8; 4]) {
        self.set_features_nowait(fa, p);
        self.wait_ready();
    }

    /// Select an interface / timing mode with Set Features of address 01h, release CE_n and select again (Section 4.5): from here
    /// on the host, device and checker run the new mode.
    pub fn select_mode(&mut self, iface: Iface, mode: u32) {
        let ib = match iface {
            Iface::Sdr => 0u8,
            Iface::NvDdr => 1,
            Iface::NvDdr2 => 2,
            Iface::NvDdr3 => 3,
        };
        self.set_features(0x01, [(mode as u8 & 0x0F) | (ib << 4) | (((mode >> 4) as u8 & 1) << 7), 0, 0, 0]);
        self.ce_high();
        // DDR idle: DQS is driven high before CE_n falls (tDBS)
        self.enter_ddr(iface);
        self.idle(2_000_000);
        self.iface = iface;
        self.mode = mode;
        self.tim = Timing::new(iface, mode);
        if let Some(p) = self.nv_per {
            self.tim = self.tim.clone().at_period(p);
        }
        self.itc = None;
        self.ce_low_now();
    }

    /// Set Features without the busy wait (the next cycle is placed by the caller).
    pub fn set_features_nowait(&mut self, fa: u8, p: [u8; 4]) {
        self.cmd(0xEF);
        self.addr(fa);
        if self.iface == Iface::Sdr {
            for b in p {
                self.din(b);
            }
        } else {
            // the DDR interfaces send every Set Features byte twice
            let d: Vec<u8> = p.iter().flat_map(|&b| [b, b]).collect();
            self.din_burst(&d);
            // the busy starts tWB after the last DQS edge (ECN 002: the falling edge of P4)
            self.last_confirm = self.last_in_edge;
        }
        if fa == 0x01 {
            self.itc = if self.iface == Iface::Sdr { self.we_rise } else { self.last_in_edge };
        }
    }

    /// ODT Configure (E2h, ONFI 5.2 6.25): the LUN address cycle, then M0 M1 Rtt1 Rtt2 (each byte twice in the NV-DDR2 / NV-DDR3 interfaces).
    pub fn odt_configure(&mut self, lun: u8, m: [u8; 4]) {
        self.cmd(0xE2);
        self.addr(lun);
        if self.iface == Iface::Sdr {
            for b in m {
                self.din(b);
            }
        } else {
            let d: Vec<u8> = m.iter().flat_map(|&b| [b, b]).collect();
            self.din_burst(&d);
        }
    }

    /// ZQ Calibration Long (F9h) / Short (D9h): the command, the LUN address cycle, then wait for the calibration busy.
    pub fn zq(&mut self, long: bool) {
        self.cmd(if long { 0xF9 } else { 0xD9 });
        self.addr(0x00);
        self.wait_ready();
    }

    pub fn get_features(&mut self, fa: u8) -> Vec<u8> {
        self.cmd(0xEE);
        self.addr(fa);
        self.wait_ready();
        self.dout(4)
    }
}
