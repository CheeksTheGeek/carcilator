// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_si_stateye.c` (Movement II SI StatEye / jitter / CDR KAT): same vectors, same expected values.
//! StatEye: pulse-response PDF convolution; dual-Dirac jitter; 2nd-order PLL CDR. Self-consistent (model lossy line, not a
//! PCI-SIG reference).
#![allow(clippy::needless_range_loop)]
#![allow(clippy::neg_cmp_op_on_partial_ord)]
use pcievhost::si::codec_si::*;
use pcievhost::si::stateye::*;

const NODE: usize = 0;
const LANE: usize = 0;
const SPUI: i32 = 16;

fn report(name: &str, ok: bool) {
    println!("[{}] {}", if ok { "PASS" } else { "FAIL" }, name);
    assert!(ok, "{name}");
}

fn configure(sn: &mut SiNodeState, loss_db: f64, sigma: f64) {
    let p = SiParams {
        samples_per_ui: SPUI,
        levels: SI_DEFAULT_LEVELS,
        rng_seed: 0,
        ch_loss_nyquist_db: loss_db,
        noise_rms_v: sigma,
        rj_rms_ui: 0.0,
        dj_pk_ui: 0.0,
    };
    si_configure(sn, Some(&p));
}

/// Warm up + fold a clean steady-state Phase-B time-domain eye (cross-check).
fn measure_td_eye(sn: &mut SiNodeState, lane: usize) -> (f64, f64) {
    let mut st: u32 = 0x1234u32 ^ ((sn.node * 16 + lane) as u32);
    for _ in 0..400 {
        st ^= st << 13;
        st ^= st >> 17;
        st ^= st << 5;
        si_process_symbol_tx(sn, st & 0xff, lane);
    }
    si_eye_reset(sn, lane);
    for _ in 0..4000 {
        st ^= st << 13;
        st ^= st >> 17;
        st ^= st << 5;
        si_process_symbol_tx(sn, st & 0xff, lane);
    }
    si_get_eye(sn, lane)
}

/// Stream a PRBS-ish source and measure the Phase-E Monte-Carlo BER.
fn measure_ber(sn: &mut SiNodeState, lane: usize, nsym: i64) -> f64 {
    let mut st: u32 = 0xBEEF1234u32 ^ ((sn.node * 16 + lane) as u32);
    for _ in 0..200 {
        st ^= st << 13;
        st ^= st >> 17;
        st ^= st << 5;
        si_process_symbol_tx(sn, st & 0xff, lane);
    }
    si_ber_reset(sn, lane);
    for _ in 0..nsym {
        st ^= st << 13;
        st ^= st >> 17;
        st ^= st << 5;
        si_process_symbol_tx(sn, st & 0xff, lane);
    }
    si_get_ber(sn, lane).0
}

