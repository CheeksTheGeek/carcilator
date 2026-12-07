// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/nvme/rules.md` lists exactly the rules of the checker (ID, name, source, text). Every rule has an
//! exact negative in `tests/rules.rs` (an exhaustive `match`). `NVME_WRITE_CATALOGUE=1 cargo test -p nvme --test catalogue` regenerates
//! the file.

use nvme::checker::Rule;

fn render() -> String {
    let mut s = String::from("<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# NVMe rule catalogue\n\nGenerated from the rule enum by `crates/nvme/tests/catalogue.rs` (`NVME_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.\n`ID` is stable. `Source` is the document revision and section or figure (Base = NVM Express Base Specification 2.4, NVM = NVM Command Set 1.3, Transport = NVMe over PCIe Transport 1.4; every Source names its revision). The citations written in round 1 (Base 2.1, NVM 1.1, Transport 1.3 numbering) are kept per rule in `docs/ref/nvme/versions.md`; `defined here` marks a number the specification leaves open; `(should)` marks a recommendation. Every row has a negative test that must report exactly that ID.\n\nGroups: R = registers, enable, reset, shutdown (host); V = what the controller shows the driver; D = doorbells; Q = queues; P = data pointers (PRP, SGL); C = completion queue entries; A = Admin commands; N = NVM commands; I = interrupts.\n\n| ID | Name | Source | Rule |\n|----|------|--------|------|\n");
    for r in Rule::ALL {
        s.push_str(&format!("| {} | {:?} | {} | {} |\n", r.id(), r, r.cite(), r.text()));
    }
    s
}

#[test]
fn catalogue_matches_the_rule_enum() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/nvme/rules.md");
    let want = render();
    if std::env::var_os("NVME_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/nvme/rules.md");
    }
    assert_eq!(std::fs::read_to_string(path).expect("docs/ref/nvme/rules.md (NVME_WRITE_CATALOGUE=1 regenerates it)"), want);
    let mut ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "rule IDs are unique");
    assert!(n >= 70, "{n} rules");
}

#[test]
fn every_citation_names_a_document_and_a_section() {
    for r in Rule::ALL {
        let c = r.cite();
        assert!(c.contains("Base") || c.contains("NVM") || c.contains("Transport"), "{} {:?}: citation {:?}", r.id(), r, c);
        assert!(c.chars().any(|ch| ch.is_ascii_digit()), "{} {:?}: citation {:?}", r.id(), r, c);
        assert!(r.text().len() > 20);
    }
}
