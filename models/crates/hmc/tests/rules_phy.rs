// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PH rules (physical layer, logical sub-block): negative, at-limit and picosecond-exact tests. The negative tests run the whole bench (host and cube transmitters through
//! `phy::Tx`, the checker judging the line bits with `beat_line`); the limits are driven at line level with hand-built beats.
mod common;
use common::*;
use hmc::chk::{C2H, H2C};
use hmc::phy::{self, LANES, LineChk, Orient, Tx, UIS, lane_bit, poly};
use hmc::pkt::{Flit, Rev};
use hmc::rules::Rule;

const UI: u64 = 80; // 640 ps beat / 8 unit intervals
const T0: u64 = 200 * CLK; // first beat of Sim::train

/// The scrambler output of one lane by the specified recurrence s[m] = s[m - tap] ^ s[m - n], from the first n output bits (the register's own bits).
fn reference_stream(rev: Rev, lane: usize, len: usize, tap_override: Option<u32>) -> Vec<bool> {
    let p = poly(rev);
    let tap = tap_override.unwrap_or(p.tap) as usize;
    let n = p.n as usize;
    let seed = phy::seed(rev, lane);
    let mut s: Vec<bool> = (0..n).map(|j| (seed >> j) & 1 != 0).collect();
    for m in n..len {
        let b = s[m - tap] ^ s[m - n];
        s.push(b);
    }
    s
}

fn run_sim(setup: impl FnOnce(&mut Sim)) -> Sim {
    let mut s = Sim::new(Rev::V2_1, 3, 60);
    setup(&mut s);
    s.train();
    s.run(1500);
    s
}

fn line_chk() -> LineChk {
    LineChk::new(Rev::V2_1, CLK)
}

// ---------------------------------------------------------------- the model itself
#[test]
fn lfsr_matches_the_polynomial_recurrence_and_the_seeds_differ() {
    for rev in [Rev::V2_1, Rev::V1_1] {
        let p = poly(rev);
        assert_eq!((p.n, p.tap), if rev == Rev::V2_1 { (31, 28) } else { (15, 14) });
        let mut seeds = vec![];
        for l in 0..LANES {
            let want = reference_stream(rev, l, 400, None);
            let mut r = phy::Lfsr::new(p, phy::seed(rev, l));
            let got: Vec<bool> = (0..400).map(|_| r.step()).collect();
            assert_eq!(got, want, "lane {l}");
            assert_ne!(phy::seed(rev, l), 0);
            seeds.push(phy::seed(rev, l));
        }
        seeds.sort_unstable();
        seeds.dedup();
        assert_eq!(seeds.len(), LANES, "a different seed on every lane");
    }
}

#[test]
fn serialization_follows_table_3() {
    // lane l carries FLIT bit u * 16 + l in unit interval u
    let f: Flit = 1u128 << 127 | 1 << 17 | 1;
    assert!(lane_bit(f, 15, 7) && lane_bit(f, 1, 1) && lane_bit(f, 0, 0));
    assert_eq!(phy::lane_byte(f, 15), 0x80);
    let mut b = [0u8; LANES];
    b[3] = 0xA5;
    assert_eq!(phy::lane_byte(phy::pack(&b), 3), 0xA5);
    assert_eq!(UIS * LANES, 128);
}

// ---------------------------------------------------------------- PH1
#[test]
fn ph1_negative_the_host_training_stream_uses_the_wrong_polynomial() {
    let s = run_sim(|s| s.host.phy.quirks.poly_tap = Some(27));
    assert_eq!(s.ids(), ["HMC-PH1"], "{}", s.dump());
}

#[test]
fn ph1_negative_the_cube_prbs_stream_uses_the_wrong_polynomial() {
    let s = run_sim(|s| s.cube.phy.quirks.poly_tap = Some(27));
    assert_eq!(s.ids(), ["HMC-PH1"], "{}", s.dump());
}

