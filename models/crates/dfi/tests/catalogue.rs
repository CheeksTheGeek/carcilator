// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule table of docs/ref/dfi/rules-dfi6.md and the registry of the checker are the same list, every row is cited, no `[verify]` marker remains.

use dfi::{RULES, Side};

fn doc() -> String {
    let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/dfi/rules-dfi6.md");
    std::fs::read_to_string(p).expect("rules-dfi6.md")
}

#[test]
fn doc_table_equals_registry() {
    let d = doc();
    let rows: Vec<Vec<&str>> = d.lines().filter(|l| l.starts_with("| DFI6-")).map(|l| l.split('|').map(str::trim).collect()).collect();
    assert_eq!(rows.len(), RULES.len(), "rows in the document vs registry");
    for (r, reg) in rows.iter().zip(RULES) {
        // ["", id, side, rule, cite, ""]
        assert_eq!(r[1], reg.id);
        assert_eq!(r[2], if reg.side == Side::Controller { "C" } else { "P" }, "{}", reg.id);
        assert!(r[4].contains("DFI 6.0.1"), "{} is not cited", reg.id);
        assert_eq!(r[5], reg.vers, "{}: versions column", reg.id);
        assert!(reg.vers.trim_end_matches('*').ends_with("6.0.1"), "{}: the catalogue is a 6.0.1 one", reg.id);
        assert!(r[4].contains(" T") || r[4].contains(" s"), "{} cites no table or section", reg.id);
    }
    assert!(!d.contains("[verify]"));
    assert!(d.contains(&format!("{} rules.", RULES.len())));
    let mut ids: Vec<_> = RULES.iter().map(|r| r.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), RULES.len(), "duplicate rule id");
}

#[test]
fn signal_table_is_consistent() {
    let defs = dfi::signal_defs();
    let mut names: Vec<_> = defs.iter().map(|s| s.name).collect();
    names.sort();
    let n = names.len();
    names.dedup();
    assert_eq!(names.len(), n, "duplicate signal");
    for s in defs {
        assert!(s.name.starts_with("dfi_"));
        assert!([25u8, 28, 31, 34, 36, 39, 42, 44, 47, 49].contains(&s.table), "{}", s.name);
    }
    // Table 36: the status interface has seven signals, Table 39 six, Table 42 five
    let count = |g: dfi::Group| defs.iter().filter(|s| s.group == g).count();
    assert_eq!((count(dfi::Group::Status), count(dfi::Group::LowPower), count(dfi::Group::Update), count(dfi::Group::Wck)), (7, 6, 5, 3));
    assert_eq!((count(dfi::Group::PhyManaged), count(dfi::Group::Message), count(dfi::Group::Error)), (5, 4, 2));
}
