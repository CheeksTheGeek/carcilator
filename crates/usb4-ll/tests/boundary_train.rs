// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::single_element_loop, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Rules U4L-D1 .. U4L-D4 at the limit and one step beyond: synthetic streams with exact times (no Port).
use usb4_ll::checker::{CheckCfg, Checker};
use usb4_ll::enc23::{Os, Ts};
use usb4_ll::lane::LaneTx23;
use usb4_ll::line::*;
use usb4_ll::t::*;

const QUIET: Pins = Pins { lane: [Word::EI; 3], sb: Some(true), ssc: false };

fn chk(tscale: u64) -> Checker {
    let mut c = Checker::new(CheckCfg { tscale, a_is_dfp: true, tol: 0, tl_idle_only: false, ..CheckCfg::default() });
    c.assume_gen(0, Gen::G3);
    c.assume_gen(1, Gen::G3);
    c
}

fn idle_words(n: usize) -> Vec<Word> {
    let mut tx = LaneTx23::new(Gen::G3);
    let sym = tx.data_bytes();
    for _ in 0..n {
        let b: Vec<u8> = (0..sym).map(|i| IDLE_PACKET[i % 4]).collect();
        tx.data_sym(&b);
    }
    tx.q.drain(..).collect()
}

fn slos1_words() -> Vec<Word> {
    let mut tx = LaneTx23::new(Gen::G3);
    tx.slos(false);
    tx.q.drain(..).collect()
}

fn ts1_words(n: usize) -> Vec<Word> {
    let mut tx = LaneTx23::new(Gen::G3);
    for _ in 0..n {
        tx.ts(Ts::new(false, 0, 0));
    }
    tx.q.drain(..).collect()
}

/// Feed `words` on lane `lane` of direction 0 from time `t` on, one per grid unit; returns the time after the last.
fn feed0(c: &mut Checker, t: u64, lane: usize, words: &[Word]) -> u64 {
    let mut t = t;
    for w in words {
        let mut a = QUIET;
        a.lane[lane] = *w;
        c.feed(t, &a, &QUIET);
        t += TICK_G23_PS;
    }
    t
}

fn idle_at(c: &mut Checker, t: u64) {
    c.feed(t, &QUIET, &QUIET);
}

// ---- D1 -------------------------------------------------------------------------------------------------------------------------------------------

#[test]
fn d1_lane_start_skew_at_the_limit_and_one_ps_beyond() {
    for (skew, bad) in [(0, false), (13_200, false), (LANE_TO_LANE_SKEW_TX_MAX, false), (LANE_TO_LANE_SKEW_TX_MAX + 1, true), (40_000, true)] {
        let mut c = chk(1000);
        let w = slos1_words()[0];
        let mut a = QUIET;
        a.lane[0] = w;
        c.feed(100_000, &a, &QUIET);
        a.lane[1] = w;
        c.feed(100_000 + skew.max(1), &a, &QUIET);
        let got = c.rule_ids().contains("U4L-D1");
        assert_eq!(got, bad, "skew {skew} ps: {:?}", c.violations());
    }
}

#[test]
fn d1_lanes_that_start_more_than_a_microsecond_apart_train_separately() {
    let mut c = chk(1000);
    let w = slos1_words()[0];
    let mut a = QUIET;
    a.lane[0] = w;
    c.feed(100_000, &a, &QUIET);
    a.lane[1] = w;
    c.feed(100_000 + US + 1, &a, &QUIET);
    assert!(!c.rule_ids().contains("U4L-D1"));
    let mut c = chk(1000);
    let mut a = QUIET;
    a.lane[0] = w;
    c.feed(100_000, &a, &QUIET);
    a.lane[1] = w;
    c.feed(100_000 + US, &a, &QUIET);
    assert!(c.rule_ids().contains("U4L-D1"), "exactly one microsecond apart is still compared");
}

#[test]
fn d1_a_lane_that_idled_in_between_starts_anew() {
    // lane 0 goes idle, so lane 1's later start is not compared against its old start
    let mut c = chk(1000);
    let w = slos1_words()[0];
    let mut a = QUIET;
    a.lane[0] = w;
    c.feed(100_000, &a, &QUIET);
    c.feed(106_600, &QUIET, &QUIET);
    let mut b = QUIET;
    b.lane[1] = w;
    c.feed(150_000, &b, &QUIET);
    assert!(!c.rule_ids().contains("U4L-D1"), "{:?}", c.violations());
}

