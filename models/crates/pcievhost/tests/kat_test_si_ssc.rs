// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_si_ssc.c` (Phase-U SSC/SRIS KAT, Movement V gate U): same vectors, same expected values.
#![allow(clippy::neg_cmp_op_on_partial_ord)]
use pcievhost::si::ssc::*;
use pcievhost::si::stateye::SiCdrParams;

fn report(name: &str, ok: bool) {
    println!("[{}] {}", if ok { "PASS" } else { "FAIL" }, name);
    assert!(ok, "{name}");
}

#[test]
fn si_ssc_kat() {
    println!("=== Phase-U SSC/SRIS KAT (Movement V, Gate U) ===");

    let depth = SI_SSC_DEPTH_PCT; // 0.5 %
    let fm = SI_SSC_MOD_FREQ_HZ; // 31.5 kHz
    let baud = 32.0e9; // Gen6 PAM4 symbol rate
    let cdr = SiCdrParams { fn_hz: 2.0e6, zeta: 0.707 }; // 2 MHz natural freq, zeta 0.707

    // 1. triangular down-spread profile
    let d = depth / 100.0;
    let v0 = si_ssc_freq_deviation(depth, fm, 0.0);
    let vpk = si_ssc_freq_deviation(depth, fm, 0.5 / fm); // half period = peak
    let vqtr = si_ssc_freq_deviation(depth, fm, 0.25 / fm); // quarter = -d/2
    // numerical mean over one period
    let mut sum = 0.0;
    let n = 2000;
    for i in 0..n {
        sum += si_ssc_freq_deviation(depth, fm, (i as f64 + 0.5) / fm / n as f64);
    }
    let mean = sum / n as f64;
    let mut in_range = true;
    for i in 0..n {
        let x = si_ssc_freq_deviation(depth, fm, i as f64 / fm / n as f64);
        if x > 1e-12 || x < -d - 1e-12 {
            in_range = false;
        }
    }
    println!(
        "    profile: v(0)={:.4}%  v(peak)={:.4}%  v(qtr)={:.4}%  mean={:.4}% (d=-{depth:.2}%)",
        v0 * 100.0,
        vpk * 100.0,
        vqtr * 100.0,
        mean * 100.0
    );
    report(
        "Test 1: triangular down-spread 0..-depth, mean ~ -depth/2, within range",
        v0.abs() < 1e-9 && (vpk + d).abs() < 1e-9 && (vqtr + d / 2.0).abs() < 1e-3 && (mean + d / 2.0).abs() < 1e-3 && in_range,
    );

    // 2. CDR tracks the SSC at fm
    let untr = si_ssc_untracked_fraction(&cdr, fm);
    let amp = si_ssc_phase_amplitude_ui(depth, fm, baud);
    let res = si_ssc_residual_ui(&cdr, depth, fm, baud);
    println!("    @ fm={:.1} kHz: applied phase={amp:.1} UI, untracked |E|={untr:.4e}, residual={res:.4e} UI", fm / 1e3);
    // Known-answer: for a 2nd-order type-2 loop at x=fm/fn=31.5k/2M=0.01575, the untracked high-pass error is |E| = x^2 /
    // sqrt((1-x^2)^2 + (2*zeta*x)^2), which evaluates to 2.4806e-4 (hand-computed and pinned here as a literal, not
    // re-derived from the model).
    const EXPECT_E_FM: f64 = 2.4806e-4;
    report(
        "Test 2: the CDR tracks the SSC at fm (untracked |E(fm)| matches the pinned 2.4806e-4)",
        untr < 0.05 && (untr - EXPECT_E_FM).abs() < 1e-6,
    );

    // 3. untracked fraction grows with modulation frequency
    let untr_lo = si_ssc_untracked_fraction(&cdr, fm);
    let untr_hi = si_ssc_untracked_fraction(&cdr, 500.0e3);
    println!("    untracked |E|: {untr_lo:.4e} @ {:.1} kHz  ->  {untr_hi:.4e} @ 500 kHz", fm / 1e3);
    report("Test 3: the untracked fraction grows as the modulation frequency rises", untr_hi > untr_lo);

    // 4. SRIS static ppm offset absorbed (type-2 loop)
    let sris = si_sris_static_residual_ui(&cdr);
    println!("    SRIS static-offset residual = {sris:.3e} UI (type-2 loop -> ~0)");
    report("Test 4: a static ppm (DC) offset is absorbed with ~zero residual", sris < 1.0e-3);

    println!("SUMMARY: PASS (all 4 tests passed)");
}
