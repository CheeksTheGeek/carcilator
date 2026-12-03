// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DDR5CKD01 clock driver for CUDIMM / CSODIMM (JESD82-531B): the four input clock pairs DCK0_A, DCK1_A, DCK0_B, DCK1_B, the three PLL
//! modes of RW00[1:0] (bypass, single PLL, dual PLL), the per-output disable bits RW00[7:4] and reset. Four-state pins; the output carries
//! the propagation delay for the shell to apply. Scope (documented gap): the PLL itself (jitter, SSC), ICT / driver / slew / delay control
//! words and the manufacturing-ID words are not modelled; tSTAB of the PLL modes and the propagation delay are "defined here".

use crate::mutation::lim;
use crate::rule::Finding;
use crate::rules;
use ddr5::Bits;

rules! { CkdRule;
    I1 => ("CKD-I1", "RW00[1:0] (PLL mode) written while input clocks are running (the host writes it after VDD ramps and before driving any DCK)", "JESD82-531B.02 4.1"),
    I2 => ("CKD-I2", "input clock period outside 1000 ~ 4600 MHz while the outputs are enabled", "JESD82-531B.02 4.1, Table 30"),
    O1 => ("CKD-O1", "clock mapping: bypass DCKn_x -> QCKn_x; single PLL DCK0_A -> all four outputs; dual PLL DCK0_A -> QCK[1:0]_A and DCK0_B -> QCK[1:0]_B", "JESD82-531B.02 4.1 Table 3"),
    O2 => ("CKD-O2", "RW00[7:4] = 1 disables the corresponding QCK output (held LOW); 0 enables it", "JESD82-531B.02 5.2.1 Table 6"),
    O3 => ("CKD-O3", "in reset (DRST_n LOW) the output clocks are LOW", "JESD82-531B.02 4.3 (defined here: LOW)"),
    O4 => ("CKD-O4", "in a PLL mode the outputs follow the input only after tSTAB since the clock started; during tSTAB the output is unknown (don't care)", "JESD82-531B.02 4.2.2 notes 5, 6 (tSTAB value defined here)"),
}

pub type Fnd = Finding<CkdRule>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CkdFault {
    SwapMap,
    EnableIgnored,
    ResetIgnored,
    NoLock,
}

impl CkdFault {
    pub const ALL: [(CkdFault, &'static str, CkdRule); 4] = [
        (CkdFault::SwapMap, "swap_map", CkdRule::O1),
        (CkdFault::EnableIgnored, "enable_ignored", CkdRule::O2),
        (CkdFault::ResetIgnored, "reset_ignored", CkdRule::O3),
        (CkdFault::NoLock, "no_lock", CkdRule::O4),
    ];
}

/// Pin order: DCK0_A, DCK1_A, DCK0_B, DCK1_B.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CkdIn {
    pub dck: [Bits; 4],
    pub drst_n: Bits,
}

pub struct Ckd {
    pub fault: Option<CkdFault>,
    rw00: u8,
    clk_since: Option<i64>,
    last_rise: Option<i64>,
    prev_dck0: Option<bool>,
    findings: Vec<Fnd>,
    last_in: Option<CkdIn>,
    out: [Bits; 4],
    tck_ps: i64,
}

impl Ckd {
    pub fn new(tck_ps: i64) -> Ckd {
        Ckd { fault: None, rw00: 0, clk_since: None, last_rise: None, prev_dck0: None, findings: vec![], last_in: None, out: [Bits::known(0); 4], tck_ps }
    }
    pub fn take_findings(&mut self) -> Vec<Fnd> {
        std::mem::take(&mut self.findings)
    }
    pub fn tstab_ps() -> i64 {
        lim("ckd_tstab", 5_000_000)
    }
    pub fn sb_write(&mut self, t: i64, rw: u8, op: u8) {
        // the outputs follow a control word write at the next evaluation
        self.last_in = None;
        if rw == 0 {
            if (op ^ self.rw00) & 3 != 0 && self.clk_since.is_some() {
                self.findings.push(Fnd { rule: CkdRule::I1, t_ps: t, msg: "RW00[1:0] written while the input clocks run".into() });
            }
            self.rw00 = op;
            if op & 3 != 0 {
                self.clk_since = self.clk_since.map(|_| t);
            }
        }
    }

