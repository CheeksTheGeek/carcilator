// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! OC-DL-41 .. OC-DL-46: the power management and recalibration procedures of DL 3.1 (DL 2.0 section 7). Every rule has a negative test, an at-limit test and a
//! picosecond-exact test; hand-built flit streams, the endpoint models are in `pm_link.rs`.
#![allow(clippy::needless_range_loop, clippy::collapsible_if)]

mod common;
use common::*;
use opencapi::chk::ChkCfg;
use opencapi::flit::*;
use opencapi::pm::DEAD_PS;
use opencapi::rules::Rule;
use periph::Ps;

const S: Ps = SLOT_PS;
const T0: Ps = 50_000;

fn cfg(recal: bool, x4ol: bool) -> ChkCfg {
    let mut c = cfg_loose(Cat::Dl31);
    c.pm_enabled = true;
    c.recal = recal;
    c.x4ol = x4ol;
    c
}

/// Host: running message 3, switch message 8 at `T0`, two slots of garbage (the dead cycles), the running message 2 `gap` ps after the end of the switch flit.
fn dead_run(gap: Ps) -> H {
    let mut h = H::with(cfg(false, false));
    h.at(0, 10_000);
    h.idle(0, false, |d| d.pm = 3);
    h.at(0, T0);
    h.idle(0, false, |d| d.pm = 8);
    h.put(0, data_flit(1));
    h.put(0, data_flit(2));
    h.at(0, T0 + S + gap);
    h.idle(0, false, |d| d.pm = 2);
    h
}

// ---- OC-DL-41 PmDead ----

#[test]
fn pm_dead_negative() {
    let h = dead_run(DEAD_PS - 1);
    assert!(h.only(Rule::PmDead), "{}", h.dump());
    // the transmitter does not send the dead cycles at all
    let mut h = H::with(cfg(false, false));
    h.at(0, T0);
    h.idle(0, false, |d| d.pm = 9);
    h.idle(0, false, |d| d.pm = 1);
    assert!(h.only(Rule::PmDead), "{}", h.dump());
}

#[test]
fn pm_dead_at_limit() {
    for gap in [DEAD_PS, DEAD_PS + 1, 3 * DEAD_PS] {
        let h = dead_run(gap);
        assert!(h.none(), "gap {gap}: {}", h.dump());
    }
    // garbage and ordinary flits that are not a good idle / replay flit are ignored inside the window
    let mut h = H::with(cfg(false, false));
    h.at(0, T0);
    h.idle(0, false, |d| d.pm = 8);
    for k in 0..2 {
        h.put(0, data_flit(k));
    }
    h.idle(0, false, |d| d.pm = 2);
    assert!(h.none(), "{}", h.dump());
}

#[test]
fn pm_dead_ps_exact() {
    let h = dead_run(DEAD_PS - 1);
    assert_eq!(h.first_t(Rule::PmDead), T0 + S + DEAD_PS - 1);
    assert_eq!(DEAD_PS, 8 * 640, "one flit at x4 width: 8 cycles of 640 ps");
    let h = dead_run(DEAD_PS);
    assert!(h.none(), "{}", h.dump());
}

// ---- OC-DL-42 PmInit ----

#[test]
fn pm_init_negative() {
    for code in [8u8, 9, 4, 5] {
        let mut h = H::with(cfg(false, false));
        h.at(1, T0);
        h.idle(1, false, |d| d.pm = code);
        assert!(h.only(Rule::PmInit), "{code}: {}", h.dump());
    }
    // the host sent 8, the device answers 9: not the same procedure
    let mut h = H::with(cfg(false, false));
    h.at(0, T0);
    h.idle(0, false, |d| d.pm = 8);
    h.at(1, T0 + S);
    h.idle(1, false, |d| d.pm = 9);
    assert!(h.only(Rule::PmInit), "{}", h.dump());
}

#[test]
fn pm_init_at_limit() {
    // the device answers after the host has already moved on to the running message and sends its own dead cycles
    let mut h = H::with(cfg(false, false));
    h.at(0, T0);
    h.idle(0, false, |d| d.pm = 8);
    h.put(0, data_flit(1));
    h.put(0, data_flit(2));
    h.idle(0, false, |d| d.pm = 2);
    h.at(1, T0 + 5 * S);
    h.idle(1, false, |d| d.pm = 8);
    h.put(1, data_flit(3));
    h.put(1, data_flit(4));
    h.idle(1, false, |d| d.pm = 2);
    assert!(h.none(), "{}", h.dump());
    // wake: the device repeats the wake message, then sends ready
    let mut h = H::with(cfg(false, false));
    h.at(0, T0);
    h.idle(0, false, |d| d.pm = 2);
    h.idle(0, false, |d| d.pm = 5);
    h.at(1, T0 + 2 * S);
    h.idle(1, false, |d| d.pm = 5);
    h.idle(1, false, |d| d.pm = 5);
    h.idle(1, false, |d| d.pm = 7);
    assert!(h.rules().is_empty() || h.only(Rule::PmSeq), "{}", h.dump());
}

