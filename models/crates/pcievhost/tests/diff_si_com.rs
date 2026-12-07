// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `si::com` against the C `si_com.c`: the COM value and the whole `SiComResult_t` breakdown are
//! compared bit for bit on random channels, with and without the converged equalizer, together with the SI state of the node
//! (channel, equalizer, params) afterwards. The equalizer search is expensive, so only part of the cases apply it.
#![allow(clippy::needless_range_loop)]
#[path = "common_si/mod.rs"]
mod common;
#[path = "common_si5/mod.rs"]
mod common5;

use common::*;
use common5::*;
use pcievhost::si::codec_si::*;
use pcievhost::si::com::*;
use pcievhost_cref::si_com as cc;

const BASE: usize = 0;
const NODES: usize = 24;

fn result_bits(r: &SiComResult) -> Vec<u64> {
    let mut v = vec![r.apply_eq as u64, r.spui as u32 as u64, r.ncursors as u32 as u64, r.cursor_idx as u32 as u64];
    v.extend(bits_of(&r.p));
    v.extend(bits_of(&[
        r.a_signal, r.sigma_isi, r.sigma_noise, r.sigma_xtalk, r.sigma_total, r.q_target, r.com_db, r.eq_cm1, r.eq_dfe,
    ]));
    v
}

fn cresult_bits(r: &cc::SiComResult_t) -> Vec<u64> {
    let mut v = vec![(r.applyEq != 0) as u64, r.spui as u32 as u64, r.ncursors as u32 as u64, r.cursorIdx as u32 as u64];
    v.extend(bits_of(&r.p));
    v.extend(bits_of(&[
        r.aSignal, r.sigmaIsi, r.sigmaNoise, r.sigmaXtalk, r.sigmaTotal, r.qTarget, r.comDb, r.eqCm1, r.eqDfe,
    ]));
    v
}

/// Parameters for the COM cases: any oversample factor without the EQ search, small ones with it (the search is
/// 48 candidates x 320 symbols).
fn com_params(r: &mut Rng, eq: bool) -> SiParams {
    let mut p = cheap_params(r);
    if !eq {
        p.samples_per_ui = if r.chance(1, 6) { r.pick(&[0, 16, 32, 33, 7, 12]) } else { p.samples_per_ui };
    } else if p.samples_per_ui < 1 || p.samples_per_ui > 3 {
        p.samples_per_ui = r.pick(&[1, 2, 3]);
    }
    p
}

#[test]
fn com_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(71);
    let mut nodes = pool(BASE, NODES);
    let mut cases = 0u32;

    for it in 0..11_000u32 {
        let ni = r.below(NODES as u64) as usize;
        let node = BASE + ni;
        let lane = rand_lane(&mut r);
        let sn = &mut nodes[ni];
        let apply_eq = r.chance(1, 60);
        let tag = format!("case {it} node {node} lane {lane} eq {apply_eq}");

        // either a fresh configuration, or the state left by the previous case (installed EQ, channel history)
        if r.chance(3, 4) {
            let p = com_params(&mut r, apply_eq);
            sync_configure(sn, Some(&p));
        }
        if r.chance(1, 3) && !apply_eq {
            // pre-install a random equalizer so the pulse response is taken through the TX-FFE / CTLE
            let (a, b, c) = (r.range_f(-0.3, 0.1), r.range_f(0.6, 1.2), r.range_f(-0.2, 0.2));
            let db = r.range_f(0.0, 9.0);
            let (dn, dt) = (r.range_f(0.0, 0.2), r.range_f(0.0, 0.1));
            // SAFETY: plain value arguments; `taps` outlives the call.
            unsafe {
                pcievhost_cref::si_eq::SiTxFfeSetCoeffs(lane as i32, node as i32, a, b, c);
                pcievhost_cref::si_eq::SiCtleSetPeaking(lane as i32, node as i32, db);
                pcievhost_cref::si_eq::SiDfeSetTaps(lane as i32, node as i32, 2, [dn, dt].as_ptr());
            }
            pcievhost::si::eq::si_tx_ffe_set_coeffs(&mut sn.eq, lane, a, b, c);
            pcievhost::si::eq::si_ctle_set_peaking(&mut sn.eq, lane, db);
            pcievhost::si::eq::si_dfe_set_taps(&mut sn.eq, lane, 2, Some(&[dn, dt]));
        }

        if r.chance(3, 4) {
            let mut cr = cc::SiComResult_t::default();
            // SAFETY: valid out-pointer.
            let cv = unsafe { cc::SiComComputeEx(lane as i32, node as i32, apply_eq as i32, &mut cr) };
            let mut rr = SiComResult::default();
            let rv = si_com_compute_ex(sn, lane, apply_eq, Some(&mut rr));
            assert_eq!(bits(cv), bits(rv), "{tag}: com");
            assert_eq!(cresult_bits(&cr), result_bits(&rr), "{tag}: breakdown");
        } else {
            // SAFETY: plain value arguments.
            let cv = unsafe { cc::SiComCompute(lane as i32, node as i32, apply_eq as i32) };
            let rv = si_com_compute(sn, lane, apply_eq);
            assert_eq!(bits(cv), bits(rv), "{tag}: com (no breakdown)");
        }
        assert_node_equal(sn, &tag);
        cases += 1;
    }
    assert!(cases >= 10_000);
}