/// Test 1: StatEye agrees with the time-domain eye (geometry) and with the Monte-Carlo BER (statistics).
#[test]
fn test1_stateye_vs_timedomain() {
    let mut sn = SiNodeState::new(NODE);
    let mut ok = true;

    // 1a) Geometry: noise OFF so the time-domain eye is the deterministic worst-case ISI inner edge. The StatEye contour at a
    //     modest BER must converge to the same opening.
    let loss = [4.0, 8.0, 12.0];

    println!("    1a) StatEye geometry vs Phase-B time-domain eye (noise off, BER=1e-6):");
    println!("        {:<8} | {:<10} {:<10} | {:<10} {:<10}", "loss dB", "SE H (V)", "TD H (V)", "SE W (UI)", "TD W (UI)");
    for i in 0..loss.len() {
        configure(&mut sn, loss[i], 0.0);
        let (tdh, tdw) = measure_td_eye(&mut sn, LANE);

        configure(&mut sn, loss[i], 0.0);
        let mut se = SiStatEyeResult::default();
        si_stat_eye(&mut sn, LANE, 1.0e-6, false /*no EQ*/, Some(&mut se));

        println!("        {:<8.1} | {:<10.4} {:<10.4} | {:<10.3} {:<10.3}", loss[i], se.eye_height_ber, tdh, se.eye_width_ber, tdw);

        // Height: agree within 0.06 V (absolute) or 25% (relative), whichever is looser -- the StatEye sees the absolute
        // worst-case ISI while the finite PRBS only approaches it.
        let dh = (se.eye_height_ber - tdh).abs();
        let tolh = 0.06 + 0.25 * tdh.abs();
        if dh > tolh {
            println!("        -> height mismatch at {:.0} dB ({:.4} vs {:.4})", loss[i], se.eye_height_ber, tdh);
            ok = false;
        }

        // Width: agree within 0.15 UI.
        if (se.eye_width_ber - tdw).abs() > 0.15 {
            println!("        -> width mismatch at {:.0} dB ({:.3} vs {:.3})", loss[i], se.eye_width_ber, tdw);
            ok = false;
        }
    }

    // 1b) Statistics: noise ON. The StatEye-predicted BER at the slice point must agree with the Phase-E Monte-Carlo BER
    //     (same channel+noise).
    let bloss = [6.0, 8.0];
    let bsig = [0.13, 0.13];
    let nsym: i64 = 800000;

    println!("    1b) StatEye-predicted BER vs Phase-E Monte-Carlo BER:");
    println!("        {:<8} {:<8} | {:<14} {:<14} {:<8}", "loss dB", "sigma", "StatEye BER", "MonteCarlo BER", "ratio");
    for i in 0..bloss.len() {
        configure(&mut sn, bloss[i], bsig[i]);
        let mut se = SiStatEyeResult::default();
        si_stat_eye(&mut sn, LANE, 1.0e-6, false, Some(&mut se));
        let se_ber = se.ber_at_centre;

        configure(&mut sn, bloss[i], bsig[i]);
        let mc_ber = measure_ber(&mut sn, LANE, nsym);

        let ratio = if mc_ber > 0.0 && se_ber > 0.0 { se_ber / mc_ber } else { 0.0 };
        println!("        {:<8.1} {:<8.3} | {:<14.3e} {:<14.3e} {:<8.2}", bloss[i], bsig[i], se_ber, mc_ber, ratio);

        // Predicted and measured BER agree within ~3x (a statistical model vs a finite Monte-Carlo run; both must be in the
        // same decade-ish band).
        if !(mc_ber > 0.0 && se_ber > 0.0 && ratio > 0.33 && ratio < 3.0) {
            println!("        -> StatEye BER and MC BER disagree by > 3x");
            ok = false;
        }
    }

    report("Test 1: StatEye agrees with the time-domain eye and the Monte-Carlo BER", ok);
}

/// Test 2: BER contour widens at higher BER, narrows toward 1e-12; sane bathtub.
#[test]
fn test2_contour_monotonic() {
    let mut sn = SiNodeState::new(NODE);
    let mut ok = true;
    configure(&mut sn, 8.0, 0.05);

    let ber = [1.0e-3, 1.0e-6, 1.0e-9, 1.0e-12];
    let n = ber.len();
    let mut h = [0.0f64; 8];
    let mut w = [0.0f64; 8];
    let mut last = SiStatEyeResult::default();

    println!("    eye opening vs target BER (loss 8 dB, sigma 0.05 V):");
    println!("        {:<12} {:<12} {:<12}", "target BER", "height (V)", "width (UI)");
    for i in 0..n {
        let mut se = SiStatEyeResult::default();
        si_stat_eye(&mut sn, LANE, ber[i], false, Some(&mut se));
        h[i] = se.eye_height_ber;
        w[i] = se.eye_width_ber;
        last = se;
        println!("        {:<12.0e} {:<12.4} {:<12.3}", ber[i], h[i], w[i]);
    }

    // Height & width must shrink monotonically as the BER target tightens.
    for i in 1..n {
        if !(h[i] < h[i - 1] + 1e-9) {
            println!("        -> height not narrowing toward 1e-12 at {:.0e}", ber[i]);
            ok = false;
        }
        if !(w[i] < w[i - 1] + 1e-9) {
            println!("        -> width not narrowing toward 1e-12 at {:.0e}", ber[i]);
            ok = false;
        }
    }
    // At least one step must STRICTLY narrow (not a degenerate flat line).
    if !(h[n - 1] < h[0] - 1e-6) {
        println!("        -> contour did not narrow from 1e-3 to 1e-12");
        ok = false;
    }

    // Bathtub sanity: BER lowest near the eye centre, rising toward both UI edges (valley-shaped about centrePhase).
    let c = last.centre_phase as usize;
    let b_c = last.bathtub[c];
    let b_l = last.bathtub[1];
    let b_r = last.bathtub[(last.nphase - 2) as usize];
    println!("        bathtub: BER(edge L)={b_l:.3e}  BER(centre)={b_c:.3e}  BER(edge R)={b_r:.3e}");
    if !(b_c < b_l && b_c < b_r) {
        println!("        -> bathtub not valley-shaped about the eye centre");
        ok = false;
    }

    report("Test 2: BER contour widens at higher BER / narrows to 1e-12; sane bathtub", ok);
}