#[test]
fn ph1_at_limit_both_polynomials_and_polarity_inverted_lanes_are_clean() {
    for rev in [Rev::V2_1, Rev::V1_1] {
        let mut s = Sim::new(rev, 3, 60);
        s.train();
        s.run(1500);
        assert!(s.ids().is_empty(), "{rev:?}: {}", s.dump());
        assert!(s.chk.phy[H2C].trainings == 1 && s.chk.phy[C2H].trainings == 1);
    }
    let mut s = Sim::new(Rev::V2_1, 3, 60);
    s.host.phy.orient = Orient { reversed: false, invert: 0xA5A5 };
    s.cube.phy.orient = Orient { reversed: false, invert: 0x0001 };
    s.train();
    s.run(1500);
    assert!(s.ids().is_empty(), "{}", s.dump());
    assert_eq!(s.chk.phy[H2C].inverted_lanes, 8);
    assert_eq!(s.chk.phy[C2H].inverted_lanes, 1);
}

#[test]
fn ph1_ps_exact_the_first_unit_interval_where_the_stream_leaves_the_recurrence() {
    let mut tx = Tx::new(Rev::V2_1);
    tx.quirks.poly_tap = Some(27);
    let mut lc = line_chk();
    for i in 0..20u64 {
        let line = tx.beat(3, 0);
        lc.beat(T0 + i * CLK, 3, line, true);
    }
    assert_eq!(lc.findings.len(), 1, "{:?}", lc.findings);
    // the defective generator takes over the register at beat 5 (UI 40): its next 31 outputs are the register's own bits, from UI 71 on every new bit is s[m-27] ^ s[m-31]
    // instead of s[m-28] ^ s[m-31]; the first unit interval at which any lane's output differs from the specified one
    let first = (71..300)
        .find(|&m| {
            (0..LANES).any(|l| {
                let good = reference_stream(Rev::V2_1, l, 300, None);
                let mut bad: Vec<bool> = good[..71].to_vec();
                for k in 71..300 {
                    let b = bad[k - 27] ^ bad[k - 31];
                    bad.push(b);
                }
                bad[m] != good[m]
            })
        })
        .unwrap();
    assert_eq!(lc.findings[0].rule, Rule::PhyScramble);
    assert_eq!(lc.findings[0].t, T0 + first as u64 * UI);
}

// ---------------------------------------------------------------- PH2
#[test]
fn ph2_negative_two_lanes_are_seeded_alike() {
    let s = run_sim(|s| s.host.phy.quirks.same_seed = true);
    assert_eq!(s.ids(), ["HMC-PH2"], "{}", s.dump());
    let s = run_sim(|s| s.cube.phy.quirks.same_seed = true);
    assert_eq!(s.ids(), ["HMC-PH2"], "{}", s.dump());
}

#[test]
fn ph2_at_limit_sixteen_different_seeds_are_clean_in_both_revisions() {
    for rev in [Rev::V2_1, Rev::V1_1] {
        let mut tx = Tx::new(rev);
        let mut lc = LineChk::new(rev, CLK);
        for i in 0..8u64 {
            let line = tx.beat(3, 0);
            lc.beat(i * CLK, 3, line, true);
        }
        assert!(lc.findings.is_empty(), "{rev:?}: {:?}", lc.findings);
    }
}

#[test]
fn ph2_ps_exact_judged_when_every_lane_has_32_unit_intervals() {
    let mut tx = Tx::new(Rev::V2_1);
    tx.quirks.same_seed = true;
    let mut lc = line_chk();
    for i in 0..8u64 {
        let line = tx.beat(3, 0);
        lc.beat(T0 + i * CLK, 3, line, true);
    }
    let f: Vec<_> = lc.findings.iter().filter(|f| f.rule == Rule::PhySeeds).collect();
    assert_eq!(f.len(), 1);
    // the 32nd digit (n = 31 register bits + the one that fixes the polarity) is unit interval 31 of the stream
    assert_eq!(f[0].t, T0 + 31 * UI);
}

