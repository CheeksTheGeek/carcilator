// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/eth/rules.md` lists exactly the rules of the `Rule` enums (ID, name, source, text). Every rule has a negative in
//! `tests/*.rs` (the per-layer test files iterate `ALL` of their enums) and `tools/eth/run_all.sh` catches the injectable ones under Carcilator.
//! `ETH_WRITE_CATALOGUE=1 cargo test -p eth --test catalogue` regenerates the file from the enums (review the diff).

use eth::rules::{AnRule, EeeRule, FecRule, GmiiRule, MacRule, MdioRule, MergeRule, MiiRule, MlRule, Pcs119Rule, PcsRule, PdelayRule, PinRule, PtpRule, Rs25Rule, RsRule, Train136Rule, TrainRule, XgmiiRule};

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
        ("MAC", "MAC frame checker (`eth::rules::MacRule`, `eth::mac`): frame format, sizes, FCS, gap, VLAN tags, MAC Control, PAUSE and PFC.", rows!(MacRule)),
        ("XGMII", "XGMII character stream checker (`eth::rules::XgmiiRule`, `eth::xgmii`): control characters, start lane, framing, deficit idle count, ordered sets, link fault signalling.", rows!(XgmiiRule)),
        ("GMII", "GMII pin timing and encodings (`eth::rules::GmiiRule`, `eth::gmii`), full duplex.", rows!(GmiiRule)),
        ("MII", "MII pin timing and encodings (`eth::rules::MiiRule`, `eth::mii`).", rows!(MiiRule)),
        ("MDIO", "MDIO management frames and timing (`eth::rules::MdioRule`, `eth::mdio`), Clause 22 and Clause 45.", rows!(MdioRule)),
        ("PCS", "10GBASE-R PCS block stream checker and receive state models (`eth::rules::PcsRule`, `eth::pcs`).", rows!(PcsRule)),
        ("PTP", "IEEE 1588 messages over Ethernet and timestamp correctness at the xMII (`eth::rules::PtpRule`, `eth::ptp`).", rows!(PtpRule)),
        ("FEC", "BASE-R FEC (Clause 74) block checker and receive judge (`eth::rules::FecRule`, `eth::fec74`, `eth::fecchk`).", rows!(FecRule)),
        ("MLPCS", "40GBASE-R / 100GBASE-R multi-lane PCS (Clause 82): lanes, alignment markers, BIP, skew, receive diagrams (`eth::rules::MlRule`, `eth::mlpcs`).", rows!(MlRule)),
        ("RS-FEC", "100GBASE-R RS-FEC (Clause 91): RS(528,514) / RS(544,514) codewords, transcoding, marker mapping (`eth::rules::RsRule`, `eth::rsfec`, `eth::rs`, `eth::trans257`).", rows!(RsRule)),
        ("RS-FEC 25G", "25GBASE-R RS-FEC (Clause 108): codeword marker and RS(528,514) (`eth::rules::Rs25Rule`, `eth::rsfec25`).", rows!(Rs25Rule)),
        ("EEE", "Energy-Efficient Ethernet LPI at the 10GBASE-R PCS (Clause 49 with Clause 78): transmit and receive diagrams and timers (`eth::rules::EeeRule`, `eth::eee`).", rows!(EeeRule)),
        ("MAC Merge", "MAC Merge sublayer (Clause 99): mPackets, SMD, frag_count, mCRC, verify (`eth::rules::MergeRule`, `eth::merge`).", rows!(MergeRule)),
        ("PTP peer delay", "IEEE 1588-2019 peer delay mechanism (`eth::rules::PdelayRule`, `eth::pdelay`).", rows!(PdelayRule)),
        ("Auto-negotiation", "Backplane auto-negotiation (Clause 73): DME pages, link codewords, resolution, arbitration (`eth::rules::AnRule`, `eth::an`).", rows!(AnRule)),
        ("Link training", "10GBASE-KR link training (Clause 72.6.10): frame, control channel, coefficient update protocol, lock and training diagrams (`eth::rules::TrainRule`, `eth::train`).", rows!(TrainRule)),
        ("PAM4 link training", "PAM4 link training (Clause 136.8.11, variant 162.8.11 / 163.8.11): training frame, PRBS13 patterns, control and status fields, request / status handshake, coefficient update, frame lock and PMD control diagrams with their timers (`eth::rules::Train136Rule`, `eth::train136`).", rows!(Train136Rule)),
        ("PCS 200G / 400G / 800G", "200GBASE-R / 400GBASE-R PCS lanes (Clause 119) and each flow of 800GBASE-R (Clause 172): marker group, PRBS9 pad, RS(544,514), interleaving (`eth::rules::Pcs119Rule`, `eth::pcs119`).", rows!(Pcs119Rule)),
        ("Pins", "Four-state pin check shared by every monitor (`eth::rules::PinRule`).", rows!(PinRule)),
    ]
}

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# Ethernet rule catalogue\n\nGenerated from the `Rule` enums by `tests/catalogue.rs` (`ETH_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.\n`ID` is stable. `Source` is a clause of IEEE Std 802.3-2022 (or the named standard: 802.1Q-2022, 1588-2019) or `defined here` (see README.md for the reasoning behind each such choice).\n",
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
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/eth/rules.md");
    let want = render();
    if std::env::var_os("ETH_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/eth/rules.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/eth/rules.md (run with ETH_WRITE_CATALOGUE=1)");
    assert_eq!(have, want, "docs/ref/eth/rules.md is out of date with the Rule enums");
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
    println!("catalogue: {n} rules");
}

#[test]
fn every_citation_is_a_clause_or_defined_here() {
    // a citation names a clause (a digit) or says "defined here"
    for (_, _, rows) in all() {
        for r in rows {
            assert!(r.cite.contains("defined here") || r.cite.chars().any(|c| c.is_ascii_digit()), "{}: {}", r.id, r.cite);
        }
    }
}

#[test]
fn the_mutation_feature_is_never_a_default_feature() {
    let toml = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
    assert!(toml.contains("mutation = []"));
    assert!(!toml.contains("default ="), "the mutation hook must not be enabled by default");
    assert!(!eth::mutation::FEATURE_ON || std::env::var_os("ETH_MUTATE").is_some() || cfg!(feature = "mutation"));
}
