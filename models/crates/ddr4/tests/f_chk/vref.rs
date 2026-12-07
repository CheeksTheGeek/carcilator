// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK cases of the VrefDQ training rules (JESD79-4C §4.13, Tables 67-68): tVREFDQE, tVREFDQX, Vref_time and the
//! entry/value/exit sequence.

use crate::common::feat::*;
use crate::common::*;
use ddr4::{Density, Rule, Width};

fn ready() -> (Harness, u32, u64) {
    let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    let base = h.dev.mode_registers().op[6] & !0xff;
    let n = 150_000u64.div_ceil(h.tck);
    (h, base, n)
}

fn mr6(h: &mut Harness, op: u32) -> u64 {
    h.tick_ex(Cmd::Mrs { mr: 6, op }, Ex::default())
}

pub fn cases() -> Vec<FCase> {
    let mut v: Vec<FCase> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // The first command after the entry MRS (here the value MRS) waits tVREFDQE = 150 ns.
    case!(Rule::tVREFDQE, &[], |bad| {
        let (mut h, b, n) = ready();
        let c = mr6(&mut h, b | 1 << 7);
        h.at_cycle_x(
            c + n - bad as u64,
            Cmd::Mrs {
                mr: 6,
                op: b | 1 << 7 | 5,
            },
            Ex::default(),
        );
        h.des_x(10);
        h
    });
    // After the exit MRS only DES until tVREFDQX = 150 ns.
    case!(Rule::tVREFDQX, &[], |bad| {
        let (mut h, b, n) = ready();
        let c = mr6(&mut h, b | 1 << 7);
        h.until_x(c + n);
        let c1 = mr6(&mut h, b | 1 << 7 | 5);
        h.until_x(c1 + n);
        let x = mr6(&mut h, b);
        h.at_cycle_x(
            x + n - bad as u64,
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            },
            Ex::default(),
        );
        h.des_x(5);
        h
    });
    // Vref_time between the last value MRS and the exit MRS.
    case!(Rule::vref_time, &[], |bad| {
        let (mut h, b, n) = ready();
        let c = mr6(&mut h, b | 1 << 7);
        h.until_x(c + n);
        let c1 = mr6(&mut h, b | 1 << 7 | 5);
        h.at_cycle_x(
            c1 + n - bad as u64,
            Cmd::Mrs { mr: 6, op: b },
            Ex::default(),
        );
        h.des_x(n + 2);
        h
    });
    // MR6 A6 (range) must keep the range selected at entry.
    case!(Rule::vref_seq, &[], |bad| {
        let (mut h, b, n) = ready();
        let c = mr6(&mut h, b | 1 << 7 | 1 << 6);
        h.until_x(c + n);
        let r = if bad { 0 } else { 1 << 6 };
        mr6(&mut h, b | 1 << 7 | r | 7);
        h.des_x(5);
        h
    });
    v
}
