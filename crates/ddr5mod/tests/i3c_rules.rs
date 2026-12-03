// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Every sideband rule at pin level: the violating form shows exactly its rule, the clean twin stays clean.

use ddr5mod::i3c::scen::{KEYS, run};

fn ids(v: &[(ddr5mod::i3c::I3cRule, String)]) -> Vec<&'static str> {
    let mut r: Vec<&str> = v.iter().map(|x| x.0.id()).collect();
    r.sort_unstable();
    r.dedup();
    r
}

#[test]
fn clean_twins_stay_clean() {
    let mut errs = Vec::new();
    for (k, _) in KEYS {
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
