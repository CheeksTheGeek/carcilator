// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate of the HDMI 2.0 / 2.1 rules: `docs/ref/hdmi/rules2.md` lists exactly the rules of the enums in `sets()` (ID, name, since, source, text, version history).
//! Rule IDs are `HDMI2-*` (2.0) and `HDMI21-*` (2.1); `hdmi::rev::since` derives the revision from the prefix and `hdmi::rev::vers` gives the per-revision history.
//! `HDMI_WRITE_CATALOGUE=1 cargo test -p hdmi --test catalogue2` regenerates the file from the enums (review the diff). Add a slice's enum with ONE line in `sets()`.

use hdmi::rev;

struct Row {
    id: &'static str,
    name: String,
    cite: &'static str,
    text: &'static str,
}

#[allow(unused_macros)]
macro_rules! rows {
    ($t:ty) => {
        <$t>::ALL.iter().map(|r| Row { id: r.id(), name: format!("{r:?}"), cite: r.cite(), text: r.text() }).collect::<Vec<Row>>()
    };
}

fn sets() -> Vec<(&'static str, &'static str, Vec<Row>)> {
    vec![
        // (title, intro, rows!(Enum)),   one line per slice enum
        ("TMDS scrambling and clock ratio", "Link checker `hdmi::link20::Link20` (rules of `hdmi::rules20::ScrRule`): scrambling (6.1.2), scrambler status and the TMDS bit clock ratio (6.1.3).", rows!(hdmi::rules20::ScrRule)),
        ("SCDC", "`hdmi::link20::Link20` (rules of `hdmi::rules20::ScdcRule`) on the register file `hdmi::scdc::Scdc` (10.4.1 .. 10.4.3).", rows!(hdmi::rules20::ScdcRule)),
        ("SCDC Read Request", "`hdmi::link20::Link20::bus` (rules of `hdmi::rules20::RrRule`), driver `hdmi::scdc::ReadRequest` (10.4.4).", rows!(hdmi::rules20::RrRule)),
        ("YCbCr 4:2:0", "`hdmi::link20::Link20` (rules of `hdmi::rules20::YccRule`) (7.1).", rows!(hdmi::rules20::YccRule)),
        ("HF-VSDB (E-EDID)", "`hdmi::hf_vsdb::check` (rules of `hdmi::hf_vsdb::HfRule`) (10.3.2).", rows!(hdmi::hf_vsdb::HfRule)),
        ("FRL link (HDMI 2.1 section 6.4.2, 6.5, 6.6)", "Fixed Rate Link: `F` framing / packets / coding, `R` Reed-Solomon, `L` lane lock and character errors, `T` link training. `docs/ref/hdmi/README-frl.md`.", rows!(hdmi::frl::rules::Rule)),
        ("ALLM / HF-VSIF (HDMI21-L)", "Auto Low-Latency Mode and the HDMI Forum Vendor Specific InfoFrame (2.1 only).", rows!(hdmi::ext::rules::AllmRule)),
        ("Extended Metadata Packet transport (HDMI21-M)", "EMP framing, data set fields, MTW / FAPA transport (2.1 only).", rows!(hdmi::ext::rules::EmpRule)),
        ("eARC Common Mode Data Channel (HDMI21-A1..A37)", "eARC discovery, heartbeat, transactions, registers and the Capabilities Data Structure (2.1 only).", rows!(hdmi::earc_rules::EarcRule)),
        ("eARC Differential Mode Audio Channel (HDMI21-A38..A50)", "eARC audio transport: falling-edge-modulated biphase-mark, IEC 60958 framing, channel status, ECC and U-bit messages (2.1 only).", rows!(hdmi::earc_rules::DmacRule)),
        ("VRR / FVA / Video Timing EMP (HDMI21-V)", "Variable Refresh Rate, Fast Vactive and the Video Timing data set (2.1 only).", rows!(hdmi::ext::rules::VrrRule)),
    ]
}

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# HDMI 2.0 / 2.1 rule catalogue\n\nGenerated from the rule enums by `tests/catalogue2.rs` (`HDMI_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.\n`ID` is stable; `Since` is the specification revision that introduced the rule (`HDMI2-*`: 2.0, `HDMI21-*`: 2.1); `Source` is a section of the HDMI Specification Version 2.1 (which contains the 2.0 text; the 2.0 document is cited as `H20`) or `defined here`; `History` is how the rule's text or limit differs between revisions (`all`: identical).\n",
    );
    for (p, intro, rows) in sets() {
        s.push_str(&format!("\n## {p}\n\n{intro}\n\n| ID | Name | Since | Source | Rule | History |\n|----|------|-------|--------|------|---------|\n"));
        for r in rows {
            s.push_str(&format!("| {} | {} | {} | {} | {} | {} |\n", r.id, r.name, rev::since(r.id).name(), r.cite, r.text, rev::vers(r.id)));
        }
    }
    s.push_str(
        "\n## FRL rules excluded from any compliance claim\n\nThe verdict of these rules depends on a table that is in a companion spreadsheet of the specification (Table 4-1), not in the specification text, and was not available: the model's version of it is a documented construction (`README-frl.md` section 3), so nothing is claimed about a real device for these rules. They are tested against the construction only.\n\n| ID | Needed table |\n|----|--------------|\n",
    );
    for r in hdmi::frl::rules::Rule::ALL {
        if let Some(why) = r.unverified_input() {
            s.push_str(&format!("| {} | {} |\n", r.id(), why));
        }
    }
    s
}

#[test]
fn catalogue_matches_the_rule_enums() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/hdmi/rules2.md");
    let want = render();
    if std::env::var_os("HDMI_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/hdmi/rules2.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/hdmi/rules2.md (run with HDMI_WRITE_CATALOGUE=1)");
    assert_eq!(have, want, "docs/ref/hdmi/rules2.md is out of date with the rule enums");
    let mut ids: Vec<&str> = Vec::new();
    for (_, _, rows) in sets() {
        for r in &rows {
            assert!(!r.cite.is_empty() && !r.text.is_empty());
            assert!(r.id.starts_with("HDMI2-") || r.id.starts_with("HDMI21-"), "{}: not a 2.x id", r.id);
            ids.push(r.id);
        }
    }
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "duplicate rule ids");
    println!("catalogue2: {n} rules");
}

#[test]
fn every_citation_is_a_section_or_defined_here() {
    for (_, _, rows) in sets() {
        for r in rows {
            let ok = r.cite.contains("defined here") || r.cite.chars().any(|c| c.is_ascii_digit()) || r.cite.contains("Appendix");
            assert!(ok, "{}: {}", r.id, r.cite);
        }
    }
}
