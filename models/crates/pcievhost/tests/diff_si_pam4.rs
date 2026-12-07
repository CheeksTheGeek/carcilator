// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `si::pam4` against the C `si_pam4.c`: the Gray map / slicer / level tables (every input of the small
//! domains), the mod-4 precoder and decoder, and the PAM4 waveform pipeline (configure, process-block with its recovered
//! symbols, eye/BER resets, DFE, eyes+RLM, level centroids, BER counters) are compared bit for bit, together with the whole
//! shared SI state (channel, EQ, params) of the node after every operation.
#![allow(clippy::needless_range_loop)]
#[path = "common_si/mod.rs"]
mod common;
#[path = "common_si5/mod.rs"]
mod common5;

use common::*;
use common5::*;
use pcievhost::si::codec_si::*;
use pcievhost::si::eq::*;
use pcievhost::si::pam4::*;
use pcievhost_cref::si_pam4 as cp;

const BASE: usize = 0;
const NODES: usize = 24;

#[test]
fn tables_and_slicer_match_c() {
    let _g = c_lock();
    let mut cases = 0;
    for sym in -300..=300 {
        // SAFETY: plain value arguments.
        unsafe {
            assert_eq!(bits(cp::SiPam4Map(sym)), bits(si_pam4_map(sym)), "map {sym}");
            assert_eq!(cp::SiPam4LevelIndex(sym), si_pam4_level_index(sym), "level index {sym}");
            assert_eq!(cp::SiPam4SymAtLevel(sym), si_pam4_sym_at_level(sym), "sym at level {sym}");
        }
        cases += 3;
    }
    for sym in [i32::MIN, i32::MAX, -1, 0] {
        // SAFETY: plain value arguments.
        unsafe {
            assert_eq!(bits(cp::SiPam4Map(sym)), bits(si_pam4_map(sym)), "map {sym}");
            assert_eq!(cp::SiPam4LevelIndex(sym), si_pam4_level_index(sym), "level index {sym}");
            assert_eq!(cp::SiPam4SymAtLevel(sym), si_pam4_sym_at_level(sym), "sym at level {sym}");
        }
    }

    let mut r = Rng::new(61);
    let t = 2.0 / 3.0;
    let mut vs = vec![0.0, -0.0, t, -t, 1.0, -1.0, 1.0 / 3.0, -1.0 / 3.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300, -1e300];
    for &e in &[t, -t, 0.0] {
        vs.push(f64::from_bits(e.to_bits() + 1));
        vs.push(f64::from_bits(e.to_bits().wrapping_sub(1)));
    }
    for _ in 0..20_000 {
        vs.push(r.range_f(-2.0, 2.0));
    }
    for v in vs {
        // SAFETY: plain value argument.
        assert_eq!(unsafe { cp::SiPam4Slice(v) }, si_pam4_slice(v), "slice {v}");
        cases += 1;
    }
    assert!(cases >= 10_000);
}

#[test]
fn precoder_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(62);
    let mut cases = 0;
    for _ in 0..12_000 {
        let n = r.below(48) as i32 - 3; // includes n <= 0
        let len = (n.max(0) as usize) + 2;
        let input: Vec<i32> = (0..len)
            .map(|_| match r.below(4) {
                0 => r.below(4) as i32,
                1 => r.below(16) as i32 - 8,
                2 => r.below(2_000_000) as i32 - 1_000_000,
                _ => (r.next() as i32) >> 8,
            })
            .collect();
        for decode in [false, true] {
            let (mut co, mut ro) = (vec![-99i32; len], vec![-99i32; len]);
            // SAFETY: both buffers hold at least max(n, 0) elements.
            unsafe {
                if decode {
                    cp::SiPam4Decode(input.as_ptr(), n, co.as_mut_ptr());
                } else {
                    cp::SiPam4Precode(input.as_ptr(), n, co.as_mut_ptr());
                }
            }
            if decode {
                si_pam4_decode(&input, n, &mut ro);
            } else {
                si_pam4_precode(&input, n, &mut ro);
            }
            assert_eq!(co, ro, "decode={decode} n={n} in={input:?}");
            cases += 1;
        }
    }
    assert!(cases >= 10_000);
}

fn pam4_params(r: &mut Rng) -> (f64, i32, f64) {
    let spui = if r.chance(1, 60) { r.pick(&[0, -2, 33, 100]) } else { r.pick(&[1, 2, 3, 4, 4, 5, 8]) };
    let loss = match r.below(8) {
        0 | 1 => 0.0,
        2 => -1.0,
        3 => f64::NAN,
        _ => r.range_f(0.5, 14.0),
    };
    let noise = match r.below(5) {
        0 | 1 => 0.0,
        2 => -0.2,
        3 => f64::NAN,
        _ => r.range_f(0.005, 0.5),
    };
    (loss, spui, noise)
}

fn rand_sym(r: &mut Rng) -> i32 {
    if r.chance(1, 25) { r.below(40) as i32 - 20 } else { r.below(4) as i32 }
}

