// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! One negative test per JTAG checker rule: a clean waveform (the TAP model driven by hand-timed pins, every time exactly AT its
//! minimum) and the same waveform with one quantity 1 ps off or one DUT behaviour altered, which must give that rule and only it.

use periph::jtag::checker::{Checker, CheckerCfg, Rule};
use periph::jtag::tap::{Tap, TapCfg, idcode};
use periph::jtag::{Pins, State, Tdo};
use periph::{NS, Ps};

#[derive(Clone, Copy)]
struct W {
    su_tms: Ps,
    su_tdi: Ps,
    high: Ps,
    low: Ps,
}

type Override = Box<dyn Fn(State, u32, Tdo) -> Tdo>;

struct R {
    t: Ps,
    tap: Tap,
    ck: Checker,
    p: Pins,
    w: W,
    /// Replaces the TAP's TDO at each falling edge: (state, falling edges seen in this run of the state, TAP's own TDO).
    ov: Option<Override>,
    run_len: u32,
    last_state: State,
    /// After the rising edge of the next cycle, change this pin `.0` later (a hold violation) or flip TDO (`.1`).
    hold: Option<(Ps, bool)>,
    flip_tdo_high: Option<Ps>,
    /// The overridden TDO, kept until the next falling edge.
    forced: Option<Tdo>,
}

impl R {
    fn new(cfg: CheckerCfg, w: W, tapcfg: TapCfg) -> R {
        R { t: 1_000 * NS, tap: Tap::new(tapcfg), ck: Checker::new(cfg), p: Pins::default(), w, ov: None, run_len: 0, last_state: State::TestLogicReset, hold: None, flip_tdo_high: None, forced: None }
    }
    fn see(&mut self, o: Tdo) {
        self.ck.eval(self.t, self.p.tck, self.p.tms, self.p.tdi, o.tdo, o.oe);
    }
    fn step(&mut self, dt: Ps, f: impl FnOnce(&mut Pins)) {
        self.t += dt;
        f(&mut self.p);
        let o = self.tap.eval(self.t, self.p);
        let o = self.forced.unwrap_or(o);
        self.see(o);
    }
    /// Let the TAP's delayed TDO (tdo_delay) happen.
    fn drain(&mut self) {
        while let Some(w) = self.tap.wake() {
            self.t = self.t.max(w);
            let o = self.tap.eval(self.t, self.p);
            self.see(o);
        }
    }
    fn cycle(&mut self, tms: bool, tdi: bool) {
        let w = self.w;
        let lead = w.low - w.su_tms.max(w.su_tdi);
        self.step(lead, |_| {});
        if w.su_tms >= w.su_tdi {
            self.step(0, |p| p.tms = tms);
            self.step(w.su_tms - w.su_tdi, |p| p.tdi = tdi);
        } else {
            self.step(0, |p| p.tdi = tdi);
            self.step(w.su_tdi - w.su_tms, |p| p.tms = tms);
        }
        self.step(w.su_tms.min(w.su_tdi), |p| p.tck = true);
        let mut left = w.high;
        if let Some((d, tms_pin)) = self.hold.take() {
            self.step(d, |p| {
                if tms_pin {
                    p.tms = !p.tms;
                } else {
                    p.tdi = !p.tdi;
                }
            });
            left -= d;
        }
        if let Some(d) = self.flip_tdo_high.take() {
            self.step(d, |_| {});
            let o = self.tap.tdo();
            self.ck.eval(self.t, true, self.p.tms, self.p.tdi, !o.tdo, o.oe);
            self.ck.eval(self.t, true, self.p.tms, self.p.tdi, o.tdo, o.oe);
            left -= d;
        }
        self.forced = None;
        self.step(left, |p| p.tck = false);
        self.drain();
        let s = self.tap.state;
        self.run_len = if s == self.last_state { self.run_len + 1 } else { 1 };
        self.last_state = s;
        if let Some(ov) = &self.ov {
            let o = ov(s, self.run_len, self.tap.tdo());
            if o != self.tap.tdo() {
                self.forced = Some(o);
                self.see(o);
            }
        }
    }
    fn run(&mut self, tms: &[bool]) {
        for &b in tms {
            self.cycle(b, false);
        }
    }
    /// reset, load IR `ir` (4 bits), shift `n` DR bits of `tdi`, return to Run-Test/Idle.
    fn session(&mut self, ir: u64, n: usize, tdi: u64) {
        self.run(&[true, true, true, true, true, false]);
        self.run(&[true, true, false, false]);
        for i in 0..4 {
            self.cycle(i == 3, (ir >> i) & 1 == 1);
        }
        self.run(&[true, false, true, false, false]);
        for i in 0..n {
            self.cycle(i + 1 == n, (tdi >> i) & 1 == 1);
        }
        self.run(&[true, false, false, false]);
    }
}

