// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Limit pairs and classification tests for the I2C checker, written after a mutation run (tools/mutate, docs/ref/periph/mutation-report.md)
//! showed that moving the Hs ratio, the acknowledge-slot index or a guard of the clock-pulse decoder went unnoticed.

use periph::i2c::checker::{Checker, Event, Rule};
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
    fn dual(fs: Mode, hs: Mode) -> Gen {
        let p = P::at_min(fs);
        Gen { t: 1_000 * NS, ck: Checker::new_dual(p.tm, Timing::for_mode(hs)), p }
    }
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
    fn start(&mut self) {
        self.at(self.p.tbuf, true, false);
        self.at(self.p.hd_sta, false, false);
    }
    fn bit_with(&mut self, b: bool, hd: Ps, low: Ps, high: Ps) {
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
    fn stop(&mut self) {
        let p = self.p;
        self.at(p.hd, false, false);
        self.at(p.low - p.hd, true, false);
        self.at(p.su_sto, true, true);
    }
    fn sr(&mut self) {
        let p = self.p;
        self.at(p.hd, false, true);
        self.at(p.low - p.hd, true, true);
        self.at(p.su_sta, true, false);
        self.at(p.hd_sta, false, false);
    }
    fn rules(&mut self) -> Vec<Rule> {
        self.ck.take_violations().into_iter().map(|v| v.rule).collect()
    }
}

/// UM10204 table 10 note: in Hs-mode the SCL HIGH period is at most 5/8 of the LOW period that follows it (the 1:2 duty cycle with its tolerance):
/// exactly 5/8 is clean, 1 ps more is a violation.
#[test]
fn hs_ratio_limit_is_five_eighths_inclusive() {
    for (high, bad) in [(500 * NS, false), (500 * NS + 1, true), (400 * NS, false)] {
        let mut g = Gen::dual(Mode::Fast, Mode::Hs100);
        g.start();
        g.byte(0x08, false);
        let mut hs = P::at_min(Mode::Hs100);
        hs.low = 800 * NS;
        hs.high = high;
        g.sr_to_hs(hs);
        g.byte(0x50, true);
        g.stop();
        let v = g.rules();
        if bad {
            assert!(!v.is_empty() && v.iter().all(|r| *r == Rule::HsRatio), "HIGH {high} ps against LOW 800000 ps: {v:?}");
        } else {
            assert!(v.is_empty(), "HIGH {high} ps against LOW 800000 ps: {v:?}");
        }
    }
}

/// SCL clocks with no START on the bus are not a transfer: no byte is decoded and no byte is flagged for its content.
#[test]
fn clock_pulses_on_an_idle_bus_decode_nothing() {
    let mut g = Gen::new(Mode::Fast);
    g.at(1_000 * NS, true, true);
    for _ in 0..10 {
        g.at(g.p.low, false, true);
        g.at(g.p.high, true, true);
    }
    assert!(g.ck.events.is_empty(), "{:?}", g.ck.events);
    // and the same clocks right after a STOP
    let mut g = Gen::new(Mode::Fast);
    g.start();
    g.byte(0x50, true);
    g.stop();
    g.ck.events.clear();
    g.at(g.p.tbuf, false, true);
    g.at(g.p.high, true, true);
    g.at(g.p.low, false, true);
    g.at(g.p.high, true, true);
    assert!(g.ck.events.iter().all(|e| !matches!(e, Event::Byte { .. })), "{:?}", g.ck.events);
}

/// A repeated START between two clock pulses of a byte is a byte-length violation.
#[test]
fn repeated_start_inside_a_byte_is_flagged() {
    let mut g = Gen::new(Mode::Fast);
    g.start();
    g.byte(0x50, true);
    for _ in 0..3 {
        g.bit(true);
    }
    g.sr();
    g.byte(0x51, true);
    g.stop();
    assert_eq!(g.rules(), vec![Rule::ByteLen]);
    // on a byte boundary it is not
    let mut g = Gen::new(Mode::Fast);
    g.start();
    g.byte(0x50, true);
    g.sr();
    g.byte(0x51, true);
    g.stop();
    assert!(g.rules().is_empty());
}

/// UM10204 table 10: tVD;DAT and tVD;ACK are separate limits; the clock pulse a data change belongs to decides which one applies: the change
/// before the ninth clock pulse of a byte (pulse count 8 mod 9) carries the acknowledge, every other one a data bit.
#[test]
fn late_data_is_classified_as_data_or_acknowledge_by_its_slot() {
    for k0 in 0..27u32 {
        let mut g = Gen::new(Mode::Fast);
        let p = g.p;
        let late = p.tm.tvd_dat_max.unwrap() + NS;
        assert_eq!(p.tm.tvd_dat_max, p.tm.tvd_ack_max);
        g.start();
        // alternating bits: a data change at every bit (the acknowledge slot of the pattern is a change too, except in the B pattern)
        let b_pattern = k0 % 9 == 0;
        for k in 0..=k0 + 1 {
            let j = k % 9;
            let level = if j == 8 { false } else if b_pattern { j % 2 == 0 } else { j % 2 == 1 };
            if k == k0 {
                g.bit_with(level, late, p.low, p.high);
            } else {
                g.bit(level);
            }
        }
        let v = g.rules();
        let want = if k0 % 9 == 8 { Rule::TvdAck } else { Rule::TvdDat };
        assert_eq!(v, vec![want], "late change before clock pulse {}", k0 + 1);
    }
}
