// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The revision table of `pcie-rev` against its independent oracle, for every rule ID of the GPL-3.0-or-later `pcievhost` checkers.
//!
//! The unit tests of `pcievhost` (which may not depend on this proprietary crate) show that each negative test raises exactly its rule and that a
//! `RevFilter` keeps or drops a finding as its table says (with a stand-in table, `specrev::test_applies`). What they cannot show is that the REAL table
//! (`pcie_rev::applies_index`) says the right thing for those rule IDs; this test does, for all of them: at every Base revision a `RevFilter` over
//! `applies_index` keeps rule `id` exactly when the hand-written oracle (`pcie_rev::oracle::applies`) says the rule exists there.

use pcie_rev::SpecRev;
use pcievhost::specphy::{checker, l0plink, retfwd, retltssm};
use pcievhost::specrev::{RevFilter, SpecRev as G};

fn ids() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = Vec::new();
    v.extend(checker::RULES.iter().map(|r| r.id));
    v.extend(retfwd::RULES.iter().map(|r| r.id));
    v.extend(retltssm::RULES.iter().map(|r| r.id));
    v.extend(l0plink::RULES.iter().map(|r| r.id));
    v
}

#[test]
fn every_pcievhost_rule_id_is_filtered_as_the_oracle_says() {
    let ids = ids();
    assert!(ids.len() > 100, "only {} rule IDs: a table went missing", ids.len());
    let mut kept_somewhere_not_everywhere = 0;
    for id in &ids {
        let mut kept = 0;
        for (i, r) in SpecRev::ALL.iter().enumerate() {
            let f = RevFilter { rev: G::ALL[i], applies: pcie_rev::applies_index };
            let want = pcie_rev::oracle::applies(id, *r);
            assert_eq!(f.keeps(id), want, "{id} at spec_rev {}", G::ALL[i].label());
            kept += usize::from(want);
        }
        assert!(kept >= 1, "{id} exists at no revision");
        kept_somewhere_not_everywhere += usize::from(kept < SpecRev::ALL.len());
    }
    // the table is not trivially "every rule at every revision"
    assert!(kept_somewhere_not_everywhere > 0);
}
