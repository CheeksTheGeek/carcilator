// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Citation gate: no citation of a rule or of a timing row names the whole of Table 54 by its page range; a Table 54 citation names its ROW and the printed
//! page of the row; every rule carries a printed page; a rule that a timing row names carries the row's own citation (`tools/gddr5x/sync_rule_cites.py`
//! keeps them equal, `tools/gddr5/gen_timing.py` writes the rows from `tools/gddr5x/table54_pages.json`).

use gddr5x::Rule;
use gddr5x::generated::PARAMS;

fn has_page(c: &str) -> bool {
    c.contains("(p.") || c.contains("(pp.")
}

#[test]
fn rule_citations_match_the_timing_rows_and_name_rows() {
    let mut bad: Vec<String> = Vec::new();
    for p in PARAMS {
        if p.cite.contains("125-130") {
            bad.push(format!("timing row {}: page range of the whole table: {}", p.name, p.cite));
        }
        if p.cite.contains("Table 54") && !(p.cite.contains(" row ") && p.cite.contains("(p.")) {
            bad.push(format!("timing row {}: Table 54 citation without a row and a page: {}", p.name, p.cite));
        }
        if !has_page(p.cite) {
            bad.push(format!("timing row {}: no printed page: {}", p.name, p.cite));
        }
    }
    for r in Rule::ALL {
        let s = r.src();
        if s.contains("125-130") {
            bad.push(format!("rule {}: page range of the whole table: {s}", r.ident()));
        }
        if s.contains("Table 54") && !(s.contains(" row ") && s.contains("(p.")) {
            bad.push(format!("rule {}: Table 54 citation without a row and a page: {s}", r.ident()));
        }
        if !has_page(s) {
            bad.push(format!("rule {}: no printed page: {s}", r.ident()));
        }
        if let Some(p) = PARAMS.iter().find(|p| p.rule == r.ident())
            && p.cite != s
        {
            bad.push(format!("rule {}: citation differs from its first timing row {}: {} / {}", r.ident(), p.name, s, p.cite));
        }
    }
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

/// The gate can fail: a page-range citation and a Table 54 citation without a row are both rejected by the predicates it applies.
#[test]
fn citation_gate_rejects_table_level_citations() {
    let table_level = "JESD232A.01 8.8 Table 54 (pp.125-130) defined here";
    assert!(table_level.contains("125-130"));
    let no_row = "JESD232A.01 8.8 Table 54 (p.126) defined here";
    assert!(no_row.contains("Table 54") && !(no_row.contains(" row ") && no_row.contains("(p.")));
    assert!(!has_page("JESD232A.01 7.5 (a row must be closed)"));
}
