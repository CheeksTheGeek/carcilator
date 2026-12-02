// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The revision history of the rules (`dp::rev`, `docs/ref/dp/versions.md`, `docs/ref/dp/versions-data.tsv`): every rule has a feature with a history, `versions.md` is generated and
//! gated, the generated table is complete and consistent with the revision gates the checker applies.

use dp::Rule;
use dp::rev::{self, Rev};

#[test]
fn versions_md_matches_its_sources() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/dp/versions.md");
    let want = rev::render();
    if std::env::var_os("DP_WRITE_VERSIONS").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/dp/versions.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/dp/versions.md (run with DP_WRITE_VERSIONS=1)");
    assert_eq!(have, want, "docs/ref/dp/versions.md is out of date");
    eprintln!("versions: {} rules, {} generated rows", Rule::ALL.len(), rev::rows().len());
}

#[test]
fn every_rule_has_a_feature_with_a_history() {
    for r in Rule::ALL {
        let f = rev::feature(*r);
        let c = rev::clauses(*r);
        assert!(!c.is_empty(), "{} {:?}: feature {f} has no row in versions-data.tsv", r.id(), r);
        assert_eq!(rev::since(*r), c[0].0, "{}", r.id());
        // a feature never disappears again once a revision has it, except that DP 1.1 / 1.1a (and 1.4a folded into 2.0) can lack a phrase
        assert!(c.iter().all(|x| x.0 >= rev::since(*r)));
    }
}

#[test]
fn the_table_knows_when_each_feature_arrived() {
    // anchors the table against what the specifications say about their own history ("New to DP v1.4", Table 2-203): the features that the checker gates on
    let since = |k: &str| rev::feature_since(k).unwrap_or_else(|| panic!("feature {k} missing"));
    assert_eq!(since("aux_manchester"), Rev::V10);
    assert_eq!(since("lt_cr"), Rev::V10);
    assert_eq!(since("interlace"), Rev::V10);
    assert_eq!(since("enhanced_framing"), Rev::V11);
    assert_eq!(since("rate_hbr2"), Rev::V12);
    assert_eq!(since("lt_tps3"), Rev::V12);
    assert_eq!(since("lt_aux_rd_interval"), Rev::V12);
    assert_eq!(since("mst"), Rev::V12);
    assert_eq!(since("mst_sideband"), Rev::V12);
    assert_eq!(since("rate_hbr3"), Rev::V14);
    assert_eq!(since("lt_tps4"), Rev::V14);
    assert_eq!(since("fec"), Rev::V14);
    assert_eq!(since("dsc"), Rev::V14);
    assert_eq!(since("lttpr"), Rev::V14);
    assert_eq!(since("ext_wake"), Rev::V14);
    assert_eq!(since("sdp_infoframe"), Rev::V14);
    assert_eq!(since("sdp_pps"), Rev::V14);
    assert_eq!(since("g128"), Rev::V20);
    assert_eq!(since("panel_replay"), Rev::V20);
}

#[test]
fn rule_since_is_the_checkers_gate() {
    assert_eq!(rev::since(Rule::FecParity), Rev::V14);
    assert_eq!(rev::since(Rule::LttprMode), Rev::V14);
    assert_eq!(rev::since(Rule::PrConfig), Rev::V20);
    assert_eq!(rev::since(Rule::SyncSymbol), Rev::V20);
    assert_eq!(rev::since(Rule::UiBounds), Rev::V10);
    assert_eq!(rev::since(Rule::FeatureNotInRevision), Rev::V10);
}

#[test]
fn every_difference_names_a_rule_and_its_reason() {
    let d = rev::differences();
    assert!(d.len() >= 5);
    for (r, t) in d {
        assert!(Rule::ALL.contains(&r) && t.len() > 20, "{}", r.id());
    }
}
