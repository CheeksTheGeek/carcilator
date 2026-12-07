// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Catalogue gate: every parameter name of docs/ref/ddr5/timing.toml (as compiled into generated.rs) is classified in
//! `rules::classify_param` as checked by a named rule, produced by the device, or unmodelled with a stated reason; every rule that
//! classification names exists; and generated.rs is in sync with timing.toml.
use ddr5::generated::ROWS;
use ddr5::rules::{classify_param, Class};
use std::collections::BTreeSet;

fn toml_names() -> BTreeSet<String> {
    let t = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/ddr5/timing.toml")).unwrap();
    t.lines().filter_map(|l| l.strip_prefix("name = \"")).map(|l| l.trim_end_matches('"').to_string()).collect()
}

#[test]
fn every_parameter_is_classified() {
    let names: BTreeSet<String> = ROWS.iter().map(|r| r.name.to_string()).collect();
    let mut unclassified = vec![];
    let (mut checked, mut produced, mut unmodelled) = (0, 0, 0);
    for n in &names {
        match classify_param(n) {
            None => unclassified.push(n.clone()),
            Some(Class::Checked(_)) => checked += 1,
            Some(Class::Produced(r)) => {
                assert!(!r.is_empty());
                produced += 1
            }
            Some(Class::Unmodelled(r)) => {
                assert!(r.len() > 3, "{n}: reason missing");
                unmodelled += 1
            }
        }
    }
    println!("CAT-DDR5: {} parameter names: {checked} checked, {produced} produced, {unmodelled} unmodelled", names.len());
    assert!(unclassified.is_empty(), "unclassified: {unclassified:?}");
}

#[test]
fn generated_matches_toml() {
    let from_gen: BTreeSet<String> = ROWS.iter().map(|r| r.name.to_string()).collect();
    assert_eq!(from_gen, toml_names(), "generated.rs is out of date: rerun tools/ddr5/gen_timing.py");
}

#[test]
fn every_checked_rule_name_is_registered() {
    for r in ddr5::Rule::ALL {
        assert_eq!(ddr5::Rule::by_name(r.name()), Some(*r));
        assert!(r.src().contains("JESD79-5") || r.src().starts_with("DD"), "{}: source missing", r.name());
    }
}
