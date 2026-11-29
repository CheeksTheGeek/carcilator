// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per SPI checker rule: a clean twin waveform (every timing exactly AT its minimum) and the same waveform with one
//! quantity 1 ps (or one protocol element) off, which must give that rule and only that rule.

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
        G {
            t: 1_000 * NS,
            pins: Pins { sclk: cfg.mode.cpol, cs_n: true, io: 0 },
            coe: 0,
            toe: 0,
            ck: Checker::new(cfg),
        }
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
    fn lane0(&mut self, dt: Ps, v: bool) {
        self.at(dt, |g| g.pins.io = (g.pins.io & !1) | u8::from(v));
    }
}

/// A mode-0 transfer of `n` clocks with the given gaps; all at-minimum values by default.
struct X {
    cs_lead: Ps,
    period: Ps,
    high: Ps,
    cs_tail: Ps,
    n: u32,
    /// the controller also drives /WP (IO2) during and between transfers
    wp: bool,
}

impl X {
    fn new(cfg: CheckerCfg) -> X {
        X { cs_lead: cfg.tslch, period: 20 * NS, high: 10 * NS, cs_tail: cfg.tchsh, n: 8, wp: false }
    }
}

/// Run a mode-0 transfer on `g`: lane 0 carries the bits of `op` (MSB first), changing at the falling (shift) edge.
fn xfer(g: &mut G, x: &X, op: u8) {
    g.coe = if x.wp { 0b0101 } else { 0b0001 };
    g.cs(0, false);
    let low = x.period - x.high;
    g.lane0(0, op & 0x80 != 0);
    for i in 0..x.n {
        g.edge(if i == 0 { x.cs_lead } else { low }, true);
        g.edge(x.high, false);
        if i + 1 < x.n {
            g.lane0(0, (op >> (7 - ((i + 1) % 8))) & 1 == 1);
        }
    }
    g.cs(x.cs_tail, true);
    g.coe = if x.wp { 0b0100 } else { 0 };
}

fn rules(g: &mut G) -> Vec<Rule> {
    g.ck.take_violations().into_iter().map(|v| v.rule).collect()
}

