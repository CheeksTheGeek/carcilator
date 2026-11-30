// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Initialization and reset (3.3.1 Table 11, 3.3.2 Table 12). The waits of tINIT1 / tINIT3 / tINIT4 / tPW_RESET are divided by
//! 1000 for simulation speed (`Options::init_div`, defined here); the limits below are the Table 11 / 12 values divided likewise.
use super::*;
use ddr5::command::{self as c, mpc};
use ddr5::{Options, Violation};

const DIV: i64 = 1000;

/// All durations in ps. `*_ps` are the values handed to the device; the case moves exactly one of them by one unit.
#[derive(Clone, Copy)]
struct P {
    low: i64,      // RESET_n low
    cs_before: i64, // CS_n low before RESET_n rises
    cs_after: i64, // CS_n low after RESET_n rises
    cmd_gap: i64,  // CS_n high (exit) to the first command, in ps
}

fn limits(tck: i64, b: &Bench) -> P {
    let n5 = b.dev.nck("tINIT5");
    let tx = b.dev.nck("tXPR");
    P { low: 200_000_000 / DIV, cs_before: 10_000, cs_after: 4_000_000_000 / DIV, cmd_gap: 2_000_000 / DIV + (n5 + tx) * tck }
}

fn run(p: P, tck_of: &Bench) -> Vec<Violation> {
    let _ = tck_of;
    let mut b = Bench::with_options(x8(), Options { init_div: DIV, ..Options::default() });
    let tck = b.tck;
    // work backwards from a command edge on the clock grid
    let m = (p.low + p.cs_after + p.cmd_gap) / tck + 30;
    let t_cmd = b.rise(m);
    let t_cs_exit = t_cmd - p.cmd_gap;
    let t_rise = t_cs_exit - p.cs_after;
    let t_fall = t_rise - p.low;
    b.pins.cs_n = ddr5::Bits::known(1);
    b.pins.reset_n = ddr5::Bits::known(1);
    b.reset_at(t_fall, false);
    b.cs_at(t_rise - p.cs_before, true);
    b.reset_at(t_rise, true);
    b.cs_at(t_cs_exit, false);
    b.run_until(b.rise(m - 4));
    b.cyc = m - 3;
    b.multi(c::enc_mpc(mpc::START_OSC), 4);
    b.idle(10);
    b.run_until(b.rise(b.cyc));
    b.dev.take_violations()
}

pub fn cases() -> Cases {
    let mut v: Cases = vec![];
    let probe = Bench::new(x8());
    let tck = probe.tck;
    let base = limits(tck, &probe);
    case!(v, "tINIT1", [Rule::tINIT1], |bad| {
        let b = Bench::new(x8());
        run(P { low: base.low - bad, ..base }, &b)
    });
    case!(v, "tINIT2", [Rule::tINIT2], |bad| {
        let b = Bench::new(x8());
        run(P { cs_before: base.cs_before - bad, ..base }, &b)
    });
    case!(v, "tINIT3", [Rule::tINIT3], |bad| {
        let b = Bench::new(x8());
        run(P { cs_after: base.cs_after - bad, ..base }, &b)
    });
    // the command-side limits are on the clock grid: one nCK early
    case!(v, "tINIT4", [Rule::tINIT4, Rule::tINIT5, Rule::tXPR], |bad| {
        let b = Bench::new(x8());
        // the first command at Te - 1 nCK is also inside the tINIT5 NOPs and the tXPR timer that follow Te
        let q = limits(tck, &b);
        run(P { cmd_gap: if bad == 1 { 2_000_000 / DIV - tck } else { q.cmd_gap }, ..q }, &b)
    });
    case!(v, "tINIT5", [Rule::tINIT5, Rule::tXPR], |bad| {
        let b = Bench::new(x8());
        let n5 = b.dev.nck("tINIT5");
        let tx = b.dev.nck("tXPR");
        // first command inside the tINIT5 NOPs: the tXPR timer has not started either
        run(P { cmd_gap: 2_000_000 / DIV + (n5 + tx) * tck - bad * (tx + 1) * tck, ..base }, &b)
    });
    // the same limits at 1 ps / exactly tINIT5 resolution (RESET and CS_n edges are not on the clock grid, the command is)
    case!(v, "tINIT4 (1 ps)", [Rule::tINIT4, Rule::tINIT5, Rule::tXPR], |bad| {
        let b = Bench::new(x8());
        let q = limits(tck, &b);
        run(P { cmd_gap: if bad == 1 { 2_000_000 / DIV - 1 } else { q.cmd_gap }, ..q }, &b)
    });
    case!(v, "tINIT5 (at limit, tXPR owed)", [Rule::tXPR], |bad| {
        let b = Bench::new(x8());
        let n5 = b.dev.nck("tINIT5");
        let q = limits(tck, &b);
        run(P { cmd_gap: if bad == 1 { 2_000_000 / DIV + n5 * tck } else { q.cmd_gap }, ..q }, &b)
    });
    case!(v, "tXPR", [Rule::tXPR], |bad| {
        let b = Bench::new(x8());
        run(P { cmd_gap: base.cmd_gap - bad * tck, ..base }, &b)
    });
    case!(v, "tPW_RESET", [Rule::tPW_RESET], |bad| {
        // a complete good initialization, then a second reset pulse
        let mut b = ready(x8());
        b.cycle(false, Some(c::enc_nop()));
        let t0 = b.rise(b.cyc + 60);
        b.cs_at(t0 - 20_000, true);
        b.reset_at(t0, false);
        let lim = 1_000_000 / DIV;
        b.reset_at(t0 + lim - bad, true);
        b.run_until(t0 + lim + 20_000);
        b.dev.take_violations()
    });
    v
}
