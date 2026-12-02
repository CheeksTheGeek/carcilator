// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CHK cases (see `chk.rs`): each returns a harness after a scenario that is `bad` (one step inside the limit) or exactly at the limit.

use crate::Case;
use crate::common::*;
use hbm2::{Mode, Options, Rule, Variant};

mod lb;
mod pin;
mod power;
mod protocol;
mod timing;

pub use lb::lb_cases;
pub use pin::pin_cases;
pub use power::power_cases;
pub use protocol::protocol_cases;
pub use timing::timing_cases;

/// A configured, initialized harness. `over`: defined-here timing overrides (ps / nCK as printed) that isolate a rule from the ones coupled to it.
pub fn mk(var: Variant, mode: Mode, org: &str, grade: &str, over: &[(&str, i64)], tweak: impl Fn(&mut MrSetup)) -> Harness {
    let h = mk_dirty(var, mode, org, grade, over, tweak);
    h.assert_clean();
    h
}

/// Like `mk` without the assertion that the initialization is clean (the case checks a violation of the MRS sequence itself).
pub fn mk_dirty(var: Variant, mode: Mode, org: &str, grade: &str, over: &[(&str, i64)], tweak: impl Fn(&mut MrSetup)) -> Harness {
    let mut o = Options::fast_init(2_000_000, 2_000_000);
    o.overrides = over.iter().map(|(n, v)| (n.to_string(), *v)).collect();
    let cfg = hbm2::Config::new(var, mode, org, grade, 0, o).unwrap();
    let mut h = Harness::new(cfg);
    let mut s = MrSetup::for_bin(&h.cfg);
    s.bl4 = mode == Mode::PseudoChannel;
    tweak(&mut s);
    h.init(&s);
    h
}

fn with_trc<'a>(over: &[(&'a str, i64)]) -> Vec<(&'a str, i64)> {
    let mut o = over.to_vec();
    if !o.iter().any(|(n, _)| *n == "tRC") {
        o.push(("tRC", 20_000));
    }
    o
}

/// Pseudo channel mode, 4 Gb, 2.0 Gbps/pin (tCK 1 ns), tRC lowered so that it does not shadow tRAS + tRP, bank groups on, BL4.
pub fn pc(over: &[(&str, i64)]) -> Harness {
    mk(Variant::Hbm2, Mode::PseudoChannel, "4Gb", "2.0G", &with_trc(over), |_| {})
}

pub fn legacy(over: &[(&str, i64)], bl4: bool) -> Harness {
    mk(Variant::Hbm2, Mode::Legacy, "4Gb", "1.6G", &with_trc(over), move |s| {
        s.bl4 = bl4;
        s.bg = !bl4;
    })
}

/// `limit - bad` clocks after `from`.
pub fn at(from: u64, limit: i64, bad: bool) -> u64 {
    (from as i64 + limit - bad as i64) as u64
}

pub fn wdata(h: &Harness) -> WData {
    let l = lanes(&h.cfg);
    let bl = if h.cfg.mode == Mode::Legacy { h.ch.mode_registers().bl() as usize } else { 4 };
    WData { beats: (0..bl).map(|i| (0..l).map(|j| (0x10 * (i + 1) + j) as u8).collect()).collect(), ..Default::default() }
}

/// Positions below 1000 are relative to the end of the initialization.
pub fn rel(h: &Harness, x: u64) -> u64 {
    if x < 1000 { h.base + x } else { x }
}

/// ACT whose second cycle is cycle `x`.
pub fn act_at(h: &mut Harness, x: u64, pc: usize, bank: u32, row: u32) -> u64 {
    let x = rel(h, x);
    h.until(x - 1);
    let n = h.act(pc, bank, row);
    assert_eq!(n, x);
    n
}

pub fn rd_at(h: &mut Harness, x: u64, pc: usize, bank: u32) -> u64 {
    let x = rel(h, x);
    h.until(x);
    h.rd(pc, bank, 1, false)
}

pub fn wr_at(h: &mut Harness, x: u64, pc: usize, bank: u32) -> u64 {
    let x = rel(h, x);
    h.until(x);
    let d = wdata(h);
    h.wr(pc, bank, 1, false, &d)
}

pub fn row_at(h: &mut Harness, x: u64, f: impl FnOnce(&mut Harness) -> u64) -> u64 {
    let x = rel(h, x);
    h.until(x);
    f(h)
}

/// Wait for the in-flight data and the write recovery of everything issued so far (used at the end of positive cases so that late violations show).
pub fn settle(h: &mut Harness, cycles: u64) {
    h.nops(cycles);
}

pub fn boxed(f: impl Fn(bool) -> Harness + 'static) -> Box<dyn Fn(bool) -> Harness> {
    Box::new(f)
}

pub fn case(rule: Rule, f: impl Fn(bool) -> Harness + 'static) -> Case {
    (rule, &[], boxed(f))
}

pub fn case_s(rule: Rule, shadows: &'static [Rule], f: impl Fn(bool) -> Harness + 'static) -> Case {
    (rule, shadows, boxed(f))
}
