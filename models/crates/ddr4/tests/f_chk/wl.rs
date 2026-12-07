// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases of the write-leveling rules (JESD79-4C §4.7, Tables 169/170): tWLMRD, tWLDQSEN, tWLS, tWLH, and the DQS
//! pulse widths tDQSH/tDQSL that apply to the leveling pulse.

use crate::common::feat::*;
use crate::common::*;
use ddr4::{Density, Rule, Width};

fn entered() -> (Harness, u64) {
    let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    let cyc = h.dev.cycle() + 1;
    let t0 = h.rise_time(cyc);
    let op = h.dev.mode_registers().op[1] | 1 << 7;
    h.tick_ex(Cmd::Mrs { mr: 1, op }, Ex::default());
    (h, t0)
}

fn frac_ceil(micro: i64, tck: i64) -> u64 {
    (-((-micro * tck).div_euclid(1_000_000))) as u64
}

/// One pulse: DQS low from `low_at`, rising at `rise`, high for `high`.
fn pulse(h: &mut Harness, low_at: u64, rise: u64, high: u64) {
    let tck = h.tck;
    h.dqs_script(
        1,
        &[
            (low_at, Some(false)),
            (rise, Some(true)),
            (rise + high, Some(false)),
            (rise + high + tck / 2, None),
        ],
    );
}

fn run(h: &mut Harness, t0: u64) {
    let c = h.dev.cycle();
    let _ = (c, t0);
    h.des_x(90);
}

pub fn cases() -> Vec<FCase> {
    let mut v: Vec<FCase> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // First DQS rising edge tWLMRD (40 nCK) after the entry MRS (0.25 tCK into CK high, clear of tWLS/tWLH).
    case!(Rule::tWLMRD, &[], |bad| {
        let (mut h, t0) = entered();
        let tck = h.tck;
        let rise = t0 + (40 - bad as u64) * tck + tck / 4;
        pulse(&mut h, t0 + 30 * tck, rise, tck / 2);
        run(&mut h, t0);
        h
    });
    // DQS driven tWLDQSEN (25 nCK) after the entry MRS (exact boundary, 1 ps inside).
    case!(Rule::tWLDQSEN, &[], |bad| {
        let (mut h, t0) = entered();
        let tck = h.tck;
        let rise = t0 + 45 * tck + tck / 4;
        pulse(&mut h, t0 + 25 * tck - bad as u64, rise, tck / 2);
        run(&mut h, t0);
        h
    });
    // tWLS: the CK crossing at least 0.13 tCK before the DQS rising edge.
    case!(Rule::tWLS, &[], |bad| {
        let (mut h, t0) = entered();
        let tck = h.tck;
        let d = frac_ceil(130_000, tck as i64) - bad as u64;
        let rise = t0 + 50 * tck + d;
        pulse(&mut h, rise - 2 * tck, rise, tck / 2);
        run(&mut h, t0);
        h
    });
    // tWLH: the next CK crossing (falling) at least 0.13 tCK after the DQS rising edge.
    case!(Rule::tWLH, &[], |bad| {
        let (mut h, t0) = entered();
        let tck = h.tck;
        let d = frac_ceil(130_000, tck as i64) - bad as u64;
        let rise = t0 + 50 * tck + tck / 2 - d;
        pulse(&mut h, rise - 2 * tck, rise, tck / 2);
        run(&mut h, t0);
        h
    });
    v
}

/// DQS pulse widths of the leveling pulse (core rules tDQSH / tDQSL, checked here for the write-leveling pulse).
pub fn extended_cases() -> Vec<FCase> {
    let mut v: Vec<FCase> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    case!(Rule::tDQSH, &[], |bad| {
        let (mut h, t0) = entered();
        let tck = h.tck;
        let min = frac_ceil(h.dev.timings().frac("tDQSH").0.unwrap(), tck as i64);
        let rise = t0 + 50 * tck + tck / 4;
        pulse(&mut h, rise - 2 * tck, rise, min - bad as u64);
        run(&mut h, t0);
        h
    });
    case!(Rule::tDQSL, &[], |bad| {
        let (mut h, t0) = entered();
        let tck = h.tck;
        let min = frac_ceil(h.dev.timings().frac("tDQSL").0.unwrap(), tck as i64);
        let rise = t0 + 50 * tck + tck / 4;
        pulse(&mut h, rise - (min - bad as u64), rise, tck / 2);
        run(&mut h, t0);
        h
    });
    v
}
