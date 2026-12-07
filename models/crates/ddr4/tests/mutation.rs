// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Guards for the mutation hook (`src/mutation.rs`, driver `tools/ddr4/mutate.sh`, report
//! `docs/ref/ddr4/mutation-report.md`): the feature must be off in every default build, and with it on but no
//! `DDR4_MUTATE` set the checker must see exactly the timings the tests see.

mod common;

#[test]
fn mutation_feature_is_never_a_default_feature() {
    let manifest = include_str!("../Cargo.toml");
    // Cargo.toml has no `default = [...]` entry at all, and the feature list is the only place `mutation` is named.
    assert!(
        !manifest
            .lines()
            .any(|l| l.trim_start().starts_with("default")),
        "ddr4 must not declare default features"
    );
    let named: Vec<&str> = manifest
        .lines()
        .filter(|l| l.contains("mutation") && !l.trim_start().starts_with('#'))
        .collect();
    assert_eq!(named, ["mutation = []"], "mutation is declared once, empty");
}

#[cfg(not(feature = "mutation"))]
#[test]
fn default_build_has_no_mutation_hook() {
    const { assert!(!cfg!(feature = "mutation")) };
}

#[cfg(feature = "mutation")]
#[test]
fn unset_mutation_is_inert() {
    // Only meaningful without DDR4_MUTATE in the environment (the runner sets it for mutated runs).
    if std::env::var_os("DDR4_MUTATE").is_some() {
        return;
    }
    assert!(ddr4::mutation::spec().is_none());
    assert_eq!(ddr4::mutation::rule_delta("tRTW"), 0);
    assert_eq!(ddr4::mutation::lit_delta("tPD_max"), 0);
    let h = common::Harness::fast(ddr4::Width::X8, ddr4::Density::Gb8, "DDR4-2400R");
    let cfg = h.dev.config().clone();
    // The checker's timings (`resolve_checker`) equal the pristine ones when no mutation is requested.
    let fresh = ddr4::Timings::resolve(&cfg);
    let checker = ddr4::Timings::resolve_checker(&cfg);
    assert_eq!(fresh.core, checker.core);
    for p in &fresh.params {
        let q = checker.param(p.name).expect("row");
        assert_eq!((p.min, p.max), (q.min, q.max), "{}", p.name);
        let r = h.dev.timings().param(p.name).expect("row");
        assert_eq!((p.min, p.max), (r.min, r.max), "{}", p.name);
    }
}
