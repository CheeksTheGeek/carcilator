// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_si_eq.c` (Phase-C/D SI equalizer KAT, gate C/D): same vectors, same expected values.
#![allow(clippy::needless_range_loop)]
use pcievhost::si::codec_si::*;
use pcievhost::si::eq::*;

const NODE: usize = 0;
const SPUI: i32 = SI_DEFAULT_SAMPLES_PER_UI;

/// Channel loss (dB @ Nyquist) at which Phase B measures a CLOSED eye.
const LOSS_CLOSED: f64 = 12.0;

// The headline channel-matched EQ.
const FFE_CM1: f64 = -0.15;
const FFE_C0: f64 = 1.00;
const FFE_CP1: f64 = 0.00;
const DFE_TAP0: f64 = 0.10;

const WARMUP: usize = 600;
const MEASURE: usize = 5000;

/// 16-bit maximal LFSR -> a data byte 0..255 (same generator as the Phase-B KAT).
fn prbs_next(st: &mut u32) -> u32 {
    let mut s = *st;
    for _ in 0..8 {
        let bit = (s ^ (s >> 2) ^ (s >> 3) ^ (s >> 5)) & 1;
        s = (s >> 1) | (bit << 15);
    }
    *st = s;
    s & 0xff
}

fn configure_loss(sn: &mut SiNodeState, loss_db: f64) {
    let p = SiParams {
        samples_per_ui: SPUI,
        levels: SI_DEFAULT_LEVELS,
        rng_seed: 0,
        ch_loss_nyquist_db: loss_db,
        noise_rms_v: 0.0,
        rj_rms_ui: 0.0,
        dj_pk_ui: 0.0,
    };
    si_configure(sn, Some(&p));
}

/// Warm up the channel + EQ history, reset the eye, then measure over a fresh, fixed PRBS run on the given lane. The caller
/// installs any EQ AFTER `configure_loss` (`si_configure` resets the per-lane EQ to identity).
fn measure_eye(sn: &mut SiNodeState, lane: usize) -> f64 {
    let mut st = 0xACE1u32;
    for _ in 0..WARMUP {
        let b = prbs_next(&mut st);
        let _ = si_process_symbol_tx(sn, b, lane);
    }
    si_eye_reset(sn, lane);
    st = 0x1234;
    for _ in 0..MEASURE {
        let b = prbs_next(&mut st);
        let _ = si_process_symbol_tx(sn, b, lane);
    }
    si_get_eye(sn, lane).0
}

/// Test 1: the closed eye REOPENS with TX-FFE + RX-DFE (the headline result).
#[test]
fn test1_eye_reopens() {
    let mut sn = SiNodeState::new(NODE);
    let lane = 0;

    // (a) No EQ: a closed eye at the chosen loss.
    configure_loss(&mut sn, LOSS_CLOSED);
    let h_closed = measure_eye(&mut sn, lane);

    // (b) With TX-FFE (pre-cursor) + RX-DFE (post-cursor): reopened.
    configure_loss(&mut sn, LOSS_CLOSED);
    si_tx_ffe_set_coeffs(&mut sn.eq, lane, FFE_CM1, FFE_C0, FFE_CP1);
    let dfe = [DFE_TAP0, 0.0, 0.0, 0.0];
    si_dfe_set_taps(&mut sn.eq, lane, 1, Some(&dfe));
    let h_open = measure_eye(&mut sn, lane);

    println!("    channel loss {LOSS_CLOSED:.1} dB @ Nyquist:");
    println!("       eye height  NO EQ  (closed)   = {h_closed:+0.5} V");
    println!("       eye height  FFE+DFE (reopened)= {h_open:+0.5} V");
    println!("       reopening   delta             = {:+0.5} V", h_open - h_closed);

    assert!(h_closed <= 0.0, "expected a CLOSED eye (height <= 0) at {LOSS_CLOSED:.1} dB, got {h_closed:+0.5}");
    assert!(h_open > 0.05, "EQ failed to reopen the eye clearly (height {h_open:+0.5} <= 0.05)");
    assert!((h_open - h_closed) > 0.10, "reopening delta {:+0.5} too small (<= 0.10)", h_open - h_closed);
}

