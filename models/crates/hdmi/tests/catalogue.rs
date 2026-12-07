// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/hdmi/rules.md` lists exactly the rules of the four `Rule` enums (ID, name, source, text). Every rule has a negative:
//! `link_neg.rs` and `edid_ddc.rs` iterate `ALL` of their enums with exhaustive matches, `cec.rs` and `boundaries.rs` cover the CEC and limit rules.
//! `HDMI_WRITE_CATALOGUE=1 cargo test -p hdmi --test catalogue` regenerates the file from the enums (review the diff).

use hdmi::rules::{CecRule, DdcRule, EdidRule, Rule};

struct Row {
    id: &'static str,
    name: String,
    cite: &'static str,
    text: &'static str,
}

macro_rules! rows {
    ($t:ty) => {
        <$t>::ALL.iter().map(|r| Row { id: r.id(), name: format!("{r:?}"), cite: r.cite(), text: r.text() }).collect::<Vec<Row>>()
    };
}

fn all() -> Vec<(&'static str, &'static str, Vec<Row>)> {
    vec![
        ("TMDS link", "Link checker (`hdmi::rules::Rule`, `hdmi::checker`): coding C, periods P, guard bands G, islands I, DVI / HDMI mode M, BCH B, packet formats K, audio A, deep colour D, InfoFrame cadence F, video V.", rows!(Rule)),
        ("E-EDID", "E-EDID checker (`hdmi::rules::EdidRule`, `hdmi::edid::check`). The base block header and checksum are VESA E-EDID, named by HDMI 8.3 but not specified in it.", rows!(EdidRule)),
        ("DDC and HPD", "E-DDC and Hot Plug Detect checker (`hdmi::rules::DdcRule`, `hdmi::ddc::DdcChecker`). The I2C timing is `periph::i2c::Checker` in Standard mode (rules I2C-*).", rows!(DdcRule)),
        ("CEC", "CEC line checker (`hdmi::rules::CecRule`, `hdmi::cec::CecChecker`), Supplement 1.", rows!(CecRule)),
    ]
}

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# HDMI rule catalogue\n\nGenerated from the `Rule` enums by `tests/catalogue.rs` (`HDMI_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.\n`ID` is stable. `Source` is a section of the HDMI Specification Version 1.4 (\"CEC n\": Supplement 1) or `defined here` (see README.md for the reasoning behind each such choice).\n",
    );
    for (p, intro, rows) in all() {
        s.push_str(&format!("\n## {p}\n\n{intro}\n\n| ID | Name | Source | Rule |\n|----|------|--------|------|\n"));
        for r in rows {
            s.push_str(&format!("| {} | {} | {} | {} |\n", r.id, r.name, r.cite, r.text));
        }
    }
    s
}

#[test]
fn catalogue_matches_the_rule_enums() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/hdmi/rules.md");
    let want = render();
    if std::env::var_os("HDMI_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/hdmi/rules.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/hdmi/rules.md (run with HDMI_WRITE_CATALOGUE=1)");
    assert_eq!(have, want, "docs/ref/hdmi/rules.md is out of date with the Rule enums");
    let mut ids: Vec<&str> = Vec::new();
    for (_, _, rows) in all() {
        for r in &rows {
            assert!(!r.cite.is_empty() && !r.text.is_empty());
            ids.push(r.id);
        }
    }
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "duplicate rule ids");
    println!("catalogue: {n} rules ({} link, {} EDID, {} DDC/HPD, {} CEC)", Rule::ALL.len(), EdidRule::ALL.len(), DdcRule::ALL.len(), CecRule::ALL.len());
}

#[test]
fn every_citation_is_a_section_or_defined_here() {
    // a citation names a section of the specification (a digit or an appendix letter) or says "defined here"
    for (_, _, rows) in all() {
        for r in rows {
            let ok = r.cite.contains("defined here") || r.cite.chars().any(|c| c.is_ascii_digit()) || r.cite.contains("Appendix");
            assert!(ok, "{}: {}", r.id, r.cite);
        }
    }
}

#[test]
fn the_mutation_feature_is_never_a_default_feature() {
    let toml = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
    assert!(toml.contains("mutation = []"));
    assert!(!toml.contains("default ="), "the mutation hook must not be enabled by default");
    assert!(!hdmi::mutation::FEATURE_ON || std::env::var_os("HDMI_MUTATE").is_some() || cfg!(feature = "mutation"));
}