/// Test 3: jitter decomposition recovers the injected RJ sigma + DJ pk-pk.
#[test]
fn test3_jitter_decomp() {
    let mut ok = true;
    const N: usize = 4000000;
    let mut seq = vec![0.0f64; N];

    // (dj_pk, rj)
    let cases = [(0.05, 0.010), (0.08, 0.015), (0.03, 0.020)];

    println!("    dual-Dirac decomposition (Tj = DJ + 2*Q*RJ, Q={SI_SE_Q_TARGET:.4} @ 1e-12):");
    println!("        {:<22} | {:<22} | {:<12}", "injected (DJpp, RJ sig)", "recovered (DJpp, RJ sig)", "Tj@1e-12");
    for (i, &(dj_pk, rj)) in cases.iter().enumerate() {
        let inj_dj_pp = 2.0 * dj_pk; // sign alternates +/- dj_pk
        let inj_rj = rj;
        si_jitter_generate(dj_pk, inj_rj, N as i32, 0xC0FFEEu32.wrapping_add(i as u32), &mut seq);

        let mut jr = SiJitterResult::default();
        si_jitter_decompose(&seq, N as i32, 1.0e-12, Some(&mut jr));

        let tj_expect = inj_dj_pp + 2.0 * si_q_from_ber(1.0e-12) * inj_rj;
        println!(
            "        ({inj_dj_pp:.4}, {inj_rj:.4})      | ({:.4}, {:.4})      | {:.4} (exp {tj_expect:.4})",
            jr.dj_pk_pk_ui, jr.rj_sigma_ui, jr.tj_at_ber_ui
        );

        // RJ within 20%, DJ pk-pk within 0.02 UI absolute or 25%.
        if !((jr.rj_sigma_ui - inj_rj).abs() <= 0.20 * inj_rj + 1e-4) {
            println!("        -> RJ sigma not recovered ({:.4} vs {inj_rj:.4})", jr.rj_sigma_ui);
            ok = false;
        }
        let djtol = 0.02 + 0.25 * inj_dj_pp;
        if !((jr.dj_pk_pk_ui - inj_dj_pp).abs() <= djtol) {
            println!("        -> DJ pk-pk not recovered ({:.4} vs {inj_dj_pp:.4})", jr.dj_pk_pk_ui);
            ok = false;
        }
        // Tj matches the dual-Dirac closed form within 15%.
        if !((jr.tj_at_ber_ui - tj_expect).abs() <= 0.15 * tj_expect + 1e-3) {
            println!("        -> Tj@1e-12 off the dual-Dirac form ({:.4} vs {tj_expect:.4})", jr.tj_at_ber_ui);
            ok = false;
        }
    }

    report("Test 3: dual-Dirac decomposition recovers injected RJ/DJ; Tj=DJ+2*Q*RJ", ok);
}

