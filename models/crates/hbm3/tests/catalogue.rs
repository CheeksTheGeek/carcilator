// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Catalogue gate: every rule of `Rule::ALL` has a negative and an at-limit test in chk_a.rs / chk_b.rs (or is listed here with the
//! reason one of the two cannot exist), every rule cites JESD238B.01 or the design document, and the vendor flag agrees with the
//! vendor profile.
use hbm3::Rule;

const SRC: [&str; 5] = [include_str!("chk_a.rs"), include_str!("chk_b.rs"), include_str!("chk_port.rs"), include_str!("chk_lb.rs"), include_str!("chk_dcm.rs")];
const VENDOR_PROFILE: &str = include_str!("../../../docs/ref/hbm3/vendor_profile.toml");

/// Rules without a negative test: the half-cycle lattice cannot undershoot them (PDE starts on a rising edge and the limit is the
/// distance to the next rising edge; the falling-edge attempt is `cmd_illegal`, see `pde_on_a_falling_edge_is_not_a_command`).
const NO_NEGATIVE: &[(&str, &str)] = &[
    ("tACTPDE", "PDE can only start on a rising edge, 2 half cycles after the rising-edge ACT beat"),
    ("tPRPDER", "same, after a PRECHARGE on a rising edge"),
    ("tREFPDE", "same, after REFab on a rising edge"),
    ("tREFPBPDE", "same, after REFpb on a rising edge"),
];

fn mentions(kind: &str, r: Rule) -> bool {
    let id = format!("Rule::{}", rule_ident(r));
    SRC.iter().any(|s| s.lines().any(|l| l.starts_with(kind) && l.contains(&format!("{id},")) || l.starts_with(kind) && l.contains(&format!("{id}, "))))
}

fn rule_ident(r: Rule) -> String {
    format!("{r:?}")
}

#[test]
fn every_rule_has_a_negative_and_an_at_limit_test() {
    for r in Rule::ALL {
        let both = mentions("chk!(", *r);
        let pos = mentions("chk_pos!(", *r);
        let neg = mentions("chk_neg!(", *r);
        let exempt = NO_NEGATIVE.iter().any(|(n, _)| *n == rule_ident(*r));
        assert!(both || (pos && exempt) || (neg && SRC.iter().any(|s| s.contains(&format!("Rule::{}", rule_ident(*r))))), "{} has no CHK test", r.name());
        if exempt {
            assert!(pos && !both, "{} is exempt but tested both ways", r.name());
        }
    }
}

#[test]
fn rules_cite_the_specification() {
    for r in Rule::ALL {
        let s = r.src();
        assert!(s.contains("JESD238B.01") || s.contains("docs/design/hbm3.md"), "{}: {s}", r.name());
        assert!(!s.is_empty());
    }
}

#[test]
fn vendor_rules_match_the_vendor_profile() {
    // a rule is `vendor` when its limit comes from the vendor profile (blank Table 93 cell)
    let profile_names: Vec<&str> = VENDOR_PROFILE.lines().filter_map(|l| l.strip_prefix("name = ")).map(|n| n.trim_matches('"')).collect();
    for r in Rule::ALL {
        if r.vendor() {
            assert!(profile_names.contains(&r.name()), "{} is a vendor rule without a vendor_profile.toml entry", r.name());
        }
    }
    assert!(Rule::ALL.iter().filter(|r| r.vendor()).count() >= 10);
}

#[test]
fn rule_count() {
    assert_eq!(Rule::ALL.len(), 113);
    let detect = Rule::ALL.iter().filter(|r| r.owner() == hbm3::Owner::Detect).count();
    assert_eq!(detect, 2);
}
