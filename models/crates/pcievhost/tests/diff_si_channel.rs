// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `si::channel` against the C `si_channel.c`: impulse responses (every tap, DC gain, delay, activity)
//! and the convolution with its per-lane history are compared bit for bit (`f64::to_bits`).
#![allow(clippy::needless_range_loop)]
#[path = "common_si/mod.rs"]
mod common;

use common::*;
use pcievhost::si::channel::*;
use pcievhost::si::codec_si::{SI_DEFAULT_SAMPLES_PER_UI, SI_MAX_LANES, SI_MAX_SAMPLES};
use pcievhost_cref::si_channel as cch;

const NODE: usize = 5;

fn c_apply(tx: &[f64], n: usize, lane: usize) -> Vec<f64> {
    let mut rx = vec![0.0f64; SI_MAX_SAMPLES];
    // SAFETY: both buffers hold `SI_MAX_SAMPLES >= n` doubles.
    unsafe { cch::SiChannelApply(tx.as_ptr(), n as i32, rx.as_mut_ptr(), lane as i32, NODE as i32) };
    rx
}

#[test]
fn init_matches_c_for_random_loss_and_spui() {
    let _g = c_lock();
    let mut r = Rng::new(11);
    let mut chan = SiChan::default();
    let spuis = [1, 2, 3, 4, 5, 6, 7, 8, 12, 16, 20, 24, 31, 32, 0, -1, 33, 100];
    let mut cases = 0;
    for _ in 0..140 {
        let loss = match r.below(6) {
            0 => 0.0,
            1 => -r.range_f(0.0, 5.0),
            2 => 1e-9,
            _ => r.range_f(0.01, 30.0),
        };
        let spui = r.pick(&spuis);
        // SAFETY: plain value arguments.
        unsafe { cch::SiChannelInit(NODE as i32, loss, spui) };
        si_channel_init(&mut chan, loss, spui);
        assert_channel_equal(NODE, &chan, &format!("loss {loss} spui {spui}"));
        cases += 1;
    }
    // Exhaustive over the oversample factor at a fixed loss.
    for spui in -2..=40 {
        for loss in [0.0, 4.0, 13.7] {
            // SAFETY: plain value arguments.
            unsafe { cch::SiChannelInit(NODE as i32, loss, spui) };
            si_channel_init(&mut chan, loss, spui);
            assert_channel_equal(NODE, &chan, &format!("loss {loss} spui {spui}"));
            cases += 1;
        }
    }
    assert!(cases >= 200);
}

fn rand_wave(r: &mut Rng, n: usize) -> Vec<f64> {
    let mut w = vec![0.0f64; SI_MAX_SAMPLES];
    let kind = r.below(4);
    for v in w.iter_mut().take(n) {
        *v = match kind {
            0 => {
                if r.chance(1, 2) {
                    1.0
                } else {
                    -1.0
                }
            }
            1 => r.range_f(-1.5, 1.5),
            2 => [-1.0, -1.0 / 3.0, 1.0 / 3.0, 1.0][r.below(4) as usize],
            _ => {
                if r.chance(1, 8) {
                    r.range_f(-1.0, 1.0)
                } else {
                    0.0
                }
            }
        };
    }
    w
}

#[test]
fn apply_matches_c_over_random_waveforms_lanes_and_resets() {
    let _g = c_lock();
    let mut r = Rng::new(12);
    let mut chan = SiChan::default();
    let mut cases = 0usize;

    // Cheap spui values dominate so a debug build stays fast; the 16/32 cases are rarer.
    let configs: Vec<(f64, i32)> = {
        let mut v = Vec::new();
        for &spui in &[1, 2, 3, 4, 5, 8, 8, 16, 32] {
            for &loss in &[0.0, 0.5, 4.0, 9.0, 16.0] {
                v.push((loss, spui));
            }
        }
        v
    };

    for (ci, &(loss, spui)) in configs.iter().enumerate() {
        // SAFETY: plain value arguments.
        unsafe { cch::SiChannelInit(NODE as i32, loss, spui) };
        si_channel_init(&mut chan, loss, spui);
        let n_calls = if spui >= 16 { 25 } else if spui >= 8 { 120 } else { 350 };
        for call in 0..n_calls {
            // Sizes: the live symbol (16 UI), arbitrary lengths including ones shorter than the history, and out-of-range lanes.
            let n = match r.below(4) {
                0 | 1 => SI_MAX_LANES * (spui.clamp(1, SI_DEFAULT_SAMPLES_PER_UI) as usize),
                2 => 1 + r.below(SI_MAX_SAMPLES as u64) as usize,
                _ => 1 + r.below(24) as usize,
            };
            let lane = if r.chance(1, 20) { SI_MAX_LANES + r.below(3) as usize } else { r.below(SI_MAX_LANES as u64) as usize };
            if r.chance(1, 12) {
                let l = r.below(SI_MAX_LANES as u64) as usize;
                // SAFETY: plain value arguments.
                unsafe { cch::SiChannelResetLane(l as i32, NODE as i32) };
                si_channel_reset_lane(&mut chan, l);
            }
            let tx = rand_wave(&mut r, n);
            let crx = c_apply(&tx, n, lane);
            let mut rrx = vec![0.0f64; SI_MAX_SAMPLES];
            si_channel_apply(&mut chan, &tx, n, &mut rrx, lane);
            if lane < SI_MAX_LANES {
                for i in 0..n {
                    assert_eq!(bits(crx[i]), bits(rrx[i]), "cfg {ci} (loss {loss} spui {spui}) call {call} lane {lane} sample {i}/{n}");
                }
            }
            cases += 1;
        }
        // The next symbol on every lane must still agree: that proves the carried history matches.
        for lane in 0..SI_MAX_LANES {
            let n = SI_MAX_LANES * (spui.clamp(1, SI_DEFAULT_SAMPLES_PER_UI) as usize);
            let tx = rand_wave(&mut r, n);
            let crx = c_apply(&tx, n, lane);
            let mut rrx = vec![0.0f64; SI_MAX_SAMPLES];
            si_channel_apply(&mut chan, &tx, n, &mut rrx, lane);
            for i in 0..n {
                assert_eq!(bits(crx[i]), bits(rrx[i]), "cfg {ci} history check lane {lane} sample {i}");
            }
            cases += 1;
        }
    }
    assert!(cases >= 10_000, "only {cases} cases");
}
