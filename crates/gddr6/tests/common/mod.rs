// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A minimal GDDR6 controller at the pins, in Rust: CK at tCK, commands centred on CK edges (CA changes tCK/4 before each edge), WCK on the UI grid
//! (DDR: toggling every UI, QDR: every 2 UI plus WCK90), write data one beat per UI centred on the sample point, and a ring of the device outputs per step.
#![allow(dead_code)]

#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default)]
use gddr6::command::{encode, Cmd};
use gddr6::{Bits, CheckMode, Config, Density, Device, Options, PinsIn, PinsOut, Rule};
use std::collections::VecDeque;

pub mod ctl;
pub mod ctl2;

#[derive(Clone, Copy, Debug)]
pub enum Slot {
    Cmd(Cmd),
    /// Raw CA values (mask cycles of WDM / WSM).
    Raw(u16, u16),
    Nop,
}

pub struct Bench {
    pub dev: Device,
    pub p: PinsIn,
    pub t: u64,
    pub tck: u64,
    pub ui: u64,
    pub k: u64,
    pub q: [VecDeque<(Slot, bool)>; 2],
    pub next_slot_rise: u64,
    pub ck_run: bool,
    pub wck_on: bool,
    pub qdr: bool,
    /// WCK phase offset in ps relative to the CK grid (may be negative).
    pub woff: i64,
    /// Per-lane WCK offset adjustments (byte lanes of both channels share `woff` plus this).
    pub woff_lane: [[i64; 2]; 2],
    pub dq_events: Vec<(u64, usize, Bits, Bits)>,
    pub ring: VecDeque<(u64, PinsOut)>,
    pub out: PinsOut,
    pub cke_n: [bool; 2],
    pub cabi_n: [Bits; 2],
    pub pending_f: [u16; 2],
    pub hold_ca: bool,
    pub cke_hi_default: [bool; 2],
}

pub fn cfg(grade: &str, dens: Density) -> Config {
    let mut o = Options::default().fast_init(5_000_000, 1_000_000);
    o.check = CheckMode::Report;
    let c0 = Config::new(dens, grade, None).unwrap();
    o.wck2dqi_ps = (c0.tck_ps / 16) as i32;
    Config::with_options(dens, grade, None, o).unwrap()
}

impl Bench {
    pub fn new(cfg: Config) -> Bench {
        let tck = cfg.tck_ps as u64;
        let mut p = PinsIn::default();
        p.reset_n = Bits::known(0);
        for c in 0..2 {
            // straps: CA6 HIGH = 2 channel, CA[5:4] = 11, CA[3:0] = 0; EDC HIGH = x16
            p.ch[c].ca = Bits::known(0x70);
            p.ch[c].edc = Bits::known(3);
            p.ch[c].cke_n = Bits::known(1);
            p.ch[c].cabi_n = Bits::known(1);
        }
        Bench {
            dev: Device::new(cfg),
            p,
            t: 0,
            tck,
            ui: tck / 8,
            k: 0,
            q: [VecDeque::new(), VecDeque::new()],
            next_slot_rise: tck,
            ck_run: false,
            wck_on: false,
            qdr: false,
            woff: 0,
            woff_lane: [[0; 2]; 2],
            dq_events: Vec::new(),
            ring: VecDeque::new(),
            out: PinsOut::default(),
            cke_n: [true; 2],
            cabi_n: [Bits::known(1); 2],
            pending_f: [0; 2],
            hold_ca: true,
            cke_hi_default: [true; 2],
        }
    }

    fn wck_level(&self, k: i64) -> (bool, bool) {
        if self.qdr {
            (k.rem_euclid(4) < 2, (k - 1).rem_euclid(4) < 2)
        } else {
            (k.rem_euclid(2) == 0, (k - 1).rem_euclid(2) == 0)
        }
    }

    /// Drive the WCK pins to their levels at absolute time `tau` (lane offsets applied).
    fn set_wck_at(&mut self, tau: i64) {
        let ui = self.ui as i64;
        for c in 0..2 {
            let (mut t, mut c_, mut t90, mut c90) = (0u32, 0u32, 0u32, 0u32);
            for b in 0..2 {
                let off = self.woff + self.woff_lane[c][b];
                let kk = (tau - off).div_euclid(ui);
                let (w, w90) = self.wck_level(kk);
                t |= (w as u32) << b;
                c_ |= (!w as u32) << b;
                t90 |= (w90 as u32) << b;
                c90 |= (!w90 as u32) << b;
            }
            self.p.ch[c].wck_t = Bits::known(t);
            self.p.ch[c].wck_c = Bits::known(c_);
            self.p.ch[c].wck90_t = Bits::known(t90);
            self.p.ch[c].wck90_c = Bits::known(c90);
        }
    }