/// Test 2: with the TX-FFE pre-cursor fixed, sweeping the DFE post-cursor tap gives an interior peak (rise, peak, fall).
#[test]
fn test2_coeff_monotonic() {
    let mut sn = SiNodeState::new(NODE);
    let lane = 0;

    let taps = [0.00, 0.025, 0.05, 0.075, 0.10, 0.125, 0.15, 0.20, 0.25];
    let n = taps.len();
    let mut height = [0.0f64; 9];

    println!("    RX-DFE post-cursor tap sweep (TX-FFE c_m1 = {FFE_CM1:.2} fixed):");
    println!("       {:<12} {:<12}", "dfe tap", "height(V)");
    for i in 0..n {
        configure_loss(&mut sn, LOSS_CLOSED);
        si_tx_ffe_set_coeffs(&mut sn.eq, lane, FFE_CM1, FFE_C0, FFE_CP1);
        let d = [taps[i], 0.0, 0.0, 0.0];
        si_dfe_set_taps(&mut sn.eq, lane, 1, Some(&d));
        height[i] = measure_eye(&mut sn, lane);
        println!("       {:<12.3} {:+0.5}", taps[i], height[i]);
    }

    // Find the argmax.
    let mut imax = 0;
    let mut hmax = height[0];
    for i in 1..n {
        if height[i] > hmax {
            hmax = height[i];
            imax = i;
        }
    }

    // (a) interior maximum.
    assert!(imax > 0 && imax < n - 1, "peak is at an endpoint (i={imax}) -- not an interior optimum");
    // (b) rising up to the peak.
    for i in 1..=imax {
        assert!(height[i] > height[i - 1], "not rising before peak at tap {:.3} ({:+0.5} <= {:+0.5})", taps[i], height[i], height[i - 1]);
    }
    // (c) falling after the peak.
    for i in imax + 1..n {
        assert!(height[i] < height[i - 1], "not falling after peak at tap {:.3} ({:+0.5} >= {:+0.5})", taps[i], height[i], height[i - 1]);
    }
    // (d) the peak is a genuine reopen (positive) and beats the no-tap setting.
    assert!(hmax > 0.05 && hmax > height[0], "peak height {hmax:+0.5} not a clear interior reopen");

    println!("    -> best at dfe tap {:.3}, height {hmax:+0.5} (channel-matched)", taps[imax]);
}

