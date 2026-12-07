// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Limit pairs for the SPI checker (1 ps resolution), written after a mutation run (tools/mutate, docs/ref/periph/mutation-report.md) showed the
//! duty-cycle arithmetic, the deselected-clock window and the /WP set-up check were pinned only coarsely.

use periph::spi::checker::{Checker, CheckerCfg, Rule};
use periph::spi::{Mode, Pins};
use periph::{NS, Ps};

struct G {
    t: Ps,
    pins: Pins,
    coe: u8,
    toe: u8,
    ck: Checker,
}

impl G {
    fn new(cfg: CheckerCfg) -> G {
        G { t: 1_000 * NS, pins: Pins { sclk: cfg.mode.cpol, cs_n: true, io: 0 }, coe: 0, toe: 0, ck: Checker::new(cfg) }
    }
    fn at(&mut self, dt: Ps, f: impl FnOnce(&mut G)) {
        self.t += dt;
        f(self);
        let (p, c, t) = (self.pins, self.coe, self.toe);
        self.ck.eval(self.t, &p, c, t);
    }
    fn edge(&mut self, dt: Ps, level: bool) {
        self.at(dt, |g| g.pins.sclk = level);
    }
    fn cs(&mut self, dt: Ps, n: bool) {
        self.at(dt, |g| g.pins.cs_n = n);
    }
    fn rules(&mut self) -> Vec<Rule> {
        self.ck.take_violations().into_iter().map(|v| v.rule).collect()
    }
}

fn cfg() -> CheckerCfg {
    let mut c = CheckerCfg::w25q(Mode::M0);
    c.flash_aware = false;
    c
}

/// A selected clock train: rising edges `period` apart (given as the successive (high, low) pairs), everything else at minimum.
fn train(cycles: &[(Ps, Ps)]) -> Vec<Rule> {
    let c = cfg();
    let mut g = G::new(c);
    g.coe = 1;
    g.cs(0, false);
    for (i, &(high, low)) in cycles.iter().enumerate() {
        g.edge(if i == 0 { c.tslch } else { low }, true);
        g.edge(high, false);
    }
    g.cs(c.tchsh, true);
    g.rules()
}

/// The clock duty rule: HIGH and LOW are each at least `duty_pct` percent of the period, at 1 ps resolution. `train` takes (HIGH, the LOW before it)
/// per cycle; the cycle that follows a HIGH is judged at the next rising edge, with that HIGH and the LOW before that edge.
#[test]
fn duty_limit_is_inclusive_to_the_picosecond() {
    let period: Ps = 100_000;
    let lim = period * Ps::from(cfg().duty_pct) / 100;
    assert_eq!(lim, 45_000);
    let hi = period - lim;
    assert!(train(&[(lim, 0), (lim, hi), (lim, hi)]).is_empty());
    assert_eq!(train(&[(lim - 1, 0), (lim, hi), (lim, hi)]), vec![Rule::Duty], "HIGH 1 ps short");
    assert_eq!(train(&[(hi + 1, 0), (lim, lim - 1), (lim, hi)]), vec![Rule::Duty], "LOW 1 ps short");
    assert!(train(&[(hi, 0), (lim, lim), (hi, hi)]).is_empty(), "HIGH and LOW exactly at the limit");
}

/// The minimum period is judged between rising edges, not between falling ones.
#[test]
fn period_is_measured_between_rising_edges() {
    let p = cfg().min_period;
    let h = p / 2 + 1;
    // rising edges exactly `p` apart, the falling edges 1 ps closer
    let v = train(&[(h, 0), (h - 1, p - h), (h, p - h + 1)]);
    assert!(v.is_empty(), "{v:?}");
    // rising edges 1 ps short, the falling edges exactly `p` apart
    let v = train(&[(h, 0), (h + 1, p - 1 - h), (h, p - h - 1)]);
    assert!(v.contains(&Rule::MinPeriod), "{v:?}");
}

/// tSHCH: an SCLK edge closer than tSHCH to the chip-select rise is a tSHCH violation; from tSHCH on it is a clock while deselected. A tSHCH of 1 ps
/// still separates the two.
#[test]
fn deselected_clock_window_is_tshch() {
    let c = cfg();
    let run = |d: Ps, c: CheckerCfg| {
        let mut g = G::new(c);
        g.coe = 1;
        g.cs(0, false);
        g.edge(c.tslch, true);
        g.edge(10 * NS, false);
        g.cs(c.tchsh, true);
        g.edge(d, true);
        g.rules()
    };
    assert_eq!(run(c.tshch - 1, c), vec![Rule::Tshch]);
    assert_eq!(run(c.tshch, c), vec![Rule::ClockWhileDeselected]);
    let mut c1 = c;
    c1.tshch = 1;
    assert_eq!(run(0, c1), vec![Rule::Tshch]);
    assert_eq!(run(1, c1), vec![Rule::ClockWhileDeselected]);
    let mut c0 = c;
    c0.tshch = 0;
    assert_eq!(run(0, c0), vec![Rule::ClockWhileDeselected]);
}

/// Two drivers on any one lane are contention, lane by lane.
#[test]
fn contention_is_seen_on_every_lane() {
    for l in 0..4u8 {
        let mut g = G::new(cfg());
        g.coe = 1 << l;
        g.toe = 1 << l;
        g.cs(0, false);
        g.edge(cfg().tslch, true);
        g.edge(10 * NS, false);
        g.coe = 0;
        g.toe = 0;
        g.cs(cfg().tchsh, true);
        assert_eq!(g.rules(), vec![Rule::Contention], "lane {l}");
    }
}

/// tWHSL: a /WP change at or after the chip-select fall, before a Write Status Register instruction is complete, is too late for any tWHSL > 0 and
/// not judged for tWHSL = 0.
#[test]
fn wp_change_after_chip_select_fall_needs_a_nonzero_twhsl() {
    for (twhsl, at_fall, want) in [(0, 3, false), (1, 0, true), (20 * NS, 3, true)] {
        let mut c = cfg();
        c.srp = true;
        c.twhsl = twhsl;
        let mut g = G::new(c);
        g.coe = 0b0101;
        g.pins.io = 0b0100;
        g.at(0, |_| {});
        g.at(500 * NS, |_| {});
        // chip select falls (WP moves with it when at_fall == 0)
        g.at(c.tslch, |g| {
            g.pins.cs_n = false;
            if at_fall == 0 {
                g.pins.io &= !0b0100;
            }
        });
        let op = 0x01u8;
        for i in 0..8 {
            g.pins.io = (g.pins.io & !1) | u8::from(op >> (7 - i) & 1 == 1);
            g.edge(if i == 0 { c.tslch } else { 10 * NS }, true);
            if i + 1 == at_fall {
                g.at(0, |g| g.pins.io &= !0b0100);
            }
            g.edge(10 * NS, false);
        }
        g.coe = 0;
        g.cs(c.tchsh, true);
        let v = g.rules();
        assert_eq!(v.contains(&Rule::Twhsl), want, "tWHSL {twhsl} ps, /WP at clock {at_fall}: {v:?}");
    }
}
