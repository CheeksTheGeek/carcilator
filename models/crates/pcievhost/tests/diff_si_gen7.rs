// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `si::gen7` against the C `si_gen7.c`: the Gen7 loss scaling (cheap, 10 000+ random inputs) and the
//! full Gen7 evaluation (PAM4 configure, 64 warm-up and 6000 measured blocks, eyes, RLM, SER/BER) are compared bit for bit,
//! the evaluation together with the whole SI state of the node afterwards. An evaluation drives 6064 blocks, so its case count
//! is below 10 000.
#![allow(clippy::needless_range_loop)]
#[path = "common_si/mod.rs"]
mod common;
#[path = "common_si5/mod.rs"]
mod common5;

use common::*;
use common5::*;
use pcievhost::si::gen7::*;
use pcievhost::si::pam4::*;
use pcievhost_cref::si_gen7 as cg;
use pcievhost_cref::si_pam4 as cp;

const BASE: usize = 0;
const NODES: usize = 10;

#[test]
fn loss_scaling_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(111);
    // SAFETY: no arguments.
    assert_eq!(bits(unsafe { cg::SiGen7LossScale() }), bits(si_gen7_loss_scale()));
    let mut cases = 0;
    for _ in 0..12_000 {
        let l = match r.below(8) {
            0 => 0.0,
            1 => -3.0,
            2 => f64::NAN,
            3 => f64::INFINITY,
            _ => r.range_f(0.0, 40.0),
        };
        // SAFETY: plain value argument.
        assert_eq!(bits(unsafe { cg::SiGen7NyquistLossDb(l) }), bits(si_gen7_nyquist_loss_db(l)), "loss {l}");
        cases += 1;
    }
    assert!(cases >= 10_000);
}

#[test]
fn gen7_eval_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(112);
    let mut nodes = pool(BASE, NODES);
    // codec_si side initialised first so the A4 comparison does not lazily re-initialise the channel under test
    for sn in nodes.iter_mut() {
        let p = cheap_params(&mut r);
        sync_configure(sn, Some(&p));
    }

    let mut cases = 0;
    for it in 0..150 {
        let ni = r.below(NODES as u64) as usize;
        let node = BASE + ni;
        let lane = r.below(16) as usize;
        let sn = &mut nodes[ni];
        let tag = format!("case {it} node {node} lane {lane}");

        let gen6_loss = match r.below(6) {
            0 => 0.0,
            1 => -1.0,
            _ => r.range_f(0.5, 8.0),
        };
        let dfe = if r.chance(1, 3) { 0.0 } else { r.range_f(-0.05, 0.2) };
        let spui = r.pick(&[1, 2, 2, 3, 4, 0]); // 0 sanitises to the default 32 (expensive): rare
        let spui = if spui == 0 && !r.chance(1, 30) { 2 } else { spui };
        let noise = match r.below(5) {
            0 => 0.0,
            1 => -0.1,
            _ => r.range_f(0.005, 0.2),
        };

        let mut cr = cg::SiGen7Result_t::default();
        // SAFETY: valid out-pointer.
        unsafe { cg::SiGen7Eval(lane as i32, node as i32, gen6_loss, dfe, spui, noise, &mut cr) };
        let mut rr = SiGen7Result::default();
        si_gen7_eval(sn, lane, gen6_loss, dfe, spui, noise, &mut rr);
        assert_eq!(
            [cr.nyquistLossDb.to_bits(), cr.worstEyeV.to_bits(), cr.rlm.to_bits(), cr.ser.to_bits(), cr.ber.to_bits()],
            [rr.nyquist_loss_db.to_bits(), rr.worst_eye_v.to_bits(), rr.rlm.to_bits(), rr.ser.to_bits(), rr.ber.to_bits()],
            "{tag}: result"
        );

        // the PAM4 lane state left behind
        let (mut eyes, mut rlm) = ([0.0f64; 3], 0.0f64);
        // SAFETY: valid out-pointers.
        unsafe { cp::SiPam4Eyes(lane as i32, node as i32, eyes.as_mut_ptr(), &mut rlm) };
        let (reyes, rrlm) = si_pam4_eyes(sn, lane);
        assert_eq!((bits_of(&eyes), bits(rlm)), (bits_of(&reyes), bits(rrlm)), "{tag}: eyes after");
        let mut lev = [0.0f64; 4];
        // SAFETY: valid out-pointer.
        unsafe { cp::SiPam4Levels(lane as i32, node as i32, lev.as_mut_ptr()) };
        assert_eq!(bits_of(&lev), bits_of(&si_pam4_levels(sn, lane)), "{tag}: levels after");
        assert_node_equal(sn, &tag);
        cases += 1;
    }
    assert!(cases >= 100);
}
