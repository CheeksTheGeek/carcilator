// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/usb2/rules.md` lists exactly the rules of the rule enums (ID, name, source, text); the
//! revision documents `docs/ref/usb2/versions.md` (rule histories) and `docs/ref/usb2/ecn-audit.md` (every document of the package,
//! applied or not applicable) are generated from `usb::rev` and every rule ID they name must exist. The negative-test gates
//! (`tests/negatives.rs` and the per-protocol files) iterate the enums with an exhaustive `match`, so a rule without a negative test
//! cannot exist. `USB_WRITE_CATALOGUE=1 cargo test -p usb --test catalogue` regenerates the files.

use usb::rev::{AUDIT, HISTORY, Status, vers};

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
        ("USB 2.0 protocol rules", "`usb::Rule`: P = packet fields, X = transactions and data toggle, D = standard requests and descriptors, L = line signalling and timing. Source: `usb_20.pdf` (USB 2.0 base text, 2025-06-03 package; errata applied: README section 0) by section / table; `defined here` marks a choice the specification leaves open. Rules whose text depends on the revision are in `versions.md`.", rows!(usb::Rule)),
        ("UTMI / UTMI+ interface rules", "`usb::UtmiRule`: checked at the pins between link and PHY. Source: UTMI 1.05 (public); UTMI+ additions from the USB3500 datasheet (secondary; the UTMI+ and ULPI specifications were not obtainable).", rows!(usb::UtmiRule)),
        ("Connect timing and suspend current rules", "`usb::connect::ConnRule`: the Connect Timing ECN with its Update, the Suspend Current ECN. Digital events carry the analog quantities (VBUS crossing VSESS_VLD, the current in uA as a step function): defined here.", rows!(usb::connect::ConnRule)),
        ("Test mode and EHSET rules", "`usb::tm::TmRule`: USB 2.0 7.1.20 and 9.4.9 with the errata of 2000-12-07 / 2002-05-28 and the TEST_MODE selector ECN, and the Embedded Hi-speed Host Electrical Test procedure 1.01 (`EHSET_v1.01`).", rows!(usb::tm::TmRule)),
        ("HSIC rules", "`usb::hsic::HsicRule`: HSIC 1.0 (`High_Speed_Inter-Chip_1_0_final`), its ECN of 2012-05-21 and the Disconnect Supplement (AUX). Pin-level events with picosecond times; the bus states of Table 3-1; durations given as per USB 2.0 are those of USB 2.0 7.1.7.5 - 7.1.7.7.", rows!(usb::hsic::HsicRule)),
        ("Battery Charging 1.2 detection rules", "`usb::bc::BcRule`: Data Contact Detect, Primary and Secondary Detection of a portable device and the charging port side (CDP), from `BC1.2_plus_errata_2012-3-15` (3.2, 3.4, Table 5-5). The analog quantities are comparator and source on / off events: defined here. The PD connect timing is `USB-C1` (Connect Timing ECN).", rows!(usb::bc::BcRule)),
        ("eUSB2 rules (control messages, XeSE1, Configuration, RAP, Resume, HS forwarding, HSx)", "`usb::eusb2::EusbRule`: eUSB2 1.2 (`eUSB2_1p2_20211217`: 3.2 - 3.3, 4.2, 5, 6, Table 7-16) with its ECNs (Native Mode Auto-Resume, Repeater HS SYNC), the USB 2.0 eUSB2 repeater effects ECN, the Double Isochronous IN ECN and the eUSB2 V2.0 supplement. The pin-level rules are decoded from the resolved eD+ / eD- levels; the HS forwarding, HSx, disconnect and entry rules are over structured events (defined here). The analog electrical chapters (7.1 - 7.3) and the hybrid repeater (Appendix B) beyond the SYNC consumption of 8 bits are not modelled; the per-state repeater machines (5.2 - 5.4), the L0 signalling of 4.2.3 / 3.3.3, the native HS waveforms and the V2.0 compliance behaviour are the sections below.", rows!(usb::eusb2::EusbRule)),
        ("On-The-Go rules (SRP, HNP, ADP)", "`usb::otg::OtgRule`: the OTG and Embedded Host Supplement 2.0 (version 1.1a, 2012-07-27): Session Request Protocol (5.1), Host Negotiation Protocol (5.2, 5.3), Attach Detection Protocol (5.4), Table 5-1 signalling timing, the OTG descriptor (6.1) and the Device Capacitance ECN. VBUS valid, SE0, the pull-ups and the ADP capacitance measurement are digital events: defined here. TA_BCON_SDB (2.5 microseconds: the Greek mu glyph is lost in the text, the unit is read from the PDF page) is part of the A-device debounce rule OTG-26.", rows!(usb::otg::OtgRule)),
        ("OTG A-device state machine rules (OTG and EH 3.0 supplement)", "`usb::otg_a::AdevRule`: the A-device state machines of the OTG and Embedded Host Supplement to the USB 3.0 Specification revision 1.1 (`usb_otg_and_eh_3-0_release_1_1_10may2012`: 6.1 common states, 6.2 USB 3.0 A-device states, 6.4.6 timers, 5.4 Role Swap Protocol timing) with the USB 2.0 A-device states of OTG 2.0 7.1 and the B-connect debounce of OTG 2.0 5.2.3. The machine is the pair (USB 2.0 state, USB 3.0 state); the reference transition function is `usb::otg_a::next`. The priorities where the supplement lists conditions that can hold together, the sub-state selection of the LTSSM timers and the one percent after a single timer value are defined here (see the module header).", rows!(usb::otg_a::AdevRule)),
        ("eUSB2 repeater state machine rules", "`usb::eusb2_rsm::RsmRule`: eUSB2 1.2 chapter 5 (Default, the host repeater states of 5.3 and the peripheral repeater states of 5.4: 31 states, 36 decoded events, every transition in `usb::eusb2_rsm::TABLE` with its section). An event that is not in the exit list of a state leaves it (defined here).", rows!(usb::eusb2_rsm::RsmRule)),
        ("eUSB2 LS / FS L0 rules (digital ping, disconnect detect, glitch filtering)", "`usb::eusb2_l0::L0Rule`: eUSB2 1.2 4.2.3 (digital ping and disconnect detect in L0, L1 / L2 and at the end of Resume) and 3.3.3 (glitch filtering), over resolved eD+ / eD- levels with ps times. The pulse widths allow the 0.25 percent data rate tolerance of the UI (defined here).", rows!(usb::eusb2_l0::L0Rule)),
        ("eUSB2 native HS waveform rules", "`usb::eusb2_hsw::HswRule`: eUSB2 1.2 3.2, 4.2.3.3 (HS packets on the differential pair as J / K / eSE0 levels, the analog ping, the micro-SOF EOP of 8 UI) with the USB 2.0 7.1.8 - 7.1.13 and 8.1 - 8.3 packet formats; the eSE0 drive after a packet and the HS entry strobe are judged by EUSB-13 and EUSB-15. Widths are whole HS UI within 500 ppm (USB 2.0 7.1.11).", rows!(usb::eusb2_hsw::HswRule)),
        ("eUSB2 V2.0 compliance mode rules", "`usb::eusb2_v2::V2Rule`: the digital behaviour of the eUSB2 V2.0 supplement 3.7.5, 3.8.5, 3.8.6, 3.9.3, 3.9.4 (TP Trigger, test patterns of Table 3-19, Error Count, THSXIPDSD) as a streaming checker over bit times. The analog parts of 3.7 / 3.8 are not digital behaviour.", rows!(usb::eusb2_v2::V2Rule)),
        ("Link Power Management (L1) rules", "`usb::lpm::LpmRule`: the LPM ECN (`USB2_LinkPowerMangement_ECN[final]`) and its errata (`USB2-LPM-Errata-final`, BESL), the Phase-locked SOFs ECN. Limits are the ECN's Table 4-6 unless the text says `defined here`; revisions in `versions.md`.", rows!(usb::lpm::LpmRule)),
    ]
}

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# USB rule catalogue\n\nGenerated from the rule enums by `tests/catalogue.rs` (`USB_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.\n`ID` is stable. `Source` is the document and section, or `defined here` (see README.md for the reasoning behind each such choice).\nEvery row has a negative test (`tests/negatives.rs` and the per-protocol test files) that must report exactly that ID; what the models do not check is listed in README.md under \"Not checked\".\n",
    );
    for (p, intro, rows) in all() {
        s.push_str(&format!("\n## {p}\n\n{intro}\n\n| ID | Name | Source | Rule |\n|----|------|--------|------|\n"));
        for r in rows {
            s.push_str(&format!("| {} | {} | {} | {} |\n", r.id, r.name, r.cite, r.text));
        }
    }
    s
}

