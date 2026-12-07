// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DQ data eye (JESD79-4C §13.6 Table 171, §13.4 tDQSQ / tQH; `ddr4::eye`): the Rx mask around DQS + tDQS2DQ per bit, the
//! effect of the trained VrefDQ, TdIPW, the per-bit read window and the limits of the configuration. Every boundary is derived
//! from the PRISTINE mask (`Device::rx(true)`), so a wrong limit inside the checker disagrees with the test.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default)]

mod common;
use common::feat::*;
use common::*;
use ddr4::{Addr, Bits, Density, EyeCfg, Rule, Width};

fn wr0() -> Cmd {
    Cmd::Wr { bg: 0, ba: 0, col: 0, ap: false, bc4: Some(false) }
}

/// An opened bank on a device with the eye installed; `vref_off_x100` moves the board's Vcent_DQ away from the device's VrefDQ.
fn eye_h(grade: &str, tck: u32, slew: u32, offsets: &[(usize, i32)], vref_off_x100: i32) -> Harness {
    let mut h = Harness::with_features_at(Width::X8, Density::Gb8, grade, tck);
    h.init(&MrSetup::default());
    let mut e = EyeCfg::default();
    e.vcent_pct_x100 = (h.dev.effective_vref_pct_x100() as i32 + vref_off_x100) as u32;
    e.slew_mv_per_ns = slew;
    for &(b, o) in offsets {
        e.rx_offset_ps[b] = o;
    }
    h.dev.set_eye(e).unwrap();
    h.assert_clean();
    let a = h.tick(Cmd::Act { bg: 0, ba: 0, row: 1 });
    let t = h.dev.timings().core.trcd.nck as u64;
    h.until(a + t);
    h
}

fn ceil_div(a: i64, b: i64) -> i64 {
    -((-a).div_euclid(b))
}

/// The data of bit 0 for a transition of the wanted polarity at beats 0 -> 1 only: rising 0,1,1,1..; falling 1,0,0,0..
fn data(rising: bool) -> [u32; 8] {
    if rising { [0, 1, 1, 1, 1, 1, 1, 1] } else { [1, 0, 0, 0, 0, 0, 0, 0] }
}

/// The nominal time of the bit's transition between beat 0 and beat 1 relative to the DQS edge of beat 0 (hold side) and of
/// beat 1 (setup side), as the harness places it (the eye centre, tCK/4 before the next edge).
fn nominal(h: &Harness) -> (i64, i64) {
    let tck = h.tck as i64;
    (tck / 2 - tck / 4, -(tck / 4))
}

struct Out {
    rules: Vec<Rule>,
    mem: Vec<Bits>,
    n_tdivw: usize,
}

fn run(h: &mut Harness, rising: bool, skew: i64) -> Out {
    h.clear();
    h.write(wr0(), &data(rising), &WriteOpts { bit_skew: vec![(0, skew)], bit_skew_from: 1, ..WriteOpts::default() });
    h.des(40);
    let mem = h.dev.memory().backdoor_read(Addr { bg: 0, ba: 0, row: 1, col: 0 }, 8);
    let v = h.dev.violations();
    Out {
        rules: v.iter().map(|x| x.rule).collect(),
        mem,
        n_tdivw: v.iter().filter(|x| x.rule == Rule::TdIVW).count(),
    }
}