#[test]
fn pm_init_ps_exact() {
    let mut h = H::with(cfg(false, false));
    h.at(1, T0 + 123);
    h.idle(1, false, |d| d.pm = 5);
    assert_eq!(h.first_t(Rule::PmInit), T0 + 123);
}

// ---- OC-DL-43 PmEcho ----

const DUE: Ps = T0 + S + 64 * S;

fn echo_run(echo_at: Option<Ps>, late_beat: Ps) -> H {
    let mut h = H::with(cfg(false, false));
    h.at(0, T0);
    h.idle(0, false, |d| d.pm = 8);
    h.put(0, data_flit(1));
    h.put(0, data_flit(2));
    h.idle(0, false, |d| d.pm = 2);
    if let Some(t) = echo_at {
        h.at(1, t);
        h.idle(1, false, |d| d.pm = 8);
    }
    if let Some(t) = echo_at {
        // the device sends its own dead cycles, then the running message
        h.put(1, data_flit(3));
        h.put(1, data_flit(4));
        h.at(1, late_beat.max(t + S + DEAD_PS));
        h.idle(1, false, |d| d.pm = 2);
    } else {
        h.at(1, late_beat);
        h.idle(1, false, |d| d.pm = 3);
    }
    h
}

#[test]
fn pm_echo_negative() {
    let h = echo_run(None, DUE + 1);
    assert!(h.only(Rule::PmEcho), "{}", h.dump());
    let h = echo_run(Some(DUE + 1), DUE + 1);
    assert!(h.rules().contains(&Rule::PmEcho), "{}", h.dump());
}

#[test]
fn pm_echo_at_limit() {
    let h = echo_run(Some(DUE), DUE);
    assert!(h.none(), "{}", h.dump());
    let h = echo_run(Some(T0 + 6 * S), DUE + 100_000);
    assert!(h.none(), "{}", h.dump());
    // no procedure, no echo owed
    let mut h = H::with(cfg(false, false));
    h.at(1, 10 * DUE);
    h.idle(1, false, |d| d.pm = 3);
    assert!(h.none(), "{}", h.dump());
}

#[test]
fn pm_echo_ps_exact() {
    let h = echo_run(None, DUE + 1);
    assert_eq!(h.first_t(Rule::PmEcho), DUE + 1);
    let h = echo_run(None, DUE);
    assert!(h.none(), "{}", h.dump());
}

// ---- recalibration helpers ----

struct R {
    h: H,
    t: Ps,
    start: Ps,
    /// the running width message the flits carry
    pm: u8,
}

impl R {
    fn new(x4ol: bool) -> R {
        R { h: H::with(cfg(true, x4ol)), t: T0, start: 0, pm: 3 }
    }
    fn host(&mut self, v: u8) -> Ps {
        self.h.at(0, self.t);
        let pm = self.pm;
        let t = self.h.idle(0, false, |d| {
            d.recal = v;
            d.pm = pm;
        });
        self.t += S;
        t
    }
    fn dev(&mut self, v: u8) -> Ps {
        self.h.at(1, self.t);
        let pm = self.pm;
        let t = self.h.idle(1, false, |d| {
            d.recal = v;
            d.pm = pm;
        });
        self.t += S;
        t
    }
    /// One recalibration: the host starts with `val`, the device echoes it, finishes with 00, the host goes back to `idle_after`.
    fn round(&mut self, val: u8, idle_after: u8) {
        self.start = self.host(val);
        self.dev(val);
        self.dev(0);
        self.host(idle_after);
    }
}

fn clean_rounds(x4ol: bool, n: u32) -> R {
    let lanes = if x4ol { 4 } else { 8 };
    let mut r = R::new(x4ol);
    r.host(1);
    for k in 0..n {
        r.round(if k % 2 == 0 { 2 } else { 3 }, if (k + 1) % lanes == 0 { 1 } else { 0 });
    }
    r
}

// ---- OC-DL-44 RecalSeq ----

#[test]
fn recal_seq_negative() {
    let mut r = R::new(false);
    r.host(1);
    r.round(2, 0);
    r.round(2, 0);
    assert!(r.h.only(Rule::RecalSeq), "{}", r.h.dump());
    // the host leaves the recalibration before the device finished
    let mut r = R::new(false);
    r.host(1);
    r.host(2);
    r.dev(2);
    r.host(0);
    assert!(r.h.only(Rule::RecalSeq), "{}", r.h.dump());
}

#[test]
fn recal_seq_at_limit() {
    // sixteen recalibrations on x8 (the lane counter wraps twice), eight on x4 OL
    let r = clean_rounds(false, 16);
    assert!(r.h.none(), "{}", r.h.dump());
    let r = clean_rounds(true, 8);
    assert!(r.h.none(), "{}", r.h.dump());
}

#[test]
fn recal_seq_ps_exact() {
    let mut r = R::new(false);
    r.host(1);
    r.round(2, 0);
    r.round(2, 0);
    assert_eq!(r.h.first_t(Rule::RecalSeq), r.start);
    let mut r = R::new(false);
    r.host(1);
    r.host(2);
    r.dev(2);
    let t = r.host(0);
    assert_eq!(r.h.first_t(Rule::RecalSeq), t);
}

