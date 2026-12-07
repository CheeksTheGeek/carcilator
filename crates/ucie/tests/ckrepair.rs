// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Advanced Package clock / track / Valid repair decisions (UCIe 4.0 4.3.4 .. 4.3.6, 4.5.3.3.3, 4.5.3.3.4): negative, at-limit and picosecond-exact tests of UC-CR1 .. UC-CR7.
//! The decision layer only (`ckrepair`); the Physical Layer program and the SystemVerilog reference are not wired yet (docs/ref/ucie/wip/STATE.md).

use ucie::ckrepair::*;
use ucie::pins::Level;
use ucie::rules::Rule;

pub fn runs_good() -> [[u32; 4]; 4] {
    let mut r = [[0u32; 4]; 4];
    for (i, row) in r.iter_mut().enumerate() {
        row[i] = ITERS;
    }
    r
}

/// Runs where the physical lane `bad` is broken: its own round is seen nowhere.
pub fn runs_bad(bad: Pin) -> [[u32; 4]; 4] {
    let mut r = runs_good();
    r[bad.idx()] = [0; 4];
    r
}

fn ids(v: Vec<Rule>) -> Vec<&'static str> {
    v.into_iter().map(|r| r.id()).collect()
}

#[test]
fn a_conforming_die_breaks_no_rule_in_every_scenario() {
    for bad in [None, Some(Pin::Ckp), Some(Pin::Ckn), Some(Pin::Trk)] {
        let r = bad.map(runs_bad).unwrap_or_else(runs_good);
        let t = ClockTrace::conforming(r);
        assert_eq!(ids(check_clock(&t)), Vec::<&str>::new(), "{bad:?}");
        assert_eq!(t.plan, bad.map(Plan::Repair).unwrap_or(Plan::None));
        assert!(!t.trainerror);
    }
    // a broken redundant lane with nothing to repair is fine
    let t = ClockTrace::conforming(runs_bad(Pin::Rdck));
    assert_eq!(t.plan, Plan::None);
    assert!(check_clock(&t).is_empty());
}

// ---- UC-CR1 pattern drive ----------------------------------------------------------------------------------------------------

#[test]
fn cr1_wrong_pin_extra_pin_or_iteration_count() {
    let mut t = ClockTrace::conforming(runs_good());
    t.driven[2].0 = vec![Pin::Rdck, Pin::Ckn];
    assert_eq!(ids(check_clock(&t)), vec!["UC-CR1"]);
    let mut t = ClockTrace::conforming(runs_good());
    t.driven[0].0 = vec![Pin::Ckn];
    assert_eq!(ids(check_clock(&t)), vec!["UC-CR1"]);
    // at the limit: exactly 128 iterations pass, 127 and 129 do not
    for (n, ok) in [(ITERS, true), (ITERS - 1, false), (ITERS + 1, false)] {
        let mut t = ClockTrace::conforming(runs_good());
        t.driven[3].1 = n;
        assert_eq!(check_clock(&t).is_empty(), ok, "{n}");
        if !ok {
            assert_eq!(ids(check_clock(&t)), vec!["UC-CR1"]);
        }
    }
}

#[test]
fn cr1_the_pattern_is_16_cycles_then_8_low_picosecond_exact() {
    // 4 GT/s: UI 250 ps. Per iteration 48 UI = 12 000 ps: 16 cycles of (1 UI high, 1 UI low) = 8000 ps, then 8 cycles low = 4000 ps.
    const UI_PS: u32 = 250;
    assert_eq!(CK_ITER_UI * UI_PS, 12_000);
    let hi: Vec<u32> = (0..CK_ITER_UI).filter(|u| clock_pattern(*u) == Level::Hi).map(|u| u * UI_PS).collect();
    assert_eq!(hi.len(), 16);
    assert_eq!(hi[0], 0);
    assert_eq!(hi[15], 15 * 500);
    for u in 32..48 {
        assert_eq!(clock_pattern(u), Level::Lo, "UI {u}: the 8 low cycles");
    }
    // the second iteration starts again at a high UI
    assert_eq!(clock_pattern(CK_ITER_UI), Level::Hi);
    // the round lasts 128 iterations = 1 536 000 ps at 4 GT/s
    assert_eq!(ITERS * CK_ITER_UI * UI_PS, 1_536_000);
}

