// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Guards for the mutation hook (`src/mutation.rs`, driver `tools/hbm4/mutate.sh`, report `docs/ref/hbm4/mutation-report.md`): the feature must be
//! off in every default build, and with it on but no `HBM4_MUTATE` set the checker must see exactly the timings the tests see.

mod common;

#[test]
fn mutation_feature_is_never_a_default_feature() {
    let manifest = include_str!("../Cargo.toml");
    assert!(!manifest.lines().any(|l| l.trim_start().starts_with("default")), "hbm4 must not declare default features");
    let named: Vec<&str> = manifest.lines().filter(|l| l.contains("mutation") && !l.trim_start().starts_with('#')).collect();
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
    if std::env::var_os("HBM4_MUTATE").is_some() {
        return;
    }
    assert!(hbm4::mutation::spec().is_none());
    assert_eq!(hbm4::mutation::rule_delta("tRTW"), 0);
    assert_eq!(hbm4::mutation::lit_delta("burst9"), 0);
    let c = common::ctx::ctx();
    let t = c.h.dev.timings().clone();
    let fresh = hbm4::Timings::resolve(c.h.dev.config(), c.h.dev.config().tck_fs);
    assert_eq!(format!("{t:?}"), format!("{fresh:?}"));
}

#[cfg(feature = "mutation")]
#[test]
fn every_mutable_field_exists() {
    let c = common::ctx::ctx();
    let mut t = c.h.dev.timings().clone();
    for f in hbm4::Timings::MUTABLE {
        assert!(t.mutate(f, 1), "{f}");
    }
    assert!(!t.mutate("no_such_field", 1));
}
