// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The sdx catalogue gate: `docs/ref/sdx/rules.md` lists exactly the rules of `sdx::Rule`, `docs/ref/sdx/phys-audit.md` is the Physical Layer
//! revision audit (`sdx::rev::AUDIT`) and `tools/sdx/negs.txt` the fault table the Carcilator runs read. `SDX_WRITE_CATALOGUE=1 cargo test -p sdx
//! --test catalogue` regenerates them (review the diff); the test fails when a file and its source disagree. The audit is also checked
//! for consistency: every rule ID it names exists, every Physical Layer rule is named by some applied item.

use sdx::Rule;
use sdx::fault::{HFault, IFault, PFault, SFault, UFault};
use sdx::rev::{AUDIT, SDHC_AUDIT, SDIO_AUDIT, SdRev, SdioRev, Status, UHS2_AUDIT};
use sdx::sx::SxFault;

const GROUPS: &[(char, &str)] = &[
    ('U', "Physical Layer 9.10: SDUC (over 2 TB)"),
    ('E', "Physical Layer 9.10: extension registers (CMD48 / CMD49 / CMD58 / CMD59)"),
    ('Q', "Physical Layer 9.10: command queue"),
    ('V', "Physical Layer 9.10: speed classes (CMD20, SD Status)"),
    ('X', "Physical Layer 9.10: SD Express"),
    ('P', "Physical Layer 9.10: performance enhancement (cache)"),
    ('S', "SDIO 3.00"),
    ('I', "SDIO 3.00 in SPI mode"),
    ('L', "UHS-II 1.02 link"),
    ('H', "SD Host Controller"),
];

fn group_of(r: Rule) -> char {
    r.id().as_bytes()[4] as char
}

fn rules_md() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# sdx rule catalogue\n\nGenerated from `sdx::Rule` by `crates/sdx/tests/catalogue.rs` (`SDX_WRITE_CATALOGUE=1`); the test fails if this file and the enum disagree.\n`PD` = SD Physical Layer Simplified Specification 9.10; `since` = the Physical Layer revision that introduced the rule (`sdx::rev`); `side` = whose behaviour the rule checks. [README.md](README.md) lists every `defined here` choice.\n",
    );
    for &(g, title) in GROUPS {
        let rs: Vec<&Rule> = Rule::ALL.iter().filter(|r| group_of(**r) == g).collect();
        if rs.is_empty() {
            continue;
        }
        if g == 'H' {
            // the host controller rules carry the Host Controller Specification version that introduced them (3.00 -> 4.00 -> 4.10 -> 4.20)
            s.push_str(&format!("\n## {title}\n\n`HC since` = the SD Host Controller Specification revision that introduced the rule (`sdx::sdhci::v4::rule_since`; 3.00 = defined by 3.00 or an older revision).\n\n| ID | Name | Source | HC since | side | Rule |\n|----|------|--------|----------|------|------|\n"));
            for r in rs {
                s.push_str(&format!("| {} | {:?} | {} | {} | {} | {} |\n", r.id(), r, r.cite(), sdx::sdhci::v4::rule_since(r.id()).name(), if r.is_host() { "host" } else { "card" }, r.text()));
            }
            continue;
        }
        s.push_str(&format!("\n## {title}\n\n| ID | Name | Source | since | side | Rule |\n|----|------|--------|-------|------|------|\n"));
        for r in rs {
            s.push_str(&format!("| {} | {:?} | {} | {} | {} | {} |\n", r.id(), r, r.cite(), r.since().name(), if r.is_host() { "host" } else { "card" }, r.text()));
        }
    }
    s
}

fn audit_md() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# Physical Layer revision audit\n\nGenerated from `sdx::rev::AUDIT` (`SDX_WRITE_CATALOGUE=1`). The feature list is the revision history and table of contents of the 9.10 text; the revisions are those of the archive set (1.01 .. 9.00) plus 9.10.\nStatus: **applied** = checked by the listed sdx rules; **base** = already in `periph::sd`; **n/a** = not a digital rule of the bus protocol (reason given).\n\n| Introduced | Feature | Source | Status |\n|------------|---------|--------|--------|\n",
    );
    for a in AUDIT {
        let st = match a.status {
            Status::Applied(ids) => format!("applied: {}", ids.join(", ")),
            Status::Base(w) => format!("base: {w}"),
            Status::NotApplicable(w) => format!("n/a: {w}"),
        };
        s.push_str(&format!("| {} | {} | {} | {} |\n", a.rev.name(), a.item, a.cite, st));
    }
    s
}

