// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Scenario context for the rule tests: a ready device (init + mode registers) and commands placed at half-clock offsets from a base.
#![allow(dead_code)]

use super::*;
use hbm4::*;

thread_local! {
    /// The data rate the scenario contexts are built at (6400 unless a test sweeps the rates).
    pub static RATE: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// The data rate of the scenario contexts.
pub fn rate() -> u32 {
    RATE.with(|r| r.get()).unwrap_or(6400)
}

pub const WL: u64 = 6;
pub const RL: u64 = 20;

pub struct Ctx {
    pub h: H,
    pub t: Timings,
    /// Base half-clock (even): offsets are relative to it.
    pub b: u64,
    pub wl: u64,
    pub rl: u64,
    pub pl: u64,
}

pub fn ctx_with(stack: Stack, rate: u32) -> Ctx {
    ctx_full(stack, rate, WL, RL, 0, 0)
}

pub fn ctx_lat(wl: u64, rl: u64) -> Ctx {
    ctx_full(Stack::G24H8, rate(), wl, rl, 0, 0)
}

pub fn ctx_full(stack: Stack, rate: u32, wl: u64, rl: u64, pl: u64, mr0: u64) -> Ctx {
    ctx_cfg(cfg(stack, rate), wl, rl, pl, mr0)
}

/// A ready context with options changed by `f`.
pub fn ctx_opt(f: impl FnOnce(&mut Options)) -> Ctx {
    ctx_cfg(cfg_with(Stack::G24H8, rate(), Variant::Hbm4, f), WL, RL, 0, 0)
}

pub fn ctx_cfg(c: Config, wl: u64, rl: u64, pl: u64, mr0: u64) -> Ctx {
    let mut h = H::new(c);
    let c = h.init();
    let c = h.setup_modes(c, wl, rl, pl, mr0);
    let t = h.dev.timings().clone();
    // let the mode-register settle and all windows pass
    let base = 2 * (c + 16);
    h.run_to_hc(base);
    assert!(h.viol.is_empty(), "setup violations: {:?}", h.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    Ctx { h, t, b: base, wl, rl, pl }
}

pub fn ctx() -> Ctx {
    ctx_with(Stack::G24H8, rate())
}

impl Ctx {
    /// Absolute hc of offset `o`.
    pub fn at(&self, o: u64) -> u64 {
        self.b + o
    }
    /// ACT executing (third slot) at offset `o` (even, >= 2).
    pub fn act(&mut self, o: u64, pc: u64, bank: u64) {
        assert!(o.is_multiple_of(2) && o >= 2, "ACT offset {o}");
        self.h.act((self.b + o) / 2 - 1, pc, bank, 5);
    }
    pub fn act_row(&mut self, o: u64, pc: u64, bank: u64, row: u64) {
        self.h.act((self.b + o) / 2 - 1, pc, bank, row);
    }
    pub fn act_drfm(&mut self, o: u64, pc: u64, bank: u64, row: u64) {
        self.h.act_d((self.b + o) / 2 - 1, pc, bank, row, true);
    }
    pub fn prepb(&mut self, o: u64, pc: u64, bank: u64) {
        self.h.prepb(self.b + o, pc, bank);
    }
    pub fn preab(&mut self, o: u64, pc: u64) {
        self.h.preab(self.b + o, pc);
    }
    pub fn refpb(&mut self, o: u64, pc: u64, bank: u64) {
        assert!(o.is_multiple_of(2));
        self.h.refpb((self.b + o) / 2, pc, bank);
    }
    pub fn rfmpb(&mut self, o: u64, pc: u64, bank: u64) {
        assert!(o.is_multiple_of(2));
        self.h.rfmpb((self.b + o) / 2, pc, bank);
    }
    pub fn rfmab(&mut self, o: u64, pc: u64) {
        assert!(o.is_multiple_of(2));
        self.h.rfmab((self.b + o) / 2, pc);
    }
    pub fn refab(&mut self, o: u64, pc: u64) {
        assert!(o.is_multiple_of(2));
        self.h.refab((self.b + o) / 2, pc);
    }
    /// READ with its WDQS strobes (the controller drives them, §6.3.3.2).
    pub fn rd(&mut self, o: u64, pc: u64, bank: u64, ap: bool) {
        assert!(o.is_multiple_of(2));
        let cyc = (self.b + o) / 2;
        self.h.rd(cyc, pc, bank, 1, ap);
        self.h.read_strobe(cyc, pc as usize, self.rl);
    }
    /// WRITE with data and strobes.
    pub fn wr(&mut self, o: u64, pc: u64, bank: u64, ap: bool) {
        assert!(o.is_multiple_of(2));
        let cyc = (self.b + o) / 2;
        self.h.wr(cyc, pc, bank, 1, ap);
        self.h.write_data(cyc, pc as usize, self.wl, [1, 2, 3, 4, 5, 6, 7, 8], None);
    }
    /// A write command without data or strobes (only for rules about the command itself).
    pub fn wr_cmd(&mut self, o: u64, pc: u64, bank: u64, ap: bool) {
        self.h.wr((self.b + o) / 2, pc, bank, 1, ap);
    }
    pub fn rd_cmd(&mut self, o: u64, pc: u64, bank: u64, ap: bool) {
        self.h.rd((self.b + o) / 2, pc, bank, 1, ap);
    }
    pub fn mrs(&mut self, o: u64, ma: u64, op: u64) {
        assert!(o.is_multiple_of(2));
        self.h.mrs((self.b + o) / 2, ma, op);
    }
    pub fn pde(&mut self, o: u64) {
        assert!(o.is_multiple_of(2));
        self.h.pde((self.b + o) / 2);
    }
    pub fn sre(&mut self, o: u64) {
        assert!(o.is_multiple_of(2));
        self.h.sre((self.b + o) / 2);
    }
    /// R0 LOW (hold the power mode) for half clocks [from, to).
    pub fn hold(&mut self, from: u64, to: u64) {
        self.h.pd_hold(self.b + from, self.b + to);
    }
    /// Stop the clock for half clocks [from, to).
    pub fn stop_ck(&mut self, from: u64, to: u64) {
        self.h.ck_off.push((self.b + from, self.b + to));
    }
    pub fn row_at(&mut self, o: u64, r: u64) {
        self.h.row.insert(self.b + o, r);
    }
    /// Run until offset `o` and return the violated rule names.
    pub fn finish(&mut self, o: u64) -> Vec<&'static str> {
        let end = self.b + o;
        self.h.run_to_hc(end);
        self.h.viol.iter().map(|v| v.rule.name()).collect()
    }
    /// Run until offset `o` and return the violations as text.
    pub fn violations_after(&mut self, o: u64) -> Vec<String> {
        self.finish(o);
        self.violations()
    }
    pub fn violations(&self) -> Vec<String> {
        self.h.viol.iter().map(|v| v.to_string()).collect()
    }
}

/// `x` rounded up to an even number of half clocks.
pub fn even(x: u64) -> u64 {
    x + (x & 1)
}
