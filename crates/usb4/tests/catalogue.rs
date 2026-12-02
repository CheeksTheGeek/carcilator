// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/usb4/rules.md` lists exactly the rules of the `Rule` enum (ID, name, source, text). The negative-test gate (`tests/negatives.rs`) iterates
//! `Rule::ALL` with an exhaustive `match`, so a rule without a negative test cannot exist. `USB4_WRITE_CATALOGUE=1 cargo test -p usb4 --test catalogue` regenerates the file.

use usb4::Rule;

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# USB4 rule catalogue\n\nGenerated from the `usb4::Rule` enum by `crates/usb4/tests/catalogue.rs` (`USB4_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.\n`ID` is stable. `Source` is `USB4 <section>` = USB4 Specification 2.0 (November 2025), `ECN-V2 <title>`, `DROM`, `IDS` or `CMG` for the companion documents, or `defined here` (README.md section 5).\nEvery row has a negative test (`crates/usb4/tests/negatives.rs`) that must report exactly that ID.\n\n| ID | Name | Source | Rule |\n|----|------|--------|------|\n",
    );
    for r in Rule::ALL {
        s.push_str(&format!("| {} | {:?} | {} | {} |\n", r.id(), r, r.cite(), r.text()));
    }
    s
}

#[test]
fn catalogue_matches_the_rule_enum() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/usb4/rules.md");
    let want = render();
    if std::env::var_os("USB4_WRITE_CATALOGUE").is_some() {
        std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap()).unwrap();
        std::fs::write(path, &want).expect("write docs/ref/usb4/rules.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/usb4/rules.md (run with USB4_WRITE_CATALOGUE=1)");
    assert_eq!(have, want, "docs/ref/usb4/rules.md is out of date with the Rule enum");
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