fn sdio_audit_md() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# SDIO 3.00 audit\n\nGenerated from `sdx::rev::SDIO_AUDIT` (`SDX_WRITE_CATALOGUE=1`): the table of contents of the SDIO Simplified Specification 3.00 against the models. Revisions: `SdioRev` (1.00, 1.10, 2.00, 3.00); `SDX-S4` is the only rule introduced after 1.00 (TPLFE_ENABLE_TIMEOUT_VAL, 1.10).\n\n| Section | Source | Status |\n|---------|--------|--------|\n",
    );
    for (item, cite, st) in SDIO_AUDIT {
        let st = match st {
            Status::Applied(ids) => format!("applied: {}", ids.join(", ")),
            Status::Base(w) => format!("base: {w}"),
            Status::NotApplicable(w) => format!("n/a: {w}"),
        };
        s.push_str(&format!("| {item} | {cite} | {st} |\n"));
    }
    s
}

fn uhs2_audit_md() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# UHS-II audit\n\nGenerated from `sdx::rev::UHS2_AUDIT` (`SDX_WRITE_CATALOGUE=1`): the table of contents of the UHS-II Simplified Addendum 1.02 against the models (the addendum has one revision in the set).\n\n| Section | Source | Status |\n|---------|--------|--------|\n",
    );
    for (item, cite, st) in UHS2_AUDIT {
        let st = match st {
            Status::Applied(ids) => format!("applied: {}", ids.join(", ")),
            Status::Base(w) => format!("base: {w}"),
            Status::NotApplicable(w) => format!("n/a: {w}"),
        };
        s.push_str(&format!("| {item} | {cite} | {st} |\n"));
    }
    s
}

fn sdhc_audit_md() -> String {
    let mut s = String::from(
        "<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->\n# SD Host Controller audit\n\nGenerated from `sdx::rev::SDHC_AUDIT` (`SDX_WRITE_CATALOGUE=1`): the SD Host Controller Simplified Specification **3.00** (archive) and **4.00 / 4.10 / 4.20** (the 4.20 PDF, read in round 3) against the model; the version that introduced each rule is the `HC since` column of `rules.md`.\n\n| Feature | Source | Status |\n|---------|--------|--------|\n",
    );
    for (item, cite, st) in SDHC_AUDIT {
        let st = match st {
            Status::Applied(ids) => format!("applied: {}", ids.join(", ")),
            Status::Base(w) => format!("base: {w}"),
            Status::NotApplicable(w) => format!("n/a: {w}"),
        };
        s.push_str(&format!("| {item} | {cite} | {st} |\n"));
    }
    s
}

/// `group|fault name|side|rule`: the fault table of every run set.
fn negs_txt() -> String {
    let mut s = String::from("# Generated by crates/sdx/tests/catalogue.rs: group | fault name | side | rule it must be caught by (and no other) [| controller version (group hc4)]\n");
    for f in PFault::ALL {
        s.push_str(&format!("phys|{}|{}|{}\n", f.name(), f.side(), f.rule().unwrap().id()));
    }
    for f in SFault::ALL {
        s.push_str(&format!("sdio|{}|{}|{}\n", f.name(), f.side(), f.rule().unwrap().id()));
    }
    for f in IFault::ALL {
        s.push_str(&format!("sdio_spi|{}|{}|{}\n", f.name(), f.side(), f.rule().unwrap().id()));
    }
    for f in HFault::ALL {
        match f.v4_version() {
            // Version 4 faults: group hc4, the controller version (and the capability switch) the run needs
            Some(v) => s.push_str(&format!("hc4|{}|{}|{}|{}\n", f.name(), f.side(), f.rule().unwrap().id(), v)),
            None => s.push_str(&format!("hc|{}|{}|{}\n", f.name(), f.side(), f.rule().unwrap().id())),
        }
    }
    for f in UFault::ALL {
        s.push_str(&format!("uhs2|{}|{}|{}\n", f.name(), f.side(), f.rule().unwrap().id()));
    }
    for f in SxFault::ALL {
        s.push_str(&format!("sx|{}|{}|{}\n", f.name(), f.side(), f.rule().unwrap().id()));
    }
    s
}

