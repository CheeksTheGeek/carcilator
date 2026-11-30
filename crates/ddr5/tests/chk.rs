// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-DDR5: for every rule of `rules.rs` a negative case (one nCK inside the limit, must report exactly the named rule) and a
//! positive case exactly at the limit (must be clean). `rule_set_is_complete` fails when a rule has no case.
//! The limits are written here from the JESD79-5 formulas (cited in each rule's source), not read back from the device checks.

mod common;
use common::*;
use std::collections::BTreeSet;

macro_rules! case {
    ($v:expr, $label:expr, [$($r:expr),+], |$bad:ident| $body:block) => {
        $v.push(crate::common::Case { label: $label, rules: vec![$($r),+], pos_only: false, f: Box::new(move |$bad: i64| -> Vec<ddr5::Violation> { $body }) });
    };
}

#[path = "chk_cases/mod.rs"]
mod chk_cases;

pub fn run_cases(cases: Vec<Case>) {
    let mut fails = vec![];
    for c in &cases {
        let pos = (c.f)(0);
        if !pos.is_empty() {
            fails.push(format!("{}: positive (at the limit) not clean:\n{}", c.label, dump(&pos)));
        }
        if c.pos_only {
            continue;
        }
        let neg = (c.f)(1);
        let got: BTreeSet<_> = neg.iter().map(|x| x.rule).collect();
        let want: BTreeSet<_> = c.rules.iter().copied().collect();
        if got != want {
            fails.push(format!("{}: negative reported {:?}, wanted {:?}\n{}", c.label, got, want, dump(&neg)));
        }
    }
    assert!(fails.is_empty(), "{} of {} cases failed:\n{}", fails.len(), cases.len(), fails.join("\n"));
}

#[test]
fn core() {
    run_cases(chk_cases::core::cases());
}

#[test]
fn data() {
    run_cases(chk_cases::data::cases());
}

#[test]
fn mode() {
    run_cases(chk_cases::mode::cases());
}

#[test]
fn refresh() {
    run_cases(chk_cases::refresh::cases());
}

#[test]
fn power() {
    run_cases(chk_cases::power::cases());
}

#[test]
fn init() {
    run_cases(chk_cases::init::cases());
}

#[test]
fn protocol() {
    run_cases(chk_cases::protocol::cases());
}

#[test]
fn feat() {
    run_cases(chk_cases::feat::cases());
}
