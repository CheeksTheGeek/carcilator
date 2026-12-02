// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gates of `docs/ref/pcie-versions.md`: every rule ID of every PCIe catalogue has a history entry, every entry names a rule, every entry is
//! complete, and the document is the rendering of the data.

use pcie_rev::{HISTORY, SpecRev};
use std::collections::BTreeSet;

fn catalogue_ids() -> BTreeSet<String> {
    let mut s = BTreeSet::new();
    for r in pcie_pipe::rules::RULES {
        s.insert(r.id.to_string());
    }
    for r in pcie_pipe::regrules::REG_RULES {
        s.insert(r.id.to_string());
    }
    for r in pcie_flit::check::Rule::ALL {
        s.insert(r.id().to_string());
    }
    for r in pcievhost::specphy::checker::RULES {
        s.insert(r.id.to_string());
    }
    for r in pcievhost::specphy::l0plink::RULES {
        s.insert(r.id.to_string());
    }
    for r in pcievhost::specphy::retltssm::RULES {
        s.insert(r.id.to_string());
    }
    for r in pcievhost::specphy::retfwd::RULES {
        s.insert(r.id.to_string());
    }
    for r in ptile_axis::check::RULES {
        s.insert(r.0.to_string());
    }
    for r in rtile_axis::check::RULES {
        s.insert(r.0.to_string());
    }
    for r in pcie4_axis::check::Rule::ALL {
        s.insert(format!("CHK-TL:{r:?}"));
    }
    // the configuration space rules live in pcie4-carc (built by tools/pcie4/test.sh, not a workspace member): read its catalogue
    let cfg = include_str!("../../pcie4-carc/src/cfgrules.rs");
    let start = cfg.find("pub const RULES").expect("cfgrules RULES");
    let end = start + cfg[start..].find("\n];").expect("end of RULES");
    for l in cfg[start..end].lines() {
        if let Some(rest) = l.trim_start().strip_prefix("(\"") {
            s.insert(rest.split('"').next().unwrap().to_string());
        }
    }
    s
}

#[test]
fn every_rule_of_every_catalogue_has_a_history() {
    let ids = catalogue_ids();
    assert!(ids.len() >= 500, "only {} catalogue ids", ids.len());
    let have: BTreeSet<String> = HISTORY.iter().map(|h| h.id.to_string()).collect();
    let missing: Vec<_> = ids.difference(&have).collect();
    assert!(missing.is_empty(), "rules without a version history: {missing:?}");
    let stale: Vec<_> = have.difference(&ids).collect();
    assert!(stale.is_empty(), "history entries that name no rule: {stale:?}");
    assert_eq!(have.len(), HISTORY.len(), "duplicate history ids");
}

#[test]
fn every_entry_is_complete() {
    for h in HISTORY {
        assert!(!h.topic.is_empty(), "{}: no topic", h.id);
        assert!(h.eff <= h.intro, "{}: eff after intro", h.id);
        if let Some(g) = h.gone {
            assert!(g > h.intro, "{}: gone before intro", h.id);
        }
        for r in SpecRev::ALL {
            let c = h.clause[r.index()];
            if h.in_text(r) {
                assert!(!c.is_empty(), "{}: no clause in {r}", h.id);
            } else {
                assert!(c.is_empty(), "{}: clause {c} in {r} where the rule does not exist", h.id);
            }
        }
        let mut prev = h.intro;
        for c in h.changes {
            assert!(c.rev > h.intro || h.intro == SpecRev::V1_0 && c.rev > SpecRev::V1_0, "{}: change in {} not after intro {}", h.id, c.rev, h.intro);
            assert!(c.rev >= prev, "{}: changes out of order", h.id);
            assert!(!c.what.is_empty() && !c.quote.is_empty(), "{}: change without text", h.id);
            prev = c.rev;
        }
        if h.kind == pcie_rev::Kind::Base && h.intro != SpecRev::V6_0 && h.quote.is_empty() && h.note.is_empty() {
            panic!("{}: a Base rule that is not Flit-only has neither a quote nor a note", h.id);
        }
    }
}

#[test]
fn the_document_is_the_rendering_of_the_data() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ref/pcie-versions.md");
    let want = pcie_rev::doc::render();
    if std::env::var("PCIE_REV_BLESS").is_ok() {
        std::fs::write(path, &want).unwrap();
    }
    let have = std::fs::read_to_string(path).expect("docs/ref/pcie-versions.md (PCIE_REV_BLESS=1 cargo test -p pcie-rev writes it)");
    assert!(have == want, "docs/ref/pcie-versions.md is stale: run `PCIE_REV_BLESS=1 cargo test -p pcie-rev --test gate`");
}

