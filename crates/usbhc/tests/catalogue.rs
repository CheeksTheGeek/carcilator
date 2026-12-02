// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/usbhc/rules.md` lists exactly the rules of the four checkers (ID, name, source, text). Every
//! rule has an exact negative in `tests/{xhci_rules,uhci,ohci,ehci}.rs` (each iterates its rule enum through an exhaustive `match`).
//! `USBHC_WRITE_CATALOGUE=1 cargo test -p usbhc --test catalogue` regenerates the file.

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
        ("xHCI (`usbhc::xhci::checker::Rule`)", "R = registers and initialisation, D = doorbells, T = rings and TRBs, C = commands and contexts, P = ports, V = what the controller shows the driver. Source: Intel xHCI Revision 2.0 by section.", rows!(usbhc::xhci::checker::Rule)),
        ("UHCI (`usbhc::uhci::UhciRule`)", "Source: Intel Universal Host Controller Interface Design Guide, revision 1.1.", rows!(usbhc::uhci::UhciRule)),
        ("OHCI (`usbhc::ohci::OhciRule`)", "Source: OpenHCI Open Host Controller Interface Specification for USB, release 1.0a.", rows!(usbhc::ohci::OhciRule)),
        ("EHCI (`usbhc::ehci::EhciRule`)", "Source: Intel Enhanced Host Controller Interface Specification for USB, revision 1.0.", rows!(usbhc::ehci::EhciRule)),
    ]
}

fn render() -> String {
    let mut s = String::from("<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# USB host controller rule catalogue\n\nGenerated from the rule enums by `crates/usbhc/tests/catalogue.rs` (`USBHC_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.\n`ID` is stable. `Source` is the document and section; `defined here` marks a number the specification leaves open. Every row has a negative test that must report exactly that ID.\n");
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
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/usbhc/rules.md");
    let want = render();
    if std::env::var_os("USBHC_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/usbhc/rules.md");
    }
    assert_eq!(std::fs::read_to_string(path).expect("docs/ref/usbhc/rules.md (USBHC_WRITE_CATALOGUE=1 regenerates it)"), want);
    let mut ids: Vec<&str> = Vec::new();
    for (_, _, rows) in all() {
        for r in &rows {
            ids.push(r.id);
        }
    }
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "rule IDs are unique");
    assert!(n >= 80, "{n} rules");
}

#[test]
fn every_citation_names_a_document_and_a_section() {
    for (_, _, rows) in all() {
        for r in rows {
            let ok = r.cite.contains("xHCI") || r.cite.contains("UHCI") || r.cite.contains("OHCI") || r.cite.contains("EHCI");
            assert!(ok && r.cite.chars().any(|c| c.is_ascii_digit()), "{} {}: citation {:?}", r.id, r.name, r.cite);
            assert!(r.text.len() > 20);
        }
    }
}
