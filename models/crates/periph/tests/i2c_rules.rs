// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per I2C checker rule: a hand-built legal waveform (the clean twin must give zero violations; waveforms sit
//! exactly AT every minimum) and the same waveform with exactly one parameter moved to its minimum minus 1 ps or one protocol
//! mutation (must give that rule, and only that rule).

use periph::i2c::checker::{Checker, Rule};
use periph::i2c::timing::{Mode, Timing};
use periph::{NS, Ps};

#[derive(Clone, Copy)]
struct P {
    tm: Timing,
    tbuf: Ps,
    hd_sta: Ps,
    su_sta: Ps,
    low: Ps,
    high: Ps,
    hd: Ps,
    su_sto: Ps,
}

impl P {
    /// Every timing exactly AT its minimum (the strictest legal waveform).
    fn at_min(mode: Mode) -> P {
        let tm = Timing::for_mode(mode);
        let hd = if tm.thd_dat_max.is_some() { 20 * NS } else { 100 * NS };
        P { tm, tbuf: tm.tbuf, hd_sta: tm.thd_sta, su_sta: tm.tsu_sta, low: tm.tlow.max(hd + tm.tsu_dat), high: tm.thigh, hd, su_sto: tm.tsu_sto }
    }
}

struct Gen {
    t: Ps,
    ck: Checker,
    p: P,
}

impl Gen {
    fn new(mode: Mode) -> Gen {
        let p = P::at_min(mode);
        Gen { t: 1_000 * NS, ck: Checker::new(p.tm), p }
    }
    /// A dual checker (F/S timing, then the Hs column after `S code A Sr`, back at the STOP).
    fn dual(fs: Mode, hs: Mode) -> Gen {
        let p = P::at_min(fs);
        Gen { t: 1_000 * NS, ck: Checker::new_dual(p.tm, Timing::for_mode(hs)), p }
    }
    /// The repeated START after a controller code: the LOW before it and its SCL rise are F/S, the START itself and everything
    /// after use the Hs parameters `hs`.
    fn sr_to_hs(&mut self, hs: P) {
        let p = self.p;
        self.at(p.hd, false, true);
        self.at(p.low - p.hd, true, true);
        self.at(hs.su_sta, true, false);
        self.at(hs.hd_sta, false, false);
        self.p = hs;
    }
    fn at(&mut self, dt: Ps, scl: bool, sda: bool) {
        self.t += dt;
        self.ck.eval(self.t, scl, sda);
    }
    /// From idle (both HIGH) to the first LOW SCL.
    fn start(&mut self) {
        self.at(self.p.tbuf, true, false);
        self.at(self.p.hd_sta, false, false);
    }
    /// One clock pulse with SDA `b` (SCL is LOW on entry, just fallen).
    fn bit_with(&mut self, b: bool, hd: Ps, low: Ps, high: Ps) {
        let prev = !b; // the previous level is irrelevant to the checker except that a change is a data change
        let _ = prev;
        self.at(hd, false, b);
        self.at(low - hd, true, b);
        self.at(high, false, b);
    }
    fn bit(&mut self, b: bool) {
        let p = self.p;
        self.bit_with(b, p.hd, p.low, p.high);
    }
    fn byte(&mut self, v: u8, ack: bool) {
        for i in (0..8).rev() {
            self.bit((v >> i) & 1 == 1);
        }
        self.bit(!ack);
    }
    /// STOP from a LOW SCL with SDA at `sda`.
    fn stop(&mut self) {
        let p = self.p;
        self.at(p.hd, false, false);
        self.at(p.low - p.hd, true, false);
        self.at(p.su_sto, true, true);
    }
    /// Repeated START from a LOW SCL.
    fn sr(&mut self) {
        let p = self.p;
        self.at(p.hd, false, true);
        self.at(p.low - p.hd, true, true);
        self.at(p.su_sta, true, false);
        self.at(p.hd_sta, false, false);
    }
}

