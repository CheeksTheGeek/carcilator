// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `si::stateye` against the C `si_stateye.c`: the BER<->Q conversion, the CDR transfer functions
//! (Phase J), the jitter generator and dual-Dirac decomposition (Phase I) and the statistical eye (Phase H) are compared bit
//! for bit, the StatEye together with the SI state of the node afterwards. The StatEye (100 bisections over a 4001-bin PMF per
//! phase) and the decomposition are expensive, so their case counts are below the 10 000 of the cheap functions.
#![allow(clippy::needless_range_loop)]
#[path = "common_si/mod.rs"]
mod common;
#[path = "common_si5/mod.rs"]
mod common5;

use common::*;
use common5::*;
use pcievhost::si::stateye::*;
use pcievhost_cref::si_stateye as cs;

const BASE: usize = 0;
const NODES: usize = 12;

fn to_c(p: &SiCdrParams) -> cs::SiCdrParams_t {
    cs::SiCdrParams_t { fnHz: p.fn_hz, zeta: p.zeta }
}

fn rand_ber(r: &mut Rng) -> f64 {
    match r.below(12) {
        0 => 0.0,
        1 => -1e-3,
        2 => 0.5,
        3 => 0.7,
        4 => 2.0,
        5 => f64::NAN,
        6 => 1.0e-12,
        7 => f64::from_bits(0x3FE0_0000_0000_0000 - 1), // just below 0.5
        _ => 10f64.powf(-r.range_f(0.0, 20.0)),
    }
}

#[test]
fn q_from_ber_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(81);
    let mut cases = 0;
    for _ in 0..20_000 {
        let b = rand_ber(&mut r);
        // SAFETY: plain value argument.
        assert_eq!(bits(unsafe { cs::SiQfromBer(b) }), bits(si_q_from_ber(b)), "ber {b:e}");
        cases += 1;
    }
    assert!(cases >= 10_000);
}

fn rand_cdr(r: &mut Rng) -> SiCdrParams {
    let fn_hz = match r.below(8) {
        0 => 0.0,
        1 => -5.0e6,
        2 => 10.0e6,
        3 => 2.0e6,
        _ => 10f64.powf(r.range_f(3.0, 9.0)),
    };
    let zeta = match r.below(6) {
        0 => 0.0,
        1 => -0.5,
        2 => 0.707,
        _ => r.range_f(0.05, 5.0),
    };
    SiCdrParams { fn_hz, zeta }
}

fn rand_freq(r: &mut Rng, fn_hz: f64) -> f64 {
    match r.below(8) {
        0 => 0.0,
        1 => -1.0e6,
        2 => 1.0,
        3 => f64::NAN,
        4 => 1e30,
        5 => fn_hz.abs().max(1.0),
        _ => 10f64.powf(r.range_f(0.0, 10.0)),
    }
}

#[test]
fn cdr_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(82);
    let mut cases = 0;
    for _ in 0..20_000 {
        let p = rand_cdr(&mut r);
        let cp = to_c(&p);
        let f = rand_freq(&mut r, p.fn_hz);
        let ap = r.range_f(0.0, 3.0);
        let bud = r.range_f(0.0, 1.0);
        // SAFETY: `cp` is a valid parameter block.
        unsafe {
            assert_eq!(bits(cs::SiCdrJitterTransfer(&cp, f)), bits(si_cdr_jitter_transfer(&p, f)), "transfer {p:?} {f}");
            assert_eq!(bits(cs::SiCdrJitterError(&cp, f)), bits(si_cdr_jitter_error(&p, f)), "error {p:?} {f}");
            assert_eq!(bits(cs::SiCdrResidualUi(&cp, f, ap)), bits(si_cdr_residual_ui(&p, f, ap)), "residual {p:?} {f}");
            assert_eq!(bits(cs::SiCdrJtolUi(&cp, f, bud)), bits(si_cdr_jtol_ui(&p, f, bud)), "jtol {p:?} {f}");
            assert_eq!(cs::SiCdrJtolPass(&cp, f, ap, bud) != 0, si_cdr_jtol_pass(&p, f, ap, bud), "pass {p:?} {f}");
        }
        cases += 1;
    }
    // the -3 dB search (200 bisections) on fewer cases
    for _ in 0..6_000 {
        let p = rand_cdr(&mut r);
        let cp = to_c(&p);
        // SAFETY: `cp` is a valid parameter block.
        assert_eq!(bits(unsafe { cs::SiCdr3dBHz(&cp) }), bits(si_cdr_3db_hz(&p)), "3dB {p:?}");
        cases += 1;
    }
    assert!(cases >= 10_000);
}

