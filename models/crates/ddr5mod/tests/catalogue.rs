// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The documents match the code: docs/ref/ddr5mod/rules.md (rule tables) and docs/ref/ddr5mod/mutation-keys.txt (every limit key).

use ddr5mod::catalogue::{mutation_keys, rules_md};
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn compare(name: &str, want: String) {
    let p = root().join("docs/ref/ddr5mod").join(name);
    if std::env::var("REGEN").is_ok() {
        std::fs::write(&p, &want).unwrap();
        return;
    }
    let have = std::fs::read_to_string(&p).unwrap_or_default();
    assert_eq!(have, want, "{name} is out of date: run `REGEN=1 cargo test -p ddr5mod --test catalogue`");
}

#[test]
fn rules_document_matches_the_code() {
    compare("rules.md", rules_md());
}

#[test]
fn mutation_keys_document_matches_the_code() {
    let keys = mutation_keys(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src"));
    assert!(keys.len() > 10, "found only {} limit keys", keys.len());
    compare("mutation-keys.txt", keys.join("\n") + "\n");
}

#[test]
fn every_rule_id_is_unique_and_cited() {
    let mut seen = std::collections::HashSet::new();
    macro_rules! audit {
        ($e:ty) => {
            for &r in <$e>::ALL {
                assert!(seen.insert(r.id()), "duplicate {}", r.id());
                assert!(!r.src().is_empty() && !r.text().is_empty(), "{} has no text / source", r.id());
                assert!(r.src().contains("JESD") || r.src().contains("defined here"), "{} has no cited source", r.id());
            }
        };
    }
    audit!(ddr5mod::rcd::RcdRule);
    audit!(ddr5mod::db::DbRule);
    audit!(ddr5mod::spd5118::HubRule);
    audit!(ddr5mod::spd5::SpdRule);
    audit!(ddr5mod::pmic::PmicRule);
    audit!(ddr5mod::ts5111::TsRule);
    audit!(ddr5mod::ckd::CkdRule);
    audit!(ddr5mod::mrdimm::MrRule);
    audit!(ddr5mod::i3c::I3cRule);
}
