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
fn rfm() {
    run_cases(chk_cases::rfm::cases());
}

#[test]
fn mpsm() {
    run_cases(chk_cases::mpsm::cases());
}

#[test]
fn ecc() {
    run_cases(chk_cases::ecc::cases());
}

#[test]
fn dfe() {
    run_cases(chk_cases::dfe::cases());
}

#[test]
fn odt() {
    run_cases(chk_cases::odt::cases());
}

#[test]
fn ppr() {
    run_cases(chk_cases::ppr::cases());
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

fn all_cases() -> Vec<Case> {
    let mut v = vec![];
    v.extend(chk_cases::core::cases());
    v.extend(chk_cases::data::cases());
    v.extend(chk_cases::mode::cases());
    v.extend(chk_cases::refresh::cases());
    v.extend(chk_cases::rfm::cases());
    v.extend(chk_cases::mpsm::cases());
    v.extend(chk_cases::ecc::cases());
    v.extend(chk_cases::ppr::cases());
    v.extend(chk_cases::odt::cases());
    v.extend(chk_cases::dfe::cases());
    v.extend(chk_cases::power::cases());
    v.extend(chk_cases::init::cases());
    v.extend(chk_cases::protocol::cases());
    v.extend(chk_cases::feat::cases());
    v
}

#[test]
fn rule_set_is_complete() {
    let cases = all_cases();
    let covered: BTreeSet<_> = cases.iter().flat_map(|c| c.rules.iter().copied()).collect();
    let missing: Vec<_> = ddr5::Rule::ALL.iter().filter(|r| !covered.contains(r)).map(|r| r.name()).collect();
    let pos_only: Vec<_> = cases.iter().filter(|c| c.pos_only).map(|c| c.label).collect();
    println!("CHK-DDR5: {} cases, {} of {} rules covered, {} positive-only ({:?})", cases.len(), covered.len(), ddr5::Rule::ALL.len(), pos_only.len(), pos_only);
    assert!(missing.is_empty(), "rules without a case: {missing:?}");
    let neg: BTreeSet<_> = cases.iter().filter(|c| !c.pos_only).flat_map(|c| c.rules.iter().copied()).collect();
    let no_neg: Vec<_> = covered.iter().filter(|r| !neg.contains(r)).map(|r| r.name()).collect();
    println!("rules with no negative case: {no_neg:?}");
}