/// Hold side: the transition of bit 0 after the DQS edge of beat 0 at the first ps outside / the last ps inside the mask.
fn hold_pair(grade: &str, tck: u32, slew: u32, off: i32, rising: bool, vref_off: i32) {
    let h0 = eye_h(grade, tck, slew, &[(0, off)], vref_off);
    let rx = h0.dev.rx(true).unwrap();
    let (_, hi) = rx.bad_k_fs(off as i64 * 1000, rising);
    let k_ok = ceil_div(hi, 1000);
    let (nom_h, _) = nominal(&h0);
    // at the limit (first ps outside): clean, beat 1 of bit 0 is the written value
    let mut p = eye_h(grade, tck, slew, &[(0, off)], vref_off);
    let o = run(&mut p, rising, k_ok - nom_h);
    assert!(o.rules.is_empty(), "{grade} slew {slew} off {off} rising {rising}: at the limit k = {k_ok} ps (hi {hi} fs): {:?}", o.rules);
    for i in 0..8 {
        assert_eq!(o.mem[i], Bits::known(data(rising)[i]), "beat {i}");
    }
    // one ps inside: TdIVW, and exactly that bit of the beat after the transition (beat 0 holds the old value) is unknown
    let mut n = eye_h(grade, tck, slew, &[(0, off)], vref_off);
    let o = run(&mut n, rising, k_ok - 1 - nom_h);
    assert_eq!(o.rules.iter().copied().collect::<std::collections::BTreeSet<_>>(), [Rule::TdIVW].into(), "{grade} slew {slew}: {:?}", o.rules);
    assert_eq!(o.n_tdivw, 1);
    assert_eq!(o.mem[0], Bits { val: 0, unk: 1 }, "bit 0 of beat 0: the transition after its DQS edge is inside its mask");
    assert_eq!(o.mem[1], Bits::known(data(rising)[1]), "beat 1 is captured later and is clean");
}

/// Setup side: the transition of bit 0 before the DQS edge of beat 1.
fn setup_pair(grade: &str, tck: u32, slew: u32, off: i32, rising: bool, vref_off: i32) {
    let h0 = eye_h(grade, tck, slew, &[(0, off)], vref_off);
    let rx = h0.dev.rx(true).unwrap();
    let (lo, _) = rx.bad_k_fs(off as i64 * 1000, rising);
    let k_ok = lo.div_euclid(1000);
    let (_, nom_s) = nominal(&h0);
    let mut p = eye_h(grade, tck, slew, &[(0, off)], vref_off);
    let o = run(&mut p, rising, k_ok - nom_s);
    assert!(o.rules.is_empty(), "{grade} slew {slew} off {off} rising {rising}: at the limit k = {k_ok} ps (lo {lo} fs): {:?}", o.rules);
    let mut n = eye_h(grade, tck, slew, &[(0, off)], vref_off);
    let o = run(&mut n, rising, k_ok + 1 - nom_s);
    assert_eq!(o.rules.iter().copied().collect::<std::collections::BTreeSet<_>>(), [Rule::TdIVW].into(), "{grade} slew {slew}: {:?}", o.rules);
    assert_eq!(o.n_tdivw, 1);
    assert_eq!(o.mem[1], Bits { val: 0, unk: 1 }, "the beat captured at the edge the transition is too close to");
    assert_eq!(o.mem[0], Bits::known(data(rising)[0]));
}

#[test]
fn rx_mask_hold_side_at_the_limit_and_one_ps_inside() {
    // two slews per grade move the boundary's fraction of a ps across the lattice (a +-1 ps error of the mask width is seen by one of them)
    for (grade, tck) in [("DDR4-2400R", 833u32), ("DDR4-3200AA", 625)] {
        for slew in [0u32, 1300, 1700] {
            for rising in [true, false] {
                hold_pair(grade, tck, slew, 0, rising, 0);
            }
        }
    }
}

#[test]
fn rx_mask_setup_side_at_the_limit_and_one_ps_inside() {
    for (grade, tck) in [("DDR4-2400R", 833u32), ("DDR4-3200AA", 625)] {
        for slew in [0u32, 1300, 1700] {
            for rising in [true, false] {
                setup_pair(grade, tck, slew, 0, rising, 0);
            }
        }
    }
}

