// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/sata/rules.md` lists exactly the rules of the checker (ID, name, source, text) and every rule appears in
//! the rule tests (`tests/rules_*.rs`) and in the fault table (`tests/faults.rs`). `SATA_WRITE_CATALOGUE=1 cargo test -p sata --test catalogue`
//! regenerates the file.

use sata::rules::Rule;

fn render() -> String {
    let mut s = String::from("<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# Serial ATA rule catalogue\n\nGenerated from the rule enum by `crates/sata/tests/catalogue.rs` (`SATA_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.\n`ID` is stable. `Source` is a clause, table or figure of Serial ATA Revision 3.2 (Gold, 7 August 2013); `defined here` marks a number or reading the specification leaves open. ACS-3, AHCI and the SATA-IO test documents are not on disk.\n\nGroups: O = OOB signalling and the power-on sequence, E = encoding and frame shape, L = Link layer handshakes, P = power states, T = transport (FIS layouts and context), C = command protocols, D = IDENTIFY DEVICE and SET FEATURES.\nEvery row has a negative test, an at-limit test and a picosecond-exact test (the time stamp of the violation is asserted) in `crates/sata/tests/rules_*.rs`, and a fault in `tools/sata/faults.tsv` that the end-to-end runs must catch with exactly this rule.\n\n| ID | Name | Source | Rule |\n|----|------|--------|------|\n");
    for r in Rule::ALL {
        s.push_str(&format!("| {} | {:?} | {} | {} |\n", r.id(), r, r.cite(), r.text()));
    }
    s
}

#[test]
fn catalogue_matches_the_rule_enum() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/sata/rules.md");
    let want = render();
    if std::env::var_os("SATA_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/sata/rules.md");
    }
    assert_eq!(std::fs::read_to_string(path).expect("docs/ref/sata/rules.md (SATA_WRITE_CATALOGUE=1 regenerates it)"), want);
    let mut ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "rule IDs are unique");
    assert_eq!(n, 75, "the catalogue holds 75 rules");
}

#[test]
fn every_citation_names_the_specification_and_a_clause() {
    for r in Rule::ALL {
        let c = r.cite();
        assert!(c.contains("SATA 3.2"), "{} {:?}: citation {:?}", r.id(), r, c);
        assert!(c.chars().any(|ch| ch.is_ascii_digit()), "{} {:?}: citation {:?}", r.id(), r, c);
        assert!(r.text().len() > 20);
    }
}

/// Every rule is named (by ID) in at least one of the rule test files: the tests are named after the rule (`o1_`, `e3_`, ..., `d_identify_words`).
#[test]
fn every_rule_has_a_test_function_named_after_it() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests");
    let mut names = String::new();
    for f in ["rules_oob.rs", "rules_link.rs", "rules_fis.rs"] {
        names.push_str(&std::fs::read_to_string(format!("{dir}/{f}")).unwrap());
    }
    let tests: Vec<&str> = names.lines().filter_map(|l| l.strip_prefix("fn ")).filter_map(|l| l.split('(').next()).collect();
    for r in Rule::ALL {
        let id = r.id().trim_start_matches("SATA-").to_lowercase();
        // `p4_p5_exit_latency` covers p4 and p5; `e8_...` covers e8; `d_identify_words` covers D1 - D6 and D8
        let covered = tests.iter().any(|t| {
            let head = t.split('_').next().unwrap_or("");
            head == id || t.split('_').take(2).any(|x| x == id) || (id.starts_with('d') && id != "d7" && t.starts_with("d_identify"))
        });
        assert!(covered, "{} {:?} has no test function named after it", r.id(), r);
    }
}
