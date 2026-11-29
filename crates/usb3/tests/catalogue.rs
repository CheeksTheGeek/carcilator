// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/usb3/rules.md` lists exactly the rules of the `Rule` enum (ID, name, source, text). The negative-test gates
//! (`tests/negatives.rs`) iterate `Rule::ALL` with an exhaustive `match`, so a rule without a negative test cannot exist.
//! `USB3_WRITE_CATALOGUE=1 cargo test -p usb3 --test catalogue` regenerates the file.

use usb3::Rule;

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# USB 3.x rule catalogue\n\nGenerated from the `usb3::Rule` enum by `crates/usb3/tests/catalogue.rs` (`USB3_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.\n`ID` is stable. `Source` is `USB3 <section>` = USB 3.2 Specification Revision 1.1 (June 2022), or `defined here` (README.md section 8).\nEvery row has a negative test (`crates/usb3/tests/negatives.rs`) that must report exactly that ID. The PIPE USB-mode rules (`U3-PIPE-*`) are in `pipe_rules.md`.\n\n| ID | Name | Source | Rule |\n|----|------|--------|------|\n",
    );
    for r in Rule::ALL {
        s.push_str(&format!("| {} | {:?} | {} | {} |\n", r.id(), r, r.cite(), r.text()));
    }
    s
}

#[test]
fn catalogue_matches_the_rule_enum() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/usb3/rules.md");
    let want = render();
    if std::env::var_os("USB3_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/usb3/rules.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/usb3/rules.md (run with USB3_WRITE_CATALOGUE=1)");
    assert_eq!(have, want, "docs/ref/usb3/rules.md is out of date with the Rule enum");
    let mut ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "duplicate rule ids");
    for r in Rule::ALL {
        assert!(!r.cite().is_empty() && !r.text().is_empty());
    }
    eprintln!("catalogue: {n} rules");
}
