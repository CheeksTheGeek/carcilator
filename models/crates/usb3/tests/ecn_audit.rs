// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gates of the revision tables (`usb3::rev`): every quotation of `AUDIT` and `R11_CHANGES` is found in the specification extract it cites, every page of the R1.1 redline that
//! carries red text is covered by a row of `R11_CHANGES` (and every row covers such a page), the flag sets are consistent, and every rule ID named exists. The extracts
//! are `/mnt/ssd/carc-models-specs/usb3/` (`USB3_SPECS` overrides); a missing directory fails the test (a gate that skips proves nothing).

use std::collections::BTreeSet;
use usb3::rev::{Ecn, Fold, Rev, Status, AUDIT, HISTORY, R11_CHANGES};
use usb3::Rule;

fn specs() -> String {
    std::env::var("USB3_SPECS").unwrap_or_else(|_| "/mnt/ssd/carc-models-specs/usb3".into())
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// The text of an extract with the page furniture (copyright / revision / form lines) removed, whitespace squashed.
fn body(path: &str) -> String {
    let t = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e} (set USB3_SPECS)"));
    let mut out = String::new();
    for l in t.lines() {
        let l2 = l.trim_start();
        if l2.starts_with("Copyright ©") || l2.starts_with("USB Implementers Forum") || l2.starts_with("June 2022") || (l2.starts_with("Revision 1.1") && l2.contains("Universal Serial Bus 3.2")) {
            continue;
        }
        out.push_str(l);
        out.push('\n');
    }
    squash(&out)
}

fn pages(spec: &str) -> BTreeSet<u32> {
    let mut s = BTreeSet::new();
    for part in spec.split(',') {
        let part = part.trim();
        match part.split_once('-') {
            Some((a, b)) => s.extend(a.trim().parse::<u32>().unwrap()..=b.trim().parse::<u32>().unwrap()),
            None => {
                s.insert(part.parse().unwrap());
            }
        }
    }
    s
}

#[test]
fn quotations_are_in_the_specification() {
    let dir = specs();
    let r11 = body(&format!("{dir}/usb32.txt"));
    let mut n = 0;
    for a in AUDIT {
        let file = a.doc.split(" (").next().unwrap();
        let path = format!("{dir}/r1.1/{file}");
        assert!(std::path::Path::new(&path).exists(), "audit row {}: {path} does not exist", a.doc);
        if !a.quote.is_empty() {
            assert!(body(&path).contains(&squash(a.quote)), "audit row {}: quotation {:?} is not in {file}", a.doc, a.quote);
            n += 1;
        }
        match a.fold {
            Fold::No => assert!(a.r11.is_empty(), "audit row {}: not folded, so no R1.1 quotation", a.doc),
            Fold::NotAnEcn => assert!(a.ecn.is_none() && a.quote.is_empty() && a.r11.is_empty()),
            Fold::Yes | Fold::Part => {
                assert!(!a.r11.is_empty(), "audit row {}: folded, so it has an R1.1 quotation", a.doc);
                assert!(r11.contains(&squash(a.r11)), "audit row {}: R1.1 quotation {:?} is not in usb32.txt", a.doc, a.r11);
                n += 1;
            }
        }
    }
    for c in R11_CHANGES {
        assert!(r11.contains(&squash(c.quote)), "R1.1 change {} {}: quotation {:?} is not in usb32.txt", c.pages, c.section, c.quote);
        n += 1;
    }
    assert!(n > 60, "only {n} quotations checked");
    eprintln!("ecn_audit: {n} quotations found, {} audit rows, {} R1.1 change groups", AUDIT.len(), R11_CHANGES.len());
}

#[test]
fn the_redline_pages_are_all_covered_and_no_row_is_empty() {
    // the red runs of the redline (tools/usb3/redline_runs.py), one `p<page>: <text>` line per run
    let runs = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/usb3/r11-redline-runs.txt")).unwrap();
    let red: BTreeSet<u32> = runs.lines().map(|l| l.strip_prefix('p').unwrap().split(':').next().unwrap().parse().unwrap()).collect();
    assert_eq!(red.len(), 57, "the redline has 57 pages with red text");
    let mut covered = BTreeSet::new();
    for c in R11_CHANGES {
        let p = pages(c.pages);
        assert!(p.iter().any(|x| red.contains(x)), "R1.1 change {} {}: no red page in {}", c.pages, c.section, c.pages);
        covered.extend(p);
        if c.status == Status::NotApplicable {
            assert!(c.rules.is_empty() && !c.note.is_empty());
        }
    }
    let missing: Vec<_> = red.difference(&covered).collect();
    assert!(missing.is_empty(), "red pages of the redline no R1.1 change row covers: {missing:?}");
}

