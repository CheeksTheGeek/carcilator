// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Boundary pairs for feature limits that the mutation run (docs/ref/ddr4/mutation-report.md) found unpinned by
//! `f_chk.rs`: the VrefDQ 150 ns limits to the picosecond. At tCK = 625 ps, 150 ns is 240 clocks exactly, so the
//! positive sits exactly on the limit and the negative moves the last clock edge by one ps.

mod common;
use common::feat::*;
use common::*;
use ddr4::{Density, Rule, Width};

const N150: u64 = 240;

fn ready() -> (Harness, u32) {
    let mut h = Harness::with_features_at(Width::X8, Density::Gb8, "DDR4-3200AA", 625);
    h.init(&MrSetup::default());
    assert_eq!(h.tck * N150, 150_000);
    let base = h.dev.mode_registers().op[6] & !0xff;
    (h, base)
}

fn mr6(h: &mut Harness, op: u32) -> u64 {
    h.tick_ex(Cmd::Mrs { mr: 6, op }, Ex::default())
}

/// The next command is at cycle `cycle`, its clock edge `delta` ps off the lattice (`delta` = -1 when `bad`).
fn shift_to(h: &mut Harness, cycle: u64, bad: bool) {
    h.until_x(cycle - 1);
    if bad {
        h.shape_override = Some((h.tck - 1, h.tck / 2));
    }
    h.tick_ex(Cmd::Des, Ex::default());
}

fn cases() -> Vec<FCase> {
    let mut v: Vec<FCase> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    case!(Rule::tVREFDQE, &[], |bad| {
        let (mut h, b) = ready();
        let c = mr6(&mut h, b | 1 << 7);
        shift_to(&mut h, c + N150, bad);
        mr6(&mut h, b | 1 << 7 | 5);
        h.des_x(10);
        h
    });
    case!(Rule::tVREFDQX, &[], |bad| {
        let (mut h, b) = ready();
        let c = mr6(&mut h, b | 1 << 7);
        h.until_x(c + N150);
        let c1 = mr6(&mut h, b | 1 << 7 | 5);
        h.until_x(c1 + N150);
        let x = mr6(&mut h, b);
        shift_to(&mut h, x + N150, bad);
        h.tick_ex(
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
    case!(Rule::vref_time, &[], |bad| {
        let (mut h, b) = ready();
        let c = mr6(&mut h, b | 1 << 7);
        h.until_x(c + N150);
        let c1 = mr6(&mut h, b | 1 << 7 | 5);
        shift_to(&mut h, c1 + N150, bad);
        mr6(&mut h, b);
        h.des_x(N150 + 2);
        h
    });
    v
}

#[test]
fn vrefdq_150ns_limits_to_the_ps() {
    run_fchk(&cases());
}

#[test]
fn vrefdq_150ns_limits_to_the_ps_under_eval_stress() {
    set_stress(true);
    run_fchk(&cases());
    set_stress(false);
}