fn scen(rule: Rule, m: bool) -> Vec<Rule> {
    let mut cfg = CheckerCfg::w25q(Mode::M0);
    cfg.flash_aware = true;
    match rule {
        Rule::IdleAtCsFall => {
            let mut g = G::new(cfg);
            if m {
                // SCLK is HIGH from the first observation on (power-up), so no edge happened while deselected
                g.pins.sclk = true;
                g.coe = 1;
                g.cs(100 * NS, false);
                g.edge(100 * NS, false);
                g.cs(cfg.tchsh, true);
            } else {
                let x = X::new(cfg);
                xfer(&mut g, &x, 0x03);
            }
            rules(&mut g)
        }
        Rule::IdleAtCsRise => {
            let mut g = G::new(cfg);
            let x = X::new(cfg);
            if m {
                g.coe = 1;
                g.cs(0, false);
                g.edge(cfg.tslch, true);
                g.cs(cfg.tchsh, true); // CS rises with SCLK HIGH
            } else {
                xfer(&mut g, &x, 0x03);
            }
            rules(&mut g)
        }
        Rule::ClockWhileDeselected => {
            let mut g = G::new(cfg);
            let x = X::new(cfg);
            xfer(&mut g, &x, 0x03);
            if m {
                g.edge(100 * NS, true);
                g.edge(10 * NS, false);
            }
            rules(&mut g)
        }
        Rule::WholeBytes => {
            cfg.whole_bytes = true;
            let mut g = G::new(cfg);
            let mut x = X::new(cfg);
            x.n = if m { 7 } else { 8 };
            xfer(&mut g, &x, 0x03);
            rules(&mut g)
        }
        Rule::Tslch => {
            let mut g = G::new(cfg);
            let mut x = X::new(cfg);
            x.cs_lead = if m { cfg.tslch - 1 } else { cfg.tslch };
            xfer(&mut g, &x, 0x03);
            rules(&mut g)
        }
        Rule::Tchsl => {
            // isolate: tCHSH and tSHSL are not asserted, so the SCLK-edge-to-CS-fall gap can be small
            cfg.tchsh = 0;
            cfg.tshsl1 = 0;
            let mut g = G::new(cfg);
            let mut x = X::new(cfg);
            x.cs_tail = 0;
            xfer(&mut g, &x, 0x03);
            g.coe = 0b0001;
            g.cs(if m { cfg.tchsl - 1 } else { cfg.tchsl }, false);
            g.edge(100 * NS, true);
            g.edge(10 * NS, false);
            g.cs(10 * NS, true);
            rules(&mut g)
        }
        Rule::Tchsh => {
            let mut g = G::new(cfg);
            let mut x = X::new(cfg);
            x.cs_tail = if m { cfg.tchsh - 1 } else { cfg.tchsh };
            xfer(&mut g, &x, 0x03);
            rules(&mut g)
        }
        Rule::Tshsl => {
            let mut g = G::new(cfg);
            let x = X::new(cfg);
            xfer(&mut g, &x, 0x03);
            g.at(if m { cfg.tshsl1 - 1 } else { cfg.tshsl1 }, |_| {});
            xfer(&mut g, &x, 0x03);
            rules(&mut g)
        }
        Rule::Tdvch => {
            let mut g = G::new(cfg);
            g.coe = 1;
            g.cs(0, false);
            // lane 0 changes tDVCH (or 1 ps less) before the rising sample edge
            let d = if m { cfg.tdvch - 1 } else { cfg.tdvch };
            g.lane0(cfg.tslch - d, true);
            g.edge(d, true);
            g.lane0(5 * NS, true);
            g.edge(5 * NS, false);
            g.coe = 0;
            g.cs(cfg.tchsh, true);
            rules(&mut g)
        }
        Rule::Tchdx => {
            let mut g = G::new(cfg);
            g.coe = 1;
            g.cs(0, false);
            g.edge(cfg.tslch, true);
            let d = if m { cfg.tchdx - 1 } else { cfg.tchdx };
            g.lane0(d, true);
            g.edge(20 * NS - d, false);
            g.coe = 0;
            g.cs(cfg.tchsh, true);
            rules(&mut g)
        }
        Rule::Tclqv => {
            let mut g = G::new(cfg);
            g.toe = 0b0010;
            g.cs(0, false);
            g.edge(cfg.tslch, true); // sample edge #1
            g.edge(10 * NS, false); // shift edge: the target must have valid data tCLQV later
            let d = if m { cfg.tclqv + 1 } else { cfg.tclqv };
            g.at(d, |g| g.pins.io |= 0b0010);
            g.edge(10 * NS - d, true); // sample edge #2
            g.edge(10 * NS, false);
            g.toe = 0;
            g.cs(cfg.tchsh, true);
            rules(&mut g)
        }
        Rule::Tshch => {
            let mut g = G::new(cfg);
            let x = X::new(cfg);
            xfer(&mut g, &x, 0x03);
            if m {
                // a glitch on SCLK closer to the chip-select rise than tSHCH
                g.edge(cfg.tshch - 2, true);
                g.edge(1, false);
            }
            rules(&mut g)
        }
        Rule::Tclqx => {
            let mut g = G::new(cfg);
            g.toe = 0b0010;
            g.cs(0, false);
            g.edge(cfg.tslch, true);
            g.edge(10 * NS, false); // shift edge
            let d = if m { cfg.tclqx - 1 } else { cfg.tclqx };
            g.at(d, |g| g.pins.io |= 0b0010);
            g.edge(10 * NS - d, true);
            g.edge(10 * NS, false);
            g.toe = 0;
            g.cs(cfg.tchsh, true);
            rules(&mut g)
        }
        Rule::Tshqz => {
            let mut g = G::new(cfg);
            let x = X::new(cfg);
            g.toe = 0b0010;
            xfer(&mut g, &x, 0x03);
            // xfer cleared coe; the target keeps driving after CS rose
            let d = if m { cfg.tshqz + 1 } else { cfg.tshqz };
            g.at(d, |_| {});
            g.at(1, |g| g.toe = 0);
            rules(&mut g)
        }
        Rule::MinPeriod => {
            let mut g = G::new(cfg);
            let mut x = X::new(cfg);
            x.period = if m { cfg.min_period - 1 } else { cfg.min_period };
            x.high = x.period.div_ceil(2);
            xfer(&mut g, &x, 0x03);
            rules(&mut g)
        }
        Rule::Duty => {
            let mut g = G::new(cfg);
            let mut x = X::new(cfg);
            x.period = 20 * NS;
            x.high = if m { 9 * NS - 200 } else { 9 * NS };
            xfer(&mut g, &x, 0x03);
            rules(&mut g)
        }
        Rule::Twhsl => {
            // SRP = 1: /WP goes LOW (driven), then a Write Status Register instruction starts exactly tWHSL later (or 1 ps earlier)
            cfg.srp = true;
            let mut g = G::new(cfg);
            g.coe = 0b0100;
            g.pins.io = 0b0100;
            g.at(0, |_| {});
            g.at(500 * NS, |g| g.pins.io &= !0b0100);
            let mut x = X::new(cfg);
            x.wp = true;
            g.at(if m { cfg.twhsl - 1 } else { cfg.twhsl }, |_| {});
            xfer(&mut g, &x, 0x01);
            rules(&mut g)
        }
        Rule::Tshwl => {
            // SRP = 1: a Write Status Register instruction ends, /WP goes HIGH tSHWL (or 1 ps less) after chip select rose
            cfg.srp = true;
            let mut g = G::new(cfg);
            g.coe = 0b0100;
            g.pins.io = 0;
            g.at(0, |_| {});
            let mut x = X::new(cfg);
            x.wp = true;
            xfer(&mut g, &x, 0x01);
            g.at(if m { cfg.tshwl - 1 } else { cfg.tshwl }, |g| g.pins.io |= 0b0100);
            rules(&mut g)
        }
        Rule::Contention => {
            let mut g = G::new(cfg);
            g.coe = 0b0011;
            g.toe = if m { 0b0010 } else { 0b0100 };
            g.cs(0, false);
            g.edge(cfg.tslch, true);
            g.edge(10 * NS, false);
            g.coe = 0;
            g.toe = 0;
            g.cs(cfg.tchsh, true);
            rules(&mut g)
        }
    }
}

