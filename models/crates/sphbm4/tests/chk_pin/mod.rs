// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pin-level negative / at-limit cases of the rules that act on the external clocks, reset and the test port rather than on the
//! decoded command stream (WCK, power-up, IEEE 1500, self-refresh WCK restart). Each case is `(rule, name, also, scenario)`: the
//! one-step-short run must report `rule` plus exactly the rules in `also` (a physical coupling, explained at the case), the
//! at-limit run must report nothing.
#![allow(dead_code)]

use super::common::*;
use sphbm4::host::{Host, R_PDE};
use sphbm4::ieee1500::{Port, Wrapped, instr};
use sphbm4::{Bits, Config, Die, Height, InitLimits, Options, Quad, Rule};

/// What a case observed: the distinct rules reported in order, and their first texts.
pub struct Outcome {
    pub rules: Vec<Rule>,
    pub texts: Vec<String>,
}

impl From<Env> for Outcome {
    fn from(e: Env) -> Outcome {
        Outcome { rules: e.rules(), texts: e.texts() }
    }
}

pub type PinCase = (Rule, &'static str, Vec<Rule>, Box<dyn Fn(bool) -> Outcome>);

fn pc(f: impl Fn(bool) -> Env + 'static) -> Box<dyn Fn(bool) -> Outcome> {
    Box::new(move |at| f(at).into())
}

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

/// A wrapped device that only records what the port reports (the port's own timing rules, away from the CA path).
#[derive(Default)]
struct Mock {
    rules: Vec<Rule>,
    texts: Vec<String>,
}

impl Wrapped for Mock {
    fn channels(&self) -> [u8; 4] {
        [0, 1, 2, 3]
    }
    fn capture(&mut self, _instr: u8, _k: usize) -> Vec<bool> {
        vec![false; 160]
    }
    fn update(&mut self, _instr: u8, _k: usize, _bits: &[bool]) {}
    fn report(&mut self, rule: Rule, detail: String) {
        if !self.rules.contains(&rule) {
            self.rules.push(rule);
        }
        self.texts.push(format!("{rule:?}: {detail}"));
    }
}

/// Port-level driver: cycles of 25 ns low + 25 ns high, as the host's defaults.
struct PortDrv {
    port: Port,
    dev: Mock,
    t: u64,
}

impl PortDrv {
    const HALF: u64 = 25_000_000;
    fn new() -> PortDrv {
        let mut d = PortDrv { port: Port::new(), dev: Mock::default(), t: 1_000_000 };
        d.eval(false, false, false, false, false, false);
        d
    }
    fn eval(&mut self, wrck: bool, sel: bool, cap: bool, shift: bool, upd: bool, wsi: bool) {
        let wrst = self.t >= 1_000_000_000;
        let (t, dev) = (self.t, &mut self.dev);
        self.port.eval(t, Some(wrck), Some(wrst), Some(wsi), Some(sel), Some(cap), Some(shift), Some(upd), dev);
    }
    fn cycle(&mut self, sel: bool, cap: bool, shift: bool, upd: bool, wsi: bool) {
        self.eval(false, sel, cap, shift, false, wsi);
        self.t += Self::HALF;
        self.eval(true, sel, cap, shift, false, wsi);
        self.t += Self::HALF;
        self.eval(false, sel, cap, shift, upd, wsi);
    }
    fn wir(&mut self, instr: u8) {
        let wir: u16 = (0x3F << 8) | instr as u16;
        self.cycle(true, false, false, false, false);
        for i in 0..14 {
            self.cycle(true, false, true, i == 13, (wir >> i) & 1 == 1);
        }
        self.cycle(true, false, false, false, false);
        self.cycle(false, false, false, false, false);
    }
    fn wdr_bit(&mut self, b: bool) {
        self.cycle(false, false, true, true, b);
        self.cycle(false, false, false, false, false);
    }
}

/// HBM_RESET asserted for `dur_fs` between the two TAP updates.
fn tres(dur_fs: u64) -> Outcome {
    let mut d = PortDrv::new();
    d.t = 2_000_000_000; // WRST_n HIGH from 1 us on
    d.eval(false, false, false, false, false, false);
    d.t += 200_000_000;
    d.wir(instr::HBM_RESET);
    d.wdr_bit(true);
    // the update edges are the falling WRCK edges of the two shift cycles: 2 cycles (100 ns) apart without a pause
    let u1 = d.t - 2 * 2 * PortDrv::HALF + 2 * PortDrv::HALF; // falling edge of the shift cycle: one cycle before the end of wdr_bit
    let _ = u1;
    d.t += dur_fs.saturating_sub(100_000_000);
    d.wdr_bit(false);
    Outcome { rules: d.dev.rules, texts: d.dev.texts }
}

/// Self refresh with WCK stopped and restarted; the exit frame is `exit_frames` frames after the restart: tCKSRX.
fn wck_restart_exit(exit_frames: u64) -> Env {
    let mut e = Env::new();
    let l = e.lim();
    let s = e.next + 4;
    for ch in 0..4 {
        e.sre(ch, s);
    }
    e.run_to(s + l.tcksr + 8);
    let restart_tick = e.next;
    e.q.drain_violations();
    e.h.stop_wck(&mut e.q);
    let t_new = e.h.t + 100_000_000;
    e.h.start_wck(t_new);
    e.h.tick0 = restart_tick;
    let x = restart_tick + exit_frames;
    for ch in 0..4 {
        e.pdx(ch, x);
    }
    e.next = x + 8;
    e.settle();
    e
}

/// A device with WRST_n released (after tINIT3), ready for IEEE 1500 sequences.
fn port_env() -> Env {
    let mut e = Env::new();
    e.q.drain_violations();
    e.h.p1500_t = e.h.t + 5_000_000_000;
    e.h.wrst_high(&mut e.q);
    e
}

/// WRCK high / low phase of the cycles driven from now on.
fn port_wave(hi: u64, lo: u64) -> Env {
    let mut e = port_env();
    e.h.t1500_hi = Some(hi);
    e.h.t1500_lo = Some(lo);
    e.h.wir_load(0x01, instr::DEVICE_ID);
    e.h.finish_1500(&mut e.q);
    e
}

fn hbm_reset_pulse_old(extra: u64) -> Env {
    let cfg = default_cfg();
    let (mut q, mut h, il) = fresh(&cfg, &fast_opts());
    h.power_up(&mut q, il.tinit1_fs.max(il.tpw_reset_fs) + 1_000);
    let mut e = env(q, h, &cfg);
    e.h.p1500_t = e.h.t + 5_000_000_000;
    e.h.wrst_high(&mut e.q);
    e.h.wir_load(0x01, instr::HBM_RESET);
    e.h.wdr_op(false, 1, Some(&[true]), true);
    e.h.p1500_t += extra;
    e.h.wdr_op(false, 1, Some(&[false]), true);
    e.h.finish_1500(&mut e.q);
    e
}

/// MODE_REGISTER_DUMP_SET captured `gap_fs` after the decode of an MRS.
fn mrs_dump(gap_delta: i64) -> Env {
    let mut e = port_env();
    let ch0 = e.q.cfg().channels()[0];
    e.h.wir_load(ch0, instr::MODE_REGISTER_DUMP_SET);
    e.h.finish_1500(&mut e.q);
    e.q.drain_violations();
    // 4000 ticks (1 us) after the current time
    let now_tick = (e.h.t - e.h.first_edge_t) / (8 * e.h.ui_fs) + e.h.tick0;
    let t = r2(now_tick + 4000);
    let lat = e.lat;
    // find the decode time of the MRS in a throw-away copy
    let mut probe = e.clone();
    probe.mrs(0, t, 9, 0x01);
    probe.run_to(t + 64);
    let m = probe.q.channel(0).last_mrs_fs().expect("MRS decoded");
    let tmod_fs = e.lim().tmod * e.q.cfg().tick_fs();
    e.mrs(0, t, 9, 0x01);
    let lo = e.h.t1500_lo.unwrap_or(e.h.t1500_half);
    // the capture edge is the rising WRCK edge `lo` after the cycle starts
    let start = (m + tmod_fs) as i64 + gap_delta - lo as i64;
    e.h.p1500_t = start as u64;
    e.h.wdr_op(true, 4, None, false);
    e.h.finish_1500(&mut e.q);
    let _ = lat;
    e
}

pub fn pin_cases() -> Vec<PinCase> {
    let mut v: Vec<PinCase> = Vec::new();
    let il = InitLimits::new(&default_cfg(), &fast_opts());
    // ---------------------------------------------------------------- power-up
    v.push((Rule::tINIT1, "RESET_n LOW at power-up", vec![], pc(move |at| power_up_for(il.tinit1_fs - if at { 0 } else { 1 }))));
    v.push((Rule::tPW_RESET, "RESET_n LOW after power-up", vec![], pc(move |at| reset_again(il.tpw_reset_fs - if at { 0 } else { 1 }))));
    v.push((Rule::tINIT2, "WCK static before RESET_n HIGH", vec![], pc(move |at| wck_static_before_reset(il.tinit2_fs - if at { 0 } else { 1 }))));
    v.push((Rule::tINIT3, "WRST_n HIGH after RESET_n HIGH", vec![], pc(move |at| wrst_after_reset(il.tinit3_fs - if at { 0 } else { 1 }))));
    // ---------------------------------------------------------------- WCK
    v.push((Rule::tWCK, "WCK period (minimum)", vec![], pc(|at| {
        let cfg = wck_cfg(62_500, 2);
        let per = 62_500 - if at { 0 } else { 1 };
        wck_pattern(cfg, per / 2, per - per / 2)
    })));
    v.push((Rule::X_clock, "WCK unknown", vec![], pc(x_on_wck)));
    v.push((Rule::tINIT10, "CA frames before tINIT10 of WCK toggling", vec![], pc(|at| boot(if at { 0 } else { -2 }, 60, |_, _| {}))));
    v.push((Rule::tINIT4, "R[3:0] HIGH before tINIT4", vec![], pc(|at| {
        boot(0, 100, |h, arm| {
            let pdx = arm + if at { 20 } else { 18 };
            h.idle_from_all(pdx, sphbm4::cmd::R_RNOP);
        })
    })));
    v.push((Rule::tINIT7, "first frames after arming carry PDE", vec![], pc(|at| {
        boot(0, 60, |h, arm| {
            // a non-PDE frame on channel 0 at tick arm + 4 (at the limit) or arm + 3 (one tick short)
            h.raw(0, arm + if at { 4 } else { 3 }, 0, 0);
        })
    })));
    v.push((Rule::tINIT5, "first MRS after power-down exit", vec![], pc(|at| {
        let lat = Host::default_lat(&default_cfg());
        boot(0, 20 + tinit5_ticks() + 40, move |h, arm| {
            let pdx = arm + 20;
            h.idle_from_all(pdx, sphbm4::cmd::R_RNOP);
            let t = pdx + tinit5_ticks() - if at { 0 } else { 2 };
            h.col(0, t, sphbm4::cmd::ColCmd::Mrs { ma: 1, op: lat.wl as u8 });
        })
    })));
    // tWCK maximum: the configured period is the maximum itself (250 ps, 4 GHz)
    v.push((Rule::tWCK, "WCK period (maximum)", vec![], pc(|at| {
        let per = 250_000 + if at { 0 } else { 1 };
        wck_pattern(wck_cfg(250_000, 0), 125_000, per - 125_000)
    })));
    // tWCKH / tWCKL: high + low = period, so one pulse out of range is always the other pulse out of range on the opposite side: the
    // violation of a pulse is reported on both rules (note 42 gives the same limits to both).
    v.push((Rule::tWCKH, "WCK high pulse (minimum)", vec![Rule::tWCKL], pc(|at| {
        let hi = 29_375 - if at { 0 } else { 1 };
        wck_pattern(pattern_cfg(62_500), hi, 62_500 - hi)
    })));
    v.push((Rule::tWCKH, "WCK high pulse (maximum)", vec![Rule::tWCKL], pc(|at| {
        let hi = 33_125 + if at { 0 } else { 1 };
        wck_pattern(pattern_cfg(62_500), hi, 62_500 - hi)
    })));
    v.push((Rule::tWCKL, "WCK low pulse (minimum)", vec![Rule::tWCKH], pc(|at| {
        let lo = 29_375 - if at { 0 } else { 1 };
        wck_pattern(pattern_cfg(62_500), 62_500 - lo, lo)
    })));
    v.push((Rule::tWCKL, "WCK low pulse (maximum)", vec![Rule::tWCKH], pc(|at| {
        let lo = 33_125 + if at { 0 } else { 1 };
        wck_pattern(pattern_cfg(62_500), 62_500 - lo, lo)
    })));
    v.push((Rule::tCKSRX, "WCK stable before self-refresh exit", vec![], pc(|at| wck_restart_exit(if at { 10 } else { 8 }))));
    // ---------------------------------------------------------------- IEEE 1500 test port
    v.push((Rule::tCKTP, "WRCK period", vec![], pc(|at| port_wave(10_000_000, 10_000_000 - if at { 0 } else { 1 }))));
    v.push((Rule::tCKTPH, "WRCK high pulse", vec![], pc(|at| port_wave(9_000_000 - if at { 0 } else { 1 }, 20_000_000))));
    v.push((Rule::tCKTPL, "WRCK low pulse", vec![], pc(|at| port_wave(20_000_000, 9_000_000 - if at { 0 } else { 1 }))));
    v.push((Rule::tWRSTL, "WRST_n LOW time", vec![], pc(|at| {
        let mut e = port_env();
        let low = (100_000_000u64) - if at { 0 } else { 1 };
        e.h.wrst_set(&mut e.q, false, low);
        e.h.wrst_set(&mut e.q, true, 8 * e.h.t1500_half);
        e.h.finish_1500(&mut e.q);
        e
    })));
    v.push((Rule::tWINIT1, "first WRCK edge after WRST_n HIGH", vec![], pc(|at| {
        let mut e = Env::new();
        e.q.drain_violations();
        e.h.p1500_t = e.h.t + 5_000_000_000;
        let lo = e.h.t1500_half;
        let gap = 60_000_000 - lo - if at { 0 } else { 1 };
        e.h.wrst_set(&mut e.q, true, gap);
        e.h.wir_load(0x01, instr::DEVICE_ID);
        e.h.finish_1500(&mut e.q);
        e
    })));
    v.push((Rule::tRES, "HBM_RESET active time", vec![], Box::new(|at| tres(1_000_000_000 - if at { 0 } else { 1 }))));
    v.push((Rule::tMRSS, "MODE_REGISTER_DUMP_SET capture after MRS", vec![], pc(|at| mrs_dump(if at { 0 } else { -1 }))));
    v.push((Rule::ieee1500_seq, "SelectWIR changes with ShiftWR", vec![], pc(|at| {
        let mut e = port_env();
        if at {
            e.h.ctl_cycle(true, false, false, false);
            e.h.ctl_cycle(true, false, true, false);
        } else {
            e.h.ctl_cycle(true, false, true, false);
        }
        e.h.ctl_cycle(true, false, false, false);
        e.h.ctl_cycle(false, false, false, false);
        e.h.finish_1500(&mut e.q);
        e
    })));
    let _ = (R_PDE, instr::BYPASS);
    v
}
