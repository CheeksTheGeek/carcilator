// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! RCD rule table: every rule has a script that breaks it and is caught by exactly that rule (and no other), and a clean twin
//! (at-limit for the timed host-side rules, the same script without the device defect for the output rules).

use ddr5mod::rcd::bench::RcdBench;
use ddr5mod::rcd::generation::{self, Gen};
use ddr5mod::rcd::rules::RcdRule;
use ddr5mod::rcd::scen::{self, TOP};
use ddr5mod::rcd::RcdCfg;

fn check(rule: RcdRule, kind: &str, rev: Gen, tck: i64, ddr: bool) -> Result<(), String> {
    let Some(c) = scen::build(rule, kind, rev, tck, ddr) else {
        return Err(format!("{} {kind}: no scenario", rule.id()));
    };
    let mut b = RcdBench::new(c.cfg);
    b.run_host(&c.host);
    let got = b.rules();
    let want: Vec<RcdRule> = c.expect.into_iter().collect();
    if got != want {
        return Err(format!("{}: got {:?} want {:?}\n{}", c.name, got.iter().map(|r| r.id()).collect::<Vec<_>>(), want.iter().map(|r| r.id()).collect::<Vec<_>>(), b.summary(3)));
    }
    if b.mon.checks() < 50 {
        return Err(format!("{}: monitor made only {} slot checks", c.name, b.mon.checks()));
    }
    Ok(())
}

fn all(rules: &[RcdRule], combos: &[(Gen, i64, bool)]) {
    let mut errs = Vec::new();
    for &r in rules {
        for &(g, tck, ddr) in combos {
            for k in scen::kinds(r) {
                if let Err(e) = check(r, k, g, tck, ddr) {
                    errs.push(e);
                }
            }
        }
    }
    assert!(errs.is_empty(), "{} failures:\n{}", errs.len(), errs.iter().take(6).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn spacing_rules_every_generation_both_modes() {
    let mut combos = Vec::new();
    for (g, t) in TOP {
        combos.push((g, t, true));
        combos.push((g, t, false));
    }
    all(&[RcdRule::I1, RcdRule::I2, RcdRule::I3, RcdRule::I4], &combos);
}

#[test]
fn host_side_rules() {
    let r = [RcdRule::I5, RcdRule::I6, RcdRule::I7, RcdRule::I9, RcdRule::I10, RcdRule::I11, RcdRule::I12, RcdRule::I13, RcdRule::I14, RcdRule::I15, RcdRule::I16, RcdRule::I17, RcdRule::I18];
    all(&r, &[(Gen::R01, 416, true), (Gen::R03, 312, true), (Gen::R01, 700, true)]);
}

#[test]
fn stab02_rule_both_modes() {
    // 500 ps in SDR mode puts a rising edge exactly on the end of tSTAB02 (25 us = 50000 cycles): the neg twin is 1 ps early
    all(&[RcdRule::I8], &[(Gen::R01, 416, true), (Gen::R01, 416, false), (Gen::R01, 500, false)]);
}

#[test]
fn pdex_rule_where_each_term_dominates() {
    // tPDEX = max(16 nCK, 10 ns): at 500 ps the ns term (20 nCK, exact) dominates, at 303 ps it is 33.003 -> 34 nCK, at 1000 ps the nCK term
    all(&[RcdRule::I12], &[(Gen::R01, 500, true), (Gen::R04, 303, true), (Gen::R01, 1000, true)]);
}

#[test]
fn output_rules_ddr() {
    let r: Vec<RcdRule> = RcdRule::ALL.iter().copied().filter(|r| r.id().starts_with("RCD-O") && *r != RcdRule::O2).collect();
    all(&r, &[(Gen::R01, 416, true), (Gen::R06, 217, true)]);
}

#[test]
fn output_rules_sdr() {
    let r = [RcdRule::O2, RcdRule::O3, RcdRule::O4, RcdRule::O5, RcdRule::O6, RcdRule::O7, RcdRule::O10, RcdRule::O12];
    all(&r, &[(Gen::R01, 416, false)]);
}

#[test]
fn tpdm_window_is_ps_exact() {
    for g in Gen::ALL {
        let (lo, hi) = if g <= Gen::R02 { (950, 1250) } else { (900, 1200) };
        for (dly, bad) in [(lo, false), (hi, false), (lo - 1, true), (hi + 1, true)] {
            let c = scen::build(RcdRule::O3, "clean", g, 416, true).unwrap();
            let mut cfg: RcdCfg = c.cfg;
            cfg.dly_ps = Some(dly);
            let mut b = RcdBench::new(cfg);
            b.run_host(&c.host);
            let want: Vec<RcdRule> = if bad { vec![RcdRule::O11] } else { vec![] };
            assert_eq!(b.rules(), want, "{} tPDM {dly} ps: {}", g.name(), b.summary(3));
        }
    }
}

#[test]
fn every_rule_has_a_scenario() {
    for &r in RcdRule::ALL {
        for k in scen::kinds(r) {
            assert!(scen::build(r, k, Gen::R01, 416, true).is_some(), "{} {k}", r.id());
        }
    }
    let _ = generation::BAND_FMAX_MHZ;
}
