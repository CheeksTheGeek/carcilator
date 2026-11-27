// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/periph/rules.md` lists exactly the rules of the four `Rule` enums (ID, name, source, text).
//! The per-protocol `every_rule_has_a_clean_twin_and_a_negative` tests iterate `Rule::ALL`, so a rule without a negative test cannot
//! exist. `PERIPH_WRITE_CATALOGUE=1 cargo test -p periph --test catalogue` regenerates the file from the enums (review the diff).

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
        ("I2C", "I2C bus checker (`periph::i2c::Rule`). Timing rules are UM10204 rev 7.0 Tables 11 and 13 minimums/maximums; rise and fall times are not simulated.", rows!(periph::i2c::Rule)),
        ("SPI", "SPI checker (`periph::spi::Rule`). SPI has no standard: every row is `defined here` unless it names the W25Q128JV datasheet; the numbers of the T rules are its AC characteristics.", rows!(periph::spi::Rule)),
        ("UART", "UART line checker (`periph::uart::Rule`, R rules) and 16550 software-interface rules (S rules).", rows!(periph::uart::Rule)),
        //JTAG
        ("JTAG", "JTAG timing / TAP checker (`periph::jtag::Rule`). IEEE 1149.1 is not public: the source of each rule is the TI primer SSYA002C or `defined here`.", rows!(periph::jtag::Rule)),
    ]
}

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# Periph rule catalogue\n\nGenerated from the `Rule` enums by `tests/catalogue.rs` (`PERIPH_WRITE_CATALOGUE=1`); the test fails if this file and the enums disagree.\n`ID` is stable. `Source` is the document and section, or `defined here` (see README.md for the reasoning behind each such choice).\n",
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
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/periph/rules.md");
    let want = render();
    if std::env::var_os("PERIPH_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/periph/rules.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/periph/rules.md (run with PERIPH_WRITE_CATALOGUE=1)");
    assert_eq!(have, want, "docs/ref/periph/rules.md is out of date with the Rule enums");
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
