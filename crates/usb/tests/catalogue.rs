// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/usb2/rules.md` lists exactly the rules of the `Rule` and `UtmiRule` enums (ID, name, source,
//! text). The negative-test gates (`tests/negatives.rs`) iterate `Rule::ALL` / `UtmiRule::ALL` with an exhaustive `match`, so a rule
//! without a negative test cannot exist. `USB_WRITE_CATALOGUE=1 cargo test -p usb --test catalogue` regenerates the file.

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
        ("USB 2.0 protocol rules", "`usb::Rule`: P = packet fields, X = transactions and data toggle, D = standard requests and descriptors, L = line signalling and timing. Source: `usb_20.pdf` (USB 2.0 base text, 2025-06-03 package; errata applied: README section 0) by section / table; `defined here` marks a choice the specification leaves open.", rows!(usb::Rule)),
        ("UTMI / UTMI+ interface rules", "`usb::UtmiRule`: checked at the pins between link and PHY. Source: UTMI 1.05 (public); UTMI+ additions from the USB3500 datasheet (secondary; the UTMI+ and ULPI specifications were not obtainable).", rows!(usb::UtmiRule)),
    ]
}

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# USB rule catalogue\n\nGenerated from the `Rule` / `UtmiRule` enums by `tests/catalogue.rs` (`USB_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.\n`ID` is stable. `Source` is the document and section, or `defined here` (see README.md for the reasoning behind each such choice).\nEvery row has a negative test (`tests/negatives.rs`) that must report exactly that ID; what the models do not check is listed in README.md under \"Not checked\".\n",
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
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/usb2/rules.md");
    let want = render();
    if std::env::var_os("USB_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/usb2/rules.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/usb2/rules.md (run with USB_WRITE_CATALOGUE=1)");
    assert_eq!(have, want, "docs/ref/usb2/rules.md is out of date with the Rule enums");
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
    eprintln!("catalogue: {n} rules");
}
