// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The pin-level corners of the JTAG checker that the TAP-model-driven tests do not reach: what counts as a TDO change, and how many IR capture
//! bits are judged. Written after a mutation run (tools/mutate, docs/ref/periph/mutation-report.md).

use periph::jtag::checker::{Checker, CheckerCfg, Rule};
use periph::{NS, Ps};

struct D {
    t: Ps,
    ck: Checker,
    tms: bool,
    tdi: bool,
    tdo: bool,
    oe: bool,
}

impl D {
    fn new() -> D {
        let mut d = D { t: 1_000 * NS, ck: Checker::new(CheckerCfg::new(4, 1)), tms: true, tdi: false, tdo: false, oe: false };
        d.ck.eval(d.t, false, true, false, false, false);
        d
    }
    fn pins(&mut self, dt: Ps, tck: bool) {
        self.t += dt;
        self.ck.eval(self.t, tck, self.tms, self.tdi, self.tdo, self.oe);
    }
    /// One TCK cycle with TMS = `tms`, then TDO / OE driven for the next edge 1 ns after the falling edge.
    fn cycle(&mut self, tms: bool, tdo_after: bool, oe_after: bool) {
        self.tms = tms;
        self.pins(10 * NS, false);
        self.pins(10 * NS, true);
        self.pins(10 * NS, false);
        self.tdo = tdo_after;
        self.oe = oe_after;
        self.pins(NS, false);
    }
    fn rules(&mut self) -> Vec<Rule> {
        self.ck.take_violations().into_iter().map(|v| v.rule).collect()
    }
}

/// JTAG-T6 applies to changes that can be observed: TDO's value while the output is disabled cannot be, its enable can.
#[test]
fn tdo_changes_while_tck_is_high_are_judged_only_when_observable() {
    // output disabled and staying disabled: the value moves, nothing to see
    let mut d = D::new();
    d.pins(20 * NS, true);
    d.tdo = true;
    d.pins(NS, true);
    assert!(d.rules().is_empty());
    // the enable rises while TCK is high
    let mut d = D::new();
    d.pins(20 * NS, true);
    d.oe = true;
    d.pins(NS, true);
    assert!(d.rules().contains(&Rule::TdoOnTckHigh));
    // the enable falls while TCK is high (value unchanged)
    let mut d = D::new();
    d.oe = true;
    d.pins(20 * NS, false);
    d.pins(20 * NS, true);
    d.rules();
    d.oe = false;
    d.pins(NS, true);
    assert!(d.rules().contains(&Rule::TdoOnTckHigh));
    // an enabled output changes its value
    let mut d = D::new();
    d.oe = true;
    d.pins(20 * NS, false);
    d.pins(20 * NS, true);
    d.rules();
    d.tdo = true;
    d.pins(NS, true);
    assert!(d.rules().contains(&Rule::TdoOnTckHigh));
}

/// After Capture-IR the first two bits out of Shift-IR are 1 then 0; a third bit is not constrained, and both of the first two are judged.
#[test]
fn only_the_first_two_ir_capture_bits_are_judged() {
    let run = |bits: [bool; 3]| {
        let mut d = D::new();
        for _ in 0..5 {
            d.cycle(true, false, false);
        }
        d.cycle(false, false, false); // Run-Test/Idle
        d.cycle(true, false, false); // Select-DR
        d.cycle(true, false, false); // Select-IR
        d.cycle(false, false, false); // Capture-IR
        d.cycle(false, bits[0], true); // -> Shift-IR; bit 0 is driven for the next edge
        d.cycle(false, bits[1], true);
        d.cycle(false, bits[2], true);
        d.cycle(false, false, true);
        d.cycle(true, false, true); // Exit1-IR
        d.rules()
    };
    assert!(run([true, false, false]).is_empty());
    assert!(run([true, false, true]).is_empty(), "the third bit is free");
    assert_eq!(run([false, false, false]), vec![Rule::IrCapture01], "bit 0 must be 1");
    assert_eq!(run([true, true, false]), vec![Rule::IrCapture01], "bit 1 must be 0");
}