#[test]
fn revision_sets_and_flags_are_consistent() {
    assert_eq!(Rev::default(), Rev::LATEST);
    assert_eq!(Rev::BASE.label(), "r1.0");
    assert_eq!(Rev::R1_1.label(), "r1.1");
    assert_eq!(Rev::LATEST.label(), "latest");
    for e in Ecn::ALL {
        assert!(Rev::LATEST.has(*e), "{e:?} not in LATEST");
        assert!(!Rev::BASE.has(*e));
        assert_eq!(Rev::R1_1.has(*e), e.in_r1_1(), "{e:?}");
        assert_eq!(Ecn::parse(e.name()), Some(*e));
        // every flag is carried by an audit row, and a flag the R1.1 text carries has an R1.1 change row (and one it does not carry has none)
        let rows: Vec<_> = AUDIT.iter().filter(|a| a.ecn == Some(*e)).collect();
        assert!(!rows.is_empty(), "no audit row carries {e:?}");
        let in_changes = R11_CHANGES.iter().any(|c| c.ecn == Some(*e));
        assert_eq!(in_changes, e.in_r1_1(), "{e:?}: R1.1 redline rows and in_r1_1 disagree");
        for a in rows {
            assert_eq!(a.fold == Fold::No, !e.in_r1_1(), "{e:?}: the audit row's fold and in_r1_1 disagree");
        }
    }
    assert_ne!(Rev::BASE, Rev::R1_1);
    assert_ne!(Rev::R1_1, Rev::LATEST);
    assert_eq!(Rev::parse("r1.0"), Some(Rev::BASE));
    assert_eq!(Rev::parse("R1.1"), Some(Rev::R1_1));
    assert_eq!(Rev::parse("latest"), Some(Rev::LATEST));
    assert_eq!(Rev::parse("r1.0+NRDY-ERDY-Behavior"), Some(Rev::BASE.with(Ecn::NrdyErdy)));
    assert_eq!(Rev::parse("r1.0+nonsense"), None);
    assert_eq!(Rev::parse("r2"), None);
    assert_eq!(Rev::BASE.with(Ecn::NrdyErdy).label(), "r1.0+NRDY-ERDY-Behavior");
}

#[test]
fn every_rule_named_exists_and_every_history_is_carried() {
    let known: Vec<&str> = Rule::ALL.iter().map(|r| r.id()).chain(usb3::ssic::SsicRule::ALL.iter().map(|r| r.id())).chain(usb3::otg3::OtgRule::ALL.iter().map(|r| r.id())).collect();
    for a in AUDIT {
        for r in a.rules {
            assert!(known.contains(r), "audit row {}: unknown rule {r}", a.doc);
        }
        if a.status == Status::NotApplicable {
            assert!(a.rules.is_empty() && !a.note.is_empty(), "audit row {}: a not-applicable document names no rule and says why", a.doc);
        } else {
            assert!(!a.rules.is_empty() || a.ecn.is_some(), "audit row {}: an applied document names rules or a flag", a.doc);
        }
        // a note that points at a document of docs/ref/usb3 points at one that exists
        for w in a.note.split_whitespace().filter(|w| w.starts_with("docs/ref/usb3/")) {
            let f = w.trim_end_matches([',', ';', ':', ')', '.']);
            assert!(std::path::Path::new(&format!("{}/../../{f}", env!("CARGO_MANIFEST_DIR"))).exists(), "audit row {}: {f} does not exist", a.doc);
        }
    }
    for c in R11_CHANGES {
        for r in c.rules {
            assert!(known.contains(r), "R1.1 change {}: unknown rule {r}", c.section);
        }
    }
    for h in HISTORY {
        assert!(known.contains(&h.id), "history: unknown rule {}", h.id);
        assert!(!h.changes.is_empty());
        for (e, _) in h.changes {
            assert!(AUDIT.iter().any(|a| a.ecn == Some(*e) && a.status == Status::Applied && a.rules.contains(&h.id)), "history of {} names {e:?}, which no applied audit row ties to it", h.id);
        }
    }
    // every rule an applied document names has a history (its text differs by revision) or is created by that document
    for a in AUDIT.iter().filter(|a| a.ecn.is_some()) {
        for r in a.rules {
            assert!(HISTORY.iter().any(|h| h.id == *r && h.changes.iter().any(|(e, _)| Some(*e) == a.ecn)), "audit row {}: rule {r} has no history entry for its flag", a.doc);
        }
    }
}