#[test]
fn jitter_generate_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(83);
    let mut cases = 0;
    for _ in 0..10_000 {
        let n = r.below(300) as i32 - 5;
        let len = n.max(0) as usize + 1;
        let dj = if r.chance(1, 4) { 0.0 } else { r.range_f(-0.1, 0.3) };
        let rj = match r.below(4) {
            0 => 0.0,
            1 => -0.01,
            _ => r.range_f(0.001, 0.1),
        };
        let seed = if r.chance(1, 8) { 0 } else { r.next() as u32 };
        let (mut co, mut ro) = (vec![3.5f64; len], vec![3.5f64; len]);
        // SAFETY: `co` holds at least max(n, 0) elements.
        unsafe { cs::SiJitterGenerate(dj, rj, n, seed, co.as_mut_ptr()) };
        si_jitter_generate(dj, rj, n, seed, &mut ro);
        assert_eq!(bits_of(&co), bits_of(&ro), "dj {dj} rj {rj} n {n} seed {seed:#x}");
        cases += 1;
    }
    assert!(cases >= 10_000);
}

fn jr_bits(r: &SiJitterResult) -> Vec<u64> {
    vec![
        r.nsamples as u32 as u64,
        r.target_ber.to_bits(),
        r.q_target.to_bits(),
        r.rj_sigma_ui.to_bits(),
        r.dj_pk_pk_ui.to_bits(),
        r.tj_at_ber_ui.to_bits(),
        r.sigma_left_ui.to_bits(),
        r.sigma_right_ui.to_bits(),
    ]
}

fn cjr_bits(r: &cs::SiJitterResult_t) -> Vec<u64> {
    vec![
        r.nsamples as u32 as u64,
        r.targetBer.to_bits(),
        r.qTarget.to_bits(),
        r.rjSigmaUi.to_bits(),
        r.djPkPkUi.to_bits(),
        r.tjAtBerUi.to_bits(),
        r.sigmaLeftUi.to_bits(),
        r.sigmaRightUi.to_bits(),
    ]
}

#[test]
fn jitter_decompose_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(84);
    let mut cases = 0;
    for it in 0..3_000 {
        let n = match r.below(6) {
            0 => r.below(20) as i32,
            1 => 17,
            _ => 100 + r.below(6000) as i32,
        };
        let mut s = vec![0.0f64; n.max(0) as usize + 1];
        match r.below(5) {
            0 => {
                // uniform noise, no structure
                for v in s.iter_mut() {
                    *v = r.range_f(-0.3, 0.3);
                }
            }
            1 => s.fill(0.25), // zero span
            _ => {
                let dj = r.range_f(0.0, 0.12);
                let rj = r.range_f(0.0, 0.03);
                let seed = r.next() as u32;
                // SAFETY: `s` holds at least n elements.
                unsafe { cs::SiJitterGenerate(dj, rj, n.max(0), seed, s.as_mut_ptr()) };
            }
        }
        let target = rand_ber(&mut r);
        let mut cj = cs::SiJitterResult_t::default();
        // SAFETY: `s` holds at least n elements; `cj` is a valid out-pointer.
        let cret = unsafe { cs::SiJitterDecompose(s.as_ptr(), n, target, &mut cj) };
        let mut rj = SiJitterResult::default();
        let rret = si_jitter_decompose(&s, n, target, Some(&mut rj));
        assert_eq!(bits(cret), bits(rret), "case {it}: tj (n {n} target {target:e})");
        assert_eq!(cjr_bits(&cj), jr_bits(&rj), "case {it}: breakdown (n {n} target {target:e})");

        if it % 7 == 0 {
            // C accepts a null result pointer
            // SAFETY: as above, null `out`.
            let c2 = unsafe { cs::SiJitterDecompose(s.as_ptr(), n, target, std::ptr::null_mut()) };
            assert_eq!(bits(c2), bits(si_jitter_decompose(&s, n, target, None)), "case {it}: tj without result");
        }
        cases += 1;
    }
    assert!(cases >= 3_000);
}

