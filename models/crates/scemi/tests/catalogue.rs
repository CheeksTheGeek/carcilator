// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `docs/ref/scemi/rules.md` is the rule enums, written out: this test fails when they differ.
//! Regenerate with `SCEMI_WRITE_CATALOGUE=1 cargo test -p scemi --test catalogue`.

use scemi::rules::{FuncRule, MacroRule, PipeRule, Rule};
use std::collections::HashSet;

fn render() -> String {
    let mut s = String::new();
    s.push_str("<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n");
    s.push_str("<!-- Generated from crates/scemi/src/rules.rs by tests/catalogue.rs: do not edit. -->\n");
    s.push_str("# SCE-MI rule catalogue\n\n");
    s.push_str("Every rule the `scemi` checkers report, with the section of the SCE-MI 2.4 standard it comes from (or `defined here` where the standard leaves a choice open). A fault run counts only when its own rule ID appears in the output.\n");
    for (title, rules) in [
        ("Pipes (`SCEMI-P-*`, sections 4.8 and 5.8)", PipeRule::ALL.iter().map(|r| Rule::Pipe(*r)).collect::<Vec<_>>()),
        ("Function-based interface (`SCEMI-F-*`, sections 4.7 and 5.6)", FuncRule::ALL.iter().map(|r| Rule::Func(*r)).collect()),
        ("Macro-based interface (`SCEMI-M-*`, sections 4.4, 5.2 and 5.4)", MacroRule::ALL.iter().map(|r| Rule::Macro(*r)).collect()),
    ] {
        s.push_str(&format!("\n## {title}\n\n| ID | Source | Rule |\n|----|--------|------|\n"));
        for r in rules {
            s.push_str(&format!("| `{}` | {} | {} |\n", r.id(), r.cite(), r.text()));
        }
    }
    s
}

#[test]
fn catalogue_matches_the_rule_enums() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/scemi/rules.md");
    let want = render();
    if std::env::var_os("SCEMI_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write catalogue");
    }
    let have = std::fs::read_to_string(path).unwrap_or_default();
    assert_eq!(have, want, "docs/ref/scemi/rules.md is stale: run with SCEMI_WRITE_CATALOGUE=1");
}

#[test]
fn ids_are_unique_and_cited() {
    let mut seen = HashSet::new();
    for r in Rule::all() {
        assert!(seen.insert(r.id()), "duplicate rule ID {}", r.id());
        assert!(r.id().starts_with("SCEMI-"));
        assert!(!r.cite().is_empty() && !r.text().is_empty());
    }
}
