// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `si::eq` against the C `si_eq.c`: coefficient setters, the three apply blocks (with their carried
//! per-lane history), and the Phase D searches `si_eq_optimize` / `si_eq_converge` are compared bit for bit.
#![allow(clippy::needless_range_loop)]
#[path = "common_si/mod.rs"]
mod common;

use common::*;
use pcievhost::si::codec_si::*;
use pcievhost::si::eq::*;
use pcievhost_cref::si_eq as ceq;

const NODE: usize = 9;

fn new_bank() -> SiEqBank {
    std::array::from_fn(|_| SiEqLane::default())
}

fn rand_coeff(r: &mut Rng) -> f64 {
    match r.below(8) {
        0 => 0.0,
        1 => 1.0,
        2 => -1.0,
        3 => 1e-15,
        4 => f64::NAN,
        _ => r.range_f(-2.0, 2.0),
    }
}

fn rand_lane(r: &mut Rng) -> usize {
    if r.chance(1, 12) { SI_MAX_LANES + r.below(4) as usize } else { r.below(SI_MAX_LANES as u64) as usize }
}

/// Set one random block of one lane identically on the C node and the Rust bank.
fn random_setter(r: &mut Rng, bank: &mut SiEqBank) {
    let lane = rand_lane(r);
    match r.below(5) {
        0 | 1 => {
            let (a, b, c) = if r.chance(1, 4) { (0.0, 1.0, 0.0) } else { (rand_coeff(r), rand_coeff(r), rand_coeff(r)) };
            // SAFETY: plain value arguments.
            unsafe { ceq::SiTxFfeSetCoeffs(lane as i32, NODE as i32, a, b, c) };
            si_tx_ffe_set_coeffs(bank, lane, a, b, c);
        }
        2 => {
            let db = match r.below(5) {
                0 => 0.0,
                1 => -0.0,
                _ => r.range_f(-12.0, 24.0),
            };
            // SAFETY: plain value arguments.
            unsafe { ceq::SiCtleSetPeaking(lane as i32, NODE as i32, db) };
            si_ctle_set_peaking(bank, lane, db);
        }
        3 => {
            let nt = r.below(9) as i32 - 2; // -2..=6
            let mut taps = [0.0f64; 8];
            for t in taps.iter_mut() {
                *t = match r.below(4) {
                    0 => 0.0,
                    _ => r.range_f(-0.3, 0.3),
                };
            }
            let null = r.chance(1, 8);
            let take = nt.max(0) as usize;
            // The C reads `taps[i]` for i < min(ntaps, 4); the slice must hold that many.
            // SAFETY: `taps` outlives the call and holds 8 doubles.
            unsafe { ceq::SiDfeSetTaps(lane as i32, NODE as i32, nt, if null { std::ptr::null() } else { taps.as_ptr() }) };
            si_dfe_set_taps(bank, lane, nt, if null { None } else { Some(&taps[..take.min(8)]) });
        }
        4 => {
            // SAFETY: plain value arguments.
            unsafe { ceq::SiEqResetLane(lane as i32, NODE as i32) };
            si_eq_reset_lane(bank, lane);
        }
        _ => unreachable!(),
    }
}

#[test]
fn setters_match_c() {
    let _g = c_lock();
    let mut r = Rng::new(21);
    // SAFETY: plain value argument.
    unsafe { ceq::SiEqInit(NODE as i32) };
    let mut bank = new_bank();
    si_eq_init(&mut bank);
    assert_eq_equal(NODE, &bank, "after init");
    for i in 0..4000 {
        random_setter(&mut r, &mut bank);
        assert_eq_equal(NODE, &bank, &format!("setter {i}"));
    }
    // SAFETY: plain value argument.
    unsafe { ceq::SiEqInit(NODE as i32) };
    si_eq_init(&mut bank);
    assert_eq_equal(NODE, &bank, "re-init");
}