// ---- UC-CR2 detection ---------------------------------------------------------------------------------------------------------

#[test]
fn cr2_detection_threshold_is_exactly_16_consecutive_iterations() {
    assert!(!detect(15));
    assert!(detect(16));
    assert!(detect(128));
    assert!(!detect(0));
    // 15 consecutive iterations on the driven lane = not detected = repair needed
    let mut r = runs_good();
    r[1][1] = 15;
    let t = ClockTrace::conforming(r);
    assert_eq!(t.plan, Plan::Repair(Pin::Ckn));
    assert!(check_clock(&t).is_empty());
    r[1][1] = 16;
    assert_eq!(ClockTrace::conforming(r).plan, Plan::None);
}

#[test]
fn cr2_a_log_that_disagrees_with_what_the_receiver_saw_is_only_cr2() {
    let mut r = runs_good();
    r[0][3] = 15; // the track receiver saw 15 iterations of the TCKP_L round: not a detection
    let mut logged = ClockTrace::conforming(r).logged;
    logged[0].0[3] = true; // the partner logged a detection anyway
    let t = ClockTrace::acting_on(r, logged);
    assert_eq!(ids(check_clock(&t)), vec!["UC-CR2"]);
    // and a miss: a detection of 16 iterations that is not logged
    let mut r = runs_good();
    r[2][2] = 16;
    let mut logged = ClockTrace::conforming(r).logged;
    logged[2].0[2] = false;
    // the die then sees RRDCK_L as unavailable but needs no repair: still no plan or remap error, only the log
    let t = ClockTrace::acting_on(r, logged);
    assert_eq!(ids(check_clock(&t)), vec!["UC-CR2"]);
}

// ---- UC-CR3 plan --------------------------------------------------------------------------------------------------------------

#[test]
fn cr3_unrepairable_cases_exit_to_trainerror() {
    // two of CKP / CKN / TRK need repair
    let mut r = runs_good();
    r[0] = [0; 4];
    r[3] = [0; 4];
    let t = ClockTrace::conforming(r);
    assert_eq!(t.plan, Plan::TrainError(Why::Two));
    assert!(t.trainerror && check_clock(&t).is_empty());
    // repair needed and the redundant lane is not available
    let mut r = runs_bad(Pin::Ckp);
    r[2] = [0; 4];
    let t = ClockTrace::conforming(r);
    assert_eq!(t.plan, Plan::TrainError(Why::NoRedundant));
    assert!(check_clock(&t).is_empty());
    // an electrical short: every receiver saw the pattern of one round
    let mut r = runs_good();
    r[1] = [ITERS; 4];
    let t = ClockTrace::conforming(r);
    assert_eq!(t.plan, Plan::TrainError(Why::Short));
    assert!(check_clock(&t).is_empty());
    // a short on the redundant lane's round is a short too (step 15)
    let mut r = runs_good();
    r[2] = [ITERS; 4];
    assert_eq!(ClockTrace::conforming(r).plan, Plan::TrainError(Why::Short));
}

#[test]
fn cr3_a_wrong_plan_or_exit_is_only_cr3() {
    let mut t = ClockTrace::conforming(runs_bad(Pin::Trk));
    t.plan = Plan::None;
    t.remap = Remap::NORMAL;
    t.checks.clear();
    assert_eq!(ids(check_clock(&t)), vec!["UC-CR3"]);
    // goes on after an unrepairable result
    let mut r = runs_good();
    r[1] = [ITERS; 4];
    let mut t = ClockTrace::conforming(r);
    t.trainerror = false;
    assert_eq!(ids(check_clock(&t)), vec!["UC-CR3"]);
    // TRAINERROR although nothing is wrong
    let mut t = ClockTrace::conforming(runs_good());
    t.trainerror = true;
    assert_eq!(ids(check_clock(&t)), vec!["UC-CR3"]);
}

