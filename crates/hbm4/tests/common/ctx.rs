// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Scenario context for the rule tests: a ready device (init + mode registers) and commands placed at half-clock offsets from a base.
#![allow(dead_code)]

use super::*;
use hbm4::*;

pub const WL: u64 = 6;
pub const RL: u64 = 20;

pub struct Ctx {
    pub h: H,
    pub t: Timings,
    /// Base half-clock (even): offsets are relative to it.
    pub b: u64,
}

pub fn ctx_with(stack: Stack, rate: u32) -> Ctx {
    let mut h = H::new(cfg(stack, rate));
    let c = h.init();
    let c = h.setup_modes(c, WL, RL, 0, 0);
    let t = h.dev.timings().clone();
    // let the mode-register settle and all windows pass
    let base = 2 * (c + 16);
    h.run_to_hc(base);
    assert!(h.viol.is_empty(), "setup violations: {:?}", h.viol.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    Ctx { h, t, b: base }
}

pub fn ctx() -> Ctx {
    ctx_with(Stack::G24H8, 6400)
}

impl Ctx {
    /// Absolute hc of offset `o`.
    pub fn at(&self, o: u64) -> u64 {
        self.b + o
    }
    /// ACT executing (third slot) at offset `o` (even, >= 2).
    pub fn act(&mut self, o: u64, pc: u64, bank: u64) {
        assert!(o % 2 == 0 && o >= 2, "ACT offset {o}");
        self.h.act((self.b + o) / 2 - 1, pc, bank, 5);
    }
    pub fn act_row(&mut self, o: u64, pc: u64, bank: u64, row: u64) {
        self.h.act((self.b + o) / 2 - 1, pc, bank, row);
    }
    pub fn prepb(&mut self, o: u64, pc: u64, bank: u64) {
        self.h.prepb(self.b + o, pc, bank);
    }
    pub fn preab(&mut self, o: u64, pc: u64) {
        self.h.preab(self.b + o, pc);
    }
    pub fn refpb(&mut self, o: u64, pc: u64, bank: u64) {
        assert!(o % 2 == 0);
        self.h.refpb((self.b + o) / 2, pc, bank);
    }
    pub fn refab(&mut self, o: u64, pc: u64) {
        assert!(o % 2 == 0);
        self.h.refab((self.b + o) / 2, pc);
    }
    /// READ with its WDQS strobes (the controller drives them, §6.3.3.2).
    pub fn rd(&mut self, o: u64, pc: u64, bank: u64, ap: bool) {
        assert!(o % 2 == 0);
        let cyc = (self.b + o) / 2;
        self.h.rd(cyc, pc, bank, 1, ap);
        self.h.read_strobe(cyc, pc as usize, RL);
    }
    /// WRITE with data and strobes.
    pub fn wr(&mut self, o: u64, pc: u64, bank: u64, ap: bool) {
        assert!(o % 2 == 0);
        let cyc = (self.b + o) / 2;
        self.h.wr(cyc, pc, bank, 1, ap);
        self.h.write_data(cyc, pc as usize, WL, [1, 2, 3, 4, 5, 6, 7, 8], None);
    }
    /// A write command without data or strobes (only for rules about the command itself).
    pub fn wr_cmd(&mut self, o: u64, pc: u64, bank: u64, ap: bool) {
        self.h.wr((self.b + o) / 2, pc, bank, 1, ap);
    }
    pub fn rd_cmd(&mut self, o: u64, pc: u64, bank: u64, ap: bool) {
        self.h.rd((self.b + o) / 2, pc, bank, 1, ap);
    }
    /// Run until offset `o` and return the violated rule names.
    pub fn finish(&mut self, o: u64) -> Vec<&'static str> {
        let end = self.b + o;
        self.h.run_to_hc(end);
        self.h.viol.iter().map(|v| v.rule.name()).collect()
    }
    pub fn violations(&self) -> Vec<String> {
        self.h.viol.iter().map(|v| v.to_string()).collect()
    }
}

/// `x` rounded up to an even number of half clocks.
pub fn even(x: u64) -> u64 {
    x + (x & 1)
}
