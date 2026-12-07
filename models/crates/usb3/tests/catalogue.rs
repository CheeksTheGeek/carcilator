// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The rule catalogue gate: `docs/ref/usb3/rules.md` lists exactly the rules of the `Rule` enum (ID, name, source, text). The negative-test gates
//! (`tests/negatives.rs`) iterate `Rule::ALL` with an exhaustive `match`, so a rule without a negative test cannot exist.
//! `USB3_WRITE_CATALOGUE=1 cargo test -p usb3 --test catalogue` regenerates the file.

use usb3::Rule;

fn render() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# USB 3.x rule catalogue\n\nGenerated from the `usb3::Rule` enum by `crates/usb3/tests/catalogue.rs` (`USB3_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.\n`ID` is stable. `Source` is `USB3 <section>` = USB 3.2 Specification Revision 1.1 (June 2022), or `defined here` (README.md section 8).\nEvery row has a negative test (`crates/usb3/tests/negatives.rs`) that must report exactly that ID. The PIPE USB-mode rules (`U3-PIPE-*`) are in `pipe_rules.md`.\n\n| ID | Name | Source | Rule |\n|----|------|--------|------|\n",
    );
    for r in Rule::ALL {
        s.push_str(&format!("| {} | {:?} | {} | {} |\n", r.id(), r, r.cite(), r.text()));
    }
    s
}

#[test]
fn catalogue_matches_the_rule_enum() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/usb3/rules.md");
    let want = render();
    if std::env::var_os("USB3_WRITE_CATALOGUE").is_some() {
        std::fs::write(path, &want).expect("write docs/ref/usb3/rules.md");
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/usb3/rules.md (run with USB3_WRITE_CATALOGUE=1)");
    assert_eq!(have, want, "docs/ref/usb3/rules.md is out of date with the Rule enum");
    let mut ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "duplicate rule ids");
    for r in Rule::ALL {
        assert!(!r.cite().is_empty() && !r.text().is_empty());
    }
    eprintln!("catalogue: {n} rules");
}

fn status(s: usb3::rev::Status) -> &'static str {
    match s {
        usb3::rev::Status::Applied => "applied",
        usb3::rev::Status::NotApplicable => "not applicable",
    }
}

