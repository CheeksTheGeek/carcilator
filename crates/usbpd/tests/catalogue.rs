// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/usbpd/rules.md` lists exactly the rules of the `Rule` enum (ID, name, source, text). The negative-test gate (`tests/negatives.rs`)
//! iterates `Rule::ALL` with an exhaustive `match`, so a rule without a negative test cannot exist. `USBPD_WRITE_CATALOGUE=1 cargo test -p usbpd --test catalogue` regenerates the file.

use usbpd::Rule;

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# USB Type-C / USB PD rule catalogue\n\nGenerated from the `usbpd::Rule` enum by `crates/usbpd/tests/catalogue.rs` (`USBPD_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.\n`ID` is stable. `Source` is `PD n` = USB Power Delivery R3.3 V1.0 section / table, `PD-ECN name` = an R3.2 V1.2 ECN folded into R3.3, `TC n` = USB Type-C R2.5, `TCPCI n` = USB Type-C Port Controller Interface R2 V1.3, or `defined here` (README.md section 3).\nEvery row has a negative test (`crates/usbpd/tests/negatives.rs`) that must report exactly that ID.\n\n| ID | Name | Source | Rule |\n|----|------|--------|------|\n",
    );
    for r in Rule::ALL {
        s.push_str(&format!("| {} | {:?} | {} | {} |\n", r.id(), r, r.cite(), r.text()));
    }
    s
}

#[test]
fn catalogue_matches_the_rule_enum() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/usbpd/rules.md");
    let want = render();
    if std::env::var_os("USBPD_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/usbpd/rules.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/usbpd/rules.md (run with USBPD_WRITE_CATALOGUE=1)");
    assert_eq!(have, want, "docs/ref/usbpd/rules.md is out of date with the Rule enum");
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