fn se_bits(r: &SiStatEyeResult) -> Vec<u64> {
    let mut v = vec![
        r.spui as u32 as u64,
        r.nphase as u32 as u64,
        r.apply_eq as u64,
        r.target_ber.to_bits(),
        r.ncursors as u32 as u64,
        r.cursor_ui as u32 as u64,
        r.best_phase as u32 as u64,
        r.centre_phase as u32 as u64,
    ];
    v.extend(bits_of(&[r.a_signal, r.sum_isi_abs, r.eye_height_ber, r.eye_width_ber, r.ber_at_centre]));
    v.extend(bits_of(&r.bathtub));
    v.extend(bits_of(&r.contour_hi));
    v.extend(bits_of(&r.phase_ui));
    v
}

fn cse_bits(r: &cs::SiStatEyeResult_t) -> Vec<u64> {
    let mut v = vec![
        r.spui as u32 as u64,
        r.nphase as u32 as u64,
        (r.applyEq != 0) as u64,
        r.targetBer.to_bits(),
        r.ncursors as u32 as u64,
        r.cursorUI as u32 as u64,
        r.bestPhase as u32 as u64,
        r.centrePhase as u32 as u64,
    ];
    v.extend(bits_of(&[r.aSignal, r.sumIsiAbs, r.eyeHeightBer, r.eyeWidthBer, r.berAtCentre]));
    v.extend(bits_of(&r.bathtub));
    v.extend(bits_of(&r.contourHi));
    v.extend(bits_of(&r.phaseUi));
    v
}

#[test]
fn stat_eye_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(85);
    let mut nodes = pool(BASE, NODES);
    let mut cases = 0;

    for it in 0..260 {
        let ni = r.below(NODES as u64) as usize;
        let node = BASE + ni;
        let lane = rand_lane(&mut r);
        let sn = &mut nodes[ni];
        let apply_eq = r.chance(1, 8);
        let tag = format!("case {it} node {node} lane {lane} eq {apply_eq}");

        let mut p = cheap_params(&mut r);
        // the 4001-bin PMF x 100 bisections x spui phases: keep the oversample factor small
        if p.samples_per_ui < 1 || p.samples_per_ui > 4 {
            p.samples_per_ui = r.pick(&[1, 2, 3, 4]);
        }
        if apply_eq && p.samples_per_ui > 2 {
            p.samples_per_ui = 2;
        }
        sync_configure(sn, Some(&p));

        let target = if r.chance(1, 5) { rand_ber(&mut r) } else { 10f64.powf(-r.range_f(1.0, 13.0)) };
        let mut cr = cs::SiStatEyeResult_t::default();
        // SAFETY: valid out-pointer.
        let cv = unsafe { cs::SiStatEye(lane as i32, node as i32, target, apply_eq as i32, &mut cr) };
        let mut rr = SiStatEyeResult::default();
        let rv = si_stat_eye(sn, lane, target, apply_eq, Some(&mut rr));
        assert_eq!(bits(cv), bits(rv), "{tag}: height");
        assert_eq!(cse_bits(&cr), se_bits(&rr), "{tag}: breakdown");
        assert_node_equal(sn, &tag);
        cases += 1;

        if it % 5 == 0 {
            // C accepts a null result pointer
            // SAFETY: null `out`.
            let cv2 = unsafe { cs::SiStatEye(lane as i32, node as i32, target, apply_eq as i32, std::ptr::null_mut()) };
            assert_eq!(bits(cv2), bits(si_stat_eye(sn, lane, target, apply_eq, None)), "{tag}: height without result");
            assert_node_equal(sn, &tag);
        }
    }
    assert!(cases >= 200);
}