#[test]
fn rx_mask_follows_the_per_bit_offset() {
    // a bit whose receiver sits 30 ps late (+) / early (-) of its strobe edge: both sides of its mask move with it
    for off in [30, -30, -50, 65, -65] {
        for rising in [true, false] {
            // (at -65 ps the hold boundary is 27 ps after the edge: the preceding pulse would be 235 ps < TdIPW (0.58 UI = 241.6 ps), a
            // TdIPW violation of its own, so that side is not probed there)
            if off != -65 {
                hold_pair("DDR4-2400R", 833, 1300, off, rising, 0);
            }
            setup_pair("DDR4-2400R", 833, 1300, off, rising, 0);
        }
    }
}

#[test]
fn a_wrong_vrefdq_moves_rising_and_falling_edges_apart() {
    let h = eye_h("DDR4-2400R", 833, 1300, &[], 0);
    let r0 = h.dev.rx(true).unwrap();
    assert_eq!(r0.shift_fs, 0);
    // the board's centre 2.60 % (4 codes) below / above the device's VrefDQ
    for vo in [260, -260] {
        let h = eye_h("DDR4-2400R", 833, 1300, &[], vo);
        let r = h.dev.rx(true).unwrap();
        // Vref - Vcent = -vo: vo > 0 means Vcent above Vref, falling edges cross Vref later
        assert_eq!(r.shift_fs, -(vo as i64 * 120_000 / 1300), "{r:?}");
        let (_, hi_r) = r.bad_k_fs(0, true);
        let (_, hi_f) = r.bad_k_fs(0, false);
        assert_eq!(hi_r - hi_f, 2 * -r.shift_fs, "rising and falling hold-side boundaries differ by 2 x shift");
        // each polarity at its own boundary
        for rising in [true, false] {
            hold_pair("DDR4-2400R", 833, 1300, 0, rising, vo);
            setup_pair("DDR4-2400R", 833, 1300, 0, rising, vo);
        }
    }
}

#[test]
fn the_trained_vrefdq_value_centres_the_eye() {
    // the effective VrefDQ comes from MR6: before training the device sits at the MR6 value; a trained value equal to the board's Vcent_DQ has no shift
    let mut h = Harness::with_features_at(Width::X8, Density::Gb8, "DDR4-2400R", 833);
    h.init(&MrSetup::default());
    let mut e = EyeCfg::default();
    e.slew_mv_per_ns = 1300;
    h.dev.set_eye(e).unwrap();
    let before = h.dev.effective_vref_pct_x100();
    let rx0 = h.dev.rx(true).unwrap();
    assert!(rx0.shift_fs < 0, "MR6 default 60 % is below the board's 70.40 %: {rx0:?}");
    // VrefDQ training mode: enter (range 1), set code 16 = 70.40 %, wait Vref_time, exit
    let base = h.dev.mode_registers().op[6] & !0xff;
    let n = 150_000u64.div_ceil(h.tck) + 2;
    let c = h.tick_ex(Cmd::Mrs { mr: 6, op: base | 1 << 7 }, Ex::default());
    h.until_x(c + n);
    let c = h.tick_ex(Cmd::Mrs { mr: 6, op: base | 1 << 7 | 16 }, Ex::default());
    h.until_x(c + n);
    h.tick_ex(Cmd::Mrs { mr: 6, op: base }, Ex::default());
    h.until_x(c + 3 * n);
    assert_ne!(h.dev.effective_vref_pct_x100(), before);
    assert_eq!(h.dev.effective_vref_pct_x100(), 7040);
    assert_eq!(h.dev.rx(true).unwrap().shift_fs, 0);
}

#[test]
fn a_transition_at_the_strobe_edge_is_inside_the_mask_of_every_offset_within_the_limit() {
    // the zero-width rule (DQ changes exactly at its DQS edge) is the degenerate case of the mask
    let mut h = eye_h("DDR4-2400R", 833, 0, &[(0, 20)], 0);
    h.write(wr0(), &D8, &WriteOpts { dq_at_edge: Some(3), ..WriteOpts::default() });
    h.des(40);
    // the next transition of DQ0 then follows 0.5 UI later: narrower than TdIPW (0.58 UI) as well
    assert_eq!(h.rules().into_iter().collect::<Vec<_>>(), vec![Rule::TdIVW, Rule::TdIPW]);
}