fn known_ids() -> Vec<&'static str> {
    all().into_iter().flat_map(|(_, _, rows)| rows.into_iter().map(|r| r.id)).collect()
}

fn render_versions() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# USB 2.0 rule revisions\n\nGenerated from `usb::rev::HISTORY` by `tests/catalogue.rs`. A checker holds the bus to a `Rev` (`CheckerCfg::rev`, `LpmChecker::new(rev)`, ...): `Rev::BASE` is the\nunamended text of 2000-04-27, `Rev::LATEST` (the default) applies every errata / ECN of the 2025-06-03 package; one document at a time can be added with `Rev::with`.\nThe table lists the rules whose text or limit differs between revisions, oldest first; every other rule is identical in all of them.\nEach row has a test that runs the same bus under the revision that accepts it and the one that does not (`tests/versions.rs`, `tests/lpm.rs`).\n\n| Rule | Revision history |\n|------|------------------|\n",
    );
    for h in HISTORY {
        s.push_str(&format!("| {} | {} |\n", h.id, vers(h.id).replace('|', "/")));
    }
    s
}

fn render_audit() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# ECN / errata audit of the USB 2.0 2025-06-03 package\n\nGenerated from `usb::rev::AUDIT` by `tests/catalogue.rs`; `tests/catalogue.rs` also checks that every rule ID named here exists in the catalogue\n(`rules.md`) and that every `Ecn` flag is carried by a row. **Applied** = the document changes a rule or a timing of a model and is a versioned rule or a rule of its own;\n**not applicable** = no rule can be written from it (electrical, mechanical, legal, informative), with the reason.\n\n| Document | Title | Status | Flag | Rules | What it changes / why not applicable |\n|----------|-------|--------|------|-------|--------------------------------------|\n",
    );
    for a in AUDIT {
        let st = if a.status == Status::Applied { "applied" } else { "not applicable" };
        let flag = a.ecn.map_or("-".to_string(), |e| e.name().to_string());
        let rules = if a.rules.is_empty() { "-".to_string() } else { a.rules.join(", ") };
        s.push_str(&format!("| `{}` | {} | {} | {} | {} | {} |\n", a.doc, a.title, st, flag, rules, a.note.replace('|', "/")));
    }
    s
}