fn deskew_lane(lane: u8, extra_ts2: usize) -> Vec<Word> {
    let mut tx = LaneTx23::new(Gen::G3);
    for _ in 0..2 {
        tx.slos(false);
    }
    for _ in 0..2 {
        tx.slos(true);
    }
    for _ in 0..16 {
        tx.ts(Ts::new(false, 1, lane));
    }
    for _ in 0..8 + extra_ts2 {
        tx.ts(Ts::new(true, 1, lane));
    }
    for _ in 0..2 {
        tx.os(Os::Deskew);
    }
    let sym = tx.data_bytes();
    for _ in 0..12 {
        let b: Vec<u8> = (0..sym).map(|i| IDLE_PACKET[(2 * i + lane as usize) % 4]).collect();
        tx.data_sym(&b);
    }
    tx.q.drain(..).collect()
}

#[test]
fn d1_de_skew_ordered_sets_of_the_lanes_in_the_same_unit() {
    // both lanes start together; lane 1 sends `shift` more TS2, so its de-skew Ordered Set comes `shift` units after lane 0's
    for (shift, bad) in [(0usize, false), (1, false), (3, false), (4, true), (6, true)] {
        let (l0, l1) = (deskew_lane(0, 0), deskew_lane(1, shift));
        let mut c = chk(1000);
        for i in 0..l1.len() + 4 {
            let mut a = QUIET;
            a.lane[0] = l0.get(i).copied().unwrap_or(Word::EI);
            a.lane[1] = l1.get(i).copied().unwrap_or(Word::EI);
            c.feed(100_000 + i as u64 * TICK_G23_PS, &a, &QUIET);
        }
        assert_eq!(c.rule_ids().contains("U4L-D1"), bad, "shift {shift} units: {:?}", c.violations());
    }
}

// ---- D2 -------------------------------------------------------------------------------------------------------------------------------------------

fn data_then_slos(cause_at: Option<u64>) -> Checker {
    // CL0 data on direction 0 up to t_s, then SLOS1; `cause_at` is the time of an illegal sync header on direction 1
    let mut c = chk(1000);
    let t_s = 2 * MS;
    let n = 8000usize;
    let data = idle_words(n + 8);
    let mut cause_done = cause_at.is_none();
    for i in 0..n {
        let t = t_s - (n - i) as u64 * TICK_G23_PS;
        if let (Some(tc), false) = (cause_at, cause_done) {
            if tc <= t {
                // the anomaly arrives between two units of direction 0: direction 0 repeats the next data word at that time
                let mut a = QUIET;
                a.lane[0] = data[i];
                let mut b = QUIET;
                b.lane[0] = Word { kind: Kind::Blk, s: 0, d: 0, first: false, unk: false };
                c.feed(tc, &a, &b);
                cause_done = true;
            }
        }
        let mut a = QUIET;
        a.lane[0] = data[i];
        c.feed(t, &a, &QUIET);
    }
    if let (Some(tc), false) = (cause_at, cause_done) {
        let mut a = QUIET;
        a.lane[0] = data[n];
        let mut b = QUIET;
        b.lane[0] = Word { kind: Kind::Blk, s: 0, d: 0, first: false, unk: false };
        c.feed(tc, &a, &b);
        cause_done = true;
    }
    assert!(cause_done);
    feed0(&mut c, t_s, 0, &slos1_words());
    c
}

#[test]
fn d2_a_restart_out_of_cl0_needs_an_anomaly_in_the_other_direction_within_20_us() {
    let t_s = 2 * MS;
    let ids = |c: &Checker| c.rule_ids().contains("U4L-D2");
    assert!(ids(&data_then_slos(None)), "no cause at all");
    assert!(!ids(&data_then_slos(Some(t_s - 1000))), "cause 1 ns before");
    assert!(!ids(&data_then_slos(Some(t_s - 20 * US))), "cause 20 us before (the limit)");
    assert!(ids(&data_then_slos(Some(t_s - 20 * US - 1))), "cause 20 us + 1 ps before");
}

// ---- D4 -------------------------------------------------------------------------------------------------------------------------------------------

/// CL0 data, then a Training from CL0 whose first SLOS1 is at `t_s`; then time passes to `t_end` (an idle unit).
fn training_from_cl0(t_s: u64, t_end: u64, restart_at: Option<u64>, data_at: Option<u64>) -> Checker {
    let mut c = chk(1000);
    feed0(&mut c, 100_000, 0, &idle_words(6));
    // an anomaly of the other direction is the cause of the restart
    let mut b = QUIET;
    b.lane[0] = Word { kind: Kind::Blk, s: 0, d: 0, first: false, unk: false };
    c.feed(t_s - 1000, &QUIET, &b);
    let mut t = feed0(&mut c, t_s, 0, &slos1_words());
    let mut tx = LaneTx23::new(Gen::G3);
    for _ in 0..2 {
        tx.slos(true);
    }
    t = feed0(&mut c, t, 0, &tx.q.drain(..).collect::<Vec<_>>());
    t = feed0(&mut c, t, 0, &ts1_words(2));
    if let Some(r) = restart_at {
        // Training.LOCK1 again: SLOS1 straight after TS1
        let mut tx = LaneTx23::new(Gen::G3);
        tx.slos(false);
        feed0(&mut c, r, 0, &tx.q.drain(..).collect::<Vec<_>>());
    }
    if let Some(d) = data_at {
        feed0(&mut c, d, 0, &idle_words(2));
    }
    let _ = t;
    idle_at(&mut c, t_end);
    c
}