// ---------------------------------------------------------------- PH3
#[test]
fn ph3_negative_a_lane_with_a_zero_register_never_changes() {
    let s = run_sim(|s| s.host.phy.quirks.zero_lane = Some(7));
    assert_eq!(s.ids(), ["HMC-PH3"], "{}", s.dump());
    let s = run_sim(|s| s.cube.phy.quirks.zero_lane = Some(2));
    assert_eq!(s.ids(), ["HMC-PH3"], "{}", s.dump());
}

/// Beats in which lane 0 carries `run` identical digits starting at unit interval `start` of the first beat; every other lane alternates.
fn run_beats(run: usize, start: usize, total_beats: usize) -> Vec<Flit> {
    (0..total_beats)
        .map(|b| {
            let mut f: Flit = 0;
            for u in 0..UIS {
                let idx = b * UIS + u;
                for l in 0..LANES {
                    let bit = if l == 0 { if idx >= start && idx < start + run { true } else if idx + 1 == start || idx == start + run { false } else { idx.is_multiple_of(2) } } else { (idx + l).is_multiple_of(2) };
                    f |= (bit as Flit) << (u * LANES + l);
                }
            }
            f
        })
        .collect()
}

fn run_findings(run: usize, start: usize) -> Vec<(u64, String)> {
    let mut lc = line_chk();
    for (i, f) in run_beats(run, start, 40).iter().enumerate() {
        lc.beat(T0 + i as u64 * CLK, 3, *f, false);
    }
    lc.findings.iter().filter(|f| f.rule == Rule::PhyRunLength).map(|f| (f.t, f.msg.clone())).collect()
}

#[test]
fn ph3_at_limit_a_run_of_100_is_clean_and_101_is_not() {
    // the run is preceded by a 0 (idx 59 is odd -> 0) and followed by a digit that differs from it
    assert!(run_findings(100, 60).is_empty());
    assert_eq!(run_findings(101, 60).len(), 1);
    assert!(run_findings(99, 61).is_empty());
}

#[test]
fn ph3_ps_exact_the_101st_digit_is_the_violation() {
    let f = run_findings(101, 60);
    // the run starts at unit interval 60 of the stream: its 101st digit is unit interval 160
    assert_eq!(f[0].0, T0 + 160 * UI);
    let f = run_findings(120, 61);
    assert_eq!(f.len(), 1, "one report per run");
    assert_eq!(f[0].0, T0 + 161 * UI);
}

#[test]
fn ph3_at_limit_an_idle_gap_ends_the_run() {
    let mut lc = line_chk();
    let ones: Flit = u128::MAX;
    // 8 beats of ones = 64 digits, idle, 8 more: no run of 101 although 128 digits are 1
    for i in 0..8 {
        lc.beat(i * CLK, 3, ones, false);
    }
    lc.beat(8 * CLK, 0, 0, false);
    for i in 9..17 {
        lc.beat(i * CLK, 3, ones, false);
    }
    assert!(lc.findings.iter().all(|f| f.rule != Rule::PhyRunLength), "{:?}", lc.findings);
}

// ---------------------------------------------------------------- PH4
#[test]
fn ph4_negative_a_wrong_lane_field_and_a_skipped_sequence_value() {
    let s = run_sim(|s| s.host.phy.quirks.ts1_bad_field = true);
    assert_eq!(s.ids(), ["HMC-PH4"], "{}", s.dump());
    let s = run_sim(|s| s.cube.phy.quirks.ts1_seq_skip = true);
    assert_eq!(s.ids(), ["HMC-PH4"], "{}", s.dump());
}

#[test]
fn ph4_at_limit_the_sequence_wraps_and_the_hmc_options_hold_it_for_2_and_4_characters() {
    for hold in [1u32, 2, 4] {
        let mut s = Sim::new(Rev::V2_1, 3, 60);
        s.cube.phy.hold = hold;
        s.chk.cfg.ts1_hold[C2H] = hold;
        s.chk.phy[C2H].set_hold(hold);
        s.train();
        s.run(300);
        assert!(s.ids().is_empty(), "hold {hold}: {}", s.dump());
        assert!(s.chk.phy[C2H].ts1_chars >= 50);
    }
    // a transmitter that holds the sequence while the checker expects +1 is reported
    let mut s = Sim::new(Rev::V2_1, 3, 60);
    s.cube.phy.hold = 2;
    s.train();
    assert_eq!(s.ids(), ["HMC-PH4"], "{}", s.dump());
}

