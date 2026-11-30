// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! More controller helpers: CKE_n control, parametrised power-up, resets.
#![allow(dead_code)]

use super::*;

pub struct PowerOpts {
    /// RESET_n low time at power-up (ps).
    pub low_ps: u64,
    /// Strap change this long before RESET_n rising (ps); None = straps stable from t = 0.
    pub strap_late_before: Option<u64>,
    /// Strap change this long after RESET_n rising (ps).
    pub strap_change_after: Option<u64>,
    /// Straps: EDC level (3 = x16, 0 = x8) and CA6.
    pub edc: u32,
    pub ca6: bool,
    /// CK starts this long after RESET_n rising (ps).
    pub ck_after: u64,
    /// Clocks of NOP before the first command.
    pub clocks: u64,
}

impl Default for PowerOpts {
    fn default() -> Self {
        PowerOpts { low_ps: 5_200_000, strap_late_before: None, strap_change_after: None, edc: 3, ca6: true, ck_after: 1_100_000, clocks: 150 }
    }
}

impl Bench {
    pub fn issue_cke(&mut self, c: usize, cmd: Cmd, cke_hi: bool) -> u64 {
        let rise = self.next_free(c);
        self.q[c].push_back((Slot::Cmd(cmd), cke_hi));
        rise
    }

    pub fn nops_cke(&mut self, c: usize, n: u64, cke_hi: bool) {
        for _ in 0..n {
            self.q[c].push_back((Slot::Nop, cke_hi));
        }
    }

    pub fn power_up_ex(&mut self, o: &PowerOpts) {
        let ca = |b: &mut Bench, v: u32| {
            for c in 0..2 {
                b.p.ch[c].ca = Bits::known(v);
            }
        };
        let base = 0x30 | if o.ca6 { 0x40 } else { 0 };
        ca(self, base);
        for c in 0..2 {
            self.p.ch[c].edc = Bits::known(o.edc);
        }
        if let Some(d) = o.strap_late_before {
            self.run_until(o.low_ps - d);
            ca(self, base ^ 1);
        }
        self.run_until(o.low_ps);
        self.p.reset_n = Bits::known(1);
        self.step();
        let rise = self.t;
        if let Some(a) = o.strap_change_after {
            self.run_until(rise + a);
            ca(self, base ^ 2);
        }
        self.run_until(rise + 12_000);
        for c in 0..2 {
            self.p.ch[c].ca = Bits::x(11);
            self.p.ch[c].edc = Bits::x(2);
        }
        self.cke_hi_default = [false; 2];
        self.hold_ca = false;
        let start = rise + o.ck_after;
        let mut t = start.max(self.t);
        t += (self.tck - self.ui - t % self.tck) % self.tck;
        self.run_until(t);
        self.ck_run = true;
        self.run_cycles(o.clocks);
    }

    /// RESET_n low for `low_ps` again (stable power), then the straps as in `Bench::new`, then wait for the clock restart conditions.
    pub fn reset_again(&mut self, low_ps: u64) {
        self.ck_run = false;
        self.hold_ca = true;
        self.p.ck_t = Bits::known(0);
        self.p.ck_c = Bits::known(1);
        self.p.reset_n = Bits::known(0);
        for c in 0..2 {
            self.p.ch[c].ca = Bits::known(0x70);
            self.p.ch[c].edc = Bits::known(3);
        }
        self.run_until(self.t + low_ps);
        self.p.reset_n = Bits::known(1);
        self.step();
    }
}
