// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-GDDR7 and the catalogue gate: every named rule of `Rule::ALL` is exercised by a negative run (reported one step on the violating side)
//! and a positive run (not reported exactly at its limit), and every `timing.toml` parameter is classified. A rule that cannot be driven
//! to a violation through the pins (a limit equal to the CA bus occupancy) is listed in `NEG_UNREACHABLE` with the reason.

#[path = "chk/matrix.rs"]
mod matrix;
#[path = "chk/fdwck.rs"]
mod fdwck;
#[path = "chk/other.rs"]
mod other;

use gddr7::generated::TIMING_ROWS;
use gddr7::rules::{ParamUse, classify_param};
use gddr7::*;
use std::collections::BTreeSet;

#[derive(Default)]
pub struct Cover {
    neg: BTreeSet<Rule>,
    pos: BTreeSet<Rule>,
}

impl Cover {
    pub fn neg(&mut self, r: Rule) {
        self.neg.insert(r);
    }
    pub fn pos(&mut self, r: Rule) {
        self.pos.insert(r);
    }
}

/// Rules whose negative run is impossible at the pins: two 8-cycle column commands are 2 nCK4 apart at best and tCCD = BL/8 = 2 nCK4 in PAM3
/// (JESD239F Table 150 note 47), so "one nCK4 early" would overlap the previous command on CA[4:3] (the at-limit run still executes).
pub const NEG_UNREACHABLE: &[(Rule, &str)] = &[
    (Rule::tCCD, "limit BL/8 = 2 nCK4 equals the CA bus occupancy of an 8-cycle command"),
    (Rule::tIRD2IRDSA, "limit BL/8 = 2 nCK4 equals the CA bus occupancy of an 8-cycle command"),
    (Rule::tRCKSTRT2RD, "limit 2 nCK4 equals the CA bus occupancy of an 8-cycle command"),
];

#[test]
fn chk_every_rule() {
    let mut cov = Cover::default();
    for twck in [143u32, 250, 500] {
        matrix::check_all(twck, &mut cov);
    }
    matrix::chk_trc(&mut cov);
    other::init(&mut cov);
    other::power(&mut cov);
    other::refresh(&mut cov);
    other::parity_crc(&mut cov);
    other::encodings(&mut cov);
    other::mode_registers(&mut cov);
    other::sequences(&mut cov);
    other::rck(&mut cov);
    other::rck_wave(&mut cov);
    other::item3(&mut cov);
    other::ecs(&mut cov);
    other::hppr(&mut cov);
    other::rfm(&mut cov);
    other::csp_fb(&mut cov);
    other::ecctm(&mut cov);
    other::caosc(&mut cov);
    other::sleeps(&mut cov);
    other::dpp(&mut cov);
    fdwck::fd_wck(&mut cov);
    fdwck::sr_tr(&mut cov);
    let mut missing = Vec::new();
    for &r in Rule::ALL {
        if !cov.pos.contains(&r) {
            missing.push(format!("{} (no at-limit / control run)", r.name()));
        }
        if !cov.neg.contains(&r) && !NEG_UNREACHABLE.iter().any(|e| e.0 == r) {
            missing.push(format!("{} (no negative run)", r.name()));
        }
    }
    assert!(missing.is_empty(), "rules without a run: {missing:#?}");
    eprintln!("CHK-GDDR7: {} rules, {} with a negative run, {} with a positive run", Rule::ALL.len(), cov.neg.len(), cov.pos.len());
}

#[test]
fn catalogue_every_timing_parameter_is_classified() {
    let mut unknown = Vec::new();
    let (mut rules, mut other, mut nc) = (0, 0, 0);
    for r in TIMING_ROWS {
        match classify_param(r.name) {
            None => unknown.push(r.name),
            Some(ParamUse::Rule(_)) => rules += 1,
            Some(ParamUse::NotChecked(_)) => nc += 1,
            Some(_) => other += 1,
        }
    }
    assert!(unknown.is_empty(), "unclassified timing.toml parameters: {unknown:?}");
    eprintln!("catalogue: {} parameters: {rules} checked by a rule, {other} outputs / analog / definitions, {nc} NOT checked (listed)", TIMING_ROWS.len());
}

#[test]
fn every_rule_has_a_citation_and_a_basis() {
    for &r in Rule::ALL {
        assert!(r.src().starts_with("JESD239F"), "{}", r.name());
        let _ = r.basis();
    }
}