fn rand_wave(r: &mut Rng, n: usize) -> Vec<f64> {
    let mut w = vec![0.0f64; SI_MAX_SAMPLES];
    let kind = r.below(3);
    for v in w.iter_mut().take(n) {
        *v = match kind {
            0 => if r.chance(1, 2) { 1.0 } else { -1.0 },
            1 => r.range_f(-1.5, 1.5),
            _ => if r.chance(1, 6) { r.range_f(-1.0, 1.0) } else { 0.0 },
        };
    }
    w
}

#[test]
fn apply_blocks_match_c() {
    let _g = c_lock();
    let mut r = Rng::new(22);
    let mut cases = 0usize;
    let spuis = [1, 2, 3, 4, 7, 8, 16, 31, 32, 32, 0, -1, 33, 100];
    for round in 0..40 {
        // SAFETY: plain value argument.
        unsafe { ceq::SiEqInit(NODE as i32) };
        let mut bank = new_bank();
        si_eq_init(&mut bank);
        for _ in 0..r.below(14) {
            random_setter(&mut r, &mut bank);
        }
        for call in 0..320 {
            if r.chance(1, 25) {
                random_setter(&mut r, &mut bank);
            }
            let lane = rand_lane(&mut r);
            let spui = r.pick(&spuis);
            let eff = if (1..=32).contains(&spui) { spui as usize } else { 32 };
            let kind = r.below(3);
            // FFE (active) needs at least one UI of samples, as the C reads `in[nsamples - spui + k]`.
            let n = match r.below(3) {
                0 => 16 * eff.min(32),
                1 => (eff + r.below((SI_MAX_SAMPLES - eff) as u64 + 1) as usize).min(SI_MAX_SAMPLES),
                _ => eff + r.below(40) as usize,
            }
            .min(SI_MAX_SAMPLES);
            let n = if kind == 0 { n.max(eff) } else { n.max(1) };
            let input = rand_wave(&mut r, n);
            let mut cout = vec![0.0f64; SI_MAX_SAMPLES];
            let mut rout = vec![0.0f64; SI_MAX_SAMPLES];
            // SAFETY: buffers hold SI_MAX_SAMPLES >= n doubles.
            unsafe {
                match kind {
                    0 => ceq::SiTxFfeApply(input.as_ptr(), n as i32, cout.as_mut_ptr(), lane as i32, NODE as i32, spui),
                    1 => ceq::SiCtleApply(input.as_ptr(), n as i32, cout.as_mut_ptr(), lane as i32, NODE as i32),
                    _ => ceq::SiDfeApply(input.as_ptr(), n as i32, cout.as_mut_ptr(), lane as i32, NODE as i32, spui),
                }
            }
            match kind {
                0 => si_tx_ffe_apply(&mut bank, &input, n, &mut rout, lane, spui),
                1 => si_ctle_apply(&mut bank, &input, n, &mut rout, lane),
                _ => si_dfe_apply(&mut bank, &input, n, &mut rout, lane, spui),
            }
            for i in 0..n {
                assert_eq!(bits(cout[i]), bits(rout[i]), "round {round} call {call} kind {kind} lane {lane} spui {spui} n {n} sample {i}");
            }
            cases += 1;
        }
        assert_eq_equal(NODE, &bank, &format!("round {round}"));
    }
    assert!(cases >= 10_000, "only {cases} cases");
}

/// A node configured identically on the C and Rust side.
fn setup(node: usize, p: &SiParams) -> SiNodeState {
    c_configure(node, Some(p));
    let mut sn = SiNodeState::new(node);
    si_configure(&mut sn, Some(p));
    sn
}

fn params(spui: i32, loss: f64, levels: i32, noise: f64, rj: f64, dj: f64, seed: u32) -> SiParams {
    SiParams {
        samples_per_ui: spui,
        levels,
        rng_seed: seed,
        ch_loss_nyquist_db: loss,
        noise_rms_v: noise,
        rj_rms_ui: rj,
        dj_pk_ui: dj,
    }
}

