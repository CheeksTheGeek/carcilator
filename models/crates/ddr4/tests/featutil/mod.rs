// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Helpers of the device-feature tests (CAL, gear-down, MPSM, CT, PPR, DLL off, frequency change, temperature,
//! read preamble training, equalization, TDQS): a harness with the features installed, the CHK runner with the
//! same exact-set negative / empty positive contract as `chk.rs`, and a few command shorthands.
#![allow(dead_code)]

use crate::common::*;
use ddr4::{Config, Density, Options, Rule, Width};
use std::collections::BTreeSet;

/// This feature set only (re-timers and device features); `ddr4::features::install` adds the CRC / parity / MPR /
/// write-leveling / VrefDQ / PDA / ODT set as well.
pub fn add_mine(dev: &mut ddr4::Device) {
    ddr4::features::add_retimers(dev);
    ddr4::features::add_device_features(dev);
}

pub type Case = (Rule, &'static [Rule], Box<dyn Fn(bool) -> Harness>);

/// A harness at `bin`/`tck` with the device features installed (not initialized).
pub fn featured(width: Width, density: Density, bin: &str, tck: u32) -> Harness {
    let opts = Options::fast_init(20_000, 20_000);
    let mut h = Harness::new(Config::with_options(width, density, bin, tck, opts).unwrap());
    add_mine(&mut h.dev);
    h
}

/// The same with explicit options.
pub fn featured_opts(
    width: Width,
    density: Density,
    bin: &str,
    tck: u32,
    opts: Options,
) -> Harness {
    let mut h = Harness::new(Config::with_options(width, density, bin, tck, opts).unwrap());
    add_mine(&mut h.dev);
    h
}

/// An initialized DDR4-2400R x8 8 Gb device with the features installed.
pub fn ready24() -> Harness {
    let mut h = featured(Width::X8, Density::Gb8, "DDR4-2400R", 833);
    h.init(&MrSetup::default());
    h.assert_clean();
    h
}

/// An initialized DDR4-3200AA x8 8 Gb device (gear-down capable) with the features installed.
pub fn ready32() -> Harness {
    let mut h = featured(Width::X8, Density::Gb8, "DDR4-3200AA", 625);
    h.init(&MrSetup::default());
    h.assert_clean();
    h
}

pub fn nck(h: &Harness, name: &str) -> u64 {
    h.dev.timings().t(name).nck as u64
}

/// `limit - bad` clocks after `from`.
pub fn gap(from: u64, limit: u64, bad: bool) -> u64 {
    from + limit - bad as u64
}

/// A pin change at an absolute time (ps).
pub type PinEv = Box<dyn FnOnce(&mut ddr4::PinsIn)>;

pub fn ev(t: u64, f: impl FnOnce(&mut ddr4::PinsIn) + 'static) -> (u64, PinEv) {
    (t, Box::new(f))
}

/// Run the clock edges `rises` (CK rising times in ps, strictly increasing; each falls half a period later) with
/// the pins held, applying `evs` (absolute times, any order) between the edges; events at exactly an edge time are
/// applied in the same call as the edge. Events later than the last edge of the run are returned unapplied.
/// `h.next_rise` becomes `last rise + tCK`. Used where a scenario needs CKE/CS_n/TEN changes at times the
/// per-command `tick` cannot express (MPSM exit, CT) or an irregular clock phase.
pub fn raw_edges(
    h: &mut Harness,
    rises: &[u64],
    mut evs: Vec<(u64, PinEv)>,
) -> Vec<(u64, PinEv)> {
    evs.sort_by_key(|e| e.0);
    let mut q: std::collections::VecDeque<(u64, PinEv)> = evs.into();
    for &r in rises {
        let f = r + h.tck / 2;
        for (edge, rising) in [(r, true), (f, false)] {
            while q.front().is_some_and(|e| e.0 < edge) {
                let (t, e) = q.pop_front().unwrap();
                h.at(t, e);
            }
            let mut same: Vec<PinEv> = Vec::new();
            while q.front().is_some_and(|e| e.0 == edge) {
                same.push(q.pop_front().unwrap().1);
            }
            h.at(edge, move |p| {
                for e in same {
                    e(p);
                }
                if rising {
                    p.ck_t = ddr4::Bits::known(1);
                    p.ck_c = ddr4::Bits::known(0);
                } else {
                    p.ck_t = ddr4::Bits::known(0);
                    p.ck_c = ddr4::Bits::known(1);
                }
            });
        }
        h.next_rise = r + h.tck;
    }
    q.into_iter().collect()
}

/// `n` regular clock periods from `h.next_rise`.
pub fn raw_cycles(h: &mut Harness, n: u64, evs: Vec<(u64, PinEv)>) -> Vec<(u64, PinEv)> {
    let rises: Vec<u64> = (0..n).map(|k| h.next_rise + k * h.tck).collect();
    raw_edges(h, &rises, evs)
}

pub fn act0() -> Cmd {
    Cmd::Act {
        bg: 0,
        ba: 0,
        row: 1,
    }
}

/// An MRS rewriting register `mr` of the device with `f` applied to its current opcode.
pub fn mrs_with(h: &Harness, mr: u32, f: impl FnOnce(u32) -> u32) -> Cmd {
    Cmd::Mrs {
        mr,
        op: f(h.dev.mode_registers().op[mr as usize]),
    }
}

/// Run a list of CHK cases: the positive (`f(false)`) reports nothing, the negative (`f(true)`) exactly its rule
/// plus the listed shadow rules.
pub fn run_cases(cases: &[Case]) {
    let mut failures = Vec::new();
    for (rule, shadow, f) in cases {
        let pos = f(false);
        if !pos.rules().is_empty() {
            failures.push(format!(
                "{} positive (at the limit) reported:\n{}",
                rule.name(),
                pos.fmt_viol()
            ));
        }
        let neg = f(true);
        let mut want: BTreeSet<Rule> = BTreeSet::from([*rule]);
        want.extend(shadow.iter().copied());
        if neg.rules() != want {
            failures.push(format!(
                "{} negative (one step inside) reported {:?}, want {:?}:\n{}",
                rule.name(),
                neg.rules(),
                want,
                neg.fmt_viol()
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} CHK failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// `run_cases` plainly and under the stressed `eval` contract (split CK legs, repeated calls, output loopback).
pub fn run_cases_both(make: fn() -> Vec<Case>) {
    run_cases(&make());
    set_stress(true);
    run_cases(&make());
    set_stress(false);
}

/// Every rule in `owned` has exactly one case in `cases`.
pub fn assert_covers(cases: &[Case], owned: &[Rule]) {
    let covered: Vec<Rule> = cases.iter().map(|c| c.0).collect();
    let set: BTreeSet<Rule> = covered.iter().copied().collect();
    assert_eq!(set.len(), covered.len(), "duplicate CHK case");
    let want: BTreeSet<Rule> = owned.iter().copied().collect();
    let missing: Vec<&str> = want.difference(&set).map(|r| r.name()).collect();
    assert!(missing.is_empty(), "rules without a CHK case: {missing:?}");
    let extra: Vec<&str> = set.difference(&want).map(|r| r.name()).collect();
    assert!(extra.is_empty(), "cases for rules not in the list: {extra:?}");
}
