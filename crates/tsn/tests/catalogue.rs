// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/tsn/rules.md` lists exactly the rules of the `Rule` enums (ID, name, source, text); `tsn::history` has a version-history entry for every rule;
//! the mutation feature is off by default. `TSN_WRITE_CATALOGUE=1 cargo test -p tsn --test catalogue` regenerates the file from the enums (review the diff).
#![allow(clippy::collapsible_if, clippy::type_complexity, clippy::manual_is_multiple_of, clippy::useless_vec, clippy::identity_op, clippy::too_many_arguments, clippy::needless_range_loop, unused_mut)]

use tsn::rules::*;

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
        ("Scheduled traffic", "Transmission gates and the gate control list as seen at a transmitting Port (`tsn::rules::GclRule`, `tsn::gcl`, `tsn::port`).", rows!(GclRule)),
        ("Transmission selection", "Strict priority, Traffic Class Table, queue order (`tsn::rules::SelRule`, `tsn::port`).", rows!(SelRule)),
        ("Credit-based shaper", "Credit-based shaper algorithm and its bandwidth parameters (`tsn::rules::CbsRule`, `tsn::cbs`).", rows!(CbsRule)),
        ("VLAN priority", "Priority Code Point encoding / decoding, priority regeneration, Traffic Class Table (`tsn::rules::VlanRule`, `tsn::vlan`).", rows!(VlanRule)),
        ("Per-stream filtering and policing", "Stream filters, maximum SDU, stream gates, flow meters, counters (`tsn::rules::PsfpRule`, `tsn::psfp`).", rows!(PsfpRule)),
        ("Frame preemption", "Frame preemption status table, hold and release, express latency (`tsn::rules::PreRule`, `tsn::preempt`).", rows!(PreRule)),
        ("Bridge Port", "Per-stream classification to queue (`tsn::rules::BridgeRule`, `tsn::bridge`).", rows!(BridgeRule)),
        ("End station", "Talker: Tspec, per-stream shaper, SR class priorities (`tsn::rules::EndRule`, `tsn::endstation`).", rows!(EndRule)),
        ("gPTP", "IEEE 802.1AS-2025 messages, intervals, peer delay, neighborRateRatio, asCapable, time accuracy (`tsn::rules::GptpRule`, `tsn::gptp`).", rows!(GptpRule)),
        ("Best timeTransmitter clock algorithm", "IEEE 802.1AS-2025 10.3 (`tsn::rules::BmcaRule`, `tsn::bmca`).", rows!(BmcaRule)),
        ("Pins", "Four-state pin check shared by every monitor (`tsn::rules::PinRule`).", rows!(PinRule)),
    ]
}

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# TSN rule catalogue\n\nGenerated from the `Rule` enums by `tests/catalogue.rs` (`TSN_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.\n`ID` is stable. `Source` is a clause of IEEE Std 802.1Q-2022 (or the named standard: 802.1AS-2025, 802.3-2022, 802.1Qcw-2023, 802.1Qdx-2024) or `defined here` (see README.md for the reasoning behind each such choice). `history.md` gives, for every rule, the revision of the standard that introduced or changed it.\n",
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
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/tsn/rules.md");
    let want = render();
    if std::env::var_os("TSN_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/tsn/rules.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/tsn/rules.md (run with TSN_WRITE_CATALOGUE=1)");
    assert_eq!(have, want, "docs/ref/tsn/rules.md is out of date with the Rule enums");
    let mut ids: Vec<&str> = Vec::new();
    for (_, _, rows) in all() {
        assert!(!rows.is_empty(), "an empty rule family: the gate would pass vacuously");
        for r in &rows {
            assert!(!r.cite.is_empty() && !r.text.is_empty());
            ids.push(r.id);
        }
    }
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "duplicate rule ids");
    for id in &ids {
        assert!(!tsn::history::history(id).is_empty(), "{id} has no version history");
    }
    let hpath = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/tsn/history.md");
    let hwant = tsn::history::render();
    if std::env::var_os("TSN_WRITE_CATALOGUE").is_some() {
        std::fs::write(hpath, &hwant).expect("write docs/ref/tsn/history.md");
    }
    assert_eq!(std::fs::read_to_string(hpath).expect("docs/ref/tsn/history.md"), hwant, "docs/ref/tsn/history.md is out of date");
    println!("catalogue: {n} rules");
}

#[test]
fn the_mutation_feature_is_not_a_default() {
    let toml = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
    assert!(toml.contains("mutation = []"), "the feature must be declared with no dependents");
    assert!(!toml.contains("default ="), "no default features");
}