fn run(rule: Rule, mutate: bool, mode: Mode) -> Vec<Rule> {
    let mut g = Gen::new(mode);
    let tm = g.p.tm;
    let m = mutate;
    match rule {
        Rule::TsuSta => {
            g.start();
            g.byte(0x50, true);
            if m {
                g.p.su_sta = tm.tsu_sta - 1;
            }
            g.sr();
            g.byte(0x51, true);
            g.stop();
        }
        Rule::ThdSta => {
            if m {
                g.p.hd_sta = tm.thd_sta - 1;
            }
            g.start();
            g.byte(0x50, true);
            g.stop();
        }
        Rule::Tlow => {
            g.start();
            if m {
                let p = g.p;
                g.bit_with(true, p.hd, tm.tlow - 1, p.high);
            } else {
                g.bit(true);
            }
            for _ in 0..8 {
                g.bit(false);
            }
            g.stop();
        }
        Rule::Thigh => {
            g.start();
            if m {
                let p = g.p;
                g.bit_with(true, p.hd, p.low, tm.thigh - 1);
            } else {
                g.bit(true);
            }
            for _ in 0..8 {
                g.bit(false);
            }
            g.stop();
        }
        Rule::TsuDat => {
            // a stretched LOW period (Table 11 note 3): tVD;DAT is not asserted for it
            g.ck.assume_no_stretch = false;
            g.start();
            let p = g.p;
            if m {
                g.bit_with(true, p.low - (tm.tsu_dat - 1), p.low, p.high);
            } else {
                g.bit_with(true, p.low - tm.tsu_dat, p.low, p.high);
            }
            for _ in 0..8 {
                g.bit(false);
            }
            g.stop();
        }
        Rule::ThdDatMax => {
            let hd = if m { tm.thd_dat_max.expect("hs") + 1 } else { tm.thd_dat_max.expect("hs") };
            g.start();
            let p = g.p;
            g.bit_with(true, hd, p.low.max(hd + tm.tsu_dat), p.high);
            for _ in 0..8 {
                g.bit(false);
            }
            g.stop();
        }
        Rule::TvdDat => {
            let max = tm.tvd_dat_max.expect("f/s");
            let hd = if m { max + 1 } else { max };
            g.start();
            let p = g.p;
            g.bit_with(true, hd, p.low.max(hd + tm.tsu_dat), p.high);
            for _ in 0..8 {
                g.bit(false);
            }
            g.stop();
        }
        Rule::TvdAck => {
            let max = tm.tvd_ack_max.expect("f/s");
            let hd = if m { max + 1 } else { max };
            g.start();
            for _ in 0..8 {
                g.bit(true);
            }
            let p = g.p;
            g.bit_with(false, hd, p.low.max(hd + tm.tsu_dat), p.high);
            g.stop();
        }
        Rule::TsuSto => {
            g.start();
            g.byte(0x50, true);
            if m {
                g.p.su_sto = tm.tsu_sto - 1;
            }
            g.stop();
        }
        Rule::Tbuf => {
            g.start();
            g.byte(0x50, true);
            g.stop();
            g.at(0, true, true);
            g.p.tbuf = if m { tm.tbuf - 1 } else { tm.tbuf };
            g.start();
            g.byte(0x50, true);
            g.stop();
        }
        Rule::ByteLen => {
            g.start();
            g.byte(0x50, true);
            for _ in 0..if m { 5 } else { 9 } {
                g.bit(false);
            }
            g.stop();
        }
        Rule::StartByteAcked => {
            g.start();
            g.byte(0x01, m);
            g.sr();
            g.byte(0x50, true);
            g.stop();
        }
        Rule::CbusAcked => {
            g.start();
            g.byte(0x02, m);
            g.stop();
        }
        Rule::HsCodeAcked => {
            g.start();
            g.byte(0x08, m);
            g.sr();
            g.byte(0x50, true);
            g.stop();
        }
        Rule::TenBitReadHeader => {
            g.start();
            if m {
                g.byte(0xF3, true);
            } else {
                g.byte(0xF2, true);
                g.byte(0x34, true);
                g.sr();
                g.byte(0xF3, true);
            }
            g.stop();
        }
        Rule::GcSecondZero => {
            g.start();
            g.byte(0x00, true);
            g.byte(if m { 0x00 } else { 0x06 }, true);
            g.stop();
        }
        Rule::NackContinue => {
            g.start();
            g.byte(0x50, true);
            g.byte(0xAA, false);
            if m {
                g.byte(0x55, true);
            }
            g.stop();
        }
        Rule::HsCodeInHs => {
            g = Gen::dual(Mode::Fast, Mode::Hs100);
            g.start();
            g.byte(0x08, false);
            g.sr_to_hs(P::at_min(Mode::Hs100));
            g.byte(if m { 0x0A } else { 0x50 }, !m);
            g.stop();
        }
        Rule::HsRatio => {
            g = Gen::dual(Mode::Fast, Mode::Hs100);
            g.start();
            g.byte(0x08, false);
            let mut hs = P::at_min(Mode::Hs100);
            if m {
                hs.high = hs.low; // 1:1 instead of 1:2
            }
            g.sr_to_hs(hs);
            g.byte(0x50, true);
            g.stop();
        }
    }
    g.ck.take_violations().into_iter().map(|v| v.rule).collect()
}