/// (spui, loss, levels, noise, rj, dj, seed, lane)
fn search_cases() -> Vec<(SiParams, usize)> {
    vec![
        (params(2, 8.0, 2, 0.0, 0.0, 0.0, 0), 0),
        (params(3, 12.0, 2, 0.0, 0.0, 0.0, 0), 2),
        (params(4, 10.0, 2, 0.05, 0.0, 0.0, 7), 1),
        (params(4, 12.0, 2, 0.0, 0.05, 0.02, 0), 5),
        (params(5, 6.0, 4, 0.0, 0.0, 0.0, 0), 3),
        (params(8, 14.0, 2, 0.03, 0.02, 0.01, 99), 15),
        (params(1, 9.0, 2, 0.0, 0.0, 0.0, 0), 0),
        (params(6, 0.0, 2, 0.0, 0.0, 0.0, 0), 4),
        (params(8, 11.0, 2, 0.0, 0.0, 0.0, 0), 16), // out-of-range lane: both sides no-op
        // The KAT configuration (32 samples per UI, closed eye at 12 dB).
        (params(32, 12.0, 2, 0.0, 0.0, 0.0, 0), 0),
    ]
}

/// Drive the same short symbol stream on every lane of both sides and compare the outputs.
fn follow_up_stream(sn: &mut SiNodeState, r: &mut Rng, tag: &str) {
    for i in 0..48 {
        let lane = r.below(SI_MAX_LANES as u64) as usize;
        let sym = if r.chance(1, 10) { 0x100 + r.below(0x100) as u32 } else { r.below(256) as u32 };
        assert_eq!(c_tx(sn.node, lane, sym), si_process_symbol_tx(sn, sym, lane), "{tag}: follow-up {i}");
    }
}

#[test]
fn optimize_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(23);
    for (k, (p, lane)) in search_cases().into_iter().enumerate() {
        let mut sn = setup(NODE, &p);
        let (mut ccm1, mut cdfe) = (0.0f64, 0.0f64);
        // SAFETY: valid out-pointers.
        let ch = unsafe { ceq::SiEqOptimize(lane as i32, NODE as i32, &mut ccm1, &mut cdfe) };
        let (rh, rcm1, rdfe) = si_eq_optimize(&mut sn, lane);
        let tag = format!("optimize case {k}");
        assert_eq!((bits(ch), bits(ccm1), bits(cdfe)), (bits(rh), bits(rcm1), bits(rdfe)), "{tag}");
        assert_node_equal(&mut sn, &tag);
        follow_up_stream(&mut sn, &mut r, &tag);
        assert_node_equal(&mut sn, &tag);
    }
}

#[test]
fn converge_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(24);
    for (k, (p, lane)) in search_cases().into_iter().enumerate() {
        let mut sn = setup(NODE, &p);
        // Put some live traffic and a margining offset in first: converge must leave the live lane's measurement alone.
        for i in 0..20 {
            let l = (i % 4) as usize;
            let s = r.below(256) as u32;
            assert_eq!(c_tx(NODE, l, s), si_process_symbol_tx(&mut sn, s, l));
        }
        // SAFETY: plain value arguments.
        let ch = unsafe { ceq::SiEqConverge(lane as i32, NODE as i32) };
        let rh = si_eq_converge(&mut sn, lane);
        let tag = format!("converge case {k}");
        assert_eq!(bits(ch), bits(rh), "{tag}");
        assert_node_equal(&mut sn, &tag);
        follow_up_stream(&mut sn, &mut r, &tag);
        assert_node_equal(&mut sn, &tag);
    }
}

/// `si_eq_converge` on a node that was never initialised initialises it first (C: SiGetParams ensures init).
#[test]
fn converge_on_uninitialised_node_matches_c() {
    let _g = c_lock();
    // Re-zero the C node by configuring a different node; the C statics of NODE+1 are still zero until first use.
    let node = 20;
    let mut sn = SiNodeState::new(node);
    // SAFETY: plain value arguments.
    let ch = unsafe { ceq::SiEqConverge(1, node as i32) };
    let rh = si_eq_converge(&mut sn, 1);
    assert_eq!(bits(ch), bits(rh));
    assert_node_equal(&mut sn, "uninitialised converge");
}