#[test]
fn d4_a_training_from_cl0_ends_or_restarts_within_700_us() {
    let t_s = 3 * MS;
    let d4 = |c: &Checker| c.rule_ids().contains("U4L-D4");
    assert!(!d4(&training_from_cl0(t_s, t_s + T_TRAINING_ERROR_MAX, None, None)), "700 us exactly");
    assert!(d4(&training_from_cl0(t_s, t_s + T_TRAINING_ERROR_MAX + 1, None, None)), "700 us + 1 ps");
    // a restart at LOCK1 inside the time restarts the count
    assert!(!d4(&training_from_cl0(t_s, t_s + T_TRAINING_ERROR_MAX + 400 * US, Some(t_s + 600 * US), None)));
    assert!(d4(&training_from_cl0(t_s, t_s + 600 * US + T_TRAINING_ERROR_MAX + 1, Some(t_s + 600 * US), None)));
    // reaching CL0 (a Data Symbol) ends the Training
    assert!(!d4(&training_from_cl0(t_s, t_s + T_TRAINING_ERROR_MAX + 400 * US, None, Some(t_s + 650 * US))));
}

#[test]
fn d4_a_training_from_cld_has_no_timeout_error() {
    // no CL0 before: the first Training of a link (tTrainingError only applies to a Training from CL0 / CL1 / CL2)
    let mut c = chk(1000);
    let t_s = 3 * MS;
    feed0(&mut c, t_s, 0, &slos1_words());
    idle_at(&mut c, t_s + 5 * T_TRAINING_ERROR_MAX);
    assert!(!c.rule_ids().contains("U4L-D4"));
}

// ---- D3 -------------------------------------------------------------------------------------------------------------------------------------------

fn sb_low(c: &mut Checker, t_fall: u64) {
    // SBTX of direction 0 high, then low from t_fall for 31 us
    let hi = Pins { lane: [Word::EI; 3], sb: Some(true), ssc: false };
    let lo = Pins { lane: [Word::EI; 3], sb: Some(false), ssc: false };
    c.feed(t_fall - 1000, &hi, &QUIET);
    c.feed(t_fall, &lo, &QUIET);
    c.feed(t_fall + 31 * US, &lo, &QUIET);
}

#[test]
fn d3_disconnect_no_earlier_than_tTrainingAbort1_after_training_began_from_cld() {
    let t_s = 3 * MS;
    let min = 1 * SEC / 1000;
    let d3 = |c: &Checker| c.rule_ids().contains("U4L-D3");
    for (dt, bad) in [(min - 1, true), (min, false), (min + 1000, false)] {
        let mut c = chk(1000);
        feed0(&mut c, t_s, 0, &slos1_words());
        sb_low(&mut c, t_s + dt);
        assert_eq!(d3(&c), bad, "disconnect {dt} ps after the first SLOS1");
    }
}

#[test]
fn d3_a_training_after_cl0_aborts_after_tTrainingAbort2() {
    let t_s = 3 * MS;
    let min = 100 * MS / 1000;
    let d3 = |c: &Checker| c.rule_ids().contains("U4L-D3");
    for (dt, bad) in [(min - 1, true), (min, false)] {
        let mut c = chk(1000);
        feed0(&mut c, 100_000, 0, &idle_words(6));
        let mut b = QUIET;
        b.lane[0] = Word { kind: Kind::Blk, s: 0, d: 0, first: false, unk: false };
        c.feed(t_s - 1000, &QUIET, &b);
        feed0(&mut c, t_s, 0, &slos1_words());
        sb_low(&mut c, t_s + dt);
        assert_eq!(d3(&c), bad, "disconnect {dt} ps after the first SLOS1");
    }
}

#[test]
fn d3_no_disconnect_by_one_and_a_half_times_the_minimum() {
    let t_s = 3 * MS;
    let min = 1 * SEC / 1000;
    let late = min + min / 2;
    for (dt, bad) in [(late, false), (late + 1, true)] {
        let mut c = chk(1000);
        feed0(&mut c, t_s, 0, &slos1_words());
        idle_at(&mut c, t_s + dt);
        assert_eq!(c.rule_ids().contains("U4L-D3"), bad, "{dt}");
    }
}