    /// The input driving output `i` (0 QCK0_A, 1 QCK1_A, 2 QCK0_B, 3 QCK1_B) in the current mode.
    fn src(&self, i: usize) -> usize {
        let m = if self.fault == Some(CkdFault::SwapMap) { 2 } else { 0 };
        match self.rw00 & 3 {
            0 => i ^ m,
            1 => m,
            _ => (if i < 2 { 0 } else { 2 }) ^ m,
        }
    }

    pub fn eval(&mut self, t: i64, p: &CkdIn) -> [Bits; 4] {
        if self.last_in.as_ref() == Some(p) {
            return self.out;
        }
        self.last_in = Some(*p);
        let reset = p.drst_n.level() != Some(true);
        if p.dck[0].level() == Some(true) && self.prev_dck0 != Some(true) {
            if let Some(prev) = self.last_rise {
                let per = t - prev;
                let any_on = (0..4).any(|i| self.rw00 & (0x10 << i) == 0);
                if per > 0 && per < 4 * lim("ckd_pmax", 1000) && !reset && any_on && (per < lim("ckd_pmin", 218) || per > lim("ckd_pmax", 1000)) {
                    self.findings.push(Fnd { rule: CkdRule::I2, t_ps: t, msg: format!("input clock period {per} ps outside 218 ~ 1000 ps (1000 ~ 4600 MHz)") });
                }
            } else {
                self.clk_since = Some(t);
            }
            self.last_rise = Some(t);
        }
        self.prev_dck0 = p.dck[0].level();
        let pll = self.rw00 & 3 != 0;
        let locked = !pll || self.fault == Some(CkdFault::NoLock) || self.clk_since.is_some_and(|c| t >= c + Ckd::tstab_ps());
        let mut o = [Bits::known(0); 4];
        for (i, slot) in o.iter_mut().enumerate() {
            let disabled = self.rw00 & (0x10 << i) != 0 && self.fault != Some(CkdFault::EnableIgnored);
            *slot = if (reset && self.fault != Some(CkdFault::ResetIgnored)) || disabled {
                Bits::known(0)
            } else if !locked {
                Bits::x(1)
            } else {
                p.dck[self.src(i)]
            };
        }
        self.out = o;
        let _ = self.tck_ps;
        o
    }
}

/// Scoreboard scenarios (Rust level): the clean twin must pass, the defect of a rule must fail exactly that rule.
pub fn run(rule: CkdRule, fault: Option<CkdFault>, neg: bool) -> Vec<CkdRule> {
    let mut bad: Vec<CkdRule> = Vec::new();
    let mut c = Ckd::new(416);
    c.fault = fault;
    let hi = |a: bool, b: bool, cc: bool, d: bool| CkdIn { dck: [Bits::bit(a), Bits::bit(b), Bits::bit(cc), Bits::bit(d)], drst_n: Bits::bit(true) };
    let mut t = 0i64;
    // power: reset low, outputs LOW; release; the host writes RW00 before the clocks
    let clk_in_reset = rule == CkdRule::O3;
    let rst = CkdIn { drst_n: Bits::bit(false), ..hi(clk_in_reset, clk_in_reset, clk_in_reset, clk_in_reset) };
    let o = c.eval(t, &rst);
    if rule == CkdRule::O3 && o.iter().any(|b| b.val != 0 || b.unk != 0) {
        bad.push(CkdRule::O3);
    }
    t += 1000;
    match rule {
        CkdRule::I1 => {
            // limit: the mode is written before any DCK edge; neg: it changes while the clock runs
            if !neg {
                c.sb_write(t, 0, 0x01);
            }
            let _ = c.eval(t + 10, &hi(false, false, false, false));
            let _ = c.eval(t + 100, &hi(true, false, false, false));
            if neg {
                c.sb_write(t + 200, 0, 0x01);
            }
        }
        CkdRule::I2 => {
            // clock edges of DCK0_A with a period of 1000 ps (limit, 1000 MHz) or 1001 ps (neg)
            let per = if neg { 1001 } else { 1000 };
            for k in 0..4 {
                let _ = c.eval(t + k * per, &hi(true, false, false, false));
                let _ = c.eval(t + k * per + per / 2, &hi(false, false, false, false));
            }
        }
        CkdRule::O1 => {
            for (mode, expect) in [(0u8, [0usize, 1, 2, 3]), (1, [0, 0, 0, 0]), (2, [0, 0, 2, 2])] {
                let mut d = Ckd::new(416);
                d.fault = fault;
                d.sb_write(0, 0, mode);
                // start the clock (DCK0_A) so that the PLL modes are locked when the mapping is probed
                let _ = d.eval(1, &hi(true, false, false, false));
                let _ = d.eval(11, &hi(false, false, false, false));
                // clock input i high alone: the outputs that map from i go high
                for i in 0..4 {
                    let mut p = hi(false, false, false, false);
                    p.dck[i] = Bits::bit(true);
                    let o = d.eval(Ckd::tstab_ps() * 2, &hi(false, false, false, false));
                    let _ = o;
                    let o = d.eval(Ckd::tstab_ps() * 2 + 10, &p);
                    for (k, &src) in expect.iter().enumerate() {
                        if (o[k].val & 1 == 1) != (src == i) {
                            bad.push(CkdRule::O1);
                        }
                    }
                }
            }
        }
        CkdRule::O2 => {
            c.sb_write(0, 0, 0x50); // QCK1_A and QCK0_B disabled (bits 5? 4,6): bits 4 and 6 -> outputs 0 and 2
            let o = c.eval(t, &hi(true, true, true, true));
            if o[0].val & 1 == 1 || o[2].val & 1 == 1 || o[1].val & 1 == 0 || o[3].val & 1 == 0 {
                bad.push(CkdRule::O2);
            }
        }
        CkdRule::O3 => {}
        CkdRule::O4 => {
            c.sb_write(0, 0, 0x01);
            let _ = c.eval(t, &hi(false, false, false, false));
            let o = c.eval(t + 10, &hi(true, false, false, false));
            if o[0].unk == 0 {
                bad.push(CkdRule::O4);
            }
            let o = c.eval(t + Ckd::tstab_ps() + 20, &hi(false, false, false, false));
            let o2 = c.eval(t + Ckd::tstab_ps() + 30, &hi(true, false, false, false));
            let _ = o;
            if o2[0].unk != 0 || o2[0].val & 1 == 0 {
                bad.push(CkdRule::O4);
            }
        }
    }
    bad.extend(c.take_findings().into_iter().map(|f| f.rule));
    bad.dedup();
    bad
}