/// Test 3: the identity EQ is bit-for-bit the no-EQ datapath, the activity predicates report inactive, loss 0 stays exact,
/// and the CTLE is a real HF peaking block.
#[test]
fn test3_identity_and_ctle() {
    let mut sn = SiNodeState::new(NODE);
    let lane = 3;

    // (a) reference run: configure loss, NEVER touch the EQ.
    configure_loss(&mut sn, LOSS_CLOSED);
    let mut reference = vec![0u32; MEASURE];
    {
        let mut st = 0xACE1u32;
        for _ in 0..WARMUP {
            let b = prbs_next(&mut st);
            let _ = si_process_symbol_tx(&mut sn, b, lane);
        }
        st = 0x1234;
        for r in reference.iter_mut() {
            let b = prbs_next(&mut st);
            *r = si_process_symbol_tx(&mut sn, b, lane);
        }
    }
    let (href, wref) = si_get_eye(&sn, lane);

    // identity-EQ run: configure loss, install identity coefficients explicitly.
    configure_loss(&mut sn, LOSS_CLOSED);
    si_tx_ffe_set_coeffs(&mut sn.eq, lane, 0.0, 1.0, 0.0);
    si_ctle_set_peaking(&mut sn.eq, lane, 0.0);
    let ztaps = [0.0f64; SI_DFE_TAPS];
    si_dfe_set_taps(&mut sn.eq, lane, 0, Some(&ztaps));

    assert!(
        !(si_tx_ffe_active(&sn.eq, lane) || si_ctle_active(&sn.eq, lane) || si_dfe_active(&sn.eq, lane)),
        "identity EQ reported ACTIVE"
    );

    {
        let mut st = 0xACE1u32;
        for _ in 0..WARMUP {
            let b = prbs_next(&mut st);
            let _ = si_process_symbol_tx(&mut sn, b, lane);
        }
        st = 0x1234;
        for (i, r) in reference.iter().enumerate() {
            let b = prbs_next(&mut st);
            let got = si_process_symbol_tx(&mut sn, b, lane);
            assert_eq!(got, *r, "identity EQ changed symbol {i}");
        }
    }
    let (hid, wid) = si_get_eye(&sn, lane);
    assert!(hid == href && wid == wref, "identity EQ changed the eye: h {hid:.17} vs {href:.17}, w {wid:.17} vs {wref:.17}");

    // (c) loss-0 round-trip stays bit-exact with identity EQ installed.
    configure_loss(&mut sn, 0.0);
    si_tx_ffe_set_coeffs(&mut sn.eq, lane, 0.0, 1.0, 0.0);
    si_ctle_set_peaking(&mut sn.eq, lane, 0.0);
    si_dfe_set_taps(&mut sn.eq, lane, 0, Some(&ztaps));
    for b in 0..=0xffu32 {
        assert_eq!(si_process_symbol_tx(&mut sn, b, lane), b, "loss-0 identity-EQ round-trip not exact at byte {b}");
    }

    // (d) CTLE transfer function: identity at 0 dB, HF peaking at +6 dB.
    si_ctle_set_peaking(&mut sn.eq, lane, 0.0);
    let g0_dc = si_ctle_gain(&sn.eq, lane, 0.0);
    let g0_nyq = si_ctle_gain(&sn.eq, lane, 0.5);
    assert!((g0_dc - 1.0).abs() <= 1e-9 && (g0_nyq - 1.0).abs() <= 1e-9, "CTLE 0 dB not unity: |H|@DC {g0_dc:.6} |H|@Nyq {g0_nyq:.6}");
    si_ctle_set_peaking(&mut sn.eq, lane, 6.0);
    let g6_dc = si_ctle_gain(&sn.eq, lane, 0.0);
    let g6_nyq = si_ctle_gain(&sn.eq, lane, 0.5);
    println!("    CTLE +6 dB transfer: |H|@DC = {g6_dc:.4}, |H|@Nyquist = {g6_nyq:.4} (boost)");
    assert!((g6_dc - 1.0).abs() < 0.05, "CTLE +6 dB DC gain not ~1 ({g6_dc:.4})");
    assert!(g6_nyq > 1.3, "CTLE +6 dB Nyquist gain not boosting ({g6_nyq:.4})");
}