    fn eval(&mut self) {
        self.out = self.dev.eval(self.t, &self.p);
        self.ring.push_back((self.t, self.out));
        if self.ring.len() > 8192 {
            self.ring.pop_front();
        }
    }

    /// Advance one UI.
    pub fn step(&mut self) {
        let ui = self.ui as i64;
        let t_new = self.t + self.ui;
        // WCK flips inside (t, t_new): evaluate at each instant (before the CK/CA/DQ update of the UI boundary)
        if self.wck_on {
            let mut inst: Vec<i64> = vec![];
            for c in 0..2 {
                for b in 0..2 {
                    let off = self.woff + self.woff_lane[c][b];
                    let tau = t_new as i64 - (t_new as i64 - off).rem_euclid(ui);
                    if tau > self.t as i64 && tau < t_new as i64 && !inst.contains(&tau) {
                        inst.push(tau);
                    }
                }
            }
            inst.sort();
            for tau in inst {
                self.t = tau as u64;
                self.set_wck_at(tau);
                self.eval();
            }
        }
        self.t = t_new;
        self.k += 1;
        let ph = (self.t % self.tck) / self.ui; // 0..8
        if self.ck_run {
            let hi = ph < 4;
            self.p.ck_t = Bits::known(hi as u32);
            self.p.ck_c = Bits::known(!hi as u32);
        }
        // CA for the next edge: R frame two UI before the rising edge (ph 6), F frame two UI before the falling edge (ph 2)
        if ph == 6 && self.hold_ca {
            self.next_slot_rise += self.tck;
        }
        if ph == 6 && !self.hold_ca {
            for c in 0..2 {
                let (slot, cke_hi) = self.q[c].pop_front().unwrap_or((Slot::Nop, self.cke_hi_default[c]));
                let (r, f) = match slot {
                    Slot::Cmd(cmd) => encode(&cmd),
                    Slot::Raw(r, f) => (r, f),
                    Slot::Nop => encode(&Cmd::Nop),
                };
                self.cke_n[c] = cke_hi;
                self.p.ch[c].ca = Bits::known(r as u32);
                self.p.ch[c].cke_n = Bits::known(cke_hi as u32);
                self.p.ch[c].cabi_n = self.cabi_n[c];
                self.pending_f[c] = f;
            }
            self.next_slot_rise += self.tck;
        }
        if ph == 2 && !self.hold_ca {
            for c in 0..2 {
                self.p.ch[c].ca = Bits::known(self.pending_f[c] as u32);
            }
        }
        let t = self.t;
        let mut i = 0;
        while i < self.dq_events.len() {
            if self.dq_events[i].0 <= t {
                let (_, c, dq, dbi) = self.dq_events.remove(i);
                self.p.ch[c].dq = dq;
                self.p.ch[c].dbi_n = dbi;
            } else {
                i += 1;
            }
        }
        if self.wck_on {
            self.set_wck_at(t as i64);
        } else {
            for c in 0..2 {
                self.p.ch[c].wck_t = Bits::known(0);
                self.p.ch[c].wck_c = Bits::known(3);
                self.p.ch[c].wck90_t = Bits::known(0);
                self.p.ch[c].wck90_c = Bits::known(3);
            }
        }
        self.eval();
    }

    pub fn run_ui(&mut self, n: u64) {
        for _ in 0..n {
            self.step();
        }
    }

    pub fn run_cycles(&mut self, n: u64) {
        self.run_ui(8 * n);
    }

    pub fn run_until(&mut self, t: u64) {
        while self.t < t {
            self.step();
        }
    }

    /// Run until every queued slot has been consumed and its falling edge has passed.
    pub fn drain(&mut self) {
        while self.q[0].len() + self.q[1].len() > 0 {
            self.step();
        }
        self.run_cycles(1);
    }

    pub fn violations(&mut self) -> Vec<gddr6::Violation> {
        self.dev.take_violations()
    }

    pub fn rules(&mut self) -> Vec<Rule> {
        self.dev.take_violations().into_iter().map(|v| v.rule).collect()
    }
}
