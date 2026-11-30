// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-LPDDR4: for every rule a negative test one clock (or one step) inside its limit that reports exactly that rule (and the rules that
//! necessarily fire with it, listed per case), and a positive test at the limit that reports nothing. The catalogue gate pins that
//! every rule has a case and every timing.toml row that maps to a rule is exercised by one.

#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::identity_op, clippy::manual_div_ceil, clippy::precedence, clippy::too_many_arguments, clippy::type_complexity)]
mod common;
use common::*;
use lpddr4::Rule;
use std::collections::BTreeSet;

mod chk {
    pub mod core_c;
    pub mod data_c;
    pub mod power_c;
    pub mod refresh_c;
    pub mod train_c;
}

fn all_cases() -> Vec<Case> {
    let mut v = Vec::new();
    v.extend(chk::core_c::cases());
    v.extend(chk::data_c::cases());
    v.extend(chk::refresh_c::cases());
    v.extend(chk::power_c::cases());
    v.extend(chk::train_c::cases());
    v
}

#[test]
fn rule_cases() {
    let mut fail = Vec::new();
    for c in all_cases() {
        let good = (c.f)(false);
        let mut base: Vec<Rule> = c.base.to_vec();
        base.sort();
        if good != base {
            fail.push(format!("{} / {}: at-limit variant reported {good:?}, expected {base:?}", c.rule.name(), c.name));
        }
        let mut exp: Vec<Rule> = c.exp.to_vec();
        exp.sort();
        let bad = (c.f)(true);
        if bad != exp {
            fail.push(format!("{} / {}: negative variant reported {bad:?}, expected {exp:?}", c.rule.name(), c.name));
        }
        assert!(c.exp.contains(&c.rule), "case {} must expect its own rule", c.name);
    }
    assert!(fail.is_empty(), "\n{}", fail.join("\n"));
}

#[test]
fn catalogue_covers_every_rule_and_row() {
    let cases = all_cases();
    let have: BTreeSet<Rule> = cases.iter().map(|c| c.rule).collect();
    let missing: Vec<&str> = Rule::ALL.iter().filter(|r| !have.contains(r)).map(|r| r.name()).collect();
    assert!(missing.is_empty(), "rules without a case: {missing:?}");
    let covered: BTreeSet<&str> = cases.iter().flat_map(|c| c.params.iter().copied()).collect();
    let mut uncovered = Vec::new();
    for n in lpddr4::spec::param_names() {
        if lpddr4::rules::for_param(n).is_some() && !covered.contains(n) {
            uncovered.push(n);
        }
    }
    assert!(uncovered.is_empty(), "timing rows that map to a rule but no case lists them: {uncovered:?}");
}
