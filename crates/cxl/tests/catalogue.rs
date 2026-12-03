// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/cxl/rules.md` lists exactly the rules of the `Rule` enum; the history data covers exactly the same rules; IDs are unique; every
//! rule has a citation, a statement and an anchor. `CXL_WRITE_CATALOGUE=1 cargo test -p cxl --test catalogue` regenerates `rules.md`; `tools/cxl/hist.py` regenerates the
//! history (`tools/cxl/hist.py --check` is the gate against the specification texts).

use cxl::Rule;
use cxl::rev::{CxlRev, applies, clause, intro};

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# CXL rule catalogue\n\nGenerated from the `cxl::Rule` enum by `crates/cxl/tests/catalogue.rs` (`CXL_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.\n`ID` is stable. `Source` is the clause of CXL 4.0 (\"defined here\" marks a number or choice the specification leaves open). The revision each rule first appeared in and its clause in every revision are in `history.md`.\nEvery row has a negative test (`crates/cxl/tests/negatives.rs`) that must report exactly that ID.\n\n| ID | Name | Intro | Source | Rule |\n|----|------|-------|--------|------|\n",
    );
    for r in Rule::ALL {
        s.push_str(&format!("| {} | {:?} | {} | {} | {} |\n", r.id(), r, intro(*r).label(), r.cite(), r.text()));
    }
    s
}

#[test]
fn catalogue_matches_the_rule_enum() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/cxl/rules.md");
    let want = render();
    if std::env::var_os("CXL_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/cxl/rules.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/cxl/rules.md (run with CXL_WRITE_CATALOGUE=1)");
    assert_eq!(have, want, "docs/ref/cxl/rules.md is out of date with the Rule enum");
    let mut ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "duplicate rule ids");
    for r in Rule::ALL {
        assert!(!r.cite().is_empty() && !r.text().is_empty() && !r.anchor().is_empty(), "{}", r.id());
        assert_eq!(Rule::from_id(r.id()), Some(*r));
    }
    eprintln!("catalogue: {n} rules");
}

#[test]
fn history_covers_every_rule_and_is_consistent() {
    let md = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/cxl/history.md")).expect("history.md (run tools/cxl/hist.py)");
    for r in Rule::ALL {
        let i = intro(*r);
        // the rule is present (has a clause) in its introduction revision and in 4.0
        assert!(clause(*r, i).is_some(), "{} has no clause in its introduction revision {}", r.id(), i.label());
        assert!(clause(*r, CxlRev::V4_0).is_some(), "{} has no clause in 4.0", r.id());
        assert!(applies(*r, CxlRev::V4_0) && applies(*r, i));
        if i > CxlRev::V1_0 {
            // not present in the revision before its introduction (by construction of the anchor search)
            let before = CxlRev::ALL[i as usize - 1];
            assert!(clause(*r, before).is_none(), "{} present in {} before its introduction", r.id(), before.label());
            assert!(!applies(*r, before));
        }
        assert!(md.contains(&format!("| {} |", r.id())), "history.md has no row for {}", r.id());
    }
}

#[test]
fn rev_parse() {
    assert_eq!(CxlRev::parse("3.2"), Some(CxlRev::V3_2));
    assert_eq!(CxlRev::parse("V4_0"), Some(CxlRev::V4_0));
    assert_eq!(CxlRev::parse("5.0"), None);
    assert!(CxlRev::V1_1 < CxlRev::V2_0);
}