const D8: [u32; 8] = [1, 2, 3, 4, 5, 6, 7, 8];

#[test]
fn a_clean_write_through_the_eye_stores_the_data() {
    let mut h = eye_h("DDR4-3200AA", 625, 0, &[(1, 12), (2, -9), (5, 25)], 0);
    h.write(wr0(), &D8, &WriteOpts::default());
    h.des(40);
    h.assert_clean();
    let m = h.dev.memory().backdoor_read(Addr { bg: 0, ba: 0, row: 1, col: 0 }, 8);
    for i in 0..8 {
        assert_eq!(m[i], Bits::known(D8[i]));
    }
}

#[test]
fn tdipw_a_pulse_narrower_than_the_input_pulse_width_is_reported() {
    let mut h = eye_h("DDR4-2400R", 833, 0, &[], 0);
    let rx = h.dev.rx(true).unwrap();
    let w = rx.min_pulse_fs / 1000; // ps (floor)
    assert!(w > 100);
    let mut t = h.t + 20_000;
    for (dt, v) in [(0u64, 1u32), (w as u64 + 1, 0), (2000, 1), (w as u64, 0)] {
        t += dt;
        let mut p = h.pins;
        p.dq = Bits::new(v, 0);
        h.dev.eval(t, &p);
        h.pins = p;
    }
    // pulses: w + 1 ps wide (fine), 2000 (fine), w ps: the width is TdIPW rounded down to a ps: exactly at the limit when w * 1000 == min_pulse_fs
    let n = h.dev.violations().iter().filter(|v| v.rule == Rule::TdIPW).count();
    let at_limit_ok = (w * 1000 == rx.min_pulse_fs) as usize;
    assert_eq!(n, 1 - at_limit_ok, "{}", h.fmt_viol());
    // one ps narrower than TdIPW: reported
    let mut h2 = eye_h("DDR4-2400R", 833, 0, &[], 0);
    let wn = ceil_div(rx.min_pulse_fs, 1000) - 1;
    let mut t = h2.t + 20_000;
    for (dt, v) in [(0u64, 1u32), (wn as u64, 0)] {
        t += dt;
        let mut p = h2.pins;
        p.dq = Bits::new(v, 0);
        h2.dev.eval(t, &p);
        h2.pins = p;
    }
    let v = h2.dev.violations();
    assert!(v.iter().any(|x| x.rule == Rule::TdIPW), "{}", h2.fmt_viol());
    // a pulse of exactly ceil(TdIPW): clean
    let mut h3 = eye_h("DDR4-2400R", 833, 0, &[], 0);
    let wp = ceil_div(rx.min_pulse_fs, 1000);
    let mut t = h3.t + 20_000;
    for (dt, v) in [(0u64, 1u32), (wp as u64, 0)] {
        t += dt;
        let mut p = h3.pins;
        p.dq = Bits::new(v, 0);
        h3.dev.eval(t, &p);
        h3.pins = p;
    }
    assert!(!h3.dev.violations().iter().any(|x| x.rule == Rule::TdIPW), "{}", h3.fmt_viol());
}