/// The hand-written oracle of the checker sweeps agrees with the generated history: first revision of every switched rule; a PIPE or
/// interface-guide rule is never switched.
#[test]
fn the_oracle_agrees_with_the_history() {
    for h in HISTORY {
        for r in SpecRev::ALL {
            assert_eq!(pcie_rev::oracle::applies(h.id, r), pcie_rev::applies(h.id, r), "{} at {r}", h.id);
        }
    }
}

/// The few limits the GPL crates carry (they cannot depend on this crate) agree with `Limits` and `SPEC_RATES`.
#[test]
fn pcievhost_limits_agree() {
    use pcievhost::specrev::SpecRev as G;
    for (i, r) in SpecRev::ALL.iter().enumerate() {
        let g = G::ALL[i];
        assert_eq!(g.label(), r.label());
        assert_eq!(g.x12_x32_widths(), r.limits().x12_x32_widths, "x12/x32 at {r}");
        assert_eq!(g.detect_quiet_ms(), u64::from(r.limits().detect_quiet_ms), "Detect.Quiet at {r}");
        for (rate, _) in pcie_rev::SPEC_RATES {
            assert_eq!(g.rate_defined(*rate), r.rate_defined(*rate), "rate {rate} at {r}");
        }
        for id in ["PHY-SYNC-01", "PHY-RTF-01", "PHY6-L0P-01", "CHK-TL:AtomicLength", "CS-PCIE-05"] {
            assert_eq!(pcie_rev::applies_index(id, i), pcie_rev::applies(id, *r));
        }
    }
}

#[test]
fn rules_that_exist_only_from_a_revision_are_off_before_it() {
    // spot checks of the decisions the checkers rely on
    for (id, first) in [
        ("PHY-SYNC-01", SpecRev::V3_0),
        ("PHY-SKP-05", SpecRev::V4_0),
        ("PHY-TS-04", SpecRev::V5_0),
        ("PHY6-L0P-01", SpecRev::V6_0),
        ("PHY-RTF-01", SpecRev::V4_0),
        ("CHK-TL:AtomicLength", SpecRev::V3_0),
        ("CHK-TL:IoCfgTcAttr", SpecRev::V2_0),
        ("PT-ID-05", SpecRev::V4_0),
        ("PIPE-REG-13", SpecRev::V4_0),
        ("CS-PCIE-05", SpecRev::V3_0),
        ("CS-SRIOV-01", SpecRev::V4_0),
        ("TL-11", SpecRev::V2_0),
        ("CHK-TL:BeNotContiguous", SpecRev::V2_0),
        ("CHK-TL:CplNoDataFields", SpecRev::V2_0),
        ("CHK-TL:RxTooLarge", SpecRev::V2_0),
        ("PT-RX-04", SpecRev::V2_0),
        ("CS-PM-01", SpecRev::V2_0),
    ] {
        let h = pcie_rev::history(id).unwrap_or_else(|| panic!("{id}"));
        assert_eq!(h.intro, first, "{id}");
        for r in SpecRev::ALL {
            // a PIPE or interface-guide rule is never switched by spec_rev; SR-IOV is applied from 3.0 though the Base text of 4.0 carries it
            let want = match h.kind {
                pcie_rev::Kind::Pipe | pcie_rev::Kind::Vendor => true,
                _ => r >= h.eff,
            };
            assert_eq!(pcie_rev::applies(id, r), want, "{id} at {r}");
        }
    }
}

/// The limits of `Limits` against the values of the cited texts, written out by hand (the quotes are in `docs/ref/pcie-versions.md`).
#[test]
fn limits_follow_the_cited_texts() {
    let detect = [64, 12, 12, 12, 12, 12];
    let poll = [None, Some(24), Some(24), Some(24), Some(24), Some(24)];
    let cto_min = [10_000, 50, 50, 50, 50, 50];
    let tag = [8, 8, 8, 10, 10, 10];
    let cap = [1u8, 2, 2, 2, 2, 2];
    let skp128 = [None, None, Some((370, 375)), Some((370, 375)), Some((370, 375)), Some((370, 375))];
    let rate = [25, 50, 80, 160, 320, 640];
    for (i, r) in SpecRev::ALL.iter().enumerate() {
        let l = r.limits();
        assert_eq!(l.detect_quiet_ms, detect[i], "Detect.Quiet at {r}");
        assert_eq!(l.polling_active_ms, poll[i], "Polling.Active at {r}");
        assert_eq!(l.cto_min_us, cto_min[i], "Completion Timeout minimum at {r}");
        assert_eq!(l.cto_max_ms, 50, "Completion Timeout maximum at {r}");
        assert_eq!(l.cto_ranges, i >= 1, "CTO ranges at {r}");
        assert_eq!(l.max_tag_bits, tag[i], "tag bits at {r}");
        assert_eq!(l.pcie_cap_version, cap[i], "Capability Version at {r}");
        assert_eq!(l.skp_8b10b, (1180, 1538), "8b/10b SKP interval at {r}");
        assert_eq!(l.skp_128b130b, skp128[i], "128b/130b SKP interval at {r}");
        assert_eq!(l.x12_x32_widths, i < 5, "x12/x32 at {r}");
        assert_eq!(l.max_rate_x10, rate[i], "highest rate at {r}");
    }
}

