// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK for the feature modules: for every feature-owned rule a negative test one nCK (or one ps step) inside the limit
//! that reports exactly that rule, and a positive test at the limit that reports nothing. Rules that are produced by
//! the device (ALERT_n pulses, the write-leveling feedback, ODT transitions) cannot be violated by a controller: their
//! tests check the produced waveform at its limits and are listed in `DEVICE_RULES` with the test that covers them.

mod common;
use common::feat::*;
use common::*;
use ddr4::{Owner, Rule};
use std::collections::BTreeSet;

#[path = "f_chk/crc.rs"]
mod crc;
#[path = "f_chk/mpr.rs"]
mod mpr;
#[path = "f_chk/odt.rs"]
mod odt;
#[path = "f_chk/parity.rs"]
mod parity;
#[path = "f_chk/pda.rs"]
mod pda;
#[path = "f_chk/vref.rs"]
mod vref;
#[path = "f_chk/wl.rs"]
mod wl;

fn all_cases() -> Vec<FCase> {
    let mut v = Vec::new();
    v.extend(crc::cases());
    v.extend(parity::cases());
    v.extend(mpr::cases());
    v.extend(wl::cases());
    v.extend(vref::cases());
    v.extend(pda::cases());
    v.extend(odt::cases());
    v
}

/// Extended forms of core rules (tMRD_PAR, tMOD_PAR, tXP_PAR, tCCD_L between MPR reads of pages 1-3): same harness,
/// reported under the core rule.
fn extended_cases() -> Vec<FCase> {
    let mut v = parity::extended_cases();
    v.extend(mpr::extended_cases());
    v.extend(wl::extended_cases());
    v.extend(pda::extended_cases());
    v.extend(odt::extended_cases());
    v
}

#[test]
fn mpr_page0_reads_at_tccd_s_are_clean() {
    mpr::page0_tccd_s_is_clean().assert_clean();
}

/// Feature-owned rules produced by the device and the test (file::function) that checks the waveform at its limits.
const DEVICE_RULES: &[(Rule, &str)] = &[
    (
        Rule::tCRC_ALERT,
        "f_crc::crc_error_alert_pulse_status_and_clear",
    ),
    (
        Rule::tCRC_ALERT_PW,
        "f_crc::crc_error_alert_pulse_status_and_clear",
    ),
    (Rule::tPAR_ALERT_ON, "f_parity::parity_error_flow"),
    (Rule::tPAR_ALERT_PW, "f_parity::parity_error_flow"),
    (
        Rule::tPAR_UNKNOWN,
        "f_parity::commands_in_the_unknown_window_are_executed",
    ),
    (
        Rule::tADC,
        "f_odt::synchronous_latencies_and_the_tadc_window",
    ),
    (Rule::tAONAS, "f_odt::asynchronous_odt_with_the_dll_off"),
    (Rule::tAOFAS, "f_odt::asynchronous_odt_with_the_dll_off"),
    (
        Rule::tWLO,
        "f_wl::feedback_follows_the_ck_level_at_the_dqs_edge",
    ),
    (
        Rule::tWLOE,
        "f_wl::feedback_follows_the_ck_level_at_the_dqs_edge",
    ),
];

#[test]
fn feature_chk_every_rule() {
    run_fchk(&all_cases());
    run_fchk(&extended_cases());
}

#[test]
fn feature_chk_under_eval_stress() {
    set_stress(true);
    run_fchk(&all_cases());
    run_fchk(&extended_cases());
    set_stress(false);
}

/// Feature-owned rules this crate implements (the other feature set's rules are not listed here).
fn implemented() -> BTreeSet<Rule> {
    use Rule::*;
    BTreeSet::from([
        tWR_CRC_DM,
        tWTR_S_CRC_DM,
        tWTR_L_CRC_DM,
        tCRC_ALERT,
        tCRC_ALERT_PW,
        tPAR_UNKNOWN,
        tPAR_ALERT_ON,
        tPAR_ALERT_PW,
        tPAR_ALERT_RSP,
        tCKESR_PAR,
        tCKSRE_PAR,
        odth,
        odt_mrs,
        odt_low,
        odt_pd,
        tADC,
        tAONAS,
        tAOFAS,
        tMRD_PDA,
        tMOD_PDA,
        tPDA_S,
        tPDA_H,
        tVREFDQE,
        tVREFDQX,
        vref_time,
        vref_seq,
        tWLMRD,
        tWLDQSEN,
        tWLS,
        tWLH,
        tWLO,
        tWLOE,
        tMPRR,
        tWR_MPR,
        mpr_usage,
        crc_error,
        ca_parity_error,
    ])
}

#[test]
fn every_implemented_feature_rule_has_a_check() {
    let cases: BTreeSet<Rule> = all_cases().iter().map(|c| c.0).collect();
    let device: BTreeSet<Rule> = DEVICE_RULES.iter().map(|d| d.0).collect();
    let impl_: BTreeSet<Rule> = implemented();
    assert!(cases.is_disjoint(&device));
    let covered: BTreeSet<Rule> = cases.union(&device).copied().collect();
    let missing: Vec<&str> = impl_.difference(&covered).map(|r| r.name()).collect();
    assert!(
        missing.is_empty(),
        "feature rules without a CHK case: {missing:?}"
    );
    let stray: Vec<&str> = covered.difference(&impl_).map(|r| r.name()).collect();
    assert!(
        stray.is_empty(),
        "CHK cases for rules not listed as implemented: {stray:?}"
    );
    for r in &impl_ {
        assert_eq!(r.owner(), Owner::Feature, "{}", r.name());
    }
}
