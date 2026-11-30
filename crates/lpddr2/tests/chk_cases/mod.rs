// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CHK case tables. Every case builds, for `bad = false`, scenarios with the limit met exactly (the checker reports nothing) and,
//! for `bad = true`, the same scenarios one clock (or one ps for ps limits) inside the limit (the checker reports exactly the
//! case's rule plus the shadow rules the specification makes inevitable). Limits are derived from `Device::timings()` (the
//! pristine values), never from the checker's own tables.
#![allow(dead_code)]

use crate::common::*;
use lpddr2::Rule;

/// One CHK case: a rule, the rules that necessarily fire with it and the scenario builder.
pub struct Case {
    pub rule: Rule,
    pub shadow: &'static [Rule],
    pub f: fn(bool) -> Vec<Tb>,
}

macro_rules! case {
    ($v:ident, $rule:expr, $shadow:expr, $f:expr) => {
        $v.push($crate::chk_cases::Case { rule: $rule, shadow: $shadow, f: $f })
    };
}

pub mod bank;
pub mod data;
pub mod init;
pub mod nvmcases;
pub mod power;

/// The SDRAM speed bins of Table 103.
pub const SD_BINS: [u32; 7] = [1066, 933, 800, 667, 533, 400, 333];

/// `x - 1` for a negative (one clock inside) scenario, `x` for the positive one.
pub fn lim(x: u32, bad: bool) -> u64 {
    x as u64 - bad as u64
}

pub fn all() -> Vec<Case> {
    let mut v = Vec::new();
    init::cases(&mut v);
    bank::cases(&mut v);
    power::cases(&mut v);
    data::cases(&mut v);
    nvmcases::cases(&mut v);
    v
}

/// Run the cases (positive: nothing reported; negative: exactly the rule and its shadows); returns (positive, negative) scenario counts.
pub fn run(cases: &[Case]) -> (usize, usize) {
    use std::collections::BTreeSet;
    let mut failures = Vec::new();
    let (mut npos, mut nneg) = (0, 0);
    for c in cases {
        let pos = (c.f)(false);
        let neg = (c.f)(true);
        if pos.is_empty() || neg.is_empty() {
            failures.push(format!("{}: no {} scenario", c.rule.name(), if pos.is_empty() { "positive" } else { "negative" }));
        }
        npos += pos.len();
        nneg += neg.len();
        for tb in &pos {
            if !tb.viols.is_empty() {
                failures.push(format!("{} positive [{}] (at the limit) reported:\n{}", c.rule.name(), tb.label, tb.fmt_viol()));
            }
        }
        for tb in &neg {
            let mut want: BTreeSet<Rule> = BTreeSet::from([c.rule]);
            want.extend(c.shadow.iter().copied());
            want.extend(tb.shadow.iter().copied());
            if tb.rules() != want {
                failures.push(format!("{} negative [{}] (one step inside) reported {:?}, want {:?}:\n{}", c.rule.name(), tb.label, tb.rules(), want, tb.fmt_viol()));
            }
        }
    }
    assert!(failures.is_empty(), "{} CHK failures:\n{}", failures.len(), failures.join("\n"));
    (npos, nneg)
}

/// The cases of `names`: (rules, positive scenarios, negative scenarios).
pub fn run_rules(names: &[Rule]) -> (usize, usize, usize) {
    let all: Vec<Case> = all().into_iter().filter(|c| names.contains(&c.rule)).collect();
    let (p, n) = run(&all);
    (all.len(), p, n)
}