/// Test 4: CDR jitter tolerance -- low freq tracked (pass), high freq fails.
#[test]
fn test4_cdr_jtol() {
    let mut ok = true;

    // 2nd-order PLL: loop natural freq 10 MHz, critically-ish damped.
    let cdr = SiCdrParams { fn_hz: 10.0e6, zeta: 0.707 };
    let f3db = si_cdr_3db_hz(&cdr);
    let budget = 0.30; // residual jitter budget (UI)
    let applied = 0.50; // applied sinusoidal jitter (UI) > budget

    println!("    2nd-order PLL CDR: fn={:.1} MHz, zeta={:.3}, -3dB BW={:.2} MHz", cdr.fn_hz / 1e6, cdr.zeta, f3db / 1e6);
    println!("    jitter transfer |H| (low-pass) and tolerance (budget={budget:.2} UI, applied={applied:.2} UI):");
    println!("        {:<12} {:<10} {:<10} {:<12} {:<8}", "freq", "|H| (LP)", "|E| (HP)", "residual UI", "verdict");

    let freq = [1.0e5, 1.0e6, 5.0e6, 2.0e7, 1.0e8, 5.0e8];
    for i in 0..freq.len() {
        let h = si_cdr_jitter_transfer(&cdr, freq[i]);
        let e = si_cdr_jitter_error(&cdr, freq[i]);
        let res = si_cdr_residual_ui(&cdr, freq[i], applied);
        let pass = si_cdr_jtol_pass(&cdr, freq[i], applied, budget);
        println!("        {:<12.2e} {:<10.4} {:<10.4} {:<12.4} {:<8}", freq[i], h, e, res, if pass { "PASS" } else { "FAIL" });
    }

    // Low-frequency (well within the loop BW) jitter must be tracked: |H| ~ 1, residual << budget, so it passes even at the
    // large applied amplitude.
    let f_low = 1.0e5; // 100 kHz, two decades below fn
    let h_low = si_cdr_jitter_transfer(&cdr, f_low);
    if !(h_low > 0.95) {
        println!("        -> low-freq jitter not tracked (|H|={h_low:.3})");
        ok = false;
    }
    if !si_cdr_jtol_pass(&cdr, f_low, applied, budget) {
        println!("        -> low-freq jitter should PASS the mask");
        ok = false;
    }

    // High-frequency (well beyond the loop BW) jitter is NOT tracked: |H| ~ 0, residual ~ applied > budget, so it fails the
    // mask.
    let f_high = 5.0e8; // 500 MHz, well above fn
    let h_high = si_cdr_jitter_transfer(&cdr, f_high);
    if !(h_high < 0.1) {
        println!("        -> high-freq jitter not rejected (|H|={h_high:.3})");
        ok = false;
    }
    if si_cdr_jtol_pass(&cdr, f_high, applied, budget) {
        println!("        -> high-freq jitter should FAIL the mask");
        ok = false;
    }

    // Jitter tolerance must fall monotonically from low to high frequency (huge tolerance at low f, ~budget at high f).
    let tol_low = si_cdr_jtol_ui(&cdr, f_low, budget);
    let tol_high = si_cdr_jtol_ui(&cdr, f_high, budget);
    println!("        JTOL(100kHz)={tol_low:.2} UI (tracked)  JTOL(500MHz)={tol_high:.3} UI (~budget)");
    // The tolerance is ~4 decades higher at low freq than at high freq (measured ratio ~1e4: 3000 UI vs ~0.3 UI). Require
    // >2000x -- a 5x margin below the real ratio, tight enough that a regression collapsing the low-freq tracking gain would
    // be caught.
    if !(tol_low > tol_high * 2000.0) {
        println!("        -> jitter-tolerance curve not high-at-low-freq (ratio {:.0})", tol_low / tol_high);
        ok = false;
    }

    report("Test 4: CDR tracks low-freq jitter (pass), rejects high-freq (fail mask)", ok);
}
