// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! The rule catalogue gate: `docs/ref/usb4-ll/rules.md` lists exactly the rules of the `Rule` enum, and every rule has a negative test: its ID appears in
//! a negative test source (`tests/neg*.rs`). `USB4LL_WRITE_CATALOGUE=1 cargo test -p usb4-ll --test catalogue` regenerates the file.

use usb4_ll::Rule;

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# USB4 Logical Layer rule catalogue\n\nGenerated from the `usb4_ll::Rule` enum by `crates/usb4-ll/tests/catalogue.rs` (`USB4LL_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.\n`ID` is stable. `Source` is `USB4 <section>` = USB4 Specification 2.0 (November 2025), `RT <section>` = USB4 Re-Timer Specification 2.0, or `defined here` (README.md section 8).\nEvery row has a negative test (`crates/usb4-ll/tests/neg*.rs`) that must report that ID.\n\n| ID | Name | Source | Rule |\n|----|------|--------|------|\n",
    );
    for r in Rule::ALL {
        s.push_str(&format!("| {} | {:?} | {} | {} |\n", r.id(), r, r.cite(), r.text()));
    }
    s
}

#[test]
fn catalogue_matches_the_rule_enum() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/usb4-ll/rules.md");
    let want = render();
    if std::env::var_os("USB4LL_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/usb4-ll/rules.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/usb4-ll/rules.md (run with USB4LL_WRITE_CATALOGUE=1)");
    assert_eq!(have, want, "docs/ref/usb4-ll/rules.md is out of date with the Rule enum");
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

#[test]
fn every_rule_has_a_negative_test() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests");
    let mut text = String::new();
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if name.starts_with("neg") && name.ends_with(".rs") {
            text.push_str(&std::fs::read_to_string(&p).unwrap());
        }
    }
    let mut missing = Vec::new();
    for r in Rule::ALL {
        // the ID as a quoted literal, e.g. "U4L-S1" (and not as a prefix of "U4L-S10")
        let lit = format!("\"{}\"", r.id());
        if !text.contains(&lit) {
            missing.push(r.id());
        }
    }
    assert!(missing.is_empty(), "rules without a negative test: {missing:?}");
}
