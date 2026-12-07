// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_si_ber.c` (Phase-E SI noise + jitter / BER KAT, gate E): same vectors, same expected values.
#![allow(clippy::needless_range_loop)]
use pcievhost::libm;
use pcievhost::si::codec_si::*;

const NODE: usize = 0;
const LANE: usize = 0;

/// Deterministic byte source (xorshift32).
fn byte_next(st: &mut u32) -> u32 {
    let mut x = *st;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *st = x;
    x & 0xff
}

/// Configure the SI core with explicit Phase-E impairment knobs.
fn configure(sn: &mut SiNodeState, spui: i32, loss_db: f64, noise_rms_v: f64, rj_rms_ui: f64, dj_pk_ui: f64) {
    let p = SiParams {
        samples_per_ui: spui,
        levels: SI_DEFAULT_LEVELS,
        rng_seed: 0,
        ch_loss_nyquist_db: loss_db,
        noise_rms_v,
        rj_rms_ui,
        dj_pk_ui,
    };
    si_configure(sn, Some(&p));
}

/// Drive `nsym` PRBS data symbols through the TX pipeline (after an optional warm-up), then read back `(ber, bits, errors)`.
fn run_ber(sn: &mut SiNodeState, lane: usize, nsym: i64, warmup: i32) -> (f64, i64, i64) {
    let mut st = 0x12345678u32 ^ (sn.node * 16 + lane) as u32;

    for _ in 0..warmup {
        let b = byte_next(&mut st);
        let _ = si_process_symbol_tx(sn, b, lane);
    }
    si_ber_reset(sn, lane);

    for _ in 0..nsym {
        let b = byte_next(&mut st);
        let _ = si_process_symbol_tx(sn, b, lane);
    }

    si_get_ber(sn, lane)
}

/// Ideal NRZ BER for a single-sided slicer at signal-to-noise ratio Q.
fn theory_ber(q: f64) -> f64 {
    0.5 * libm::erfc(q / 2.0f64.sqrt())
}

const T1_SPUI: i32 = 2; // open eye: any spui >= 2 works; small => fast
const T1_NSYM: i64 = 300000; // 4.8 M bits/point
const RELTOL: f64 = 0.20; // measured within +/-20% of theory

/// Test 1: BER vs SNR tracks `0.5*erfc(Q/sqrt2)` within tolerance.
#[test]
fn test1_ber_vs_snr() {
    let mut sn = SiNodeState::new(NODE);
    let qs = [2.0, 2.5, 3.0, 3.5];

    println!("    open (loss-0) NRZ eye, Gaussian voltage noise, {T1_NSYM} symbols/point:");
    println!("       {:<6} {:<9} {:<13} {:<13} {:<9} {:<8}", "Q", "sigma(V)", "BER theory", "BER meas", "ratio", "errors");

    for &q in &qs {
        let sigma = 1.0 / q; // signal amplitude is 1.0
        configure(&mut sn, T1_SPUI, 0.0, sigma, 0.0, 0.0);

        let (meas, _bits, errs) = run_ber(&mut sn, LANE, T1_NSYM, 0);
        let theory = theory_ber(q);
        let ratio = if theory > 0.0 { meas / theory } else { 0.0 };

        println!("       {q:<6.2} {sigma:<9.4} {theory:<13.3e} {meas:<13.3e} {ratio:<9.3} {errs:<8}");

        assert!(
            ratio > (1.0 - RELTOL) && ratio < (1.0 + RELTOL),
            "Q={q:.2} off theory: ratio {ratio:.3} outside [{:.2}, {:.2}]",
            1.0 - RELTOL,
            1.0 + RELTOL
        );
    }
}

/// Test 2: BER is strictly monotonic increasing in the noise RMS.
#[test]
fn test2_monotonic() {
    let mut sn = SiNodeState::new(NODE);
    let sig = [0.30, 0.35, 0.40, 0.45, 0.50, 0.55];
    let mut ber = [0.0f64; 6];

    println!("    open eye, rising noise RMS (200000 symbols/point):");
    println!("       {:<9} {:<13}", "sigma(V)", "BER meas");
    for i in 0..sig.len() {
        configure(&mut sn, T1_SPUI, 0.0, sig[i], 0.0, 0.0);
        ber[i] = run_ber(&mut sn, LANE, 200000, 0).0;
        println!("       {:<9.3} {:<13.3e}", sig[i], ber[i]);
    }

    for i in 1..sig.len() {
        assert!(ber[i] > ber[i - 1], "not increasing at sigma {:.3} ({:.3e} <= {:.3e})", sig[i], ber[i], ber[i - 1]);
    }
}

/// Test 3: zero noise + zero jitter on an open eye => BER == 0 and bit-exact.
#[test]
fn test3_zero_impairment() {
    let mut sn = SiNodeState::new(NODE);

    // (a) BER counters: many symbols, exactly zero errors.
    configure(&mut sn, SI_DEFAULT_SAMPLES_PER_UI, 0.0, 0.0, 0.0, 0.0);
    let (ber, bits, errs) = run_ber(&mut sn, LANE, 50000, 0);
    println!("    noise=0 jitter=0 open eye: bits={bits} errors={errs} BER={ber:.3e}");
    assert!(bits > 0 && errs == 0 && ber == 0.0, "expected zero errors over an open eye");

    // (b) the round-trip is still bit-exact for every data byte.
    configure(&mut sn, SI_DEFAULT_SAMPLES_PER_UI, 0.0, 0.0, 0.0, 0.0);
    for b in 0..=0xffu32 {
        assert_eq!(si_process_symbol_tx(&mut sn, b, LANE), b, "round-trip not exact at byte {b}");
    }
}

/// Test 4: timing jitter closes the bathtub: on a lossy (sloped) eye with fixed noise, rising random jitter raises the BER.
#[test]
fn test4_jitter_bathtub() {
    let mut sn = SiNodeState::new(NODE);
    let loss = 8.0; // dB @ Nyquist: a partly-closed, sloped eye
    let sigma = 0.08; // fixed noise floor
    let rj = [0.00, 0.05, 0.10, 0.15, 0.20];
    let n = rj.len();
    let mut ber = [0.0f64; 5];

    println!("    lossy eye ({loss:.0} dB), fixed noise sigma={sigma:.2}, rising RJ (30000 sym/pt):");
    println!("       {:<10} {:<13}", "rjRms(UI)", "BER meas");
    for i in 0..n {
        configure(&mut sn, SI_DEFAULT_SAMPLES_PER_UI, loss, sigma, rj[i], 0.0);
        ber[i] = run_ber(&mut sn, LANE, 30000, 400).0;
        println!("       {:<10.3} {:<13.3e}", rj[i], ber[i]);
    }

    for i in 1..n {
        assert!(ber[i] >= ber[i - 1], "bathtub not rising at rj {:.3} ({:.3e} < {:.3e})", rj[i], ber[i], ber[i - 1]);
    }
    assert!(ber[n - 1] > ber[0] * 1.5, "jitter did not clearly raise BER ({:.3e} vs {:.3e})", ber[n - 1], ber[0]);
}