#[test]
fn ph4_ps_exact_reported_at_the_beat_that_carries_the_character() {
    let s = run_sim(|s| s.host.phy.quirks.ts1_bad_field = true);
    // the TS1 phase starts at beat 100 of Sim::train; the lane field is in the first beat of the first character
    assert_eq!(s.chk.violations[0].t, T0 + 100 * CLK);
    let s = run_sim(|s| s.cube.phy.quirks.ts1_seq_skip = true);
    // characters 0 .. 4 are fine, the 6th (index 5) carries the skipped value: its first beat is beat 10 of the TS1 phase (cube TS1 starts at beat 110)
    assert_eq!(s.chk.violations[0].t, T0 + (110 + 10) * CLK);
}

// ---------------------------------------------------------------- PH5
fn retrained(setup: impl FnOnce(&mut Sim)) -> Sim {
    let mut s = Sim::new(Rev::V2_1, 3, 60);
    setup(&mut s);
    s.train();
    s.retrain(20);
    s
}

#[test]
fn ph5_negative_the_lane_order_or_the_polarity_changes_at_a_retraining() {
    let s = retrained(|s| s.host.phy.quirks.flip_reversal_on_retrain = true);
    assert_eq!(s.ids(), ["HMC-PH5"], "{}", s.dump());
    let s = retrained(|s| s.cube.phy.quirks.flip_polarity_on_retrain = true);
    assert_eq!(s.ids(), ["HMC-PH5"], "{}", s.dump());
}

#[test]
fn ph5_at_limit_a_fixed_reversal_and_polarity_survive_retrainings_and_a_reset_may_change_them() {
    let s = retrained(|s| {
        s.host.phy.orient = Orient { reversed: true, invert: 0x8001 };
        s.cube.phy.orient = Orient { reversed: true, invert: 0x0F00 };
    });
    assert!(s.ids().is_empty(), "{}", s.dump());
    assert!(s.chk.phy[H2C].reversed && s.chk.phy[C2H].reversed);
    // and the traffic over such a board is read correctly
    let mut t = Sim::new(Rev::V2_1, 3, 60);
    t.host.phy.orient = Orient { reversed: true, invert: 0x8001 };
    t.cube.phy.orient = Orient { reversed: true, invert: 0x0F00 };
    t.train();
    t.run_until_done(4000);
    assert!(t.ids().is_empty(), "{}", t.dump());
    assert!(t.chk.stats.requests >= 50 && t.chk.stats.responses >= 30, "{:?}", t.chk.stats);
    assert_eq!((s.chk.phy[H2C].inverted_lanes, s.chk.phy[C2H].inverted_lanes), (2, 4));
    assert_eq!(s.chk.phy[H2C].trainings, 2);
    // a power-on reset starts again: the new orientation is accepted
    let mut s = retrained(|_| {});
    s.chk.pin(s.t(), hmc::chk::Pin::Rst, false);
    s.chk.pin(s.t() + 100_000, hmc::chk::Pin::Rst, true);
    s.host.phy.orient.reversed = true;
    s.c += 400;
    s.retrain(20);
    assert!(s.ids().is_empty(), "{}", s.dump());
}

#[test]
fn ph5_ps_exact_polarity_at_unit_interval_31_reversal_at_the_first_ts1_beat() {
    // the second training of Sim::retrain(20): idle for 20 clocks after the 240 beats of the first one
    let t2 = T0 + (240 + 20) * CLK;
    let s = retrained(|s| s.cube.phy.quirks.flip_polarity_on_retrain = true);
    assert_eq!(s.chk.violations[0].t, t2 + 31 * UI);
    let s = retrained(|s| s.host.phy.quirks.flip_reversal_on_retrain = true);
    assert_eq!(s.chk.violations[0].t, t2 + 100 * CLK);
}
