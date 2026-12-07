// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_si_com.c` (Phase-G SI Channel Operating Margin KAT, gate G): same vectors, same expected values.
//! SELF-CONSISTENT, not a PCI-SIG reference: the channel is the model's own synthetic lossy line.
#![allow(clippy::needless_range_loop)]
#![allow(clippy::neg_cmp_op_on_partial_ord)]
use pcievhost::libm;
use pcievhost::si::codec_si::*;
use pcievhost::si::com::*;

const NODE: usize = 0;
const LANE: usize = 0;
const SPUI: i32 = 16; // oversample factor (timing resolution)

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

/// Warm up + fold a clean steady-state Phase-B eye height (cross-check metric).
fn measure_eye_height(sn: &mut SiNodeState, lane: usize) -> f64 {
    let mut st: u32 = 0x1234u32 ^ ((sn.node * 16 + lane) as u32);
    for _ in 0..400 {
        st ^= st << 13;
        st ^= st >> 17;
        st ^= st << 5;
        si_process_symbol_tx(sn, st & 0xff, lane);
    }
    si_eye_reset(sn, lane);
    for _ in 0..2000 {
        st ^= st << 13;
        st ^= st >> 17;
        st ^= st << 5;
        si_process_symbol_tx(sn, st & 0xff, lane);
    }
    si_get_eye(sn, lane).0
}

/// Stream a PRBS-ish source and measure the Phase-E BER over `nsym` symbols.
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

/// Test 1: COM strictly decreases as channel loss rises (the loss -> COM table).
#[test]
fn test1_monotonic_vs_loss() {
    let mut sn = SiNodeState::new(NODE);
    let mut ok = true;
    let loss = [0.0, 2.0, 4.0, 6.0, 8.0, 10.0, 12.0, 14.0, 16.0];
    let n = loss.len();
    let sigma = 0.02; // fixed small noise floor
    let mut com = [0.0f64; 16];

    println!("    COM vs loss (self-consistent; noise sigma={sigma:.2} V, Q={SI_COM_Q_TARGET:.4} @BER=1e-12):");
    println!("       {:<8} {:<10} {:<12} {:<12} {:<10}", "loss dB", "A_s (V)", "sigma_ISI", "sigma_n", "COM dB");

    for i in 0..n {
        configure(&mut sn, loss[i], sigma);
        let mut r = SiComResult::default();
        com[i] = si_com_compute_ex(&mut sn, LANE, false /*no EQ*/, Some(&mut r));
        println!("       {:<8.1} {:<10.4} {:<12.4} {:<12.4} {:<+10.3}", loss[i], r.a_signal, r.sigma_isi, r.sigma_total, com[i]);
    }

    for i in 1..n {
        if !(com[i] < com[i - 1] - 1e-6) {
            println!("       -> COM not strictly decreasing at loss {:.0} dB ({:.3} >= {:.3})", loss[i], com[i], com[i - 1]);
            ok = false;
        }
    }

    report("Test 1: COM strictly decreases as channel loss at Nyquist increases", ok);
}

/// Test 2: the converged equalizer raises COM at lossy operating points.
#[test]
fn test2_eq_improves_com() {
    let mut sn = SiNodeState::new(NODE);
    let mut ok = true;
    let loss = [6.0, 10.0, 14.0];
    let sigma = 0.02;

    println!("    EQ improves COM (SiEqOptimize converges TX-FFE + DFE):");
    println!("       {:<8} {:<12} {:<12} {:<14}", "loss dB", "COM no-EQ", "COM +EQ", "won (cm1,dfe)");

    for i in 0..loss.len() {
        configure(&mut sn, loss[i], sigma);
        let c0 = si_com_compute(&mut sn, LANE, false /*no EQ*/);

        configure(&mut sn, loss[i], sigma);
        let mut r = SiComResult::default();
        let c1 = si_com_compute_ex(&mut sn, LANE, true /*apply EQ*/, Some(&mut r));

        println!("       {:<8.1} {:<+12.3} {:<+12.3} ({:.2}, {:.3})", loss[i], c0, c1, r.eq_cm1, r.eq_dfe);

        if !(c1 > c0 + 1e-6) {
            println!("       -> EQ did not improve COM at loss {:.0} dB ({:.3} -> {:.3})", loss[i], c0, c1);
            ok = false;
        }
    }

    report("Test 2: applying the converged equalizer increases COM at lossy points", ok);
}

