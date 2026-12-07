// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_si_substrate.c` (Phase-A SI sampled-waveform substrate KAT, gate A): same vectors, same expected
//! values. Two independent nodes stand in for the TX and RX endpoints.
#![allow(clippy::needless_range_loop)]
use pcievhost::si::codec_si::*;

const NODE_TX: usize = 0;
const NODE_RX: usize = 1;

/// Test 1: TX-pipeline byte recovery over the identity channel for every byte on all 16 lanes, plus the RX identity shim.
#[test]
fn test1_identity_roundtrip() {
    let mut tx_node = SiNodeState::new(NODE_TX);
    let mut rx_node = SiNodeState::new(NODE_RX);
    si_init(&mut tx_node);
    si_init(&mut rx_node);

    for lane in 0..SI_MAX_LANES {
        for b in 0..=0xffu32 {
            let tx = si_process_symbol_tx(&mut tx_node, b, lane);
            assert_eq!(tx, b, "lane {lane} byte 0x{b:02x} -> tx recovered 0x{tx:x}");
            // RX shim is a pure identity: feed it a value unrelated to tx.
            let probe = (b * 7 + 1) & 0xff;
            assert_eq!(si_process_symbol_rx(&mut rx_node, probe, lane), probe, "lane {lane}: RX shim not identity for 0x{probe:x}");
        }
    }
}

/// Test 2: symbols above a data byte (K-code marker / framing tokens) pass through the TX and RX shims unchanged.
#[test]
fn test2_control_passthrough() {
    let mut tx_node = SiNodeState::new(NODE_TX);
    let mut rx_node = SiNodeState::new(NODE_RX);
    si_init(&mut tx_node);
    si_init(&mut rx_node);

    let ctrl: [u32; 8] = [0x100, 0x1bc, 0x1fb, 0x1fd, 0x1fe, 0x17c, 0x21c, 0x3ff];
    for lane in 0..SI_MAX_LANES {
        for &c in &ctrl {
            assert_eq!(si_process_symbol_tx(&mut tx_node, c, lane), c);
            assert_eq!(si_process_symbol_rx(&mut rx_node, c, lane), c);
        }
    }
}

/// Test 3: per-lane independence (distinct non-zero seeds, separate state, a lane reset leaves siblings alone).
#[test]
fn test3_lane_independence() {
    let mut tx_node = SiNodeState::new(NODE_TX);
    si_init(&mut tx_node);

    // (a) distinct, non-zero per-lane seeds.
    for i in 0..SI_MAX_LANES {
        let si = si_lane_seed_value(&tx_node, i);
        assert_ne!(si, 0);
        for j in i + 1..SI_MAX_LANES {
            assert_ne!(si, si_lane_seed_value(&tx_node, j));
        }
    }

    // (b) cross-lane: hammer lane i, then confirm lane j's own TX pipeline still recovers every byte exactly.
    for li in 0..SI_MAX_LANES {
        let lj = (li + 1) % SI_MAX_LANES;
        for b in 0..=0xffu32 {
            let _ = si_process_symbol_tx(&mut tx_node, b, li);
        }
        for b in 0..=0xffu32 {
            assert_eq!(si_process_symbol_tx(&mut tx_node, b, lj), b);
        }
    }

    // (c) resetting lane 0 must not perturb lane 1's RNG state.
    let before = si_get_rng_state(&tx_node, 1, SI_DIR_TX);
    si_reset_lane_state(&mut tx_node, 0, SI_DIR_TX);
    assert_eq!(si_get_rng_state(&tx_node, 1, SI_DIR_TX), before);
}

/// Test 4: reset lockstep (TX and RX banks reset to the same per-lane seed, distinct nodes differ, a fresh round-trip is
/// exact) and the seed negative control.
#[test]
fn test4_reset_lockstep() {
    let lane = 7;
    let mut tx_node = SiNodeState::new(NODE_TX);
    let mut rx_node = SiNodeState::new(NODE_RX);
    si_init(&mut tx_node);
    si_init(&mut rx_node);

    // Advance both ends with traffic, then reset both at a "framing token".
    for b in 0..=0xffu32 {
        let tx = si_process_symbol_tx(&mut tx_node, b, lane);
        let _ = si_process_symbol_rx(&mut rx_node, tx, lane);
    }

    si_reset_lane_state(&mut tx_node, lane, SI_DIR_TX);
    si_reset_lane_state(&mut tx_node, lane, SI_DIR_RX);
    si_reset_lane_state(&mut rx_node, lane, SI_DIR_TX);
    si_reset_lane_state(&mut rx_node, lane, SI_DIR_RX);

    let tx_a = si_get_rng_state(&tx_node, lane, SI_DIR_TX);
    let rx_a = si_get_rng_state(&tx_node, lane, SI_DIR_RX);
    let tx_b = si_get_rng_state(&rx_node, lane, SI_DIR_TX);
    let rx_b = si_get_rng_state(&rx_node, lane, SI_DIR_RX);
    assert!(tx_a == rx_a && tx_b == rx_b, "TX/RX banks lockstep within each node");
    assert!(tx_a != 0 && tx_b != 0, "genuinely seeded, not both-zero");
    assert_ne!(tx_a, tx_b, "distinct nodes => distinct per-lane seeds");

    for b in 0..=0xffu32 {
        assert_eq!(si_process_symbol_tx(&mut tx_node, b, lane), b);
    }

    // Negative control: a different base seed must change the per-lane RNG state after reset.
    let default_seed = si_get_rng_state(&rx_node, lane, SI_DIR_RX);
    let p = SiParams {
        samples_per_ui: SI_DEFAULT_SAMPLES_PER_UI,
        levels: SI_DEFAULT_LEVELS,
        rng_seed: 0xABCD1234,
        ch_loss_nyquist_db: 0.0,
        noise_rms_v: 0.0,
        rj_rms_ui: 0.0,
        dj_pk_ui: 0.0,
    };
    si_configure(&mut rx_node, Some(&p));
    assert_ne!(si_get_rng_state(&rx_node, lane, SI_DIR_RX), default_seed, "seed had no effect");
    si_init(&mut rx_node); // restore default seeds
}

/// Test 5: the waveform exercises the DSP: mixed NRZ patterns slice back to the exact byte.
#[test]
fn test5_waveform_is_real() {
    let mut tx_node = SiNodeState::new(NODE_TX);
    si_init(&mut tx_node);

    for &pat in &[0x00u32, 0xFF, 0xA5, 0x5A, 0x01, 0x80] {
        assert_eq!(si_process_symbol_tx(&mut tx_node, pat, 3), pat);
    }
}