/// The fixed-definition message codes by revision, by hand: LTR (10h) and OBFF (12h) are 3.0, the others 1.0.
#[test]
fn message_codes_follow_the_cited_tables() {
    let codes: [(u8, usize); 19] = [
        (0x00, 0), (0x10, 2), (0x12, 2), (0x14, 0), (0x18, 0), (0x19, 0), (0x1b, 0), (0x20, 0), (0x21, 0), (0x22, 0), (0x23, 0), (0x24, 0), (0x25, 0),
        (0x26, 0), (0x27, 0), (0x30, 0), (0x31, 0), (0x33, 0), (0x50, 0),
    ];
    assert_eq!(codes.len(), pcie_rev::MSG_CODES.len());
    for (c, first) in codes {
        for (i, r) in SpecRev::ALL.iter().enumerate() {
            assert_eq!(pcie_rev::msg_defined(c, *r), i >= first, "message {c:#x} at {r}");
        }
    }
    for (i, r) in SpecRev::ALL.iter().enumerate() {
        assert!(!pcie_rev::msg_defined(0x77, *r), "an undefined code at {r} ({i})");
    }
}

/// Per-rule evidence: every rule that has Base text is anchored to its own sentence (`anchor`, one regex of tools/pcie-rev/anchors.py);
/// two rules share a sentence only when both list each other in `shared` (the specification sentence genuinely covers both); a PIPE rule
/// has an anchor only where Base defines the behaviour, else at most `feature` evidence of the Base feature it needs; an interface-guide rule has none; every change entry has its own anchor.
#[test]
fn every_rule_with_base_text_has_its_own_anchor() {
    use pcie_rev::Kind;
    use std::collections::BTreeMap;
    let mut anchored = 0;
    let mut by_quote: BTreeMap<(&str, &str), Vec<&str>> = BTreeMap::new();
    for h in HISTORY {
        match h.kind {
            Kind::Base | Kind::Model => {
                assert!(!h.anchor.is_empty() && !h.quote.is_empty(), "{}: a Base rule without its own anchor", h.id);
                assert!(h.feature.is_empty(), "{}: a Base rule carries feature evidence", h.id);
                anchored += 1;
            }
            // a PIPE rule has its own Base sentence only where Base defines the behaviour at the pins, else `feature` evidence or nothing
            Kind::Pipe => {
                assert_eq!(h.anchor.is_empty(), h.quote.is_empty(), "{}: anchor and quote disagree", h.id);
                assert!(h.feature.is_empty() || h.anchor.is_empty(), "{}: both an own sentence and feature evidence", h.id);
            }
            Kind::Vendor => {
                assert!(h.anchor.is_empty() && h.quote.is_empty(), "{}: an interface-guide rule claims a Base sentence of its own", h.id);
            }
        }
        if !h.anchor.is_empty() {
            let key = h.quote.split_once(": ").filter(|(a, _)| a.len() == 3).map_or(h.quote, |(_, b)| b);
            by_quote.entry((h.anchor, key)).or_default().push(h.id);
        }
        for c in h.changes {
            assert!(!c.anchor.is_empty(), "{}: a change in {} without its regex", h.id, c.rev);
        }
        for o in h.shared {
            let other = pcie_rev::history(o).unwrap_or_else(|| panic!("{}: shared with unknown {o}", h.id));
            assert!(other.shared.contains(&h.id), "{}: lists {o} as sharing its sentence, {o} does not list it back", h.id);
            assert_eq!(other.anchor, h.anchor, "{} and {o} are declared as sharing a sentence but have different anchors", h.id);
        }
    }
    assert!(anchored >= 300, "only {anchored} anchored rules");
    // one anchor, one rule: two rules on one anchor (and quote) must be declared as sharing it
    for ((_, q), ids) in &by_quote {
        for i in ids {
            let h = pcie_rev::history(i).unwrap();
            for j in ids {
                assert!(i == j || h.shared.contains(j), "{i} and {j} share the sentence \"{q}\" without declaring it");
            }
        }
    }
}