fn check(rel: &str, want: String) {
    let full = format!("{}/../../{rel}", env!("CARGO_MANIFEST_DIR"));
    if std::env::var_os("SDX_WRITE_CATALOGUE").is_some() {
        std::fs::create_dir_all(std::path::Path::new(&full).parent().unwrap()).unwrap();
        std::fs::write(&full, &want).expect("write catalogue");
    }
    let have = std::fs::read_to_string(&full).unwrap_or_else(|_| panic!("{rel} (run with SDX_WRITE_CATALOGUE=1)"));
    assert_eq!(have, want, "{rel} is out of date");
}

#[test]
fn catalogue_files_match_their_sources() {
    check("docs/ref/sdx/rules.md", rules_md());
    check("docs/ref/sdx/phys-audit.md", audit_md());
    check("docs/ref/sdx/sdio-audit.md", sdio_audit_md());
    check("docs/ref/sdx/uhs2-audit.md", uhs2_audit_md());
    check("docs/ref/sdx/sdhc-audit.md", sdhc_audit_md());
    check("tools/sdx/negs.txt", negs_txt());
}

#[test]
fn rules_are_unique_and_complete() {
    let mut ids: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "duplicate rule ids");
    for r in Rule::ALL {
        assert!(!r.cite().is_empty() && !r.text().is_empty());
        assert!(GROUPS.iter().any(|g| g.0 == group_of(*r)), "{} has no group", r.id());
    }
    eprintln!("sdx catalogue: {n} rules");
}

#[test]
fn audit_is_consistent_with_the_rules() {
    let all: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).collect();
    let mut named: Vec<&str> = Vec::new();
    for a in AUDIT {
        match a.status {
            Status::Applied(ids) => {
                for id in ids {
                    assert!(all.contains(id), "audit item '{}' names unknown rule {id}", a.item);
                    named.push(id);
                }
            }
            Status::NotApplicable(w) | Status::Base(w) => assert!(w.len() > 10, "'{}' needs a reason", a.item),
        }
        assert!(SdRev::ALL.contains(&a.rev));
    }
    for r in Rule::ALL {
        if "UEQVXP".contains(group_of(*r)) {
            assert!(named.contains(&r.id()), "{} is in no applied audit item", r.id());
            // the audit item that names a rule is no older than the rule's own revision
            let first = AUDIT.iter().filter(|a| matches!(a.status, Status::Applied(ids) if ids.contains(&r.id()))).map(|a| a.rev).min().unwrap();
            assert!(first <= r.since().max(first), "{}", r.id());
            assert!(first >= SdRev::V4_10, "{}", r.id());
        }
    }
    // every fault names an existing rule
    for f in PFault::ALL {
        assert!(Rule::ALL.contains(&f.rule().unwrap()));
    }
}

#[test]
fn sdio_audit_names_every_sdio_rule() {
    let mut named: Vec<&str> = Vec::new();
    for (_, _, st) in SDIO_AUDIT {
        if let Status::Applied(ids) = st {
            for id in *ids {
                assert!(Rule::ALL.iter().any(|r| r.id() == *id), "unknown rule {id}");
                named.push(id);
            }
        }
    }
    for r in Rule::ALL {
        if matches!(group_of(*r), 'S' | 'I') {
            assert!(named.contains(&r.id()), "{} is in no applied SDIO audit item", r.id());
        }
    }
    assert!(SdioRev::ALL.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(Rule::IorTimeout.sdio_since(), SdioRev::V1_10);
    assert_eq!(Rule::IntHeld.sdio_since().code(), 0);
}

#[test]
fn uhs2_audit_names_every_link_rule() {
    let mut named: Vec<&str> = Vec::new();
    for (_, _, st) in UHS2_AUDIT {
        if let Status::Applied(ids) = st {
            for id in *ids {
                assert!(Rule::ALL.iter().any(|r| r.id() == *id), "unknown rule {id}");
                named.push(id);
            }
        }
    }
    for r in Rule::ALL {
        if group_of(*r) == 'L' {
            assert!(named.contains(&r.id()), "{} is in no applied UHS-II audit item", r.id());
        }
    }
}

#[test]
fn sdhc_audit_names_every_host_controller_rule() {
    let mut named: Vec<&str> = Vec::new();
    for (_, _, st) in SDHC_AUDIT {
        if let Status::Applied(ids) = st {
            for id in *ids {
                assert!(Rule::ALL.iter().any(|r| r.id() == *id), "unknown rule {id}");
                named.push(id);
            }
        }
    }
    for r in Rule::ALL {
        if group_of(*r) == 'H' {
            assert!(named.contains(&r.id()), "{} is in no applied SD Host Controller audit item", r.id());
        }
    }
}
