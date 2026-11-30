// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin-level test bench for the LPDDR6 model: drives CK / WCK / CS / CA / DQ per quarter clock (one WCK edge) and records every violation and every read beat.
#![allow(dead_code)]

use lpddr6::command::encode;
use lpddr6::{Bits, Cmd, Config, Device, Options, PinsIn, Rule, Violation};
use std::collections::{BTreeMap, HashMap};

/// (tCK in ps, MR1 band) pairs used by the rule tests: three data rates in three latency regimes.
pub const RATES: [(u32, u8); 3] = [(2500, 1), (1252, 4), (628, 9)];

pub struct Tb {
    pub dev: Device,
    pub tck: u64,
    pub ui: u64,
    pub step: u64,
    rise: HashMap<u64, (Bits, Bits)>,
    fall: HashMap<u64, Bits>,
    dq: HashMap<u64, Bits>,
    wck: Vec<(u64, u64)>,
    cs_force: Vec<(u64, u64, bool)>,
    ck_stop: Vec<(u64, u64)>,
    reset_n: Vec<(u64, bool)>,
    pub viol: Vec<Violation>,
    pub reads: BTreeMap<u64, (Bits, u32)>,
    pub alert: BTreeMap<u64, bool>,
    pub band: u8,
    pub cur: u64,
}

impl Tb {
    pub fn raw(tck: u32, density: u16, opt: Options) -> Tb {
        let cfg = Config::new(tck, density, opt).unwrap();
        Tb {
            dev: Device::new(cfg),
            tck: tck as u64,
            ui: tck as u64 / 4,
            step: 0,
            rise: HashMap::new(),
            fall: HashMap::new(),
            dq: HashMap::new(),
            wck: Vec::new(),
            cs_force: Vec::new(),
            ck_stop: Vec::new(),
            reset_n: vec![(0, false), (20_000 / (tck as u64 / 4) + 1, true)],
            viol: Vec::new(),
            reads: BTreeMap::new(),
            alert: BTreeMap::new(),
            band: 0,
            cur: 0,
        }
    }

    pub fn opt() -> Options {
        Options { fast_init: Some((10_000, 10_000)), uninit: lpddr6::config::Uninit::Zero, ..Options::default() }
    }

    /// Boot: reset, first NOP (CK sync), tINIT5 wait, MR1 band write. `cur` is left on the first free even cycle.
    pub fn boot(tck: u32, band: u8, density: u16, opt: Options) -> Tb {
        let mut t = Tb::raw(tck, density, opt);
        let c0 = (60_000 / t.tck + 2) & !1;
        t.cmd(c0, Cmd::Nop);
        let c1 = (c0 + 2 + 2_000_000 / t.tck + 4) & !1;
        t.mrw(c1, 1, band);
        t.band = band;
        t.cur = (c1 + 24) & !1;
        t.run_to(t.cur);
        let v = t.take();
        assert!(v.is_empty(), "boot violations: {v:?}");
        t
    }

    pub fn cmd(&mut self, cycle: u64, c: Cmd) {
        let f = encode(&c);
        self.rise.insert(cycle, (f.cs1, f.r1));
        self.fall.insert(cycle, f.f1);
        self.rise.insert(cycle + 1, (f.cs2, f.r2));
        self.fall.insert(cycle + 1, f.f2);
    }
    pub fn mrw(&mut self, cycle: u64, ma: u8, op: u8) {
        self.cmd(cycle, Cmd::Mrw1 { ma, bc: false });
        self.cmd(cycle + 2, Cmd::Mrw2 { op });
    }
    pub fn act(&mut self, cycle: u64, bank: u8, row: u32) {
        self.cmd(cycle, Cmd::Act1 { row_hi: (row >> 11) as u8, bank, sc: 0 });
        self.cmd(cycle + 2, Cmd::Act2 { row_lo: (row & 0x7ff) as u16 });
    }
    pub fn wck_window(&mut self, from_cycle: u64, to_cycle: u64) {
        self.wck.push((from_cycle * 4, to_cycle * 4));
    }
    pub fn dq_beat(&mut self, t_ps: u64, v: Bits) {
        self.dq.insert(t_ps / self.ui, v);
    }
    pub fn force_cs(&mut self, from_ps: u64, to_ps: u64, level: bool) {
        self.cs_force.push((from_ps / self.ui, to_ps / self.ui, level));
    }
    pub fn stop_ck(&mut self, from_ps: u64, to_ps: u64) {
        self.ck_stop.push((from_ps / self.ui, to_ps / self.ui));
    }
    pub fn reset_at(&mut self, t_ps: u64, level: bool) {
        self.reset_n.push((t_ps / self.ui, level));
        self.reset_n.sort();
    }

    pub fn run_to(&mut self, cycle: u64) {
        let end = cycle * 4;
        while self.step < end {
            self.one();
        }
    }

    fn one(&mut self) {
        let s = self.step;
        let (cycle, ph) = (s / 4, s % 4);
        let mut pins = PinsIn::default();
        let stopped = self.ck_stop.iter().any(|(a, b)| s >= *a && s < *b);
        let ck = ph < 2;
        let (ckt, ckc) = if stopped { (Bits::known(0), Bits::known(1)) } else { (Bits::known(ck as u32), Bits::known(!ck as u32)) };
        let rn = self.reset_n.iter().rev().find(|(x, _)| *x <= s).map(|x| x.1).unwrap_or(false);
        pins.reset_n = Bits::known(rn as u32);
        let mut cs = Bits::known(0);
        let mut ca = Bits::known(0);
        if ph < 2 {
            if let Some((c, a)) = self.rise.get(&cycle) {
                cs = *c;
                ca = *a;
            }
        } else {
            if let Some(a) = self.fall.get(&cycle) {
                ca = *a;
            }
            if let Some((_, a)) = self.rise.get(&cycle) {
                let _ = a;
            }
        }
        if let Some((_, _, l)) = self.cs_force.iter().find(|(a, b, _)| s >= *a && s < *b) {
            cs = Bits::known(*l as u32);
        }
        let on = self.wck.iter().any(|(a, b)| s >= *a && s < *b);
        let w = on && (s & 1) == 1;
        let dq = self.dq.get(&s).copied().unwrap_or(Bits::x(12));
        for p in 0..2 {
            let sc = &mut pins.sc[p];
            sc.ck_t = ckt;
            sc.ck_c = ckc;
            sc.wck_t = Bits::known(w as u32);
            sc.wck_c = Bits::known(!w as u32);
            sc.cs = cs;
            sc.ca = ca;
            sc.dq = dq;
        }
        let o = self.dev.eval(s * self.ui, &pins);
        self.viol.extend(self.dev.take_violations());
        if o.sc[0].dq_oe != 0 {
            self.reads.insert(s, (o.sc[0].dq, o.sc[0].dq_oe));
        }
        self.alert.insert(s, o.alert);
        self.step += 1;
    }

    pub fn take(&mut self) -> Vec<Violation> {
        std::mem::take(&mut self.viol)
    }
    pub fn rules(&self) -> Vec<Rule> {
        let mut v: Vec<Rule> = self.viol.iter().map(|x| x.rule).collect();
        v.sort();
        v.dedup();
        v
    }
}

/// Largest even value strictly below `limit` and smallest even value at or above it (commands sit on even cycles).
pub fn lo_hi(limit: i64) -> (u64, u64) {
    let hi = ((limit + 1) & !1).max(2);
    (hi as u64 - 2, hi as u64)
}
