// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PMIC (5100 + 5000 / 5010 deltas) and TS5111: every rule has a defect / script caught by exactly that rule, and a clean twin.

use ddr5mod::pmic::{PmicFault, PmicKind, PmicRule};
use ddr5mod::pmic_tb::{run_pmic, run_ts};
use ddr5mod::ts5111::{TsFault, TsRule};

const KINDS: [PmicKind; 3] = [PmicKind::P5100, PmicKind::P5000, PmicKind::P5010];

fn ids(v: &[(PmicRule, String)]) -> Vec<&'static str> {
    let mut r: Vec<&str> = v.iter().map(|x| x.0.id()).collect();
    r.dedup();
    r
}

#[test]
fn pmic_output_rules_clean_and_faulted_on_every_kind() {
    let mut errs = Vec::new();
    for k in KINDS {
        for &r in PmicRule::ALL {
            if r.id().starts_with("PMIC-I") {
                continue;
            }
            let clean = run_pmic(r, k, None, true);
            if !clean.is_empty() {
                errs.push(format!("{} {} clean: {:?}", k.name(), r.id(), clean));
            }
            let f = PmicFault::ALL.iter().find(|f| f.2 == r).unwrap().0;
            let got = ids(&run_pmic(r, k, Some(f), true));
            if got != vec![r.id()] {
                errs.push(format!("{} {} fault {:?}: got {:?}", k.name(), r.id(), f, got));
            }
        }
    }
    assert!(errs.is_empty(), "{}", errs.join("\n"));
}

#[test]
fn pmic_host_rules_negative_and_at_limit() {
    for k in KINDS {
        for r in [PmicRule::I1, PmicRule::I2] {
            assert_eq!(ids(&run_pmic(r, k, None, false)), vec![r.id()], "{} {} negative", k.name(), r.id());
            assert!(run_pmic(r, k, None, true).is_empty(), "{} {} at limit", k.name(), r.id());
        }
    }
}

#[test]
fn client_pmic_has_four_switches_and_the_longer_1v8_limit() {
    assert_eq!(PmicKind::P5100.switches(), 3);
    assert_eq!(PmicKind::P5000.switches(), 4);
    assert_eq!(PmicKind::P5010.switches(), 4);
    assert!(PmicKind::P5000.t18_max() > PmicKind::P5100.t18_max());
}

#[test]
fn ts5111_rules() {
    let mut errs = Vec::new();
    for &r in TsRule::ALL {
        let clean = run_ts(r, None);
        if !clean.is_empty() {
            errs.push(format!("{} clean: {:?}", r.id(), clean));
        }
        let f = TsFault::ALL.iter().find(|f| f.2 == r).unwrap().0;
        let mut got: Vec<&str> = run_ts(r, Some(f)).iter().map(|x| x.0.id()).collect();
        got.dedup();
        if got != vec![r.id()] {
            errs.push(format!("{} fault {:?}: got {:?}", r.id(), f, got));
        }
    }
    assert!(errs.is_empty(), "{}", errs.join("\n"));
}
