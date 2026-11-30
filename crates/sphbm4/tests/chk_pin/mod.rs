// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin-level negative / at-limit cases of the rules that act on the external clocks, reset and the test port rather than on the
//! decoded command stream (WCK, power-up, IEEE 1500, self-refresh WCK restart). Each case is `(rule, name, also, scenario)`: the
//! one-step-short run must report `rule` plus exactly the rules in `also` (a physical coupling, explained at the case), the
//! at-limit run must report nothing.
#![allow(dead_code)]

use super::common::*;
use sphbm4::host::{Host, R_PDE};
use sphbm4::ieee1500::instr;
use sphbm4::{Bits, Config, Die, Height, InitLimits, Options, Quad, Rule};

pub type PinCase = (Rule, &'static str, Vec<Rule>, Box<dyn Fn(bool) -> Env>);

fn fresh(cfg: &Config, opts: &Options) -> (Quad, Host, InitLimits) {
    (Quad::new(cfg, opts), Host::new(cfg), InitLimits::new(cfg, opts))
}

fn env(q: Quad, h: Host, cfg: &Config) -> Env {
    Env { q, h, lat: Host::default_lat(cfg), next: 0 }
}

/// RESET_n low for `low_fs` from t = 0 (WCK static), then released: tINIT1 (first release).
fn power_up_for(low_fs: u64) -> Env {
    let cfg = default_cfg();
    let (mut q, mut h, il) = fresh(&cfg, &fast_opts());
    let _ = il;
    h.power_up(&mut q, low_fs);
    env(q, h, &cfg)
}

/// Bring up normally, stop WCK, hold it static for 20 ns, then RESET_n LOW for `low_fs`: tPW_RESET.
fn reset_again(low_fs: u64) -> Env {
    let mut e = Env::new();
    e.q.drain_violations();
    e.h.stop_wck(&mut e.q);
    let t_low = e.h.t + 20_000_000;
    e.h.pins.reset_n = Bits::known(0);
    e.h.t = t_low;
    e.q.eval(e.h.t, &e.h.pins);
    e.h.t = t_low + low_fs;
    e.h.pins.reset_n = Bits::known(1);
    e.q.eval(e.h.t, &e.h.pins);
    e
}

/// WCK toggles from 1 ns after RESET_n HIGH; it is stopped `static_fs` before the next RESET_n rising edge: tINIT2.
fn wck_static_before_reset(static_fs: u64) -> Env {
    let cfg = default_cfg();
    let opts = fast_opts();
    let (mut q, mut h, il) = fresh(&cfg, &opts);
    let low = il.tinit1_fs.max(il.tpw_reset_fs) + 1_000;
    h.power_up(&mut q, low);
    // run WCK for 20 ns, stop it (static t LOW / c HIGH) and release the next reset `static_fs` later
    let stop_at = h.t + 1_000_000 + 20_000_000;
    h.run_until(&mut q, stop_at);
    // end on a full period: the last edge must be the falling one
    while h.ui % 2 == 1 {
        let nt = h.t + h.ui_fs;
        h.run_until(&mut q, nt);
    }
    h.stop_wck(&mut q);
    q.drain_violations();
    let t_stop = h.t;
    // RESET_n LOW for tPW_RESET starting right away, WCK stays static
    h.pins.reset_n = Bits::known(0);
    h.t = t_stop + 1_000;
    q.eval(h.t, &h.pins);
    let t_rel = (t_stop + 1_000 + il.tpw_reset_fs).max(t_stop + static_fs);
    h.t = t_rel;
    h.pins.reset_n = Bits::known(1);
    q.eval(h.t, &h.pins);
    env(q, h, &cfg)
}

/// WRST_n goes HIGH `after_fs` after RESET_n HIGH: tINIT3.
fn wrst_after_reset(after_fs: u64) -> Env {
    let cfg = default_cfg();
    let opts = fast_opts();
    let (mut q, mut h, il) = fresh(&cfg, &opts);
    let low = il.tinit1_fs.max(il.tpw_reset_fs) + 1_000;
    h.power_up(&mut q, low);
    h.zero_until = h.arm_frame();
    h.p1500_t = low + after_fs;
    h.wrst_set(&mut q, true, 0);
    env(q, h, &cfg)
}

fn wck_cfg(period_fs: u64, bin: usize) -> Config {
    Config::at_period(bin, period_fs, Height::H8, Die::Gb32)
}

/// A device brought up at `cfg`, then WCK edges follow the pattern (high fs, low fs) from the next UI for 64 UIs.
fn wck_pattern(cfg: Config, hi: u64, lo: u64) -> Env {
    let opts = fast_opts();
    let mut q = Quad::new(&cfg, &opts);
    let mut h = Host::new(&cfg);
    let il = InitLimits::new(&cfg, &opts);
    h.power_up(&mut q, il.tinit1_fs.max(il.tpw_reset_fs) + 1_000);
    let lat = Host::default_lat(&cfg);
    let next = h.bring_up(&mut q, lat, &[]);
    let mut e = Env { q, h, lat, next };
    e.settle();
    e.q.drain_violations();
    let from = (e.h.ui + 8) & !1;
    e.h.wck_pattern = Some((from, hi, lo));
    let t = e.next + 64;
    e.run_to(t);
    e
}

fn x_on_wck(at: bool) -> Env {
    let mut e = Env::new();
    e.q.drain_violations();
    if !at {
        // WCK_t unknown in the middle of a UI
        let t = e.h.t + 1;
        e.h.pins.wck_t = Bits::x(1);
        e.q.eval(t, &e.h.pins);
        e.h.t = t;
    }
    e.q.eval(e.h.t + 2, &e.h.pins);
    e
}


/// Power up, schedule the frames relative to the arming frame, run `run` ticks past it.
fn boot(zero_off: i64, run: u64, f: impl FnOnce(&mut Host, u64)) -> Env {
    let cfg = default_cfg();
    let opts = fast_opts();
    let (mut q, mut h, il) = fresh(&cfg, &opts);
    h.power_up(&mut q, il.tinit1_fs.max(il.tpw_reset_fs) + 1_000);
    let arm = h.arm_frame();
    h.zero_until = (arm as i64 + zero_off) as u64;
    f(&mut h, arm);
    h.run_to_tick(&mut q, arm + run);
    env(q, h, &cfg)
}

fn tinit5_ticks() -> u64 {
    let cfg = default_cfg();
    (200_000_000u64).div_ceil(cfg.tick_fs())
}

fn pattern_cfg(per: u64) -> Config {
    wck_cfg(per, 2)
}

pub fn pin_cases() -> Vec<PinCase> {
    let mut v: Vec<PinCase> = Vec::new();
    let il = InitLimits::new(&default_cfg(), &fast_opts());
    // ---------------------------------------------------------------- power-up
    v.push((Rule::tINIT1, "RESET_n LOW at power-up", vec![], Box::new(move |at| power_up_for(il.tinit1_fs - if at { 0 } else { 1 }))));
    v.push((Rule::tPW_RESET, "RESET_n LOW after power-up", vec![], Box::new(move |at| reset_again(il.tpw_reset_fs - if at { 0 } else { 1 }))));
    v.push((Rule::tINIT2, "WCK static before RESET_n HIGH", vec![], Box::new(move |at| wck_static_before_reset(il.tinit2_fs - if at { 0 } else { 1 }))));
    v.push((Rule::tINIT3, "WRST_n HIGH after RESET_n HIGH", vec![], Box::new(move |at| wrst_after_reset(il.tinit3_fs - if at { 0 } else { 1 }))));
    // ---------------------------------------------------------------- WCK
    v.push((Rule::tWCK, "WCK period (minimum)", vec![], Box::new(|at| {
        let cfg = wck_cfg(62_500, 2);
        let per = 62_500 - if at { 0 } else { 1 };
        wck_pattern(cfg, per / 2, per - per / 2)
    })));
    v.push((Rule::X_clock, "WCK unknown", vec![], Box::new(x_on_wck)));
    v.push((Rule::tINIT10, "CA frames before tINIT10 of WCK toggling", vec![], Box::new(|at| boot(if at { 0 } else { -2 }, 60, |_, _| {}))));
    v.push((Rule::tINIT4, "R[3:0] HIGH before tINIT4", vec![], Box::new(|at| {
        boot(0, 100, |h, arm| {
            let pdx = arm + if at { 20 } else { 18 };
            h.idle_from_all(pdx, sphbm4::cmd::R_RNOP);
        })
    })));
    v.push((Rule::tINIT7, "first frames after arming carry PDE", vec![], Box::new(|at| {
        boot(0, 60, |h, arm| {
            // a non-PDE frame on channel 0 at tick arm + 4 (at the limit) or arm + 3 (one tick short)
            h.raw(0, arm + if at { 4 } else { 3 }, 0, 0);
        })
    })));
    v.push((Rule::tINIT5, "first MRS after power-down exit", vec![], Box::new(|at| {
        let lat = Host::default_lat(&default_cfg());
        boot(0, 20 + tinit5_ticks() + 40, move |h, arm| {
            let pdx = arm + 20;
            h.idle_from_all(pdx, sphbm4::cmd::R_RNOP);
            let t = pdx + tinit5_ticks() - if at { 0 } else { 2 };
            h.col(0, t, sphbm4::cmd::ColCmd::Mrs { ma: 1, op: lat.wl as u8 });
        })
    })));
    // tWCK maximum: the configured period is the maximum itself (250 ps, 4 GHz)
    v.push((Rule::tWCK, "WCK period (maximum)", vec![], Box::new(|at| {
        let per = 250_000 + if at { 0 } else { 1 };
        wck_pattern(wck_cfg(250_000, 0), 125_000, per - 125_000)
    })));
    // tWCKH / tWCKL: high + low = period, so one pulse out of range is always the other pulse out of range on the opposite side: the
    // violation of a pulse is reported on both rules (note 42 gives the same limits to both).
    v.push((Rule::tWCKH, "WCK high pulse (minimum)", vec![Rule::tWCKL], Box::new(|at| {
        let hi = 29_375 - if at { 0 } else { 1 };
        wck_pattern(pattern_cfg(62_500), hi, 62_500 - hi)
    })));
    v.push((Rule::tWCKH, "WCK high pulse (maximum)", vec![Rule::tWCKL], Box::new(|at| {
        let hi = 33_125 + if at { 0 } else { 1 };
        wck_pattern(pattern_cfg(62_500), hi, 62_500 - hi)
    })));
    v.push((Rule::tWCKL, "WCK low pulse (minimum)", vec![Rule::tWCKH], Box::new(|at| {
        let lo = 29_375 - if at { 0 } else { 1 };
        wck_pattern(pattern_cfg(62_500), 62_500 - lo, lo)
    })));
    v.push((Rule::tWCKL, "WCK low pulse (maximum)", vec![Rule::tWCKH], Box::new(|at| {
        let lo = 33_125 + if at { 0 } else { 1 };
        wck_pattern(pattern_cfg(62_500), 62_500 - lo, lo)
    })));
    let _ = (R_PDE, instr::BYPASS);
    v
}
