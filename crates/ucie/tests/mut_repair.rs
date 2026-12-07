// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tests that kill the mutation survivors of the repair code (`ckchk.rs`, `ckrepair.rs`, `sbrepair.rs`, `mb.rs`, `phy.rs`), round 8 lane uciesurvA. Each test names the
//! rule and the clause it protects; the survivors it kills and the equivalence arguments for the rest are in `docs/ref/ucie/mutation-r8-repair.md`.
//! `CkTrack` is driven directly with scripted pins (one UI per tick) and sideband messages: the checker only ever sees pins and messages, so this is its own input.

use ucie::ckchk::CkTrack;
use ucie::ckrepair::*;
use ucie::mb::{ITER, Job};
use ucie::pins::{Dir, Geometry, Level};
use ucie::rules::Rule;

fn ids(v: Vec<Rule>) -> Vec<&'static str> {
    v.into_iter().map(|r| r.id()).collect()
}

fn has(v: &[(Rule, String)], r: Rule) -> bool {
    v.iter().any(|(x, _)| *x == r)
}

// ---- decision layer (ckrepair.rs) ----------------------------------------------------------------------------------------------

/// UC-CR5, 4.5.3.3.3 step 22 b / c: the success of a check round is exactly "seen only on the repaired Receiver": the whole truth table of `check_ok`.
#[test]
fn cr5_check_ok_truth_table_for_every_pin() {
    for bits in 0..8u32 {
        let (p, n, t) = (bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
        assert_eq!(check_ok(Pin::Ckp, p, n, t), p && !n && !t, "ckp {bits:03b}");
        assert_eq!(check_ok(Pin::Ckn, p, n, t), !p && n && !t, "ckn {bits:03b}");
        assert_eq!(check_ok(Pin::Trk, p, n, t), !p && !n && t, "trk {bits:03b}");
        assert!(!check_ok(Pin::Rdck, p, n, t));
    }
}

fn good_checks() -> Vec<(Pin, [bool; 3], bool)> {
    [Pin::Ckp, Pin::Ckn, Pin::Trk].into_iter().map(|p| (p, ClockTrace::seen_after_repair(None, p), true)).collect()
}

/// UC-CR2: the log of EVERY receiver of EVERY round is compared with what the Receiver saw (here the first receiver, RCKP_L, of each round).
#[test]
fn cr2_a_wrong_log_bit_of_the_first_receiver_is_judged() {
    for round in 0..4 {
        let mut r = [[0u32; 4]; 4];
        for (i, row) in r.iter_mut().enumerate() {
            row[i] = ITERS;
        }
        let mut logged = ClockTrace::conforming(r).logged;
        // RCKP_L logged as detected in a round where it was not (the round's other bits stay right)
        logged[round].0[0] = !logged[round].0[0];
        let t = ClockTrace::acting_on(r, logged);
        assert!(ids(check_clock(&t)).contains(&"UC-CR2"), "round {round}");
    }
}

/// UC-CR5: a die that repaired and ran no check round (n = 0) breaks the rule; a die that ran a fourth check round breaks it too (4.5.3.3.3 step 22: three rounds).
#[test]
fn cr5_zero_or_four_check_rounds_break_the_rule() {
    let mut r = [[0u32; 4]; 4];
    for (i, row) in r.iter_mut().enumerate() {
        row[i] = ITERS;
    }
    r[0] = [0; 4]; // TCKP_L round: the Ckp receiver saw nothing -> repair of Ckp
    let t0 = ClockTrace::conforming(r);
    assert_eq!(t0.plan, Plan::Repair(Pin::Ckp));
    assert!(check_clock(&t0).is_empty());
    let mut t = t0.clone();
    t.checks.clear();
    assert_eq!(ids(check_clock(&t)), vec!["UC-CR5"]);
    let mut t = t0.clone();
    t.checks = good_checks();
    t.checks.push((Pin::Trk, [false, false, true], true));
    assert_eq!(ids(check_clock(&t)), vec!["UC-CR5"], "four check rounds, each one fine on its own");
}

/// UC-CR5: the check rounds run in the order TCKP_L, TCKN_L, TTRK_L; a die that calls them in another order breaks the rule even when every verdict is right.
#[test]
fn cr5_check_rounds_in_the_wrong_order() {
    let mut r = [[0u32; 4]; 4];
    for (i, row) in r.iter_mut().enumerate() {
        row[i] = ITERS;
    }
    r[1] = [0; 4];
    let mut t = ClockTrace::conforming(r);
    assert_eq!(t.plan, Plan::Repair(Pin::Ckn));
    t.checks = good_checks();
    t.checks.swap(0, 1);
    assert_eq!(ids(check_clock(&t)), vec!["UC-CR5"]);
}

/// UC-CR7: each of the three comparisons of the Valid decision is its own defect: the log of the TVLD_L round, the log of the TRDVLD_L round, the plan.
#[test]
fn cr7_each_valid_log_is_judged_on_its_own() {
    let mut t = ValidTrace::conforming((ITERS, 0), (0, ITERS));
    assert!(check_valid(&t).is_empty());
    // the first log wrong, the plan the die took consistent with the logs it was given
    t.logged_tvld = (false, false);
    t.logged_trdvld = (false, ITERS > 0);
    t.plan = derive_valid(t.logged_tvld, t.logged_trdvld);
    t.trainerror = t.plan == ValPlan::TrainError;
    t.check = if t.plan == ValPlan::Repair { Some((true, false, true)) } else { None };
    assert_eq!(ids(check_valid(&t)), vec!["UC-CR7"], "first log wrong");
    // the second log wrong alone: RVLD_L detected, the redundant lane's round logged as seen on RVLD_L only (plan stays None)
    let mut t = ValidTrace::conforming((ITERS, 0), (0, ITERS));
    t.logged_trdvld = (true, false);
    t.plan = derive_valid(t.logged_tvld, t.logged_trdvld);
    t.trainerror = t.plan == ValPlan::TrainError;
    assert_eq!(t.plan, ValPlan::None);
    assert_eq!(ids(check_valid(&t)), vec!["UC-CR7"], "second log wrong");
}

// ---- sideband repair (sbrepair.rs) ---------------------------------------------------------------------------------------------

/// 4.5.3.2 step 6: only `Result[3:0]` counts: a bit 4 or higher is not a detected combination.
#[test]
fn sr_select_looks_at_result_bits_3_to_0_only() {
    use ucie::sbrepair::select;
    assert_eq!(select(0), None);
    assert_eq!(select(0x10), None);
    assert_eq!(select(0xf0), None);
    assert_eq!(select(0b1000), Some(3));
    assert_eq!(select(0b0100), Some(2));
    assert_eq!(select(0x11), Some(0));
}

// ---- mainband Transmitter (mb.rs) ----------------------------------------------------------------------------------------------

/// 4.5.3.3.3 step 2 / 4.5.3.3.4 step 2: a clock repair round lasts 128 iterations of 48 UI, a VALTRAIN round 128 iterations of 8 UI; the Per Lane ID round 128 x 16 UI.
#[test]
fn pattern_round_lengths_are_128_iterations_in_ui() {
    assert_eq!(ITER, 128);
    assert_eq!(Job::Clk.ui(), 128 * 48);
    assert_eq!(Job::ClkPin(Pin::Ckn).ui(), 128 * 48);
    assert_eq!(Job::Val.ui(), 128 * 8);
    assert_eq!(Job::ValPin(true).ui(), 128 * 8);
    assert_eq!(Job::Id.ui(), 128 * 16);
}

// ---- CkTrack: register fields and the partner's applied repairs (ckchk.rs) -----------------------------------------------------

fn round_msgs(ck: &mut CkTrack, n: usize) {
    for _ in 0..n {
        ck.send("MBINIT.REPAIRCLK init req", 0);
        ck.send("MBINIT.REPAIRCLK result req", 0);
        ck.resp("MBINIT.REPAIRCLK result resp", 0);
    }
}

fn reg_of(ck: &CkTrack) -> (u32, u32, u32, u32) {
    let r = ck.reg();
    (r & 0xf, r >> 4 & 0xf, r >> 8 & 3, r >> 10 & 3)
}

/// 9.5.3.39 bits 11:0: every field reads "no repair" (Fh / Fh / 3 / 3) before anything was applied.
#[test]
fn reg_reads_no_repair_before_anything_is_applied() {
    let mut ck = CkTrack::new();
    assert_eq!(ck.reg(), 0xfff);
    ck.begin();
    assert_eq!(ck.reg(), 0xf | 0xf << 4 | 3 << 8 | 3 << 10);
}

/// 9.5.3.39 TRDCK_P: 0 = TCKP repaired, 1 = TCKN, 2 = TTRK; an apply repair message with another code (3) repairs nothing.
#[test]
fn reg_tx_clock_field_follows_the_announced_repair() {
    for (info, want) in [(0u16, 0u32), (1, 1), (2, 2), (3, 0xf), (0xf, 0xf)] {
        let mut ck = CkTrack::new();
        ck.begin();
        ck.send("MBINIT.REPAIRCLK apply repair req", info);
        assert_eq!(reg_of(&ck), (want, 0xf, 3, 3), "info {info}");
    }
}

/// 9.5.3.39: the partner's {apply repair} codes 0, 1, 2 fill RRDCK_P; any other value (3, 14, 15, 16, 17) is not a repair of this Receiver.
#[test]
fn reg_rx_clock_field_follows_the_partners_apply_repair() {
    for (info, want) in [(0u16, 0u32), (1, 1), (2, 2), (3, 0xf), (4, 0xf), (14, 0xf), (15, 0xf), (16, 0), (0x13, 0xf)] {
        let mut ck = CkTrack::new();
        ck.begin();
        ck.partner_applied("MBINIT.REPAIRCLK apply repair req", info);
        assert_eq!(reg_of(&ck), (0xf, want, 3, 3), "info {info:#x}");
    }
    // the message must be the clock one
    let mut ck = CkTrack::new();
    ck.partner_applied("MBINIT.REPAIRVAL done req", 0);
    assert_eq!(reg_of(&ck), (0xf, 0xf, 3, 3));
}

/// 9.5.3.39 RRDVLD_P: only code 0 of MsgInfo[1:0] of the partner's REPAIRVAL {apply repair} is a repair (the values 1, 2, 3 are not; bits above 1 are not part of the field).
#[test]
fn reg_rx_valid_field_is_a_repair_only_for_code_0() {
    for (info, want) in [(0u16, 0u32), (1, 3), (2, 3), (3, 3), (4, 0), (0x10, 0)] {
        let mut ck = CkTrack::new();
        ck.partner_applied("MBINIT.REPAIRVAL apply repair req", info);
        assert_eq!(reg_of(&ck), (0xf, 0xf, 3, want), "info {info:#x}");
    }
}

/// 9.5.3.39 TRDVLD_P: the module's own REPAIRVAL {apply repair} with code 0 is a repair (0), other codes are not (3).
#[test]
fn reg_tx_valid_field_is_a_repair_only_for_code_0() {
    for (info, want) in [(0u16, 0u32), (1, 3), (2, 3), (3, 3), (4, 0), (5, 3)] {
        let mut ck = CkTrack::new();
        ck.begin();
        ck.send("MBINIT.REPAIRVAL apply repair req", info);
        assert_eq!(reg_of(&ck), (0xf, 0xf, want, 3), "info {info}");
    }
}

/// All four fields at once, each with a value that differs from every other field's, so a field shifted into another's place is seen.
#[test]
fn reg_fields_sit_at_bits_3_0_7_4_9_8_11_10() {
    let mut ck = CkTrack::new();
    ck.begin();
    ck.send("MBINIT.REPAIRCLK apply repair req", 1);
    ck.partner_applied("MBINIT.REPAIRCLK apply repair req", 2);
    ck.send("MBINIT.REPAIRVAL apply repair req", 0);
    ck.partner_applied("MBINIT.REPAIRVAL apply repair req", 3);
    // TRDCK_P = 1, RRDCK_P = 2, TRDVLD_P = 0, RRDVLD_P = 3
    assert_eq!(ck.reg(), 0xc21);
    ck.partner_applied("MBINIT.REPAIRVAL apply repair req", 0);
    assert_eq!(ck.reg(), 0x21);
}

/// 9.5.3.39 TRDCK_P = 7: the check repair failed (TRAINERROR after a check round); a TRAINERROR before any check leaves the field "none" (Fh).
#[test]
fn reg_tx_clock_field_is_7_after_a_failed_check_and_not_after_a_plan_exit() {
    let mut ck = CkTrack::new();
    ck.begin();
    round_msgs(&mut ck, 4);
    ck.send("MBINIT.REPAIRCLK apply repair req", 0);
    ck.send("MBINIT.REPAIRCLK check repair init req", 0);
    ck.send("MBINIT.REPAIRCLK check results req", 0);
    ck.resp("MBINIT.REPAIRCLK check results resp", 0);
    ck.send("TRAINERROR Entry req", 0);
    assert_eq!(reg_of(&ck).0, 7);
    // the exit at the plan stage (no check round ran): the field keeps what was announced (none)
    let mut ck = CkTrack::new();
    ck.begin();
    round_msgs(&mut ck, 4);
    ck.send("TRAINERROR Entry req", 0);
    assert_eq!(reg_of(&ck).0, 0xf);
    // a TRAINERROR with fewer than four plan rounds is not the flow's exit at all
    let mut ck = CkTrack::new();
    ck.begin();
    round_msgs(&mut ck, 3);
    ck.send("MBINIT.REPAIRCLK apply repair req", 1);
    ck.send("MBINIT.REPAIRCLK check repair init req", 0);
    ck.send("MBINIT.REPAIRCLK check results req", 0);
    ck.send("TRAINERROR Entry req", 0);
    assert_eq!(reg_of(&ck).0, 1);
}

fn val_msgs(ck: &mut CkTrack, n: usize) {
    for _ in 0..n {
        ck.send("MBINIT.REPAIRVAL init req", 0);
        ck.send("MBINIT.REPAIRVAL result req", 0);
        ck.resp("MBINIT.REPAIRVAL result resp", 0);
    }
}

/// 9.5.3.39 TRDVLD_P = 1: the Valid repair check failed (TRAINERROR after the third Valid round, 4.5.3.3.4); two rounds only is the plan exit and keeps the field at 3.
#[test]
fn reg_tx_valid_field_is_1_after_a_failed_valid_check_only() {
    for (rounds, want) in [(3usize, 1u32), (2, 3), (4, 1)] {
        let mut ck = CkTrack::new();
        ck.begin();
        round_msgs(&mut ck, 4);
        ck.send("MBINIT.REPAIRCLK done req", 0);
        val_msgs(&mut ck, rounds);
        ck.send("TRAINERROR Entry req", 0);
        assert_eq!(reg_of(&ck).2, want, "{rounds} Valid rounds");
    }
    // the Valid exit is only taken after the clock flow is done
    let mut ck = CkTrack::new();
    ck.begin();
    val_msgs(&mut ck, 3);
    ck.send("TRAINERROR Entry req", 0);
    assert_eq!(reg_of(&ck).2, 3);
    // a repaired Valid lane that then failed reads 1, not 0
    let mut ck = CkTrack::new();
    ck.begin();
    round_msgs(&mut ck, 4);
    ck.send("MBINIT.REPAIRCLK done req", 0);
    val_msgs(&mut ck, 3);
    ck.send("MBINIT.REPAIRVAL apply repair req", 0);
    ck.send("TRAINERROR Entry req", 0);
    assert_eq!(reg_of(&ck).2, 1);
}

// ---- CkTrack: scripted pins ----------------------------------------------------------------------------------------------------

/// One burst of the clock repair pattern: `edges` toggles at one UI spacing, then low until `period` UI after the burst's start.
#[derive(Clone, Copy)]
struct B {
    edges: u64,
    period: u64,
    /// A single edge to high that is then held for `period` UI (a lone edge).
    hold: bool,
}

const GOOD: B = B { edges: 32, period: 48, hold: false };
const SHORT: B = B { edges: 30, period: 48, hold: false };

fn hold(period: u64) -> B {
    B { edges: 0, period, hold: true }
}

fn rep(b: B, n: usize) -> Vec<B> {
    vec![b; n]
}

/// Levels, one per UI, of a list of bursts (low before the first edge, the pattern starts with an edge to high).
fn wave(bs: &[B]) -> Vec<Level> {
    let mut v = Vec::new();
    for b in bs {
        for u in 0..b.period {
            v.push(if b.hold { Level::Hi } else if u < b.edges { Level::from_bool(u % 2 == 0) } else { Level::Lo });
        }
    }
    v
}

fn idle_dirs(tx_pin: Option<Pin>) -> (Dir, Dir) {
    let g = Geometry::ADV64;
    let mut tx = Dir::reset(g);
    let mut rx = Dir::reset(g);
    for d in [&mut tx, &mut rx] {
        (d.ckp, d.ckn, d.trk, d.rdck) = (Level::Z, Level::Z, Level::Z, Level::Z);
    }
    (rx.ckp, rx.ckn, rx.trk, rx.rdck) = (Level::Lo, Level::Lo, Level::Lo, Level::Lo);
    if let Some(p) = tx_pin {
        set(&mut tx, p, Level::Lo);
    }
    (tx, rx)
}

fn set(d: &mut Dir, p: Pin, l: Level) {
    match p {
        Pin::Ckp => d.ckp = l,
        Pin::Ckn => d.ckn = l,
        Pin::Rdck => d.rdck = l,
        Pin::Trk => d.trk = l,
    }
}

/// Bit of the {result resp} log for the pin of a round: RCKP_L 0, RCKN_L 1, RTRK_L 2, RRDCK_L 3.
fn log_bit(p: Pin) -> u16 {
    match p {
        Pin::Ckp => 1,
        Pin::Ckn => 2,
        Pin::Trk => 4,
        Pin::Rdck => 8,
    }
}

/// One MBINIT.REPAIRCLK pattern round: the module drives `tx_bursts` on `pin`, the partner's Receiver on `pin` sees `rx_bursts`; the partner logs `log`.
fn clk_round(ck: &mut CkTrack, t: &mut u64, pin: Pin, tx_bursts: &[B], rx_bursts: &[B], log: u16, tail: usize) {
    let (mut tx, mut rx) = idle_dirs(Some(pin));
    for _ in 0..6 {
        ck.tick(*t, 1, &tx, &rx);
        *t += 1;
    }
    ck.send("MBINIT.REPAIRCLK init req", 0);
    let (wt, wr) = (wave(tx_bursts), wave(rx_bursts));
    for i in 0..wt.len().max(wr.len()) {
        set(&mut tx, pin, wt.get(i).copied().unwrap_or(Level::Lo));
        set(&mut rx, pin, wr.get(i).copied().unwrap_or(Level::Lo));
        ck.tick(*t, 1, &tx, &rx);
        *t += 1;
    }
    // the silence after the last burst: a lone edge may still follow (tests append it to the burst list instead)
    for _ in 0..tail {
        ck.tick(*t, 1, &tx, &rx);
        *t += 1;
    }
    ck.send("MBINIT.REPAIRCLK result req", 0);
    ck.resp("MBINIT.REPAIRCLK result resp", log);
}

/// A complete conforming flow (four rounds, no repair), the first round (TCKP_L) with the given transmitter / receiver bursts and log; returns what `done req` reports.
fn flow_t(tx0: &[B], rx0: &[B], log0: u16, tail: usize) -> Vec<(Rule, String)> {
    let mut ck = CkTrack::new();
    ck.begin();
    let mut t = 0u64;
    clk_round(&mut ck, &mut t, Pin::Ckp, tx0, rx0, log0, tail);
    for p in [Pin::Ckn, Pin::Rdck, Pin::Trk] {
        clk_round(&mut ck, &mut t, p, &rep(GOOD, 128), &rep(GOOD, 128), log_bit(p), 8);
    }
    ck.send("MBINIT.REPAIRCLK done req", 0)
}

fn flow(tx0: &[B], rx0: &[B], log0: u16) -> Vec<(Rule, String)> {
    flow_t(tx0, rx0, log0, 8)
}

fn mix(parts: &[(B, usize)]) -> Vec<B> {
    parts.iter().flat_map(|(b, n)| std::iter::repeat_n(*b, *n)).collect()
}

#[test]
fn scripted_conforming_flow_is_clean() {
    assert!(flow(&rep(GOOD, 128), &rep(GOOD, 128), 1).is_empty());
}

/// UC-CR2 / 4.5.3.3.3 step 3: a Receiver detects with 16 consecutive iterations, not with 15, and a malformed burst starts the count again from zero.
#[test]
fn cr2_the_receiver_detection_counts_consecutive_good_iterations() {
    // (what the Receiver saw, whether it counts as detected)
    let cases: Vec<(&str, Vec<B>, bool)> = vec![
        ("16 good then bad", mix(&[(GOOD, 16), (SHORT, 112)]), true),
        ("15 good then bad", mix(&[(GOOD, 15), (SHORT, 113)]), false),
        ("8 good, bad, 8 good ...", mix(&[(GOOD, 8), (SHORT, 1), (GOOD, 8), (SHORT, 111)]), false),
        ("bad, then 15 good", mix(&[(SHORT, 1), (GOOD, 15), (SHORT, 112)]), false),
        ("bad, then 16 good", mix(&[(SHORT, 1), (GOOD, 16), (SHORT, 111)]), true),
        ("15, bad, 15, bad", mix(&[(GOOD, 15), (SHORT, 1), (GOOD, 15), (SHORT, 97)]), false),
        ("all 128", rep(GOOD, 128), true),
    ];
    for (name, rx, det) in cases {
        let log = if det { 1 } else { 0 };
        let v = flow(&rep(GOOD, 128), &rx, log);
        assert!(!has(&v, Rule::CrDetect), "{name}: logged {log}: {v:?}");
        // and the opposite log is a UC-CR2 violation
        let v = flow(&rep(GOOD, 128), &rx, 1 - log);
        assert!(has(&v, Rule::CrDetect), "{name}: the wrong log {} was not judged", 1 - log);
    }
}

/// UC-CR2: a lone edge in the silence before 16 good iterations is its own malformed burst (it must not join the next burst).
#[test]
fn cr2_a_lone_edge_is_a_burst_of_its_own() {
    // the lone edge leaves the pin high: the first burst after it then has 31 edges (malformed), so 16 bursts give 15 good iterations: not detected
    let mut rx = vec![hold(20)];
    rx.extend(rep(GOOD, 16));
    rx.extend(rep(SHORT, 111));
    let v = flow(&rep(GOOD, 128), &rx, 0);
    assert!(!has(&v, Rule::CrDetect), "{v:?}");
}

/// UC-CR1 / 4.5.3.3.3 step 2: 128 iterations of 32 edges; any malformed burst makes the count wrong, whatever its size.
#[test]
fn cr1_a_malformed_burst_makes_the_iteration_count_wrong() {
    // 128 good + one burst of 30 edges: 129 bursts, one malformed
    let v = flow(&mix(&[(GOOD, 128), (SHORT, 1)]), &rep(GOOD, 128), 1);
    assert!(has(&v, Rule::CrPattern), "{v:?}");
    // 128 good + a lone edge in the last UI of the round (closed by the end of the round, not by silence)
    let v = flow_t(&mix(&[(GOOD, 128), (hold(1), 1)]), &rep(GOOD, 128), 1, 0);
    assert!(has(&v, Rule::CrPattern), "lone edge at the end: {v:?}");
    // exactly 128 good bursts
    assert!(!has(&flow(&rep(GOOD, 128), &rep(GOOD, 128), 1), Rule::CrPattern));
    // 127 and 129 good bursts
    assert!(has(&flow(&rep(GOOD, 127), &rep(GOOD, 128), 1), Rule::CrPattern));
    assert!(has(&flow(&rep(GOOD, 129), &rep(GOOD, 128), 1), Rule::CrPattern));
}

/// UC-CR1 / step 2: the 8 cycles (16 UI) low between two iterations are measured from the last edge of a burst to the first edge of the next: 16 UI is the limit.
#[test]
fn cr1_the_gap_between_iterations_is_16_ui_from_edge_to_edge() {
    // the last edge of a burst is at UI 31; the next burst's first edge at period + 0
    let at = |period: u64| flow(&rep(B { edges: 32, period, hold: false }, 128), &rep(GOOD, 128), 1);
    assert!(!has(&at(47), Rule::CrPattern), "period 47 UI: first edge exactly 16 UI after the last edge");
    assert!(has(&at(46), Rule::CrPattern), "period 46 UI: 15 UI");
    assert!(!has(&at(48), Rule::CrPattern));
    assert!(has(&at(32), Rule::CrPattern));
}

/// A burst is closed by 4 UI without an edge: edges 5 UI apart (4 silent UI between them) stay in one burst, edges 6 UI apart (5 silent UI) split it.
#[test]
fn cr1_a_burst_is_closed_by_more_than_4_ui_of_silence() {
    // 16 edges one UI apart, a pause, 16 more edges: total 32 edges per iteration
    let burst = |pause: u64| {
        let mut v = Vec::new();
        let mut lv = Level::Lo;
        for u in 0..60u64 {
            let e = (u < 16) || (u >= 15 + pause && u < 15 + pause + 16);
            if e {
                lv = if lv == Level::Lo { Level::Hi } else { Level::Lo };
            }
            v.push(lv);
        }
        v
    };
    let run = |pause: u64| {
        let mut ck = CkTrack::new();
        ck.begin();
        let mut t = 0;
        let (mut tx, rx0) = idle_dirs(Some(Pin::Ckp));
        let mut rx = rx0;
        for _ in 0..6 {
            ck.tick(t, 1, &tx, &rx);
            t += 1;
        }
        ck.send("MBINIT.REPAIRCLK init req", 0);
        for _ in 0..128 {
            // the burst starts and ends low (an even number of edges per half): re-low it each iteration
            for l in burst(pause) {
                set(&mut tx, Pin::Ckp, l);
                set(&mut rx, Pin::Ckp, l);
                ck.tick(t, 1, &tx, &rx);
                t += 1;
            }
            // return to low (32 edges leave the level low)
        }
        for _ in 0..8 {
            ck.tick(t, 1, &tx, &rx);
            t += 1;
        }
        ck.send("MBINIT.REPAIRCLK result req", 0);
        ck.resp("MBINIT.REPAIRCLK result resp", 1);
        for p in [Pin::Ckn, Pin::Rdck, Pin::Trk] {
            clk_round(&mut ck, &mut t, p, &rep(GOOD, 128), &rep(GOOD, 128), log_bit(p), 8);
        }
        ck.send("MBINIT.REPAIRCLK done req", 0)
    };
    // the pause is the spacing between edge 16 and edge 17 (in UI) minus the 1 UI of a normal toggle
    assert!(!has(&run(5), Rule::CrPattern), "edges 5 UI apart stay one burst");
    assert!(has(&run(6), Rule::CrPattern), "edges 6 UI apart are two bursts");
}

// ---- MbRx / MbTx pattern detectors and drivers (mb.rs) -------------------------------------------------------------------------

use ucie::mb::{MbRx, MbTx};

fn rx_pins(g: Geometry, p: Pin, l: Level) -> Dir {
    let mut d = Dir::reset(g);
    (d.ckp, d.ckn, d.trk, d.rdck) = (Level::Lo, Level::Lo, Level::Lo, Level::Lo);
    set(&mut d, p, l);
    d
}

/// Feed `bursts` (1 tick = 1 UI) to the clock detectors, the pin `p` carrying them, and return the longest run of good iterations of every pin.
fn mbrx_runs(rx: &mut MbRx, p: Pin, bursts: &[B]) -> [u32; 4] {
    let g = Geometry::ADV64;
    for _ in 0..3 {
        rx.tick(&rx_pins(g, p, Level::Lo));
    }
    for l in wave(bursts) {
        rx.tick(&rx_pins(g, p, l));
    }
    for _ in 0..12 {
        rx.tick(&rx_pins(g, p, Level::Lo));
    }
    rx.clk_runs()
}

/// 4.5.3.3.3 step 3: the Receiver's longest run counts exactly the consecutive good iterations (32 edges, 8 UI of quiet), per pin, from the very first iteration, with the state
/// of a Receiver that was just built and after `clear()`; 16 is the detection limit of `clk_ok`.
#[test]
fn mbrx_clock_runs_count_consecutive_good_iterations_exactly() {
    let g = Geometry::ADV64;
    let cases: Vec<(&str, Vec<B>, u32)> = vec![
        ("15", mix(&[(GOOD, 15), (SHORT, 3)]), 15),
        ("16", mix(&[(GOOD, 16), (SHORT, 3)]), 16),
        ("17", mix(&[(GOOD, 17), (SHORT, 3)]), 17),
        ("128", rep(GOOD, 128), 128),
        ("8 bad 8", mix(&[(GOOD, 8), (SHORT, 1), (GOOD, 8), (SHORT, 1)]), 8),
        ("bad then 15", mix(&[(SHORT, 1), (GOOD, 15), (SHORT, 1)]), 15),
        ("33 edges", mix(&[(B { edges: 34, period: 48, hold: false }, 1), (GOOD, 4), (SHORT, 1)]), 4),
    ];
    for p in [Pin::Ckp, Pin::Ckn, Pin::Trk, Pin::Rdck] {
        for (name, bursts, want) in &cases {
            for cleared in [false, true] {
                let mut rx = MbRx::new(g);
                if cleared {
                    rx.clear();
                }
                let r = mbrx_runs(&mut rx, p, bursts);
                for q in [Pin::Ckp, Pin::Ckn, Pin::Rdck, Pin::Trk] {
                    assert_eq!(r[q.idx()], if q == p { *want } else { 0 }, "{p:?} {name} cleared {cleared}: pin {q:?}");
                }
                if p != Pin::Rdck {
                    let k = [Pin::Ckp, Pin::Ckn, Pin::Trk].iter().position(|x| *x == p).unwrap();
                    let ok = rx.clk_ok();
                    assert_eq!(ok[k], *want >= 16, "{p:?} {name}");
                    assert_eq!(ok.iter().filter(|b| **b).count(), usize::from(*want >= 16));
                }
            }
        }
    }
}

/// One VALTRAIN sample sequence: `n` iterations of four 1s then four 0s (`good`), or four 1s, three 0s, one 1 less... a malformed iteration (`bad`: 1110 0000).
fn val_samples(parts: &[(bool, usize)], prefix: usize) -> Vec<Level> {
    let mut v = vec![Level::Lo; prefix];
    for (good, n) in parts {
        for _ in 0..*n {
            let it = if *good { [1, 1, 1, 1, 0, 0, 0, 0] } else { [1, 1, 1, 0, 0, 0, 0, 0] };
            v.extend(it.iter().map(|b| Level::from_bool(*b == 1)));
        }
    }
    v
}

/// Feed VALTRAIN samples on Valid lane `lane` of a `MbRx` with the forwarded clock toggling every tick; returns (RVLD run, RRDVLD run).
fn mbrx_val(rx: &mut MbRx, lane: usize, s: &[Level]) -> (u32, u32) {
    let g = Geometry::ADV64;
    let mut ck = Level::Lo;
    let mut tick = |rx: &mut MbRx, l: Level| {
        let mut d = Dir::reset(g);
        d.ckp = ck;
        d.ckn = if ck == Level::Hi { Level::Lo } else { Level::Hi };
        (d.vld, d.rdvld) = (Level::Lo, Level::Lo);
        if lane == 0 { d.vld = l } else { d.rdvld = l }
        rx.tick(&d);
        ck = if ck == Level::Hi { Level::Lo } else { Level::Hi };
    };
    tick(rx, Level::Lo);
    for l in s {
        tick(rx, *l);
    }
    rx.val_runs()
}

/// 4.5.3.3.4 step 3: Valid detection on RVLD_L / RRDVLD_L counts consecutive VALTRAIN iterations exactly (new Receiver and cleared one); `val_ok` is true from 16.
/// A pattern that starts out of step with the 8-sample grid is re-aligned on its first iteration, which is then not counted ("defined here", mb.rs `tick`).
#[test]
fn mbrx_valid_runs_count_consecutive_iterations_exactly() {
    let cases: Vec<(&str, Vec<Level>, u32)> = vec![
        ("15", val_samples(&[(true, 15), (false, 3)], 0), 15),
        ("16", val_samples(&[(true, 16), (false, 3)], 0), 16),
        ("17", val_samples(&[(true, 17), (false, 3)], 0), 17),
        ("128", val_samples(&[(true, 128)], 0), 128),
        ("8 bad 8", val_samples(&[(true, 8), (false, 1), (true, 8), (false, 1)], 0), 8),
        ("bad then 15", val_samples(&[(false, 1), (true, 15), (false, 1)], 0), 15),
        ("bad bad 16", val_samples(&[(false, 2), (true, 16), (false, 1)], 0), 16),
        // out of step by 3 samples: the first iteration only re-aligns
        ("prefix 3, 16", val_samples(&[(true, 16), (false, 3)], 3), 15),
        ("prefix 3, 17", val_samples(&[(true, 17), (false, 3)], 3), 16),
        ("prefix 3, 20", val_samples(&[(true, 20)], 3), 19),
        ("prefix 5, 20", val_samples(&[(true, 20)], 5), 19),
    ];
    for lane in 0..2 {
        for (name, s, want) in &cases {
            for cleared in [false, true] {
                let mut rx = MbRx::new(Geometry::ADV64);
                if cleared {
                    rx.clear();
                }
                let r = mbrx_val(&mut rx, lane, s);
                let (a, b) = if lane == 0 { (*want, 0) } else { (0, *want) };
                assert_eq!(r, (a, b), "lane {lane} {name} cleared {cleared}");
                if lane == 0 {
                    assert_eq!(rx.val_ok(), *want >= 16, "{name}");
                }
            }
        }
    }
}

/// Per-pin pattern played by the Transmitter for a pattern round: the pin under test follows `clock_pattern` (two ticks per UI), the other three are tri-stated.
fn play_clk(flt_extra: Option<(Pin, Pin)>, p: Pin) -> (Vec<Dir>, u64, u64) {
    let mut tx = MbTx::new(Geometry::ADV64);
    tx.flt.ck_extra = flt_extra;
    let before = tx.jobs_done;
    tx.play(Job::ClkPin(p));
    let mut v = Vec::new();
    while tx.busy() && v.len() < 20_000 {
        v.push(tx.tick());
    }
    (v, tx.jobs_done - before, 0)
}

/// 4.5.3.3.3 steps 2, 7, 12, 17: a pattern round lasts exactly 128 x 48 UI = 12 288 ticks (two ticks per UI), ends with the job counted once, drives the pin under test with
/// `clock_pattern` (starting with the edge to high) and tri-states the other three; the defect "two pins drive" adds the extra pin only to its own round.
#[test]
fn mbtx_clock_round_is_128_iterations_of_clock_pattern_on_one_pin() {
    for p in [Pin::Ckp, Pin::Ckn, Pin::Rdck, Pin::Trk] {
        let (v, done, _) = play_clk(None, p);
        // the job is over (not busy) at the first tick of its last UI (a UI is two ticks)
        assert_eq!(v.len(), 2 * 128 * 48 - 1, "{p:?} ticks");
        assert_eq!(done, 1, "{p:?} jobs");
        for (i, d) in v.iter().enumerate() {
            let want = clock_pattern((i / 2) as u32);
            for q in [Pin::Ckp, Pin::Ckn, Pin::Rdck, Pin::Trk] {
                let l = match q {
                    Pin::Ckp => d.ckp,
                    Pin::Ckn => d.ckn,
                    Pin::Rdck => d.rdck,
                    Pin::Trk => d.trk,
                };
                assert_eq!(l, if q == p { want } else { Level::Z }, "{p:?} tick {i} pin {q:?}");
            }
        }
    }
    // the defect: the extra pin only joins the round of the pin it is declared for
    for p in [Pin::Ckp, Pin::Ckn, Pin::Rdck, Pin::Trk] {
        let (v, _, _) = play_clk(Some((Pin::Trk, Pin::Rdck)), p);
        let extra = v.iter().any(|d| d.rdck != Level::Z);
        assert_eq!(extra, p == Pin::Trk || p == Pin::Rdck, "{p:?}");
        if p == Pin::Trk {
            assert!(v.iter().all(|d| d.rdck == d.trk), "the extra pin carries the same pattern");
        }
    }
}

// ---- CkTrack: check rounds after a repair (UC-CR4, UC-CR5) ---------------------------------------------------------------------

type Lv = Vec<Level>;

/// A round with arbitrary pin levels per tick (`tx`: what the module drives, `rx`: what the partner's Receivers see); a `check` round uses the check repair messages.
fn round_lv(ck: &mut CkTrack, t: &mut u64, check: bool, tx: &[(Pin, Lv)], rx: &[(Pin, Lv)], log: Option<u16>, tail: usize) {
    let (mut dt, mut dr) = idle_dirs(None);
    for (p, w) in tx {
        set(&mut dt, *p, if w.first() == Some(&Level::Z) { Level::Z } else { Level::Lo });
    }
    for _ in 0..6 {
        ck.tick(*t, 1, &dt, &dr);
        *t += 1;
    }
    ck.send(if check { "MBINIT.REPAIRCLK check repair init req" } else { "MBINIT.REPAIRCLK init req" }, 0);
    let n = tx.iter().chain(rx.iter()).map(|(_, w)| w.len()).max().unwrap_or(0);
    for i in 0..n {
        for (p, w) in tx {
            set(&mut dt, *p, w.get(i).copied().unwrap_or(Level::Lo));
        }
        for (p, w) in rx {
            set(&mut dr, *p, w.get(i).copied().unwrap_or(Level::Lo));
        }
        ck.tick(*t, 1, &dt, &dr);
        *t += 1;
    }
    for _ in 0..tail {
        ck.tick(*t, 1, &dt, &dr);
        *t += 1;
    }
    ck.send(if check { "MBINIT.REPAIRCLK check results req" } else { "MBINIT.REPAIRCLK result req" }, 0);
    if let Some(l) = log {
        ck.resp(if check { "MBINIT.REPAIRCLK check results resp" } else { "MBINIT.REPAIRCLK result resp" }, l);
    }
}

fn good() -> Lv {
    wave(&rep(GOOD, 128))
}

/// The four plan rounds of a die whose TCKP_L (Ckp) lane is dead: the partner sees the pattern on every pin but Ckp; then the die announces the repair of Ckp.
fn plan_repair_ckp(ck: &mut CkTrack, t: &mut u64) {
    ck.begin();
    for (p, log) in [(Pin::Ckp, 0u16), (Pin::Ckn, 2), (Pin::Rdck, 8), (Pin::Trk, 4)] {
        let rx = if p == Pin::Ckp { vec![] } else { vec![(p, good())] };
        round_lv(ck, t, false, &[(p, good())], &rx, Some(log), 8);
    }
    ck.send("MBINIT.REPAIRCLK apply repair req", 0);
}

/// The three check rounds of that repair: logical TCKP_L is carried by the physical Ckn, TCKN_L by Rdck, TTRK_L by Trk, and each is seen only on its own Receiver.
fn good_checks_on_wire(ck: &mut CkTrack, t: &mut u64) {
    for (phys, log) in [(Pin::Ckn, 1u16), (Pin::Rdck, 2), (Pin::Trk, 4)] {
        round_lv(ck, t, true, &[(phys, good())], &[(phys, good())], Some(log), 8);
    }
}

#[test]
fn check_rounds_of_a_conforming_repair_are_clean() {
    let mut ck = CkTrack::new();
    let mut t = 0;
    plan_repair_ckp(&mut ck, &mut t);
    good_checks_on_wire(&mut ck, &mut t);
    assert!(ck.send("MBINIT.REPAIRCLK done req", 0).is_empty());
}

/// UC-CR5: a check round on which nothing was driven and nothing answered is a failed check (nothing detected); the die that then exits to TRAINERROR is right, and a round that
/// drove no pin names no physical pin for the remap (UC-CR4).
#[test]
fn check_round_without_pattern_is_a_failure_the_die_may_exit_on() {
    let mut ck = CkTrack::new();
    let mut t = 0;
    plan_repair_ckp(&mut ck, &mut t);
    round_lv(&mut ck, &mut t, true, &[], &[], None, 20);
    let v = ck.send("TRAINERROR Entry req", 0);
    assert!(v.is_empty(), "{v:?}");
}

/// UC-CR4: the physical pin of a check round is the one that toggled, even when it sent a single iteration (the first check round carries TCKP_L, which the repair put on Ckn).
#[test]
fn check_round_on_the_wrong_pin_is_a_remap_violation_even_for_one_iteration() {
    for n in [1usize, 2, 128] {
        let mut ck = CkTrack::new();
        let mut t = 0;
        plan_repair_ckp(&mut ck, &mut t);
        round_lv(&mut ck, &mut t, true, &[(Pin::Trk, wave(&rep(GOOD, n)))], &[(Pin::Trk, wave(&rep(GOOD, n)))], Some(0), 8);
        let v = ck.send("TRAINERROR Entry req", 0);
        assert!(has(&v, Rule::CrRemap), "{n} iterations: {v:?}");
    }
}

/// UC-CR4: when two pins toggle in a check round the one with more bursts is the pin under test; a burst that follows too soon after the previous one counts as one burst
/// (the pin with 128 bursts of 40 UI has 255 events, the one with 300 clean bursts more).
#[test]
fn check_round_with_two_toggling_pins_names_the_one_with_more_bursts() {
    let mut ck = CkTrack::new();
    let mut t = 0;
    plan_repair_ckp(&mut ck, &mut t);
    let early = wave(&rep(B { edges: 32, period: 40, hold: false }, 128));
    round_lv(&mut ck, &mut t, true, &[(Pin::Trk, wave(&rep(GOOD, 300))), (Pin::Ckn, early)], &[], Some(0), 8);
    let v = ck.send("TRAINERROR Entry req", 0);
    assert!(has(&v, Rule::CrRemap), "{v:?}");
}

/// UC-CR3: the exit of an unrepairable plan (two lanes need repair) is taken at the plan stage; a die that runs a check round first and exits afterwards did not.
#[test]
fn an_exit_after_a_check_round_is_not_the_plan_stage_exit() {
    let mut ck = CkTrack::new();
    let mut t = 0;
    ck.begin();
    for (p, log) in [(Pin::Ckp, 0u16), (Pin::Ckn, 0), (Pin::Rdck, 8), (Pin::Trk, 4)] {
        let rx = if p == Pin::Ckp || p == Pin::Ckn { vec![] } else { vec![(p, good())] };
        round_lv(&mut ck, &mut t, false, &[(p, good())], &rx, Some(log), 8);
    }
    round_lv(&mut ck, &mut t, true, &[(Pin::Ckn, good())], &[], None, 8);
    let v = ck.send("TRAINERROR Entry req", 0);
    assert!(has(&v, Rule::CrPlan), "{v:?}");
    // the plan stage exit itself is fine
    let mut ck = CkTrack::new();
    let mut t = 0;
    ck.begin();
    for (p, log) in [(Pin::Ckp, 0u16), (Pin::Ckn, 0), (Pin::Rdck, 8), (Pin::Trk, 4)] {
        let rx = if p == Pin::Ckp || p == Pin::Ckn { vec![] } else { vec![(p, good())] };
        round_lv(&mut ck, &mut t, false, &[(p, good())], &rx, Some(log), 8);
    }
    assert!(ck.send("TRAINERROR Entry req", 0).is_empty());
}

/// The same with malformed bursts: 200 bursts of 30 edges (200 events) against 300 clean bursts.
#[test]
fn check_round_with_two_toggling_pins_counts_malformed_bursts_once() {
    let mut ck = CkTrack::new();
    let mut t = 0;
    plan_repair_ckp(&mut ck, &mut t);
    round_lv(&mut ck, &mut t, true, &[(Pin::Trk, wave(&rep(GOOD, 300))), (Pin::Ckn, wave(&rep(SHORT, 200)))], &[], Some(0), 8);
    let v = ck.send("TRAINERROR Entry req", 0);
    assert!(has(&v, Rule::CrRemap), "{v:?}");
}

/// UC-CR1: a pin that becomes driven only at the last edge of a pattern round is still a driven pin.
#[test]
fn a_second_pin_driven_from_the_last_edge_of_the_round_is_a_pattern_violation() {
    let mut ck = CkTrack::new();
    let mut t = 0;
    ck.begin();
    let last = 127 * 48 + 31;
    let mut late = vec![Level::Z; last];
    late.extend(std::iter::repeat_n(Level::Lo, 20));
    round_lv(&mut ck, &mut t, false, &[(Pin::Ckp, good()), (Pin::Rdck, late)], &[(Pin::Ckp, good())], Some(1), 8);
    for (p, log) in [(Pin::Ckn, 2u16), (Pin::Rdck, 8), (Pin::Trk, 4)] {
        round_lv(&mut ck, &mut t, false, &[(p, good())], &[(p, good())], Some(log), 8);
    }
    let v = ck.send("MBINIT.REPAIRCLK done req", 0);
    assert!(has(&v, Rule::CrPattern), "{v:?}");
}

/// UC-CR5: a fourth check round (the rule has three) is reported and the checker names the fourth round's lane as TTRK_L, the last one.
#[test]
fn a_fourth_check_round_is_reported() {
    let mut ck = CkTrack::new();
    let mut t = 0;
    plan_repair_ckp(&mut ck, &mut t);
    good_checks_on_wire(&mut ck, &mut t);
    round_lv(&mut ck, &mut t, true, &[(Pin::Trk, good())], &[(Pin::Trk, good())], Some(4), 8);
    let v = ck.send("MBINIT.REPAIRCLK done req", 0);
    assert!(has(&v, Rule::CrCheck), "{v:?}");
}

// ---- CkTrack: the Valid rounds (UC-CR6, UC-CR7) ---------------------------------------------------------------------------------

/// VALTRAIN samples of lane `lane` (the other Valid lane tri-stated) with the forwarded clock toggling every tick, one sample per tick (the first tick has no edge).
fn val_round(ck: &mut CkTrack, t: &mut u64, tx: Option<(usize, &[Level])>, rx: [&[Level]; 2], log: Option<u16>) {
    let g = Geometry::ADV64;
    let mut clk = Level::Lo;
    let mk = |clk: Level, txs: Option<(usize, Level)>, r: [Level; 2], is_tx: bool| {
        let mut d = Dir::reset(g);
        (d.ckp, d.ckn) = (clk, if clk == Level::Hi { Level::Lo } else { Level::Hi });
        (d.vld, d.rdvld) = (Level::Z, Level::Z);
        if is_tx {
            if let Some((k, l)) = txs {
                if k == 0 { d.vld = l } else { d.rdvld = l }
            }
        } else {
            (d.vld, d.rdvld) = (r[0], r[1]);
        }
        d
    };
    let tl = |i: usize| tx.map(|(k, s)| (k, s.get(i).copied().unwrap_or(Level::Lo)));
    let rl = |i: usize| [rx[0].get(i).copied().unwrap_or(Level::Lo), rx[1].get(i).copied().unwrap_or(Level::Lo)];
    for _ in 0..4 {
        // idle ticks before the round: the clock sits still
        let (d1, d2) = (mk(clk, None, [Level::Z; 2], true), mk(clk, None, [Level::Lo; 2], false));
        ck.tick(*t, 1, &d1, &d2);
        *t += 1;
    }
    ck.send("MBINIT.REPAIRVAL init req", 0);
    let n = tx.map_or(0, |(_, s)| s.len()).max(rx[0].len()).max(rx[1].len());
    // an even number of toggles: every round ends (and so the next one starts) with the clock low
    let n = n + n % 2;
    // the first tick of the round has the clock at rest, then it toggles every tick
    for i in 0..=n {
        if i > 0 {
            clk = if clk == Level::Hi { Level::Lo } else { Level::Hi };
        }
        let (d1, d2) = (mk(clk, tl(i.wrapping_sub(1)), [Level::Z; 2], true), mk(clk, None, rl(i.wrapping_sub(1)), false));
        let (d1, d2) = if i == 0 { (mk(clk, None, [Level::Z; 2], true), mk(clk, None, [Level::Lo; 2], false)) } else { (d1, d2) };
        ck.tick(*t, 1, &d1, &d2);
        *t += 1;
    }
    ck.send("MBINIT.REPAIRVAL result req", 0);
    if let Some(l) = log {
        ck.resp("MBINIT.REPAIRVAL result resp", l);
    }
}

fn vgood(n: usize) -> Lv {
    val_samples(&[(true, n)], 0)
}

fn clock_done(ck: &mut CkTrack, t: &mut u64) {
    ck.begin();
    for (p, log) in [(Pin::Ckp, 1u16), (Pin::Ckn, 2), (Pin::Rdck, 8), (Pin::Trk, 4)] {
        round_lv(ck, t, false, &[(p, good())], &[(p, good())], Some(log), 8);
    }
    assert!(ck.send("MBINIT.REPAIRCLK done req", 0).is_empty());
}

fn det(s: &[Level]) -> bool {
    // the expected detection of one case is given by the caller; this is only the plan reader
    !s.is_empty()
}

/// A conforming die's MBINIT.REPAIRVAL flow for the partner's views `x0` (lane RVLD_L in the TVLD_L round) and `x1` (lane RRDVLD_L in the TRDVLD_L round), the logs the
/// partner returns being `d0` / `d1` (the detections the caller derived from the text), the die acting on the logs; returns every violation reported on the way.
fn val_flow(x0: &[Level], x1: &[Level], d0: bool, d1: bool) -> Vec<(Rule, String)> {
    let mut ck = CkTrack::new();
    let mut t = 0;
    clock_done(&mut ck, &mut t);
    let l0 = u16::from(d0);
    let l1 = u16::from(d1) << 1;
    let none: &[Level] = &[];
    let v128 = vgood(128);
    val_round(&mut ck, &mut t, Some((0, &v128)), [x0, none], Some(l0));
    val_round(&mut ck, &mut t, Some((1, &v128)), [none, x1], Some(l1));
    let plan = derive_valid((d0, false), (false, d1));
    let mut out = Vec::new();
    match plan {
        ValPlan::None => out.extend(ck.send("MBINIT.REPAIRVAL done req", 0)),
        ValPlan::TrainError => out.extend(ck.send("TRAINERROR Entry req", 0)),
        ValPlan::Repair => {
            out.extend(ck.send("MBINIT.REPAIRVAL apply repair req", 0));
            // the check round: TVLD_L now rides the redundant lane; the partner sees it on its RVLD_L
            val_round(&mut ck, &mut t, Some((1, &v128)), [none, &v128], Some(1));
            out.extend(ck.send("MBINIT.REPAIRVAL done req", 0));
        }
    }
    let _ = det(none);
    out
}

#[test]
fn valid_flow_is_clean_for_every_detection_outcome() {
    let g = |n: usize| vgood(n);
    // (x0, x1, detection of x0, detection of x1)
    let cases: Vec<(&str, Lv, Lv, bool, bool)> = vec![
        ("RVLD seen: no repair", g(128), g(128), true, true),
        ("RVLD 16 good", val_samples(&[(true, 16), (false, 112)], 0), g(128), true, true),
        ("RVLD 15 good, repair", val_samples(&[(true, 15), (false, 113)], 0), g(128), false, true),
        ("RVLD 8 bad 8, repair", val_samples(&[(true, 8), (false, 1), (true, 8), (false, 1)], 0), g(128), false, true),
        ("RVLD bad then 15, repair", val_samples(&[(false, 1), (true, 15), (false, 1)], 0), g(128), false, true),
        ("RVLD bad then 16", val_samples(&[(false, 1), (true, 16), (false, 1)], 0), g(128), true, true),
        ("RRDVLD 16 good", g(128), val_samples(&[(true, 16), (false, 112)], 0), true, true),
        ("RRDVLD 15 good (no repair needed)", g(128), val_samples(&[(true, 15), (false, 113)], 0), true, false),
        ("RRDVLD 8 bad 8", g(128), val_samples(&[(true, 8), (false, 1), (true, 8), (false, 1)], 0), true, false),
        ("RRDVLD bad then 15", g(128), val_samples(&[(false, 1), (true, 15), (false, 1)], 0), true, false),
        ("RVLD misaligned 3 + 17: detected", val_samples(&[(true, 17), (false, 2)], 3), g(128), true, true),
        ("RVLD misaligned 3 + 16: 15 counted, repair", val_samples(&[(true, 16), (false, 2)], 3), g(128), false, true),
        ("RRDVLD misaligned 5 + 17: detected", g(128), val_samples(&[(true, 17), (false, 2)], 5), true, true),
        ("RRDVLD misaligned 5 + 16: not detected", g(128), val_samples(&[(true, 16), (false, 2)], 5), true, false),
        ("neither lane: no repair possible", vec![], vec![], false, false),
        ("RVLD lost, RRDVLD not seen either", val_samples(&[(true, 15)], 0), val_samples(&[(true, 15)], 0), false, false),
    ];
    for (name, x0, x1, d0, d1) in cases {
        let v = val_flow(&x0, &x1, d0, d1);
        assert!(v.is_empty(), "{name}: {v:?}");
    }
}

/// UC-CR7 (4.5.3.3.4 step 11 / 13): a repair whose check fails is followed by the TRAINERROR exit: the die is right to leave and nothing is reported.
#[test]
fn valid_check_that_fails_may_exit_to_trainerror() {
    let mut ck = CkTrack::new();
    let mut t = 0;
    clock_done(&mut ck, &mut t);
    let none: &[Level] = &[];
    let v128 = vgood(128);
    val_round(&mut ck, &mut t, Some((0, &v128)), [none, none], Some(0));
    val_round(&mut ck, &mut t, Some((1, &v128)), [none, &v128], Some(2));
    assert!(ck.send("MBINIT.REPAIRVAL apply repair req", 0).is_empty());
    // the check round shows nothing on the Receiver and the partner has no response: logged (0, 0)
    val_round(&mut ck, &mut t, Some((1, &v128)), [none, none], None);
    let v = ck.send("TRAINERROR Entry req", 0);
    assert!(v.is_empty(), "{v:?}");
}

/// 4.5.3.3.4: after a successful flow a later TRAINERROR (another state) leaves the Valid verdict and the register field alone.
#[test]
fn a_trainerror_after_a_finished_valid_flow_changes_nothing() {
    let mut ck = CkTrack::new();
    let mut t = 0;
    clock_done(&mut ck, &mut t);
    let none: &[Level] = &[];
    let v128 = vgood(128);
    val_round(&mut ck, &mut t, Some((0, &v128)), [none, none], Some(0));
    val_round(&mut ck, &mut t, Some((1, &v128)), [none, &v128], Some(2));
    ck.send("MBINIT.REPAIRVAL apply repair req", 0);
    val_round(&mut ck, &mut t, Some((1, &v128)), [none, &v128], Some(1));
    assert!(ck.send("MBINIT.REPAIRVAL done req", 0).is_empty());
    assert_eq!(reg_of(&ck).2, 0);
    assert!(ck.send("TRAINERROR Entry req", 0).is_empty());
    assert_eq!(reg_of(&ck).2, 0, "TRDVLD_P stays 'repaired'");
}

/// 4.5.3.3.4: a flow cut short is not judged: a done after one round, and after two rounds of which the second got no response, report nothing.
#[test]
fn an_unfinished_valid_flow_is_not_judged() {
    let none: &[Level] = &[];
    let v128 = vgood(128);
    let mut ck = CkTrack::new();
    let mut t = 0;
    clock_done(&mut ck, &mut t);
    val_round(&mut ck, &mut t, Some((0, &v128)), [&v128, none], Some(1));
    assert!(ck.send("MBINIT.REPAIRVAL done req", 0).is_empty());
    let mut ck = CkTrack::new();
    let mut t = 0;
    clock_done(&mut ck, &mut t);
    val_round(&mut ck, &mut t, Some((0, &v128)), [none, none], Some(1));
    val_round(&mut ck, &mut t, Some((1, &v128)), [none, none], None);
    assert!(ck.send("MBINIT.REPAIRVAL done req", 0).is_empty());
}

/// UC-CR6: both Valid lanes driven in a round, or the wrong lane, is a pattern violation, and the lane driven is seen from its first known sample.
#[test]
fn valid_round_driving_the_wrong_lane_is_a_pattern_violation() {
    let none: &[Level] = &[];
    let v128 = vgood(128);
    // the TVLD_L round driven on the redundant lane
    let mut ck = CkTrack::new();
    let mut t = 0;
    clock_done(&mut ck, &mut t);
    val_round(&mut ck, &mut t, Some((1, &v128)), [&v128, none], Some(1));
    val_round(&mut ck, &mut t, Some((1, &v128)), [none, &v128], Some(2));
    let v = ck.send("MBINIT.REPAIRVAL done req", 0);
    assert!(has(&v, Rule::CrValPattern), "{v:?}");
    // 127 iterations
    let mut ck = CkTrack::new();
    let mut t = 0;
    clock_done(&mut ck, &mut t);
    let v127 = vgood(127);
    val_round(&mut ck, &mut t, Some((0, &v127)), [&v127, none], Some(1));
    val_round(&mut ck, &mut t, Some((1, &v128)), [none, &v128], Some(2));
    let v = ck.send("MBINIT.REPAIRVAL done req", 0);
    assert!(has(&v, Rule::CrValPattern), "{v:?}");
}

// ---- Phy: Advanced Package repair state, lane repair decision, sideband detection (phy.rs) --------------------------------------

mod common;
use common::*;
use ucie::link::Link;
use ucie::phy::{AdvRepair, Phy, PhyCfg, RDI_ACTIVE};
use ucie::pindef::{PinDefects, PinId};
use ucie::seq_table::{S_ACTIVE, S_MBINIT_PARAM, S_MBINIT_REPAIRCLK, S_SBINIT};

fn adv_link() -> Link {
    let (a, b) = cfgs(Geometry::ADV64);
    let mut l = Link::new(a, b, false);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    l
}

/// 9.5.3.39: the register reads zero until the flow ran (and the sideband fields until the apply of step 8).
#[test]
fn adv_register_fields_read_zero_before_the_flow() {
    assert_eq!(AdvRepair::default().reg(), 0);
    assert!(!AdvRepair::default().run);
    let p = Phy::new(PhyCfg::new(Geometry::ADV64, MS));
    assert_eq!(p.sb_fields(), 0);
    assert_eq!(p.adv.reg(), 0);
}

/// 9.5.3.39: `run` rises exactly when an Advanced Package module is in MBINIT.REPAIRCLK, never before and never for a standard package.
#[test]
fn adv_run_flag_follows_mbinit_repairclk_of_advanced_packages_only() {
    let mut l = adv_link();
    let mut seen_run = false;
    for _ in 0..1_500_000 {
        l.step();
        if l.a.st != S_MBINIT_REPAIRCLK && !seen_run {
            assert!(!l.a.adv.run, "run before REPAIRCLK (state {:#x}, tick {})", l.a.st, l.t);
        }
        if l.a.st == S_MBINIT_REPAIRCLK {
            seen_run = true;
        }
        if l.a.st == S_ACTIVE && l.b.st == S_ACTIVE {
            break;
        }
    }
    assert!(seen_run && l.a.adv.run && l.b.adv.run);
    // a standard package runs the same state without the Advanced Package flow
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = Link::new(a, b, false);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let mut passed = false;
    for _ in 0..1_500_000 {
        l.step();
        passed |= l.a.st == S_MBINIT_REPAIRCLK;
        assert!(!l.a.adv.run && !l.b.adv.run);
        if l.a.st == S_ACTIVE && l.b.st == S_ACTIVE {
            break;
        }
    }
    assert!(passed && l.a.st == S_ACTIVE);
    assert_eq!(l.a.adv.reg(), 0);
}

/// 4.5.3.3.3 step 22: a check round that reports a failure ends the flow at once: exactly four pattern rounds and one check round were played when TRDCK_P reads 7.
#[test]
fn a_failed_first_check_round_ends_the_flow_after_one_check_round() {
    let mut l = adv_link();
    l.a_to_b.pins = PinDefects { stuck: vec![(PinId::Ckn, Level::Lo)], short: vec![] };
    l.a.flt_ck.fail_check = true;
    let mut at = None;
    for _ in 0..1_500_000 {
        l.step();
        if l.a.adv.tx_ck == 7 {
            at = Some(l.a.mbtx.jobs_done);
            break;
        }
    }
    assert_eq!(at, Some(5), "jobs played when the check failed: four pattern rounds and the first check round");
    assert_eq!(l.a.adv.reg() & 0xf, 7);
    // a check round that is not failed on purpose leaves the field at the repaired lane
    let mut l = adv_link();
    l.a_to_b.pins = PinDefects { stuck: vec![(PinId::Ckn, Level::Lo)], short: vec![] };
    for _ in 0..1_500_000 {
        l.step();
        if l.a.st == S_ACTIVE && l.b.st == S_ACTIVE {
            break;
        }
    }
    assert_eq!(l.a.adv.tx_ck, 1);
}

/// 4.5.3.3.4 step 11 / 13: a Valid repair whose check round sees nothing is a failure: TRDVLD_P reads 1 and the die goes to TRAINERROR.
#[test]
fn a_valid_repair_that_fails_its_check_reads_failed() {
    let mut l = adv_link();
    l.a_to_b.pins = PinDefects { stuck: vec![(PinId::Vld, Level::Lo)], short: vec![] };
    let mut injected = false;
    let mut failed = false;
    for _ in 0..1_500_000 {
        l.step();
        if !injected && l.a.adv.tx_val == 0 {
            // the repair is applied: the redundant Valid lane dies before the check round
            l.a_to_b.pins.stuck.push((PinId::Rdvld, Level::Lo));
            injected = true;
        }
        if injected && l.a.adv.tx_val == 1 {
            failed = true;
            break;
        }
        if l.a.st == S_ACTIVE && l.b.st == S_ACTIVE {
            break;
        }
    }
    assert!(injected && failed, "tx_val {}", l.a.adv.tx_val);
    assert_eq!(l.a.adv.reg() >> 8 & 3, 1);
}

/// Whether module A's data lane failures lead to an Apply repair in MBINIT.REPAIRMB (4.3.3.2, MBINIT.REPAIRMB step 4: at most two lanes per group of 32).
fn repairs_at(g: Geometry, lanes: &[usize], late: bool) -> bool {
    let (a, b) = cfgs(g);
    let mut l = Link::new(a, b, false);
    for &p in lanes {
        if late {
            l.a_to_b.stuck_late.push((p, Level::Hi));
        } else {
            l.a_to_b.stuck.push((p, Level::Hi));
        }
    }
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let mut ever = false;
    for _ in 0..3_000_000 {
        if (0x30..=0x3c).contains(&l.a.st) {
            l.a_to_b.late_on = true;
        }
        l.step();
        ever |= !l.a.mbtx.map.bad.is_empty();
        if (l.a.st == S_ACTIVE && l.b.st == S_ACTIVE) || l.a.stats.trainerrors > 0 || (!late && l.a.st >= 0x30) {
            break;
        }
    }
    ever
}

/// `late`: the lanes stick only once A is in MBTRAIN (the LINKSPEED error path), else from the start (MBINIT.REPAIRMB); the two decisions are the same.
fn repairs(g: Geometry, lanes: &[usize]) -> bool {
    let early = repairs_at(g, lanes, false);
    let late = repairs_at(g, lanes, true);
    assert_eq!(early, late, "{lanes:?}: MBINIT.REPAIRMB and MBTRAIN.LINKSPEED decide alike");
    early
}

#[test]
fn lane_repair_decision_limits_two_lanes_per_group_of_32() {
    let g = Geometry::ADV64;
    assert!(!repairs(g, &[]));
    assert!(repairs(g, &[1, 2]));
    assert!(repairs(g, &[33, 34]));
    assert!(repairs(g, &[1, 2, 33, 34]));
    assert!(!repairs(g, &[1, 2, 3]), "three in group 0");
    assert!(!repairs(g, &[33, 34, 35]), "three in group 1");
    assert!(!repairs(g, &[1, 2, 3, 33]), "three in group 0, one in group 1");
    assert!(repairs(g, &[31, 32, 33]), "lane 31 closes group 0, lanes 32 and 33 open group 1");
    assert!(repairs(g, &[30, 31, 32]), "lanes 30 and 31 are group 0, lane 32 is group 1");
    assert!(repairs(g, &[62, 63]), "the last lanes of group 1");
    assert!(!repairs(g, &[61, 62, 63]));
    // the x32 module has one group
    let g = Geometry::ADV32;
    assert!(repairs(g, &[1, 2]));
    assert!(!repairs(g, &[1, 2, 3]), "three in the only group of a x32 module");
    assert!(!repairs(g, &[29, 30, 31]));
}

/// 4.5.3.2: the sideband initialisation of an Advanced Package module with a clean board ends at a fixed tick; that tick is "defined here" (the pattern is detected after
/// two words per combination, 4.5.3.2 steps 2 .. 6) and a detection that took one word more or less would move it.
#[test]
fn sbinit_of_a_clean_advanced_package_pair_ends_at_a_fixed_tick() {
    let mut l = adv_link();
    let mut at = None;
    for _ in 0..200_000 {
        l.step();
        if l.a.st == S_MBINIT_PARAM && l.b.st == S_MBINIT_PARAM {
            at = Some(l.t);
            break;
        }
    }
    assert!(l.a.trace.iter().any(|(_, s)| *s == S_SBINIT));
    assert_eq!(at, Some(GOLDEN_SBINIT_END), "tick at which both modules are in MBINIT.PARAM");
}

/// Measured on the unmutated tree (round 8 lane uciesurvA); the value changes only when the model's SBINIT timing is changed on purpose.
const GOLDEN_SBINIT_END: u64 = 88_642;

/// Module A starts `ahead` ticks before module B (B never sees what A sent meanwhile): returns both Results and the tick (counted from B's start) at which both are in
/// MBINIT.PARAM.
fn async_sbinit(ahead: u64, no_mirror: bool) -> (Option<u8>, Option<u8>, u64) {
    let mut l = adv_link();
    l.a.flt_sb.no_mirror = no_mirror;
    for _ in 0..ahead {
        let ra = ucie::link::wire(l.g, &l.tb, &l.b_to_a);
        l.ta = l.a.step(&ra);
    }
    for _ in 0..300_000 {
        l.step();
        if l.a.st == S_MBINIT_PARAM && l.b.st == S_MBINIT_PARAM {
            break;
        }
    }
    (l.a.sb_res, l.b.sb_res, l.t)
}

/// 4.5.3.2: the dies start their sideband initialisation independently; whatever the offset (a fraction of a word up to several words) both Receivers freeze the same
/// Result (all four combinations) and the initialisation ends at the same tick after the later start. The ticks are "defined here", measured on the unmutated tree.
#[test]
fn sbinit_with_the_dies_starting_at_different_ticks() {
    // module B's tick of arrival in MBINIT.PARAM for A starting 100, 200, ... 4000 ticks ahead (a sideband word is 960 ticks with its gap)
    const END: [u64; 40] = [88642, 88642, 88642, 89602, 89602, 89602, 88902, 88802, 88702, 88642, 88642, 88642, 89602, 89602, 89602, 88962, 88862, 88762, 88662, 88642, 88642, 88642, 89602, 89602, 89602, 88922, 88822, 88722, 88642, 88642, 88642, 88642, 89602, 89602, 89602, 88882, 88782, 88682, 88642, 88642];
    for (k, want) in END.iter().enumerate() {
        let ahead = 100 * (k as u64 + 1);
        for nm in [false, true] {
            let (ra, rb, t) = async_sbinit(ahead, nm);
            assert_eq!((ra, rb, t), (Some(15), Some(15), *want), "A starts {ahead} ticks ahead, no_mirror {nm}");
        }
    }
}

/// The sideband initialisation of every pass through SBINIT (after each TRAINERROR) takes as long as the first one: the detection state of the Receivers is cleared on entry.
#[test]
fn sbinit_takes_the_same_time_in_every_pass() {
    let mut l = adv_link();
    l.a_to_b.pins = PinDefects { stuck: vec![(PinId::Ckp, Level::Lo), (PinId::Trk, Level::Lo)], short: vec![] };
    for _ in 0..500_000 {
        l.step();
    }
    let tr = &l.a.trace;
    let mut d = Vec::new();
    for (i, (t0, s)) in tr.iter().enumerate() {
        if *s == S_SBINIT
            && let Some((t1, _)) = tr[i..].iter().find(|(_, x)| *x == S_MBINIT_PARAM)
        {
            d.push(t1 - t0);
        }
    }
    assert!(d.len() >= 3, "{d:?}");
    assert!(d.iter().all(|x| *x == 8_642), "{d:?}");
}

/// UC-SR1: with the redundant pair held low for message words, the pattern words (which decide the Result) are still mirrored, so both Results read all four combinations.
#[test]
fn sideband_pattern_words_are_mirrored_even_when_messages_are_not() {
    let mut l = adv_link();
    l.a.flt_sb.no_mirror = true;
    for _ in 0..400_000 {
        l.step();
        if l.a.sb_res.is_some() && l.b.sb_res.is_some() {
            break;
        }
    }
    assert_eq!((l.a.sb_res, l.b.sb_res), (Some(0xf), Some(0xf)));
}

/// 4.5.3.2: a standard package has no sideband Result at all.
#[test]
fn sideband_result_is_unset_for_a_standard_package() {
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = Link::new(a, b, false);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    for _ in 0..200_000 {
        l.step();
        if l.a.st == S_MBINIT_PARAM && l.b.st == S_MBINIT_PARAM {
            break;
        }
    }
    assert!(l.a.sb_res.is_none() && l.a.sb_peer_res.is_none() && l.b.sb_peer_res.is_none());
}