fn render_audit() -> String {
    use usb3::rev::{Ecn, Fold, AUDIT, R11_CHANGES};
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# ECN audit of the USB 3.2 package\n\n\
Generated from `usb3::rev::{AUDIT, R11_CHANGES}` by `crates/usb3/tests/catalogue.rs` (`USB3_WRITE_CATALOGUE=1`); `tests/ecn_audit.rs` checks every quotation against the specification extracts, \
that every page of the R1.1 redline with red text is covered, and that every rule ID named exists.\n\n\
**Base.** The text the rules were written from is USB 3.2 Revision 1.1 (June 2022): `/mnt/ssd/carc-models-specs/usb3/usb32.txt` is byte-identical to `r1.1/USB_3.2_Revision_1.1.txt`, so every rule cites R1.1 and \
the R1.1 text is not a change *against* the model's base; it is the base. R1.1 is Revision 1.0 (2017-09-22) with errata and ECNs folded in, and the ECN documents say `Applied to: USB 3.2 R1.0`. \
The revisions of `usb3::rev::Rev` therefore run **backwards** from the base: `Rev::BASE` is R1.0 (no ECN), `Rev::R1_1` is R1.1 as printed (the documents it folds in), `Rev::LATEST` (the default of every checker) is R1.1 plus the documents it does not carry.\n\n\
Not in the printed R1.1: *NRDY / ERDY Behavior* (no sentence of it is in R1.1), *System RFI spec add CP0* (no section 6.14), the placement bullet of *Gen 1x2 SKP OS Correction* (6.4.3.1 still reads \"after each transmitted TS1, TS2 Ordered Set, LMP, TP Data Packet Payload, or Logical idle\"), \
and the E.3.4.2.1 wording \"Gen 2x2\" -> \"Gen 1x2\". Partly folded: *TxEQ* (the table, not the sentence).\n\n\
**Applied** = the document changes a rule or a timing of a model and is a versioned rule or a rule of its own; **not applicable** = no rule can be written from it (electrical, editorial, repeater), with the reason.\n\n\
## Documents of the package\n\n| Document | Title | Status | In R1.1 | Flag | Rules | What it changes / why not applicable |\n|---|---|---|---|---|---|---|\n",
    );
    for a in AUDIT {
        let fold = match a.fold {
            Fold::Yes => "yes",
            Fold::Part => "in part",
            Fold::No => "no",
            Fold::NotAnEcn => "(supplement)",
        };
        s.push_str(&format!(
            "| `{}` | {} | {} | {} | {} | {} | {} |\n",
            a.doc,
            a.title,
            status(a.status),
            fold,
            a.ecn.map_or("-", |e| e.name()),
            if a.rules.is_empty() { "-".to_string() } else { a.rules.join(", ") },
            a.note
        ));
    }
    let applied = AUDIT.iter().filter(|a| a.status == usb3::rev::Status::Applied).count();
    s.push_str(&format!("\n{} documents / parts: {} applied, {} not applicable; {} revision flags (`Ecn::ALL`), {} of them in the printed R1.1.\n", AUDIT.len(), applied, AUDIT.len() - applied, Ecn::ALL.len(), Ecn::ALL.iter().filter(|e| e.in_r1_1()).count()));
    s.push_str("\n## Changes of the R1.1 redline against R1.0\n\n`USB 3.2 Revision 1.1 Redline against 3.2 R1.0.pdf` (571 pages): every group of red text, from `r11-redline-runs.txt` (`tools/usb3/redline_runs.py`; 57 pages carry red text, 270 runs). Changes with no ECN document behind them are the editorial rows.\n\n| Redline pages | R1.1 section | Document | Status | Rules | Change |\n|---|---|---|---|---|---|\n");
    for c in R11_CHANGES {
        s.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} |\n",
            c.pages,
            c.section,
            c.ecn.map_or("(none)", |e| e.name()),
            status(c.status),
            if c.rules.is_empty() { "-".to_string() } else { c.rules.join(", ") },
            c.note
        ));
    }
    s.push_str(&format!("\n{} change groups; {} applied, {} not applicable.\n", R11_CHANGES.len(), R11_CHANGES.iter().filter(|c| c.status == usb3::rev::Status::Applied).count(), R11_CHANGES.iter().filter(|c| c.status == usb3::rev::Status::NotApplicable).count()));
    s
}

fn render_versions() -> String {
    use usb3::rev::HISTORY;
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# USB 3.x rule revisions\n\nGenerated from `usb3::rev::HISTORY` by `crates/usb3/tests/catalogue.rs`. A checker holds the link to a `Rev` (`CheckCfg::rev`, `Checker::set_rev`; the Carcilator runs take `+USB3_REV=<name>`): \
`Rev::BASE` is USB 3.2 Revision 1.0 (2017-09-22, no ECN), `Rev::R1_1` is Revision 1.1 as printed, `Rev::LATEST` (the default) adds the documents R1.1 does not carry; one document at a time can be added with `Rev::with`. \
The table lists the rules whose text or limit differs between revisions; every other rule is identical in all of them. Each row has a test that runs the same stimulus under the revisions that accept it and the ones that do not (`tests/versions.rs`) and a Carcilator pair where the difference is visible at the PIPE pins (README 13).\n\n| Rule | Revision history |\n|---|---|\n",
    );
    for h in HISTORY {
        s.push_str(&format!("| {} | {} |\n", h.id, usb3::rev::vers(h.id)));
    }
    s
}

fn check_file(name: &str, want: String) {
    let path = format!("{}/../../docs/ref/usb3/{name}", env!("CARGO_MANIFEST_DIR"));
    if std::env::var_os("USB3_WRITE_CATALOGUE").is_some() {
        std::fs::write(&path, &want).unwrap_or_else(|e| panic!("write {path}: {e}"));
    }
    let have = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("{path} (run with USB3_WRITE_CATALOGUE=1)"));
    assert_eq!(have, want, "docs/ref/usb3/{name} is out of date (USB3_WRITE_CATALOGUE=1 regenerates it)");
}

#[test]
fn ecn_audit_and_versions_are_generated() {
    check_file("ecn-audit.md", render_audit());
    check_file("versions.md", render_versions());
}