fn mode_for(rule: Rule) -> Mode {
    match rule {
        Rule::ThdDatMax => Mode::Hs100,
        Rule::HsCodeAcked => Mode::Hs400,
        _ => Mode::Fast,
    }
}

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    for &rule in Rule::ALL {
        let mode = mode_for(rule);
        let clean = run(rule, false, mode);
        assert!(clean.is_empty(), "{rule:?}: the clean twin must not violate anything, got {clean:?}");
        let bad = run(rule, true, mode);
        assert!(!bad.is_empty(), "{rule:?}: the mutation was not caught");
        assert!(bad.iter().all(|r| *r == rule), "{rule:?}: the mutation must trigger only its own rule, got {bad:?}");
    }
}

/// Rules whose mutation is a timing minimum also hold in every speed mode (exactly at min clean, 1 ps below caught).
#[test]
fn timing_rules_in_every_mode() {
    let modes = [Mode::Standard, Mode::Fast, Mode::FastPlus, Mode::Hs100, Mode::Hs400];
    for mode in modes {
        let tm = Timing::for_mode(mode);
        for rule in [Rule::TsuSta, Rule::ThdSta, Rule::Tlow, Rule::Thigh, Rule::TsuDat, Rule::TsuSto] {
            // Hs-mode: tHD;DAT max (70/150 ns) and tLOW min leave 90/170 ns >= tSU;DAT (10 ns): the set-up time cannot be
            // violated without first violating tHD;DAT max, so the isolated case does not exist there
            if rule == Rule::TsuDat && tm.thd_dat_max.is_some() {
                continue;
            }
            assert!(run(rule, false, mode).is_empty(), "{mode:?} {rule:?} at minimum must be clean");
            assert_eq!(run(rule, true, mode).iter().collect::<std::collections::BTreeSet<_>>().into_iter().copied().collect::<Vec<_>>(), vec![rule], "{mode:?} {rule:?}");
        }
        if tm.tbuf > 0 {
            assert!(run(Rule::Tbuf, false, mode).is_empty());
            assert!(!run(Rule::Tbuf, true, mode).is_empty());
        }
        if tm.tvd_dat_max.is_some() {
            assert!(run(Rule::TvdDat, false, mode).is_empty());
            assert!(!run(Rule::TvdDat, true, mode).is_empty());
            assert!(run(Rule::TvdAck, false, mode).is_empty());
            assert!(!run(Rule::TvdAck, true, mode).is_empty());
        }
        if tm.thd_dat_max.is_some() {
            assert!(run(Rule::ThdDatMax, false, mode).is_empty());
            assert!(!run(Rule::ThdDatMax, true, mode).is_empty());
        }
    }
}

/// The catalogue row of an I2C rule is `docs/ref/periph/rules.md` (gate in tests/catalogue.rs); the ID prefix is stable.
#[test]
fn ids_are_unique_and_prefixed() {
    let mut seen = std::collections::HashSet::new();
    for r in Rule::ALL {
        assert!(r.id().starts_with("I2C-"));
        assert!(seen.insert(r.id()), "duplicate id {}", r.id());
        assert!(r.cite().contains("UM10204"));
    }
}

/// Same-instant SCL and SDA changes: the SCL edge is processed first (defined here).
#[test]
fn simultaneous_scl_sda_change_is_scl_first() {
    // SCL rises and SDA falls at the same instant = a START at tSU = 0 from the SCL rise: for a repeated START that is tSU;STA.
    let mut g = Gen::new(Mode::Fast);
    g.start();
    g.byte(0x50, true);
    let p = g.p;
    g.at(p.hd, false, true);
    g.at(p.low - p.hd, true, true);
    g.at(0, true, false); // SDA falls with no delay after the rise
    assert!(g.ck.take_violations().iter().any(|v| v.rule == Rule::TsuSta));
    // SCL falls and SDA changes together: a data change at tHD;DAT = 0 (not a START/STOP)
    let mut g = Gen::new(Mode::Fast);
    g.start();
    g.at(g.p.low, true, false);
    g.at(g.p.high, false, true);
    assert!(g.ck.take_violations().is_empty());
}