// ---- OC-DL-45 RecalLane ----

#[test]
fn recal_lane_negative() {
    // before the first recalibration the next lane is lane 0: 01
    let mut r = R::new(false);
    r.host(0);
    assert!(r.h.only(Rule::RecalLane), "{}", r.h.dump());
    // after the first one the next lane is lane 1: 00
    let mut r = R::new(false);
    r.host(1);
    r.round(2, 1);
    assert!(r.h.only(Rule::RecalLane), "{}", r.h.dump());
    // x4 OL wraps after four: the fifth idle value is 01
    let mut r = R::new(true);
    r.host(1);
    for k in 0..4u32 {
        r.round(if k % 2 == 0 { 2 } else { 3 }, 0);
    }
    assert!(r.h.only(Rule::RecalLane), "{}", r.h.dump());
}

#[test]
fn recal_lane_at_limit() {
    let r = clean_rounds(false, 9);
    assert!(r.h.none(), "{}", r.h.dump());
    let r = clean_rounds(true, 5);
    assert!(r.h.none(), "{}", r.h.dump());
    // recalibration off: no check of the host's idle Recal Info
    let mut h = H::with(cfg(false, false));
    h.at(0, T0);
    h.idle(0, false, |d| d.recal = 0);
    assert!(h.none(), "{}", h.dump());
}

#[test]
fn recal_lane_ps_exact() {
    let mut r = R::new(false);
    r.t = T0 + 77;
    let t = r.host(0);
    assert_eq!(r.h.first_t(Rule::RecalLane), t);
}

// ---- OC-DL-46 PmRecalExcl ----

#[test]
fn pm_recal_excl_negative() {
    // a width change starts during a recalibration (either of the two alternating Recal Info values)
    for val in [2u8, 3] {
        let mut r = R::new(false);
        r.pm = 2;
        r.host(1);
        r.host(val);
        r.h.at(0, r.t);
        let t = r.h.idle(0, false, |d| {
            d.recal = val;
            d.pm = 5;
        });
        assert!(r.h.only(Rule::PmRecalExcl), "{val}: {}", r.h.dump());
        assert_eq!(r.h.first_t(Rule::PmRecalExcl), t);
    }
    // ... or while only the device is still recalibrating (it answers 10 / 11 until it finished)
    let mut r = R::new(false);
    r.pm = 2;
    r.host(1);
    r.host(2);
    r.dev(2);
    r.host(0);
    r.h.at(0, r.t);
    let t = r.h.idle(0, false, |d| {
        d.recal = 0;
        d.pm = 5;
    });
    assert!(r.h.rules().contains(&Rule::PmRecalExcl), "{}", r.h.dump());
    assert_eq!(r.h.first_t(Rule::PmRecalExcl), t);
    // a recalibration starts during a width change
    let mut r = R::new(false);
    r.pm = 2;
    r.host(1);
    r.h.at(0, r.t);
    r.h.idle(0, false, |d| {
        d.recal = 1;
        d.pm = 5;
    });
    r.t += S;
    r.h.at(0, r.t);
    let t = r.h.idle(0, false, |d| {
        d.recal = 2;
        d.pm = 5;
    });
    assert!(r.h.only(Rule::PmRecalExcl), "{}", r.h.dump());
    assert_eq!(r.h.first_t(Rule::PmRecalExcl), t);
}

#[test]
fn pm_recal_excl_at_limit() {
    // a width change right after a recalibration, a recalibration right after the dead cycles of a width change
    let mut r = R::new(false);
    r.host(1);
    r.round(2, 0);
    r.h.at(0, r.t);
    r.h.idle(0, false, |d| d.pm = 8);
    assert!(r.h.none(), "{}", r.h.dump());
    let mut r = R::new(false);
    r.h.at(0, T0);
    r.h.idle(0, false, |d| {
        d.pm = 8;
        d.recal = 1;
    });
    r.h.put(0, data_flit(1));
    r.h.put(0, data_flit(2));
    r.h.at(0, T0 + S + DEAD_PS);
    r.h.idle(0, false, |d| {
        d.pm = 2;
        d.recal = 1;
    });
    r.h.at(1, T0 + 3 * S + DEAD_PS);
    r.h.idle(1, false, |d| d.pm = 8);
    r.h.put(1, data_flit(3));
    r.h.put(1, data_flit(4));
    r.h.at(1, T0 + 4 * S + 2 * DEAD_PS);
    r.h.idle(1, false, |d| d.pm = 2);
    r.t = T0 + 5 * S + 2 * DEAD_PS;
    r.pm = 2;
    r.host(2);
    assert!(r.h.none(), "{}", r.h.dump());
}

#[test]
fn pm_recal_excl_ps_exact() {
    let mut r = R::new(false);
    r.h.at(0, T0 + 11);
    r.h.idle(0, false, |d| {
        d.recal = 1;
        d.pm = 4;
    });
    r.h.at(0, T0 + 11 + S);
    let t = r.h.idle(0, false, |d| {
        d.recal = 3;
        d.pm = 4;
    });
    assert_eq!(r.h.first_t(Rule::PmRecalExcl), t);
}
