// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/dp/rules.md` lists exactly the rules of the `Rule` enum (ID, name, source, text). The negative-test gate (`tests/negatives.rs`) iterates
//! `Rule::ALL` with an exhaustive `match`, so a rule without a negative test cannot exist. `DP_WRITE_CATALOGUE=1 cargo test -p dp --test catalogue` regenerates the file.

use dp::Rule;

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# DisplayPort rule catalogue\n\nGenerated from the `dp::Rule` enum by `crates/dp/tests/catalogue.rs` (`DP_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.\n`ID` is stable. `Source` is `DP2 <section>` = VESA DisplayPort Standard 2.0, `CTS-LL <test>` = DisplayPort Link Layer Compliance Test Standard 1.0, or `defined here` (README.md section 10).\nEvery row has a negative test (`crates/dp/tests/negatives.rs`) that must report exactly that ID.\n\n| ID | Name | Source | Rule |\n|----|------|--------|------|\n",
    );
    for r in Rule::ALL {
        s.push_str(&format!("| {} | {:?} | {} | {} |\n", r.id(), r, r.cite(), r.text()));
    }
    s
}

#[test]
fn catalogue_matches_the_rule_enum() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/dp/rules.md");
    let want = render();
    if std::env::var_os("DP_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/dp/rules.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/dp/rules.md (run with DP_WRITE_CATALOGUE=1)");
    assert_eq!(have, want, "docs/ref/dp/rules.md is out of date with the Rule enum");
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
