// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-HBM2: for every rule a negative test one nCK (or one ps step for ps rules) inside the limit that reports exactly that rule (plus the
//! shadows declared with the case), and a positive test exactly at the limit that reports nothing. The catalogue gate at the end fails when a rule
//! has no case (or a documented structural exemption). Several rules have more than one case (read and write, both pseudo channels, both revisions).

mod common;
mod chk_cases;
use common::*;
use hbm2::{Rule, Variant};
use std::collections::BTreeSet;

pub type Case = (Rule, &'static [Rule], Box<dyn Fn(bool) -> Harness>);

/// Rules whose limit cannot be undercut on the pins (the violating gap would put two commands on one bus slot) and are exercised positively
/// only: (rule, why).
pub const STRUCTURAL: &[(Rule, &str)] = &[
    (Rule::tACTPDE, "ACT to PDE >= 1 nCK: PDE in the ACT second cycle is the cke_cnop case"),
    (Rule::tPRPDE, "PRE to PDE >= 1 nCK: the same bus slot"),
    (Rule::tREFPDE, "REF to PDE >= 1 nCK: the same bus slot"),
    (Rule::tREFSBPDE, "REFSB to PDE >= 1 nCK: the same bus slot"),
];

/// Rules whose limit is strictly inside the combination of other cited limits (JESD235D Table 67: a WDQS falling edge sits 0.45..0.55 tCK after its
/// rising edge, which is within +-0.2 tCK of a CK edge, so it is at least 0.25 tCK from every CK rising edge while tDSS / tDSH only ask 0.2 tCK):
/// their limit cannot be reached without also violating the dominating rules. The negative must report the rule (plus the declared shadows), the
/// positive (strobe edge exactly at the limit) must not report the rule and only shadows.
pub const DOMINATED: &[(Rule, &str)] = &[
    (Rule::tDSS, "dominated by tDQSS + tDQSL: a falling WDQS edge cannot come within 0.25 tCK of a CK rising edge unless a pulse width is violated"),
    (Rule::tDSH, "dominated by tDQSS + tDQSH: the same, after the CK rising edge"),
];

fn all_cases() -> Vec<Case> {
    let mut v = Vec::new();
    v.extend(chk_cases::timing_cases());
    v.extend(chk_cases::protocol_cases());
    v.extend(chk_cases::power_cases());
    v.extend(chk_cases::pin_cases());
    v.extend(chk_cases::lb_cases());
    v
}

fn run_chk() {
    let cases = all_cases();
    let mut failures = Vec::new();
    let mut clean_dominated: BTreeSet<Rule> = BTreeSet::new();
    for (i, (rule, shadow, f)) in cases.iter().enumerate() {
        let pos = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(false))) {
            Ok(h) => h,
            Err(_) => {
                failures.push(format!("#{i} {} positive scenario panicked", rule.id()));
                continue;
            }
        };
        if DOMINATED.iter().any(|(r, _)| r == rule) {
            let got = pos.rules();
            if got.contains(rule) || !got.iter().all(|g| shadow.contains(g)) {
                failures.push(format!("#{i} {} positive (dominated limit) reported:\n{}", rule.id(), pos.fmt_viol()));
            }
            if got.is_empty() {
                clean_dominated.insert(*rule);
            }
        } else if !pos.rules().is_empty() {
            failures.push(format!("#{i} {} positive (at the limit) reported:\n{}", rule.id(), pos.fmt_viol()));
        }
        if STRUCTURAL.iter().any(|(r, _)| r == rule) {
            continue;
        }
        let neg = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(true))) {
            Ok(h) => h,
            Err(_) => {
                failures.push(format!("#{i} {} negative scenario panicked", rule.id()));
                continue;
            }
        };
        let mut want: BTreeSet<Rule> = BTreeSet::from([*rule]);
        want.extend(shadow.iter().copied());
        // a rule of the case reported at least once, nothing outside rule + shadows
        let got = neg.rules();
        if !got.contains(rule) || !got.is_subset(&want) {
            failures.push(format!("#{i} {} negative (one step inside) reported {:?}, want {:?}:\n{}", rule.id(), got, want, neg.fmt_viol()));
        }
    }
    for (r, _) in DOMINATED {
        if !clean_dominated.contains(r) {
            failures.push(format!("{}: no case reaches the limit with a clean (empty) positive", r.id()));
        }
    }
    assert!(failures.is_empty(), "{} CHK failures:\n{}", failures.len(), failures.join("\n"));
    eprintln!("CHK: {} cases", cases.len());
}

#[test]
fn chk_every_rule() {
    run_chk();
}

/// The catalogue gate: every rule of the registry has a case, every structural exemption names a rule that has a (positive) case.
#[test]
fn catalogue_every_rule_has_a_case() {
    let cases = all_cases();
    let have: BTreeSet<Rule> = cases.iter().map(|c| c.0).collect();
    let missing: Vec<&str> = Rule::ALL.iter().filter(|r| !have.contains(r)).map(|r| r.id()).collect();
    assert!(missing.is_empty(), "rules without a CHK case: {missing:?}");
    for (r, why) in STRUCTURAL {
        assert!(have.contains(r), "structural exemption {} has no positive case ({why})", r.id());
    }
    let _ = Variant::Hbm2;
}
