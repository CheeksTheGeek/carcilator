// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The hPPR programming-time rule by width (JESD79-5 Table 342): tPGMa = 1000 ms for x4/x8, tPGMb = 2000 ms for x16. The E2E gate
//! (tools/ddr5/run_all.sh, negative run NEG 33) makes the reference controller issue the PRE one clock short of the programming time
//! of ITS width; the device must then report exactly the rule of that width, so the gate's expected rule is width-aware
//! (`neg_primary`). Before the fix the gate expected tPGMa on every width and an x16 run (reported, correctly, as tPGMb) failed.
mod common;
use common::*;
use ddr5::bench::Bench;
use ddr5::{Rule, Width};
use std::collections::BTreeSet;
use std::process::Command;

/// WRA of the PPR sequence, then the PRE `n` clocks after it; the rules the device reported.
fn rules_for(w: Width, n_of: impl Fn(&Bench) -> i64) -> BTreeSet<Rule> {
    let mut b: Bench = ready_opt(cfg(w, 4800, 'B'), ppr_opts());
    ppr_enter(&mut b, 1);
    let wc = ppr_write(&mut b, bank(0, 0), 0x55, true, true);
    let n = n_of(&b);
    gap(&mut b, wc, n);
    b.pre(bank(0, 0));
    finish(b).into_iter().map(|v| v.rule).collect()
}

/// The controller's own wait (ddr5_ctrl.sv: `(P_TPGM_PS + TCK - 1) / TCK`, P_TPGM_PS from ddr5_params.rs: tPGMb on x16, else tPGMa), minus
/// the one clock of NEG 33.
fn neg33_wait(b: &Bench, w: Width) -> i64 {
    let name = if w == Width::X16 { "tPGMb" } else { "tPGMa" };
    ck_ps(b, b.dev.tm.min(name).ps / PPR_DIV) - 1
}

#[test]
fn table_342_limits_are_1000_ms_x8_and_2000_ms_x16() {
    let b = ready_opt(cfg(Width::X8, 4800, 'B'), ppr_opts());
    assert_eq!(b.dev.tm.min("tPGMa").ps, 1_000_000_000_000);
    assert_eq!(b.dev.tm.min("tPGMb").ps, 2_000_000_000_000);
}

#[test]
fn neg33_on_x8_is_exactly_tpgma() {
    for w in [Width::X4, Width::X8] {
        assert_eq!(rules_for(w, |b| neg33_wait(b, w)), BTreeSet::from([Rule::tPGMa]), "{w:?}");
    }
}

#[test]
fn neg33_on_x16_is_exactly_tpgmb() {
    assert_eq!(rules_for(Width::X16, |b| neg33_wait(b, Width::X16)), BTreeSet::from([Rule::tPGMb]));
}

/// x16 has the longer limit: waiting only the x4/x8 time (tPGMa) is still a tPGMb violation, and waiting tPGMb is clean.
#[test]
fn x16_needs_tpgmb_not_tpgma() {
    let a = |b: &Bench| ck_ps(b, b.dev.tm.min("tPGMa").ps / PPR_DIV);
    let bb = |b: &Bench| ck_ps(b, b.dev.tm.min("tPGMb").ps / PPR_DIV);
    assert_eq!(rules_for(Width::X16, a), BTreeSet::from([Rule::tPGMb]));
    assert_eq!(rules_for(Width::X16, bb), BTreeSet::new());
    assert_eq!(rules_for(Width::X8, a), BTreeSet::new());
}

/// The gate script's expectation (`neg_primary` of tools/ddr5/run_all.sh, sourced definitions-only through RUN_ALL_LIB=1).
#[test]
fn gate_expects_the_rule_of_the_width() {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tools/ddr5/run_all.sh");
    let ask = |id: &str, width: &str, prim: &str| -> String {
        let out = Command::new("bash")
            .env("RUN_ALL_LIB", "1")
            .args(["-c", &format!("source '{script}' && neg_primary {id} {width} {prim}")])
            .output()
            .expect("bash");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    };
    assert_eq!(ask("33", "8", "tPGMa"), "tPGMa");
    assert_eq!(ask("33", "4", "tPGMa"), "tPGMa");
    assert_eq!(ask("33", "16", "tPGMa"), "tPGMb");
    // every other id keeps the table's rule on every width
    assert_eq!(ask("34", "16", "tPGM_sPPR"), "tPGM_sPPR");
    assert_eq!(ask("3", "16", "tRAS"), "tRAS");
}