// ---- UC-CR4 remap -------------------------------------------------------------------------------------------------------------

#[test]
fn cr4_the_remap_table_of_4_3_5() {
    assert_eq!(derive_remap(Some(Pin::Ckp)), Remap { ckp: Pin::Ckn, ckn: Pin::Rdck, trk: Pin::Trk });
    assert_eq!(derive_remap(Some(Pin::Ckn)), Remap { ckp: Pin::Ckp, ckn: Pin::Rdck, trk: Pin::Trk });
    assert_eq!(derive_remap(Some(Pin::Trk)), Remap { ckp: Pin::Ckp, ckn: Pin::Ckn, trk: Pin::Rdck });
    assert_eq!(derive_remap(None), Remap::NORMAL);
}

#[test]
fn cr4_a_wrong_remap_is_only_cr4() {
    for bad in [Pin::Ckp, Pin::Ckn, Pin::Trk] {
        let mut t = ClockTrace::conforming(runs_bad(bad));
        t.remap = derive_remap(Some(match bad {
            Pin::Ckp => Pin::Ckn,
            Pin::Ckn => Pin::Trk,
            _ => Pin::Ckp,
        }));
        assert_eq!(ids(check_clock(&t)), vec!["UC-CR4"], "{bad:?}");
    }
    let mut t = ClockTrace::conforming(runs_good());
    t.remap = derive_remap(Some(Pin::Ckp));
    assert_eq!(ids(check_clock(&t)), vec!["UC-CR4"]);
}

// ---- UC-CR5 check repair ------------------------------------------------------------------------------------------------------

#[test]
fn cr5_success_only_when_the_pattern_is_seen_only_on_the_repaired_receiver() {
    assert!(check_ok(Pin::Ckp, true, false, false));
    assert!(!check_ok(Pin::Ckp, true, true, false), "seen on RCKN_L too");
    assert!(!check_ok(Pin::Ckp, true, false, true), "seen on RTRK_L too");
    assert!(!check_ok(Pin::Ckp, false, false, false), "seen nowhere");
    assert!(check_ok(Pin::Ckn, false, true, false));
    assert!(check_ok(Pin::Trk, false, false, true));
}

#[test]
fn cr5_a_wrong_check_verdict_or_a_missing_check_is_only_cr5() {
    let mut t = ClockTrace::conforming(runs_bad(Pin::Ckn));
    t.checks[1].2 = false; // the pattern was seen only on RCKN_L but the die calls it a failure
    assert_eq!(ids(check_clock(&t)), vec!["UC-CR5"]);
    let mut t = ClockTrace::conforming(runs_bad(Pin::Ckn));
    t.checks[0].1 = [true, true, false];
    assert_eq!(ids(check_clock(&t)), vec!["UC-CR5"], "seen on two receivers but called a success");
    let mut t = ClockTrace::conforming(runs_bad(Pin::Ckp));
    t.checks.pop();
    assert_eq!(ids(check_clock(&t)), vec!["UC-CR5"]);
    let mut t = ClockTrace::conforming(runs_good());
    t.checks.push((Pin::Ckp, [true, false, false], true));
    assert_eq!(ids(check_clock(&t)), vec!["UC-CR5"], "a check without a repair");
}

// ---- UC-CR6 / UC-CR7 Valid ----------------------------------------------------------------------------------------------------

#[test]
fn valtrain_is_four_ones_then_four_zeros_picosecond_exact() {
    // 4 GT/s: UI 250 ps: one iteration = 2000 ps, 128 iterations = 256 000 ps
    let hi: Vec<u32> = (0..VAL_ITER_UI * 2).filter(|u| valtrain(*u) == Level::Hi).collect();
    assert_eq!(hi, vec![0, 1, 2, 3, 8, 9, 10, 11]);
    assert_eq!(VAL_ITER_UI * 250, 2000);
    assert_eq!(ITERS * VAL_ITER_UI * 250, 256_000);
}

