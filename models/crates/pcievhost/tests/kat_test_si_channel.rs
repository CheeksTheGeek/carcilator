// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_si_channel.c` (Phase-B SI channel + eye KAT, gate B): same vectors, same expected values.
#![allow(clippy::needless_range_loop)]
use pcievhost::si::channel::*;
use pcievhost::si::codec_si::*;

const NODE: usize = 0;
const SPUI: i32 = SI_DEFAULT_SAMPLES_PER_UI;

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

/// Count the impulse-response taps whose magnitude exceeds a fraction of the peak tap (ISI tail length proxy).
fn tail_len(c: &SiChan, frac: f64) -> i32 {
    let taps = si_channel_taps(c);
    let mut pk = 0.0f64;
    for i in 0..taps {
        let a = si_channel_tap(c, i).abs();
        if a > pk {
            pk = a;
        }
    }
    let mut n = 0;
    for i in 0..taps {
        if si_channel_tap(c, i).abs() > frac * pk {
            n += 1;
        }
    }
    n
}

/// 16-bit maximal LFSR (x^16+x^14+x^13+x^11+1) -> a data byte 0..255.
fn prbs_next(st: &mut u32) -> u32 {
    let mut s = *st;
    for _ in 0..8 {
        let bit = (s ^ (s >> 2) ^ (s >> 3) ^ (s >> 5)) & 1;
        s = (s >> 1) | (bit << 15);
    }
    *st = s;
    s & 0xff
}

/// Test 1: impulse response has DC gain ~1, a single bit spreads into a multi-tap ISI tail, and the tail grows with loss.
#[test]
fn test1_impulse_sanity() {
    let mut sn = SiNodeState::new(NODE);

    // (a) DC gain ~1 at a representative loss.
    si_channel_init(&mut sn.chan, 8.0, SPUI);
    let dc = si_channel_dc_gain(&sn.chan);
    assert!((dc - 1.0).abs() <= 1e-6, "DC gain = {dc:.9} (expected ~1)");

    // (b) a delta in -> the impulse response out (spread over many taps).
    let nsamp = SI_SYMBOL_BITS * SPUI as usize;
    let mut tx = [0.0f64; SI_MAX_SAMPLES];
    let mut rx = [0.0f64; SI_MAX_SAMPLES];
    tx[0] = 1.0;
    si_channel_reset_lane(&mut sn.chan, 0);
    si_channel_apply(&mut sn.chan, &tx, nsamp, &mut rx, 0);
    let spread = rx[..nsamp].iter().filter(|v| v.abs() > 1e-4).count();
    assert!(spread >= 2, "delta response spread = {spread} samples (expected >1)");

    // (c) ISI tail length is monotonic non-decreasing in loss.
    let mut prev = 0;
    println!("    ISI tail (taps > 1% of peak) vs loss:");
    for (i, &loss) in [4.0, 8.0, 12.0, 16.0].iter().enumerate() {
        si_channel_init(&mut sn.chan, loss, SPUI);
        let t = tail_len(&sn.chan, 0.01);
        println!("       loss {loss:5.1} dB -> {t:3} taps");
        assert!(!(i > 0 && t < prev), "tail must not shrink as loss grows");
        prev = t;
    }
}

fn measure_eye_height(sn: &mut SiNodeState, loss_db: f64) -> f64 {
    configure_loss(sn, loss_db);

    let lane = 0;
    let warmup = 400;
    let measure = 4000;

    let mut st = 0xACE1u32;

    // Warm up the channel ISI history (fill the convolution memory).
    for _ in 0..warmup {
        let b = prbs_next(&mut st);
        let _ = si_process_symbol_tx(sn, b, lane);
    }

    // Reset the folded eye, then measure over a fresh, identical PRBS run.
    si_eye_reset(sn, lane);
    st = 0x1234;
    for _ in 0..measure {
        let b = prbs_next(&mut st);
        let _ = si_process_symbol_tx(sn, b, lane);
    }

    si_get_eye(sn, lane).0
}

/// Test 2: the eye height is ~full at 0 dB and STRICTLY decreases as the loss rises.
#[test]
fn test2_eye_closes() {
    let mut sn = SiNodeState::new(NODE);
    let losses = [0.0, 4.0, 8.0, 12.0, 16.0];
    let mut height = [0.0f64; 5];

    println!("    eye height vs loss-at-Nyquist:");
    println!("       {:<10} {:<12} {:<10}", "loss(dB)", "height(V)", "width(UI)");
    for i in 0..5 {
        height[i] = measure_eye_height(&mut sn, losses[i]);
        let (_h, w) = si_get_eye(&sn, 0);
        println!("       {:<10.1} {:<12.5} {:<10.3}", losses[i], height[i], w);
    }

    assert!(height[0] >= 0.999, "0 dB eye height = {:.5} (expected ~1.0)", height[0]);
    for i in 1..5 {
        assert!(
            height[i] < height[i - 1],
            "NOT strictly decreasing at loss {:.1}: {:.5} >= {:.5}",
            losses[i],
            height[i],
            height[i - 1]
        );
    }
}