/// Test 4: per-lane EQ coefficients and history are independent.
#[test]
fn test4_lane_independence() {
    let mut sn = SiNodeState::new(NODE);
    let lane_a = 0;
    let lane_b = 5;

    // Per-lane coefficient banks are independent.
    configure_loss(&mut sn, LOSS_CLOSED);
    si_tx_ffe_set_coeffs(&mut sn.eq, lane_a, FFE_CM1, FFE_C0, FFE_CP1);
    let dfe_a = [DFE_TAP0, 0.0, 0.0, 0.0];
    si_dfe_set_taps(&mut sn.eq, lane_a, 1, Some(&dfe_a));
    // laneB left at identity.
    assert!(
        si_tx_ffe_active(&sn.eq, lane_a)
            && !si_tx_ffe_active(&sn.eq, lane_b)
            && si_dfe_active(&sn.eq, lane_a)
            && !si_dfe_active(&sn.eq, lane_b),
        "per-lane EQ banks leaked"
    );

    // Pass A: laneB alone (identity EQ), measured.
    configure_loss(&mut sn, LOSS_CLOSED);
    let h_a = measure_eye(&mut sn, lane_b);

    // Pass B: identical laneB stream, with laneA simultaneously EQ'd and hammered with unrelated traffic on every step.
    configure_loss(&mut sn, LOSS_CLOSED);
    si_tx_ffe_set_coeffs(&mut sn.eq, lane_a, FFE_CM1, FFE_C0, FFE_CP1);
    si_dfe_set_taps(&mut sn.eq, lane_a, 1, Some(&dfe_a));
    {
        let mut s_b = 0xACE1u32;
        let mut s_a = 0xC0DEu32;
        for _ in 0..WARMUP {
            let b = prbs_next(&mut s_b);
            let _ = si_process_symbol_tx(&mut sn, b, lane_b);
            let a = prbs_next(&mut s_a);
            let _ = si_process_symbol_tx(&mut sn, a, lane_a);
        }
        si_eye_reset(&mut sn, lane_b);
        s_b = 0x1234;
        for _ in 0..MEASURE {
            let b = prbs_next(&mut s_b);
            let _ = si_process_symbol_tx(&mut sn, b, lane_b);
            let a = prbs_next(&mut s_a);
            let _ = si_process_symbol_tx(&mut sn, a, lane_a);
        }
    }
    let (h_b, _w_b) = si_get_eye(&sn, lane_b);

    assert!(h_a == h_b, "laneB eye changed by laneA EQ/traffic: {h_a:.12} vs {h_b:.12}");
    assert!(h_a != 0.0, "a real measurement, not a vacuous zero");
}

/// Test 5 (Phase D): `si_eq_optimize` converges the EQ to reopen a closed eye and is self-consistent with an independent
/// remeasure.
#[test]
fn test5_eq_optimize() {
    let mut sn = SiNodeState::new(NODE);
    let lane = 0;

    // No-EQ baseline at the closed-eye loss.
    configure_loss(&mut sn, LOSS_CLOSED);
    let h_closed = measure_eye(&mut sn, lane);

    // Run the optimizer (channel already configured by configure_loss).
    configure_loss(&mut sn, LOSS_CLOSED);
    let (h_opt, bcm1, bdfe) = si_eq_optimize(&mut sn, lane);

    // Independently remeasure with the optimizer's installed coefficients.
    let h_check = measure_eye(&mut sn, lane);

    println!("    SiEqOptimize @ {LOSS_CLOSED:.1} dB loss:");
    println!("       no-EQ eye (closed)        = {h_closed:+.5} V");
    println!("       optimized eye (reported)  = {h_opt:+.5} V  (c_m1={bcm1:.2}, dfe={bdfe:.3})");
    println!("       optimized eye (remeasured)= {h_check:+.5} V");

    let reopened = (h_opt > 0.0) && (h_opt > h_closed + 0.05);
    let consistent = (h_opt - h_check).abs() < 0.02;
    assert!(reopened && consistent, "reopened {reopened} consistent {consistent}");
}

/// Test 6 (Phase D remainder): `si_eq_converge` optimizes on an isolated scratch node and installs the winning coefficients
/// onto the live lane.
#[test]
fn test6_eq_converge() {
    let mut sn = SiNodeState::new(NODE);
    let lane = 0;

    configure_loss(&mut sn, LOSS_CLOSED);
    let h_closed = measure_eye(&mut sn, lane);

    configure_loss(&mut sn, LOSS_CLOSED);
    let h_conv = si_eq_converge(&mut sn, lane); // scratch-isolated convergence
    let h_live = measure_eye(&mut sn, lane); // live lane now carries the coeffs

    println!("    SiEqConverge @ {LOSS_CLOSED:.1} dB loss:");
    println!("       no-EQ eye (closed)        = {h_closed:+.5} V");
    println!("       converged (returned)      = {h_conv:+.5} V");
    println!("       live eye (remeasured)     = {h_live:+.5} V");

    let reopened = (h_live > 0.0) && (h_live > h_closed + 0.05);
    let consistent = (h_conv - h_live).abs() < 0.02; // converged coeffs landed live
    assert!(reopened && consistent, "reopened {reopened} consistent {consistent}");
}