fn scen(rule: Rule, m: bool) -> Vec<Rule> {
    let mut cfg = CheckerCfg::new(4, 1);
    let mut w = W { su_tms: cfg.tsu_tms, su_tdi: cfg.tsu_tdi, high: cfg.tch_min, low: cfg.tcl_min };
    let mut tc = TapCfg::reference(idcode(1, 0xCA7C, 0x0A5));
    let mut ir = 0b0010u64; // IDCODE
    match rule {
        Rule::TmsSetup => w.su_tms = if m { cfg.tsu_tms - 1 } else { cfg.tsu_tms },
        Rule::TdiSetup => w.su_tdi = if m { cfg.tsu_tdi - 1 } else { cfg.tsu_tdi },
        Rule::TckHigh => w.high = if m { cfg.tch_min - 1 } else { cfg.tch_min },
        Rule::TckLow => {
            // the pins must still change a set-up time before the rise: lower the set-up times so that tCL can be the minimum
            cfg.tsu_tms = NS;
            cfg.tsu_tdi = NS;
            w.su_tms = NS;
            w.su_tdi = NS;
            w.low = if m { cfg.tcl_min - 1 } else { cfg.tcl_min };
        }
        Rule::TdoDelay => tc.tdo_delay = if m { cfg.tco_max + 1 } else { cfg.tco_max },
        Rule::BypassDelay => ir = 0b1111,
        _ => {}
    }
    let mut r = R::new(cfg, w, tc);
    match rule {
        Rule::TmsHold | Rule::TdiHold => {
            let h = if rule == Rule::TmsHold { cfg.th_tms } else { cfg.th_tdi };
            // a pin change `h` (or 1 ps less) after the rising edge of the eighth cycle
            for i in 0..8 {
                if i == 7 {
                    r.hold = Some((if m { h - 1 } else { h }, rule == Rule::TmsHold));
                }
                r.cycle(true, false);
            }
        }
        Rule::TdoOnTckHigh => {
            r.session(ir, 4, 0x5);
            r.run(&[true, true, true, true, true, false, true, false, false]); // to Shift-DR
            if m {
                r.flip_tdo_high = Some(2 * NS);
            }
            r.cycle(false, false);
        }
        Rule::TdoEnable => {
            if m {
                r.ov = Some(Box::new(|s, _, o| if s == State::RunTestIdle { Tdo { tdo: o.tdo, oe: true } } else { o }));
            }
            r.session(ir, 4, 0x5);
        }
        Rule::IrCapture01 => {
            if m {
                // the first bit out of Shift-IR is 0 instead of the 1 of the captured 01
                r.ov = Some(Box::new(|s, k, o| if s == State::ShiftIr && k == 1 { Tdo { tdo: false, oe: o.oe } } else { o }));
            }
            r.session(ir, 4, 0x5);
        }
        Rule::BypassDelay => {
            if m {
                // the third bit out of a bypass scan is inverted
                r.ov = Some(Box::new(|s, k, o| if s == State::ShiftDr && k == 3 { Tdo { tdo: !o.tdo, oe: o.oe } } else { o }));
            }
            r.session(ir, 8, 0xA5);
        }
        _ => r.session(ir, 8, 0x5A),
    }
    r.ck.take_violations().into_iter().map(|v| v.rule).collect()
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
fn the_checker_follows_the_state_machine() {
    let cfg = CheckerCfg::new(4, 1);
    let w = W { su_tms: cfg.tsu_tms, su_tdi: cfg.tsu_tdi, high: cfg.tch_min, low: cfg.tcl_min };
    let mut r = R::new(cfg, w, TapCfg::reference(0x1234_5679));
    assert_eq!(r.ck.state(), None);
    r.run(&[true, true, true, true]);
    assert_eq!(r.ck.state(), None, "four TMS-high clocks are not enough to know the state");
    r.run(&[true]);
    assert_eq!(r.ck.state(), Some(State::TestLogicReset));
    r.run(&[false, true, false]);
    assert_eq!(r.ck.state(), Some(State::CaptureDr));
    assert!(r.ck.take_violations().is_empty());
}
