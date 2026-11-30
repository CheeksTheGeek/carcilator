// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Shared test environment: a powered-up, initialised quad channel driven through the pin-level host.
#![allow(dead_code)]

use sphbm4::cmd::*;
use sphbm4::host::{Host, Lat, R_PDE};
use sphbm4::{Config, Die, Height, Options, Quad, Rule, Violation};


#[derive(Clone)]
pub struct Env {
    pub q: Quad,
    pub h: Host,
    pub lat: Lat,
    /// next free rising tick (even): commands may be scheduled at `next` and later
    pub next: u64,
}

pub fn default_cfg() -> Config {
    // SPHBM4-32.0 at its maximum WCK frequency: tWCK = 62.5 ps, UI = 31.25 ps, tCK = 500 ps
    Config::at_period(2, 62_500, Height::H8, Die::Gb32)
}

pub fn fast_opts() -> Options {
    Options { init_scale: 0.001, ..Options::default() }
}

pub fn ov(list: &[(&str, f64)]) -> Options {
    let mut o = fast_opts();
    for (k, v) in list {
        o.overrides.insert((*k).to_string(), *v);
    }
    o
}

/// Round up to a rising (even) tick.
pub fn r2(x: u64) -> u64 {
    x + (x & 1)
}

impl Env {
    pub fn new() -> Env {
        Env::with(default_cfg(), fast_opts(), &[])
    }
    pub fn with_opts(o: Options) -> Env {
        Env::with(default_cfg(), o, &[])
    }
    pub fn with(cfg: Config, opts: Options, extra: &[(u8, u8)]) -> Env {
        let mut q = Quad::new(&cfg, &opts);
        let mut h = Host::new(&cfg);
        let il = sphbm4::InitLimits::new(&cfg, &opts);
        h.power_up(&mut q, il.tinit1_fs.max(il.tpw_reset_fs) + 1_000);
        let lat = Host::default_lat(&cfg);
        let next = h.bring_up(&mut q, lat, extra);
        let mut e = Env { q, h, lat, next };
        e.settle();
        e
    }
    /// Run until every frame before `next` is decoded.
    pub fn settle(&mut self) {
        let t = self.next;
        self.h.run_to_tick(&mut self.q, t);
    }
    /// Advance `next` to `t` (even) and run.
    pub fn run_to(&mut self, t: u64) {
        self.next = r2(t).max(self.next);
        self.settle();
    }
    pub fn viol(&self) -> Vec<Violation> {
        self.q.violations().to_vec()
    }
    pub fn texts(&self) -> Vec<String> {
        self.q.violations().iter().take(5).map(|v| v.to_string()).collect()
    }
    /// Distinct violated rules in order of first appearance.
    pub fn rules(&self) -> Vec<Rule> {
        let mut v: Vec<Rule> = Vec::new();
        for x in self.q.violations() {
            if !v.contains(&x.rule) {
                v.push(x.rule);
            }
        }
        v
    }
    pub fn clear(&mut self) {
        self.q.drain_violations();
    }
    pub fn lim(&self) -> sphbm4::Limits {
        self.q.channel(0).lim.clone()
    }

    // ---- command DSL (ticks are the rising slot of the command; bank = SID x 16 + BA)
    pub fn act(&mut self, ch: usize, t: u64, pc: u8, bank: u32, row: u32) {
        self.h.act(ch, t, pc, (bank / 16) as u8, (bank % 16) as u8, row, false);
    }
    pub fn act_drfm(&mut self, ch: usize, t: u64, pc: u8, bank: u32, row: u32) {
        self.h.act(ch, t, pc, (bank / 16) as u8, (bank % 16) as u8, row, true);
    }
    pub fn pre(&mut self, ch: usize, t: u64, pc: u8, bank: u32) {
        self.h.row(ch, t, RowCmd::Prepb { pc, sid: (bank / 16) as u8, ba: (bank % 16) as u8 });
    }
    pub fn preab(&mut self, ch: usize, t: u64, pc: u8) {
        self.h.row(ch, t, RowCmd::Preab { pc });
    }
    pub fn refab(&mut self, ch: usize, t: u64, pc: u8) {
        self.h.row(ch, t, RowCmd::Refab { pc, ecs_low: false });
    }
    pub fn refpb(&mut self, ch: usize, t: u64, pc: u8, bank: u32) {
        self.h.row(ch, t, RowCmd::Refpb { pc, sid: (bank / 16) as u8, ba: (bank % 16) as u8 });
    }
    pub fn rfmpb(&mut self, ch: usize, t: u64, pc: u8, bank: u32) {
        self.h.row(ch, t, RowCmd::Rfmpb { pc, sid: (bank / 16) as u8, ba: (bank % 16) as u8 });
    }
    pub fn rfmab(&mut self, ch: usize, t: u64, pc: u8) {
        self.h.row(ch, t, RowCmd::Rfmab { pc });
    }
    pub fn rd(&mut self, ch: usize, t: u64, pc: u8, bank: u32, col: u8, ap: bool) {
        self.h.col(ch, t, ColCmd::Rd { pc, sid: (bank / 16) as u8, ba: (bank % 16) as u8, col, ap });
    }
    /// A write with data (all words a pattern of `seed`).
    #[allow(clippy::too_many_arguments)]
    pub fn wr(&mut self, ch: usize, t: u64, pc: u8, bank: u32, col: u8, ap: bool, seed: u32) {
        self.h.col(ch, t, ColCmd::Wr { pc, sid: (bank / 16) as u8, ba: (bank % 16) as u8, col, ap });
        let dq: [u32; 8] = std::array::from_fn(|i| seed.wrapping_mul(0x0101_0101).wrapping_add(i as u32 * 0x0001_0203));
        let words = Host::pc_words(pc, dq, [0; 8], [0; 8]);
        let ui = self.h.wr_ui(t, self.lat.wl);
        self.h.write_words(ui, ch, words);
    }
    pub fn mrs(&mut self, ch: usize, t: u64, ma: u8, op: u8) {
        self.h.col(ch, t, ColCmd::Mrs { ma, op });
    }
    pub fn pde(&mut self, ch: usize, t: u64) {
        self.h.row(ch, t, RowCmd::Pde);
        self.h.idle_from(ch, t + 2, R_PDE);
    }
    pub fn sre(&mut self, ch: usize, t: u64) {
        self.h.row(ch, t, RowCmd::Sre { ecs_low: false });
        self.h.idle_from(ch, t + 2, R_PDE);
    }
    /// Exit at the rising slot `t`: RNOP-coded HHHH and RNOP idle afterwards.
    pub fn pdx(&mut self, ch: usize, t: u64) {
        self.h.idle_from(ch, t, R_RNOP);
    }
}

pub fn pde_row() -> u16 {
    R_PDE
}
