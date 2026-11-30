// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/riscv-debug/rules.md` lists exactly the rules of `riscv_debug::checker::Rule` (ID, name,
//! source, text). `tests/negatives.rs` iterates `Rule::ALL`, so a rule without a negative cannot exist.
//! `RVD_WRITE_CATALOGUE=1 cargo test -p riscv-debug --test catalogue` regenerates the file from the enum (review the diff).

use riscv_debug::checker::Rule;

const FAMILIES: [(&str, &str, &str); 7] = [
    ("D", "JTAG DTM", "the DTM as seen on the JTAG pins (IDCODE, dtmcs, dmi scans)"),
    ("M", "Debug Module registers", "dmstatus, dmcontrol and the register file of the Debug Module"),
    ("A", "Abstract commands", "command, abstractcs, abstractauto, data and program buffer registers"),
    ("S", "System bus access", "sbcs, sbaddress and sbdata"),
    ("R", "Run control and resets", "halt, resume, reset and halt-on-reset of harts"),
    ("C", "Hart in Debug Mode", "dcsr, dpc and single step on entry to and exit from Debug Mode"),
    ("H", "Debugger obligations", "what the debugger (the DMI master) must do"),
];

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# RISC-V debug rule catalogue\n\nGenerated from `riscv_debug::checker::Rule` by `crates/riscv-debug/tests/catalogue.rs` (`RVD_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.\n`ID` is stable. `Source` is a section of \"RISC-V External Debug Support, version 0.13.2\" (\"spec\") or `defined here`; response limits are parameters of `CheckerCfg`.\nEvery rule has a negative run in `tests/negatives.rs` (a defect injected into the reference DM / DTM, or defective debugger stimulus) that is caught by exactly that rule.\n",
    );
    for (f, name, what) in FAMILIES {
        s.push_str(&format!("\n## {name} (RVD-{f}*)\n\nRules about {what}.\n\n| ID | Name | Source | Rule |\n|----|------|--------|------|\n"));
        for r in Rule::ALL.iter().filter(|r| r.id().starts_with(&format!("RVD-{f}")) && r.id()[5..].chars().all(|c| c.is_ascii_digit())) {
            s.push_str(&format!("| {} | {:?} | {} | {} |\n", r.id(), r, r.cite(), r.text()));
        }
    }
    s
}

#[test]
fn catalogue_matches_the_rule_enum() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/riscv-debug/rules.md");
    let want = render();
    if std::env::var_os("RVD_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/riscv-debug/rules.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/riscv-debug/rules.md (run with RVD_WRITE_CATALOGUE=1)");
    assert_eq!(have, want, "docs/ref/riscv-debug/rules.md is out of date with the Rule enum");
    let mut ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    for r in Rule::ALL {
        assert!(!r.cite().is_empty() && !r.text().is_empty());
        assert!(FAMILIES.iter().any(|(f, _, _)| r.id().starts_with(&format!("RVD-{f}"))), "{} is in no family", r.id());
    }
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "duplicate rule ids");
    eprintln!("catalogue: {n} rules");
}