// ---------------------------------------------------------------------------------------------------------------- pin-level scenarios

/// A pin event of a CKD scenario script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CkdEv {
    /// input clock `i` (0 DCK0_A, 1 DCK1_A, 2 DCK0_B, 3 DCK1_B) level
    Dck(usize, bool),
    Drst(bool),
    /// sideband write of a control word
    Sb(u8, u8),
}

/// The scenarios of the CKD rules: key, rule id and defect name (empty: the violating form is a host script, `CKD-I*`).
pub const KEYS: &[(&str, &str, &str)] = &[
    ("CKD-I1", "CKD-I1", ""),
    ("CKD-I2", "CKD-I2", ""),
    ("CKD-O1m0", "CKD-O1", "swap_map"),
    ("CKD-O1m1", "CKD-O1", "swap_map"),
    ("CKD-O1m2", "CKD-O1", "swap_map"),
    ("CKD-O2", "CKD-O2", "enable_ignored"),
    ("CKD-O3", "CKD-O3", "reset_ignored"),
    ("CKD-O4", "CKD-O4", "no_lock"),
];

/// The timed pin events (ps) of scenario `key`; `neg` selects the violating host script of an `I*` rule (the defects of the `O*` rules are
/// device faults and use the same script).
pub fn script(key: &str, neg: bool) -> Vec<(i64, CkdEv)> {
    use CkdEv::{Dck, Drst, Sb};
    let tstab = Ckd::tstab_ps();
    let mut v: Vec<(i64, CkdEv)> = Vec::new();
    let all_low = |v: &mut Vec<(i64, CkdEv)>, t: i64| (0..4).for_each(|i| v.push((t, Dck(i, false))));
    // power: reset low, no clocks
    v.push((0, Drst(false)));
    all_low(&mut v, 0);
    match key {
        "CKD-I1" => {
            if !neg {
                v.push((1000, Sb(0, 0x01)));
            }
            v.push((1010, Drst(true)));
            v.push((1100, Dck(0, true)));
            if neg {
                v.push((1200, Sb(0, 0x01)));
            }
            v.push((1300, Dck(0, false)));
        }
        "CKD-I2" => {
            // clock edges of DCK0_A with a period of 1000 ps (the limit, 1000 MHz) or 1001 ps (violating)
            let per = if neg { 1001 } else { 1000 };
            v.push((1000, Drst(true)));
            for k in 0..4 {
                v.push((2000 + k * per, Dck(0, true)));
                v.push((2000 + k * per + per / 2, Dck(0, false)));
            }
        }
        k if k.starts_with("CKD-O1m") => {
            let mode = u8::from(k.ends_with('1')) + 2 * u8::from(k.ends_with('2'));
            v.push((500, Sb(0, mode)));
            v.push((1000, Drst(true)));
            // the clock starts on DCK0_A, then every input is raised alone after tSTAB
            v.push((2000, Dck(0, true)));
            v.push((2010, Dck(0, false)));
            let mut t = 2000 + tstab * 2;
            for i in 0..4 {
                v.push((t, Dck(i, true)));
                v.push((t + 100, Dck(i, false)));
                t += 1000;
            }
        }
        "CKD-O2" => {
            v.push((500, Sb(0, 0x50))); // QCK0_A and QCK0_B disabled
            v.push((1000, Drst(true)));
            all_low(&mut v, 1000);
            for i in 0..4 {
                v.push((2000, Dck(i, true)));
            }
            for i in 0..4 {
                v.push((3000, Dck(i, false)));
            }
        }
        "CKD-O3" => {
            // clocks run while the reset is low: the outputs stay LOW
            for i in 0..4 {
                v.push((500, Dck(i, true)));
                v.push((1500, Dck(i, false)));
            }
            v.push((3000, Drst(true)));
        }
        _ => {
            // CKD-O4: the PLL mode is written before the clock; the output is unknown for tSTAB, then follows
            v.push((500, Sb(0, 0x01)));
            v.push((1000, Drst(true)));
            v.push((2000, Dck(0, true)));
            v.push((2500, Dck(0, false)));
            v.push((2000 + tstab + 100, Dck(0, true)));
            v.push((2000 + tstab + 600, Dck(0, false)));
            v.push((2000 + tstab + 7000, Dck(0, true)));
        }
    }
    v.sort_by_key(|e| e.0);
    v
}