#[test]
fn every_rule_has_a_clean_twin_and_a_negative() {
    for &rule in Rule::ALL {
        let clean = scen(rule, false);
        assert!(clean.is_empty(), "{rule:?}: the clean twin must not violate anything, got {clean:?}");
        let bad = scen(rule, true);
        assert!(!bad.is_empty(), "{rule:?}: the mutation was not caught");
        assert!(bad.iter().all(|r| *r == rule), "{rule:?}: only its own rule may fire, got {bad:?}");
    }
}

#[test]
fn write_class_opcodes_need_the_longer_deselect_time() {
    let cfg = CheckerCfg::w25q(Mode::M0);
    for (op, min, class) in [(0x03u8, cfg.tshsl1, "read"), (0x02, cfg.tshsl2, "program"), (0x20, cfg.tshsl2, "erase"), (0x01, cfg.tshsl2, "status write")] {
        for m in [false, true] {
            let mut g = G::new(cfg);
            let x = X::new(cfg);
            xfer(&mut g, &x, op);
            g.at(if m { min - 1 } else { min }, |_| {});
            xfer(&mut g, &x, 0x03);
            let v = rules(&mut g);
            assert_eq!(!v.is_empty(), m, "{class} opcode {op:#04x} followed by a {} ps deselect: {v:?}", if m { min - 1 } else { min });
        }
    }
}

#[test]
fn clean_waveforms_in_every_clock_mode() {
    // the same transfer in every mode: the idle-level and edge-role rules follow CPOL / CPHA
    for mi in 0..4u8 {
        let mode = Mode::from_index(mi);
        let mut cfg = CheckerCfg::w25q(mode);
        cfg.flash_aware = false;
        let mut g = G::new(cfg);
        g.coe = 1;
        g.cs(0, false);
        let idle = mode.cpol;
        for i in 0..8 {
            g.edge(if i == 0 { cfg.tslch } else { 10 * NS }, !idle);
            if mode.cpha {
                g.lane0(0, i % 2 == 0);
            }
            g.edge(10 * NS, idle);
            if !mode.cpha {
                g.lane0(0, i % 2 == 0);
            }
        }
        g.coe = 0;
        g.cs(cfg.tchsh, true);
        // lane changes at the shift edge relative to the sample edge are >= 10 ns away in every mode
        let v: Vec<_> = g.ck.take_violations();
        assert!(v.is_empty(), "mode {mi}: {v:?}");
    }
}

/// The two /WP rules apply to Write Status Register instructions with SRP = 1 only (W25Q128JV 9.6 note 3): the same /WP movements around a read or with
/// `srp` off give nothing.
#[test]
fn wp_rules_are_for_write_status_register_with_srp_only() {
    for (op, srp, expect) in [(0x01u8, true, true), (0x31, true, true), (0x11, true, true), (0x03, true, false), (0x02, true, false), (0x01, false, false)] {
        let mut cfg = CheckerCfg::w25q(Mode::M0);
        cfg.srp = srp;
        let mut g = G::new(cfg);
        g.coe = 0b0100;
        g.pins.io = 0b0100;
        g.at(0, |_| {});
        g.at(500 * NS, |g| g.pins.io &= !0b0100);
        let mut x = X::new(cfg);
        x.wp = true;
        g.at(NS, |_| {}); // 1 ns before the instruction: far less than tWHSL
        xfer(&mut g, &x, op);
        g.at(NS, |g| g.pins.io |= 0b0100); // and 1 ns after it: far less than tSHWL
        let v = rules(&mut g);
        assert_eq!(!v.is_empty(), expect, "op {op:#04x} srp {srp}: {v:?}");
        if expect {
            assert!(v.contains(&Rule::Twhsl) && v.contains(&Rule::Tshwl), "{v:?}");
        }
    }
}