// ---- D1 at Gen 4 ----------------------------------------------------------------------------------------------------------------------------------

fn gen4_lane(l: usize, extra_f: usize) -> Vec<Word> {
    use usb4_ll::gen4::{self, TsKind};
    use usb4_ll::lane::LaneTx4;
    let mut tx = LaneTx4::new(l);
    for _ in 0..2 {
        tx.ts(TsKind::Ts1, 1);
    }
    for _ in 0..16 {
        tx.ts(TsKind::Ts1, 2);
    }
    tx.ts.load_prts(l);
    for _ in 0..2 {
        tx.ts(TsKind::Ts2, 3);
    }
    for _ in 0..16 {
        tx.ts(TsKind::Ts2, 4);
    }
    for _ in 0..2 {
        tx.ts(TsKind::Ts3, 5);
    }
    for _ in 0..16 {
        tx.ts(TsKind::Ts3, 6);
    }
    for _ in 0..4 {
        tx.ts(TsKind::Ts4, 0);
    }
    for c in 1..=15u8 {
        tx.ts(TsKind::Ts4, c);
        if c == 14 {
            for _ in 0..extra_f {
                tx.ts(TsKind::Ts4, 14);
            }
        }
    }
    tx.activate();
    let per = gen4::deskew_block(2).distribute(2);
    tx.block(&per[l]);
    tx.block(&per[l]);
    tx.q.drain(..).collect()
}

#[test]
fn d1_de_skew_block_shares_of_the_lanes_at_gen_4() {
    // lane 1 repeats the TS4 with Counter Eh `k` more times (17.5 ns each) before its De-skew Block: its share of the block completes `k` TS4 later than lane 0's
    for (k, bad) in [(0usize, false), (1, false), (2, true), (3, true)] {
        let (l0, l1) = (gen4_lane(0, 0), gen4_lane(1, k));
        let mut c = Checker::new(CheckCfg { tscale: 1000, a_is_dfp: true, tol: 0, ..CheckCfg::default() });
        c.assume_gen(0, Gen::G4);
        c.assume_gen(1, Gen::G4);
        for i in 0..l1.len() + 4 {
            let mut a = QUIET;
            a.lane[0] = l0.get(i).copied().unwrap_or(Word::EI);
            a.lane[1] = l1.get(i).copied().unwrap_or(Word::EI);
            c.feed(100_000 + i as u64 * TICK_G4_PS, &a, &QUIET);
        }
        assert_eq!(c.rule_ids().contains("U4L-D1"), bad, "{k} extra TS4: {:?}", c.violations());
    }
}

#[test]
fn d2_a_restart_early_in_the_run_without_any_anomaly_has_no_cause() {
    // a time of 0 means "no anomaly yet": a restart within 20 us of the start of the run is no more caused than one at 2 ms
    let mut c = chk(1000);
    let t_s = 10 * US;
    let n = 1000usize;
    let data = idle_words(n);
    for (i, w) in data.iter().enumerate() {
        let mut a = QUIET;
        a.lane[0] = *w;
        c.feed(t_s - (n - i) as u64 * TICK_G23_PS, &a, &QUIET);
    }
    feed0(&mut c, t_s, 0, &slos1_words());
    assert!(c.rule_ids().contains("U4L-D2"));
}

#[test]
fn r4_the_uncorrectable_block_is_followed_by_a_recovery_within_the_limit_without_an_elt_recovery() {
    // the tick path of U4L-R4: no ELT_Recovery arrives at all
    for (dt, bad) in [(T_RECOVERY_RX_ERR_MAX, false), (T_RECOVERY_RX_ERR_MAX + 1, true)] {
        let mut c = Checker::new(CheckCfg { tscale: 5, tol: 0, ..CheckCfg::default() });
        c.assume_gen(0, Gen::G4);
        c.assume_gen(1, Gen::G4);
        c.note_line_unc(0, 10 * MS);
        c.feed(10 * MS + dt, &QUIET, &QUIET);
        assert_eq!(c.rule_ids().contains("U4L-R4"), bad, "dt {dt}");
    }
}

#[test]
fn d3_a_disconnect_outside_training_is_not_early() {
    // no Training began (the time of its start is 0): a Disconnect early in the run has no tTrainingAbort to be measured against
    let mut c = chk(1000);
    c.disconnect_hook(0, 1000);
    assert!(!c.rule_ids().contains("U4L-D3"));
}