fn check_file(name: &str, want: String) {
    let path = format!("{}/../../docs/ref/usb2/{name}", env!("CARGO_MANIFEST_DIR"));
    if std::env::var_os("USB_WRITE_CATALOGUE").is_some() {
        std::fs::write(&path, &want).unwrap_or_else(|e| panic!("write {path}: {e}"));
    }
    let have = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("{path} (run with USB_WRITE_CATALOGUE=1)"));
    assert_eq!(have, want, "docs/ref/usb2/{name} is out of date (USB_WRITE_CATALOGUE=1 regenerates it)");
}

#[test]
fn catalogue_matches_the_rule_enums() {
    check_file("rules.md", render());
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

#[test]
fn versions_and_the_ecn_audit_are_generated_and_name_real_rules() {
    check_file("versions.md", render_versions());
    check_file("ecn-audit.md", render_audit());
    let known = known_ids();
    for h in HISTORY {
        assert!(known.contains(&h.id), "versions: unknown rule {}", h.id);
        assert!(!h.changes.is_empty());
    }
    for a in AUDIT {
        for r in a.rules {
            assert!(known.contains(r), "audit row {}: unknown rule {r}", a.doc);
        }
        if a.status == Status::NotApplicable {
            assert!(a.rules.is_empty() && !a.note.is_empty(), "audit row {}: a not-applicable document names no rule and says why", a.doc);
        }
    }
    // every revision flag is carried by a row, and every flag a rule history names is one of them
    for e in usb::rev::Ecn::ALL {
        assert!(AUDIT.iter().any(|a| a.ecn == Some(*e)), "no audit row carries {e:?}");
    }
    for h in HISTORY {
        for (e, _) in h.changes {
            assert!(AUDIT.iter().any(|a| a.ecn == Some(*e) && a.status == Status::Applied));
        }
    }
}