#[test]
fn tdqs2dq_and_tdq2dq_limits_of_the_configuration() {
    for (grade, tck, d2d_max, dq2dq_max) in [
        ("DDR4-2400R", 833u32, 0.17f64, None),
        ("DDR4-2666V", 750, 0.19, Some(0.105f64)),
        ("DDR4-3200AA", 625, 0.22, Some(0.125)),
    ] {
        let h = Harness::with_features_at(Width::X8, Density::Gb8, grade, tck);
        let mut dev = h.dev.clone();
        let ui = tck as f64 / 2.0;
        // the largest whole ps within tDQS2DQ(max), and one more
        let lim = (d2d_max * ui).floor() as i32;
        // (all bits at the same offset: the spread of the word stays legal for the at-limit checks)
        let mut e = EyeCfg::default();
        e.rx_offset_ps[..8].fill(lim);
        assert!(dev.set_eye(e).is_ok(), "{grade} +{lim}");
        let mut e = EyeCfg::default();
        e.rx_offset_ps[..8].fill(-lim);
        assert!(dev.set_eye(e).is_ok(), "{grade} -{lim}");
        let mut e = EyeCfg::default();
        e.rx_offset_ps[2] = -(lim + 1);
        let r = dev.set_eye(e);
        assert!(r.is_err() && r.unwrap_err().contains("tDQS2DQ"), "{grade}: -{} ps is beyond tDQS2DQ", lim + 1);
        let mut e = EyeCfg::default();
        e.rx_offset_ps[4] = lim + 1;
        let r = dev.set_eye(e);
        assert!(r.is_err() && r.unwrap_err().contains("tDQS2DQ"), "{grade}: +{} ps is beyond tDQS2DQ", lim + 1);
        if let Some(m) = dq2dq_max {
            let s = (m * ui).floor() as i32;
            let mut e = EyeCfg::default();
            e.rx_offset_ps[0] = -s / 2 - s % 2;
            e.rx_offset_ps[1] = s / 2;
            assert!(dev.set_eye(e.clone()).is_ok(), "{grade}: spread {s}");
            e.rx_offset_ps[1] += 1;
            let r = dev.set_eye(e);
            assert!(r.is_err() && r.unwrap_err().contains("tDQ2DQ"), "{grade}: spread {} is beyond tDQ2DQ", s + 1);
        } else {
            // "tbd" in Table 171 up to DDR4-2400: no limit to check
            let mut e = EyeCfg::default();
            e.rx_offset_ps[0] = 70;
            e.rx_offset_ps[1] = -70;
            assert!(dev.set_eye(e).is_ok());
        }
    }
}

#[test]
fn tdqsq_and_tqh_limits_of_the_read_skews() {
    // DDR4-2400: tDQSQ <= 0.17 UI = 70.805 ps, tQH >= 0.74 UI = 308.21 ps
    let h = Harness::with_features_at(Width::X8, Density::Gb8, "DDR4-2400R", 833);
    let mut dev = h.dev.clone();
    let mut e = EyeCfg::default();
    e.rd_late_ps[2] = 70;
    e.rd_hold_ps[2] = 309;
    assert!(dev.set_eye(e.clone()).is_ok());
    e.rd_late_ps[2] = 71;
    assert!(dev.set_eye(e.clone()).unwrap_err().contains("tDQSQ"));
    e.rd_late_ps[2] = 70;
    e.rd_hold_ps[2] = 308;
    assert!(dev.set_eye(e).unwrap_err().contains("tQH"));
}

#[test]
fn read_window_of_a_bit_is_valid_between_late_and_hold() {
    let mut e = EyeCfg::default();
    e.rd_late_ps[0] = 40;
    e.rd_hold_ps[0] = 300;
    let ui = 416;
    for age in [40, 41, 300] {
        assert!(e.read_bit_valid(0, age, ui), "{age}");
        assert!(e.read_bit_valid(0, age + ui, ui), "{age} one beat later");
    }
    for age in [0, 39, 301, 415] {
        assert!(!e.read_bit_valid(0, age, ui), "{age}");
    }
    // a bit without a configured hold is always valid
    assert!(e.read_bit_valid(1, 100, ui) && e.read_bit_valid(1, 350, ui));
    let (v, u) = e.read_byte(0, 0xff, 0, 350, ui);
    assert_eq!((v, u), (0xfe, 0x01));
}
