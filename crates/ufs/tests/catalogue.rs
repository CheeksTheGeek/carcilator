// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/ufs/rules.md` lists exactly the rules of the checkers (ID, name, source, text, first revision).
//! Every rule has an exact negative in `tests/rules.rs`. `UFS_WRITE_CATALOGUE=1 cargo test -p ufs --test catalogue` regenerates the file.

use ufs::rev::{changes, since};
use ufs::rules::Rule;

fn render() -> String {
    let mut s = String::from("<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# UFS rule catalogue\n\nGenerated from the rule enum by `crates/ufs/tests/catalogue.rs` (`UFS_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.\n`ID` is stable. `Source`: UFS = JESD220F (UFS 4.0) clause / table / figure, HCI = JESD223G (UFSHCI 5.0); `defined here` marks a number the specification leaves open; `(should)` marks a recommendation. `Since` is the first revision whose text states the rule (see `versions.md`). Every row has a negative test that must report exactly that ID.\n\nGroups: U = UPIU framing; C = COMMAND UPIU; D = RESPONSE and DATA IN; W = write path; Q = query; S = SCSI commands and logical units; P = power modes; M = task management; T = reset, power and timing; H = host software use of the UFSHCI; X = host controller behaviour.\n\n| ID | Name | Source | Since | Revision differences | Rule |\n|----|------|--------|-------|----------------------|------|\n");
    for r in Rule::ALL {
        s.push_str(&format!("| {} | {:?} | {} | {} | {} | {} |\n", r.id(), r, r.cite(), since(*r), changes(*r).unwrap_or("-"), r.text()));
    }
    s
}

#[test]
fn catalogue_matches_the_rule_enum() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/ufs/rules.md");
    let want = render();
    if std::env::var_os("UFS_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/ufs/rules.md");
    }
    assert_eq!(std::fs::read_to_string(path).expect("docs/ref/ufs/rules.md (UFS_WRITE_CATALOGUE=1 regenerates it)"), want);
    let mut ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "rule IDs are unique");
    assert!(n >= 100, "{n} rules");
}

#[test]
fn every_citation_names_a_document_and_a_section() {
    for r in Rule::ALL {
        let c = r.cite();
        assert!(c.starts_with("UFS ") || c.starts_with("HCI "), "{} {:?}: citation {:?}", r.id(), r, c);
        assert!(c.chars().any(|ch| ch.is_ascii_digit()), "{} {:?}: citation {:?}", r.id(), r, c);
        assert!(r.text().len() > 20);
    }
}