/// Test 3: loss 0 is the identity: one unit tap, post-channel waveform == input exactly, and the codec round-trip is exact.
#[test]
fn test3_identity_loss0() {
    let mut sn = SiNodeState::new(NODE);

    si_channel_init(&mut sn.chan, 0.0, SPUI);
    assert!(si_channel_taps(&sn.chan) == 1 && !si_channel_active(&sn.chan));

    let nsamp = SI_SYMBOL_BITS * SPUI as usize;
    let mut tx = [0.0f64; SI_MAX_SAMPLES];
    let mut rx = [0.0f64; SI_MAX_SAMPLES];
    let mut st = 0xBEEFu32;
    for v in tx.iter_mut().take(nsamp) {
        *v = if prbs_next(&mut st) & 1 != 0 { 1.0 } else { -1.0 };
    }

    si_channel_reset_lane(&mut sn.chan, 0);
    si_channel_apply(&mut sn.chan, &tx, nsamp, &mut rx, 0);
    for i in 0..nsamp {
        assert!(rx[i] == tx[i], "sample {i}: rx {:.17e} != tx {:.17e}", rx[i], tx[i]);
    }

    // And the full codec round-trip is still bit-exact at loss 0.
    configure_loss(&mut sn, 0.0);
    for b in 0..=0xffu32 {
        assert_eq!(si_process_symbol_tx(&mut sn, b, 5), b);
    }
}

/// Test 4: per-lane independence: a delta on lane 0 never appears on lane 1, and lane 1 measures the identical eye whether
/// or not lane 0 is hammered.
#[test]
fn test4_lane_independence() {
    let mut sn = SiNodeState::new(NODE);
    configure_loss(&mut sn, 10.0);

    let nsamp = SI_SYMBOL_BITS * SPUI as usize;
    let mut tx = [0.0f64; SI_MAX_SAMPLES];
    let mut rx0 = [0.0f64; SI_MAX_SAMPLES];
    let mut rx1 = [0.0f64; SI_MAX_SAMPLES];

    // Lane 1 sees an all-zero input; lane 0 sees a delta.
    si_channel_reset_lane(&mut sn.chan, 1);
    si_channel_apply(&mut sn.chan, &tx, nsamp, &mut rx1, 1); // zero in -> zero out

    tx[0] = 1.0;
    si_channel_reset_lane(&mut sn.chan, 0);
    si_channel_apply(&mut sn.chan, &tx, nsamp, &mut rx0, 0); // delta on lane 0

    // Now drive lane 1 with zeros again; still zero (lane 0 did not leak in).
    tx[..nsamp].fill(0.0);
    si_channel_apply(&mut sn.chan, &tx, nsamp, &mut rx1, 1);
    for i in 0..nsamp {
        assert!(rx1[i].abs() <= 1e-12, "lane1 contaminated at {i}: {:.3e}", rx1[i]);
    }
    // Sanity: lane 0 actually produced a response (so the test isn't vacuous).
    let e0: f64 = rx0[..nsamp].iter().map(|v| v.abs()).sum();
    assert!(e0 >= 0.5);

    // Eye independence.
    let lane1 = 1;
    let warmup = 400;
    let measure = 4000;

    // Pass A: lane 1 alone.
    configure_loss(&mut sn, 10.0);
    let mut s1 = 0x1234u32;
    for _ in 0..warmup {
        let b = prbs_next(&mut s1);
        let _ = si_process_symbol_tx(&mut sn, b, lane1);
    }
    si_eye_reset(&mut sn, lane1);
    for _ in 0..measure {
        let b = prbs_next(&mut s1);
        let _ = si_process_symbol_tx(&mut sn, b, lane1);
    }
    let (h_a, _w_a) = si_get_eye(&sn, lane1);

    // Pass B: identical lane-1 stream, with lane 0 hammered on every step.
    configure_loss(&mut sn, 10.0);
    s1 = 0x1234;
    let mut s0 = 0xC0DEu32;
    for _ in 0..warmup {
        let b = prbs_next(&mut s1);
        let _ = si_process_symbol_tx(&mut sn, b, lane1);
        let b = prbs_next(&mut s0);
        let _ = si_process_symbol_tx(&mut sn, b, 0);
    }
    si_eye_reset(&mut sn, lane1);
    for _ in 0..measure {
        let b = prbs_next(&mut s1);
        let _ = si_process_symbol_tx(&mut sn, b, lane1);
        let b = prbs_next(&mut s0);
        let _ = si_process_symbol_tx(&mut sn, b, 0);
    }
    let (h_b, _w_b) = si_get_eye(&sn, lane1);

    assert!(h_a == h_b, "lane1 eye changed by lane0 traffic: {h_a:.12} vs {h_b:.12}");
    assert!(h_a > 0.0, "a real (closed-ish) eye, not a vacuous zero");
}