/// The pin monitor of the CKD outputs: it rebuilds from the pins what each output must be (reset -> LOW, disabled -> LOW, PLL not yet
/// stable -> unknown, else the mapped input) and names the rule of the cause when an output differs. Independent of `Ckd`.
pub struct CkdMon {
    rw00: u8,
    clk_since: Option<i64>,
    prev_dck0: bool,
    pub findings: Vec<Fnd>,
    pub checks: u64,
}

impl Default for CkdMon {
    fn default() -> Self {
        Self::new()
    }
}

impl CkdMon {
    pub fn new() -> CkdMon {
        CkdMon { rw00: 0, clk_since: None, prev_dck0: false, findings: Vec::new(), checks: 0 }
    }
    pub fn sb_write(&mut self, t: i64, rw: u8, op: u8) {
        if rw == 0 {
            self.rw00 = op;
            if op & 3 != 0 {
                self.clk_since = self.clk_since.map(|_| t);
            }
        }
    }
    /// Update the input history (every input change) without judging.
    pub fn input(&mut self, t: i64, p: &CkdIn) {
        let d0 = p.dck[0].level() == Some(true);
        if d0 && !self.prev_dck0 && self.clk_since.is_none() {
            self.clk_since = Some(t);
        }
        self.prev_dck0 = d0;
    }
    /// Judge the outputs `q` (settled) for the inputs `p` at time `t`.
    pub fn check(&mut self, t: i64, p: &CkdIn, q: &[Bits; 4]) {
        let reset = p.drst_n.level() != Some(true);
        let pll = self.rw00 & 3 != 0;
        let locked = !pll || self.clk_since.is_some_and(|c| t >= c + Ckd::tstab_ps());
        for (i, o) in q.iter().enumerate() {
            let src = match self.rw00 & 3 {
                0 => i,
                1 => 0,
                _ => if i < 2 { 0 } else { 2 },
            };
            let disabled = self.rw00 & (0x10 << i) != 0;
            let (want, rule): (Bits, CkdRule) = if reset {
                (Bits::known(0), CkdRule::O3)
            } else if disabled {
                (Bits::known(0), CkdRule::O2)
            } else if !locked {
                (Bits::x(1), CkdRule::O4)
            } else {
                (p.dck[src], CkdRule::O1)
            };
            self.checks += 1;
            let same = if want.unk != 0 { o.unk != 0 } else { o.unk == 0 && (o.val & 1) == (want.val & 1) };
            if !same {
                self.findings.push(Fnd { rule, t_ps: t, msg: format!("QCK{i} = {:?}, expected {:?}", (o.val & 1, o.unk & 1), (want.val & 1, want.unk & 1)) });
            }
        }
    }
}
