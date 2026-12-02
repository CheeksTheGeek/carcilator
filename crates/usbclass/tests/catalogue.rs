// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/usbclass/rules.md` lists exactly the rules of the `Rule` enum (ID, name, source, text), and every
//! rule cites a source. `USBCLASS_WRITE_CATALOGUE=1 cargo test -p usbclass --test catalogue` regenerates the file.

use usbclass::Rule;

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# USB class rule catalogue\n\nGenerated from the `usbclass::Rule` enum by `tests/catalogue.rs` (`USBCLASS_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.\n`ID` is stable. `Source` is the document and section / table of the specification text under `/mnt/ssd/carc-models-specs/usbclass` (or `usbcts`), or `defined here`.\nEvery row has a negative test (`tests/negatives.rs`, exhaustive over the enum) that must report exactly that ID.\n\n| ID | Name | Source | Rule |\n|----|------|--------|------|\n",
    );
    for r in Rule::ALL {
        s.push_str(&format!("| {} | {:?} | {} | {} |\n", r.id(), r, r.cite(), r.text()));
    }
    s
}

#[test]
fn catalogue_matches_the_rule_enum() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/usbclass/rules.md");
    let want = render();
    if std::env::var_os("USBCLASS_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/usbclass/rules.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/usbclass/rules.md (run with USBCLASS_WRITE_CATALOGUE=1)");
    assert_eq!(have, want, "docs/ref/usbclass/rules.md is out of date with the Rule enum");
    let mut ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    for r in Rule::ALL {
        assert!(!r.cite().is_empty() && !r.text().is_empty());
    }
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "duplicate rule ids");
    eprintln!("catalogue: {n} rules");
}