fn compare_lane(sn: &SiNodeState, lane: usize, tag: &str) {
    let node = sn.node as i32;
    let l = lane as i32;
    let (mut ceyes, mut crlm) = ([0.0f64; 3], 0.0f64);
    // SAFETY: valid out-pointers.
    unsafe { cp::SiPam4Eyes(l, node, ceyes.as_mut_ptr(), &mut crlm) };
    let (reyes, rrlm) = si_pam4_eyes(sn, lane);
    assert_eq!((bits_of(&ceyes), bits(crlm)), (bits_of(&reyes), bits(rrlm)), "{tag}: eyes/rlm lane {lane}");

    let mut clev = [0.0f64; 4];
    // SAFETY: valid out-pointer.
    unsafe { cp::SiPam4Levels(l, node, clev.as_mut_ptr()) };
    assert_eq!(bits_of(&clev), bits_of(&si_pam4_levels(sn, lane)), "{tag}: levels lane {lane}");

    let (mut ser, mut ber, mut sy, mut se, mut be) = (-1.0f64, -1.0f64, -1i64, -1i64, -1i64);
    // SAFETY: valid out-pointers.
    unsafe { cp::SiPam4GetBer(l, node, &mut ser, &mut ber, &mut sy, &mut se, &mut be) };
    let (rser, rber, rsy, rse, rbe) = si_pam4_get_ber(sn, lane);
    assert_eq!((bits(ser), bits(ber), sy, se, be), (bits(rser), bits(rber), rsy, rse, rbe), "{tag}: ber lane {lane}");
}

#[test]
fn pam4_pipeline_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(63);
    let mut nodes = pool(BASE, NODES);

    // initialise the codec_si side first so the A4 comparison does not lazily re-initialise the channel under test
    for sn in nodes.iter_mut() {
        let p = cheap_params(&mut r);
        sync_configure(sn, Some(&p));
    }

    let mut cases = 0u32;
    for it in 0..14_000u32 {
        let ni = r.below(NODES as u64) as usize;
        let node = BASE + ni;
        let lane = rand_lane(&mut r);
        let sn = &mut nodes[ni];
        let tag = format!("op {it} node {node} lane {lane}");

        match r.below(20) {
            0..=9 => {
                // a block of 16 symbols; recovered symbols are compared when requested
                let mut syms = [0i32; SI_PAM4_BLK_UI];
                for s in syms.iter_mut() {
                    *s = rand_sym(&mut r);
                }
                let want_rec = r.chance(2, 3);
                let (mut crec, mut rrec) = ([-5i32; SI_PAM4_BLK_UI], [-5i32; SI_PAM4_BLK_UI]);
                // SAFETY: `syms`/`crec` hold SI_PAM4_BLK_UI entries (or the pointer is null).
                unsafe {
                    cp::SiPam4ProcessBlock(
                        syms.as_ptr(),
                        if want_rec { crec.as_mut_ptr() } else { std::ptr::null_mut() },
                        lane as i32,
                        node as i32,
                    )
                };
                si_pam4_process_block(sn, &syms, if want_rec { Some(&mut rrec[..]) } else { None }, lane);
                assert_eq!(crec, rrec, "{tag}: recovered");
                compare_lane(sn, lane, &tag);
            }
            10 | 11 => {
                let (loss, spui, noise) = pam4_params(&mut r);
                // SAFETY: plain value arguments.
                unsafe { cp::SiPam4Configure(node as i32, loss, spui, noise) };
                si_pam4_configure(sn, loss, spui, noise);
                compare_lane(sn, lane, &tag);
            }
            12 => {
                // SAFETY: plain value arguments.
                unsafe { cp::SiPam4ResetLane(lane as i32, node as i32) };
                si_pam4_reset_lane(sn, lane);
                compare_lane(sn, lane, &tag);
            }
            13 | 14 => {
                let tap = match r.below(4) {
                    0 => 0.0,
                    1 => -0.0,
                    2 => r.range_f(-0.3, 0.3),
                    _ => r.range_f(-2.0, 2.0),
                };
                // SAFETY: plain value arguments.
                unsafe { cp::SiPam4SetDfe(lane as i32, node as i32, tap) };
                si_pam4_set_dfe(sn, lane, tap);
            }
            15 => {
                // SAFETY: plain value arguments.
                unsafe { cp::SiPam4EyeReset(lane as i32, node as i32) };
                si_pam4_eye_reset(sn, lane);
                compare_lane(sn, lane, &tag);
            }
            16 => {
                // SAFETY: plain value arguments.
                unsafe { cp::SiPam4BerReset(lane as i32, node as i32) };
                si_pam4_ber_reset(sn, lane);
                compare_lane(sn, lane, &tag);
            }
            17 | 18 => {
                // equalizers shared with the NRZ path: TX-FFE and CTLE change the pipeline
                let (a, b, c) = (r.range_f(-0.3, 0.1), r.range_f(0.5, 1.2), r.range_f(-0.2, 0.2));
                let db = r.range_f(0.0, 9.0);
                // SAFETY: plain value arguments.
                unsafe {
                    pcievhost_cref::si_eq::SiTxFfeSetCoeffs(lane as i32, node as i32, a, b, c);
                    pcievhost_cref::si_eq::SiCtleSetPeaking(lane as i32, node as i32, db);
                }
                si_tx_ffe_set_coeffs(&mut sn.eq, lane, a, b, c);
                si_ctle_set_peaking(&mut sn.eq, lane, db);
            }
            _ => {
                let p = cheap_params(&mut r);
                sync_configure(sn, Some(&p));
            }
        }
        assert_node_equal(sn, &tag);
        cases += 1;
    }
    assert!(cases >= 10_000);

    for ni in 0..NODES {
        for lane in 0..SI_MAX_LANES {
            compare_lane(&nodes[ni], lane, "final");
        }
        assert_node_equal(&mut nodes[ni], "final");
    }
}