/// Test 3: COM ranks consistently with the Phase-B eye and the Phase-E BER: higher COM => larger eye height => lower BER.
#[test]
fn test3_com_eye_ber_correlation() {
    let mut sn = SiNodeState::new(NODE);
    let mut ok = true;
    let loss = [5.0, 7.0, 9.0];
    let n = loss.len();
    let sigma = 0.12; // stress the eye so BER is measurable
    let nsym: i64 = 300000;
    let mut com = [0.0f64; 8];
    let mut eh = [0.0f64; 8];
    let mut ber = [0.0f64; 8];

    println!("    COM <-> eye <-> BER correlation (noise sigma={sigma:.2} V, {nsym} symbols):");
    println!("       {:<8} {:<12} {:<12} {:<12}", "loss dB", "COM dB", "eye H (V)", "Phase-E BER");

    for i in 0..n {
        configure(&mut sn, loss[i], sigma);
        com[i] = si_com_compute(&mut sn, LANE, false /*no EQ*/);

        configure(&mut sn, loss[i], sigma);
        eh[i] = measure_eye_height(&mut sn, LANE);

        configure(&mut sn, loss[i], sigma);
        ber[i] = measure_ber(&mut sn, LANE, nsym);

        println!("       {:<8.1} {:<+12.3} {:<+12.4} {:<12.3e}", loss[i], com[i], eh[i], ber[i]);
    }

    // Consistent ordering as loss rises: COM down, eye down, BER up (non-strict on BER, since the count can floor at 0 --
    // but here all three are distinct).
    for i in 1..n {
        if !(com[i] < com[i - 1] - 1e-6) {
            println!("       -> COM not decreasing at loss {:.0} dB", loss[i]);
            ok = false;
        }
        if !(eh[i] < eh[i - 1] - 1e-9) {
            println!("       -> eye height not decreasing at loss {:.0} dB", loss[i]);
            ok = false;
        }
        if !(ber[i] >= ber[i - 1] - 1e-12) {
            println!("       -> BER not non-decreasing at loss {:.0} dB", loss[i]);
            ok = false;
        }
    }
    // End-to-end: the highest-COM point has the largest eye and the lowest BER.
    if !(com[0] > com[n - 1] && eh[0] > eh[n - 1] && ber[0] < ber[n - 1]) {
        println!("       -> end-to-end COM/eye/BER ranking inconsistent");
        ok = false;
    }

    report("Test 3: higher COM => larger eye height => lower BER (consistent ranking)", ok);
}

/// Test 4: a (near-)ideal channel (loss 0) yields a large positive COM.
#[test]
fn test4_ideal_sanity() {
    let mut sn = SiNodeState::new(NODE);
    let mut ok = true;

    // (a) loss 0 with a tiny noise floor: ISI is zero, so COM = 20*log10(1 / (Q*sigma)) is large and positive.
    configure(&mut sn, 0.0, 1.0e-4);
    let mut r = SiComResult::default();
    let com = si_com_compute_ex(&mut sn, LANE, false, Some(&mut r));
    println!("    ideal channel (loss 0, noise 1e-4 V): A_s={:.4} sigma_ISI={:.2e} COM={:+.3} dB", r.a_signal, r.sigma_isi, com);
    if !(r.sigma_isi < 1e-9) {
        println!("       -> ideal channel has non-zero ISI");
        ok = false;
    }
    if !(com > 40.0) {
        println!("       -> ideal-channel COM not large positive ({com:.3} dB)");
        ok = false;
    }

    // (b) loss 0 with a KNOWN noise floor exercises the log COM path (not the sigmaTot==0 fast-path that just returns the
    //     SI_COM_IDEAL_DB constant). With zero ISI at loss 0 the interference is exactly the noise sigma and the main
    //     cursor is the full unit swing (A_s = 1.0), so the analytic COM is the hand-pinned known answer
    //     20*log10(1 / (Q*sigma)).
    let sigma_b = 1.0e-3;
    configure(&mut sn, 0.0, sigma_b);
    let mut r_n = SiComResult::default();
    let com_n = si_com_compute_ex(&mut sn, LANE, false, Some(&mut r_n));
    let com_n_ref = 20.0 * libm::log10(1.0 / (SI_COM_Q_TARGET * sigma_b)); // ~43.055 dB
    println!(
        "    loss 0, noise {sigma_b:.0e} V: A_s={:.4} sigma_ISI={:.2e} COM={:+.3} dB (analytic {:+.3})",
        r_n.a_signal, r_n.sigma_isi, com_n, com_n_ref
    );
    if !(r_n.sigma_isi < 1e-9) {
        println!("       -> loss-0 channel has non-zero ISI");
        ok = false;
    }
    if !((r_n.a_signal - 1.0).abs() < 1e-6) {
        println!("       -> loss-0 main cursor not unit swing ({:.4})", r_n.a_signal);
        ok = false;
    }
    if !((com_n - com_n_ref).abs() < 0.05) {
        println!("       -> COM off the analytic 20*log10(A_s/(Q*sigma)) reference ({com_n:.3} vs {com_n_ref:.3})");
        ok = false;
    }

    report("Test 4: a (near-)ideal channel yields a large positive COM", ok);
}
