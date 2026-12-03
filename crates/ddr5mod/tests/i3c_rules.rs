// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Every sideband rule at pin level: the violating form shows exactly its rule, the clean twin stays clean.

use ddr5mod::i3c::scen::{DEV_KEYS, HUB_KEYS, KEYS, run};

fn ids(v: &[(&'static str, String)]) -> Vec<&'static str> {
    let mut r: Vec<&str> = v.iter().map(|x| x.0).collect();
    r.sort_unstable();
    r.dedup();
    r
}

#[test]
fn clean_twins_stay_clean() {
    let mut errs = Vec::new();
    for k in KEYS.iter().map(|k| k.0).chain(HUB_KEYS.iter().map(|k| k.0)).chain(DEV_KEYS.iter().map(|k| k.0)) {
        let f = run(k, false);
        if !f.is_empty() {
            errs.push(format!("{k} clean: {} findings, first {:?}", f.len(), f.first()));
        }
    }
    assert!(errs.is_empty(), "{}", errs.join("\n"));
}

#[test]
fn violating_forms_show_exactly_their_rule() {
    let mut errs = Vec::new();
    for (k, r) in KEYS {
        let Some(r) = r else { continue };
        let f = run(k, true);
        if ids(&f) != vec![r.id()] {
            errs.push(format!("{k}: want {}, got {:?} ({} findings, first {:?})", r.id(), ids(&f), f.len(), f.first()));
        }
    }
    assert!(errs.is_empty(), "{}", errs.join("\n"));
}

#[test]
fn hub_pmic_ts_rules_violating_forms_show_exactly_their_rule() {
    let mut errs = Vec::new();
    for (k, id, _) in HUB_KEYS.iter().chain(DEV_KEYS.iter()) {
        let f = run(k, true);
        if ids(&f) != vec![*id] {
            errs.push(format!("{k}: want {id}, got {:?} ({} findings, first {:?})", ids(&f), f.len(), f.first()));
        }
    }
    assert!(errs.is_empty(), "{}", errs.join("\n"));
}

#[test]
fn module_bring_up_scenarios_are_clean() {
    for k in ["MOD", "MOD-CU"] {
        let f = run(k, false);
        assert!(f.is_empty(), "{k}: {} findings, first {:?}", f.len(), f.first());
    }
}