#[test]
fn cr6_the_valid_rounds_drive_one_lane_each() {
    let ok = ValidTrace::conforming((ITERS, 0), (0, ITERS));
    assert!(check_valid(&ok).is_empty());
    let mut t = ok.clone();
    t.tvld_round = (true, true, ITERS);
    assert_eq!(ids(check_valid(&t)), vec!["UC-CR6"]);
    let mut t = ok.clone();
    t.trdvld_round = (false, true, ITERS - 1);
    assert_eq!(ids(check_valid(&t)), vec!["UC-CR6"]);
    let mut t = ok.clone();
    t.trdvld_round = (true, false, ITERS);
    assert_eq!(ids(check_valid(&t)), vec!["UC-CR6"]);
}

#[test]
fn cr7_the_valid_decision_table() {
    let p = |a: (u32, u32), b: (u32, u32)| ValidTrace::conforming(a, b).plan;
    assert_eq!(p((128, 0), (0, 128)), ValPlan::None, "RVLD_L only: no repair");
    assert_eq!(p((0, 0), (0, 128)), ValPlan::Repair, "neither, redundant available");
    assert_eq!(p((0, 0), (0, 0)), ValPlan::TrainError, "neither and no redundant");
    assert_eq!(p((0, 0), (128, 128)), ValPlan::TrainError, "redundant round seen on both");
    assert_eq!(p((0, 0), (128, 0)), ValPlan::TrainError, "redundant round seen on RVLD_L only");
    assert_eq!(p((128, 128), (0, 128)), ValPlan::TrainError, "both");
    assert_eq!(p((0, 128), (0, 128)), ValPlan::TrainError, "RRDVLD_L only");
    // at the limit: 16 iterations detect, 15 do not
    assert_eq!(p((16, 0), (0, 128)), ValPlan::None);
    assert_eq!(p((15, 0), (0, 16)), ValPlan::Repair);
    assert_eq!(p((15, 0), (0, 15)), ValPlan::TrainError);
    for (a, b) in [((128, 0), (0, 128)), ((0, 0), (0, 128)), ((0, 0), (0, 0))] {
        assert!(check_valid(&ValidTrace::conforming(a, b)).is_empty());
    }
}

#[test]
fn cr7_wrong_logs_plans_exits_or_checks_are_only_cr7() {
    let ok = ValidTrace::conforming((0, 0), (0, ITERS));
    let mut t = ok.clone();
    t.plan = ValPlan::None;
    t.check = None;
    assert_eq!(ids(check_valid(&t)), vec!["UC-CR7"], "no repair although Valid failed");
    let mut t = ok.clone();
    t.check = None;
    assert_eq!(ids(check_valid(&t)), vec!["UC-CR7"], "repair not checked");
    let mut t = ok.clone();
    t.check = Some((true, false, false));
    assert_eq!(ids(check_valid(&t)), vec!["UC-CR7"], "a good check called a failure");
    let mut t = ok.clone();
    t.check = Some((true, true, true));
    assert_eq!(ids(check_valid(&t)), vec!["UC-CR7"], "a bad check called a success");
    let mut t = ok.clone();
    t.logged_tvld = (true, false);
    assert_eq!(ids(check_valid(&t)), vec!["UC-CR7"], "log of 0 iterations as a detection");
    let bad = ValidTrace::conforming((128, 128), (0, ITERS));
    let mut t = bad.clone();
    t.trainerror = false;
    assert_eq!(ids(check_valid(&t)), vec!["UC-CR7"], "goes on after an unrepairable Valid");
    let mut t = ValidTrace::conforming((128, 0), (0, ITERS));
    t.check = Some((true, false, true));
    assert_eq!(ids(check_valid(&t)), vec!["UC-CR7"], "a check without a repair");
}
