// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_si_gen7.c` (Phase-X PCIe Gen7 128 GT/s preview KAT, Movement V gate X): same vectors, same
//! expected values. The four tests run in order over one node inside one `#[test]`, as the C `main`.
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::needless_range_loop, clippy::excessive_precision)]
use pcievhost::si::codec_si::*;
use pcievhost::si::gen7::*;
use pcievhost::si::pam4::*;

const NODE: usize = 0;
const LANE: usize = 0;
const SPUI: i32 = 16;

fn report(name: &str, ok: bool) {
    println!("[{}] {}", if ok { "PASS" } else { "FAIL" }, name);
    assert!(ok, "{name}");
}

fn fill(st: &mut u32, blk: &mut [i32; SI_PAM4_BLK_UI]) {
    for i in 0..SI_PAM4_BLK_UI {
        *st ^= *st << 13;
        *st ^= *st >> 17;
        *st ^= *st << 5;
        blk[i] = (*st & 3) as i32;
    }
}

/// Gen6 PAM4 baseline at a raw Nyquist loss (no Gen7 rescale): `(worst eye, ber)`.
fn pam4_eval(sn: &mut SiNodeState, lane: usize, loss_db: f64, dfe: f64, noise: f64) -> (f64, f64) {
    si_pam4_configure(sn, loss_db, SPUI, noise);
    si_pam4_reset_lane(sn, lane);
    si_pam4_set_dfe(sn, lane, dfe);
    let mut st: u32 = 0xBEEFu32 ^ ((sn.node * 16 + lane) as u32);
    let mut blk = [0i32; SI_PAM4_BLK_UI];
    for _ in 0..64 {
        fill(&mut st, &mut blk);
        si_pam4_process_block(sn, &blk, None, lane);
    }
    si_pam4_eye_reset(sn, lane);
    si_pam4_ber_reset(sn, lane);
    for _ in 0..6000 {
        fill(&mut st, &mut blk);
        si_pam4_process_block(sn, &blk, None, lane);
    }
    let (eyes, _rlm) = si_pam4_eyes(sn, lane);
    let mut w = eyes[0];
    for i in 1..SI_PAM4_EYES {
        if eyes[i] < w {
            w = eyes[i];
        }
    }
    let (_, ber, _, _, _) = si_pam4_get_ber(sn, lane);
    (w, ber)
}

#[test]
fn si_gen7_kat() {
    let mut sn = SiNodeState::new(NODE);
    si_init(&mut sn);
    println!("=== Phase-X PCIe Gen7 (128 GT/s) preview KAT (Movement V, Gate X) ===");

    // 1. loss scaling. Independent known-answer: the spec formula scale = IL(2fN)/IL(fN) = 0.6*sqrt(2) + 0.4*2 evaluates to
    //    the pinned decimal literal below (hand-computed: 0.6*1.4142135623730951 + 0.8 = 1.6485281374238571). We assert
    //    against that literal -- NOT against a re-evaluation of the same expression the implementation uses -- and assert
    //    the 4 dB loss against an independently computed product.
    const EXPECT_SCALE: f64 = 1.6485281374238571; // pinned literal, spec-derived by hand
    const EXPECT_LOSS_4DB: f64 = 6.5941125496954283; // 4.0 * EXPECT_SCALE, hand-computed
    let scale = si_gen7_loss_scale();
    println!("    Gen7 loss scale = {scale:.4} (Gen6 4 dB -> Gen7 {:.3} dB)", si_gen7_nyquist_loss_db(4.0));
    report(
        "Test 1: Gen7 Nyquist loss = 0.6*sqrt(2)+0.4*2 ~= 1.6485x Gen6",
        (scale - EXPECT_SCALE).abs() < 1e-9
            && (si_gen7_nyquist_loss_db(4.0) - EXPECT_LOSS_4DB).abs() < 1e-9
            && scale > 1.6
            && scale < 1.7,
    );

    // 2. Gen7 eye more closed than Gen6 on the same physical channel
    let (g6eye, _g6ber) = pam4_eval(&mut sn, LANE, 4.0, 0.0, 0.04);
    let mut g7 = SiGen7Result::default();
    si_gen7_eval(&mut sn, LANE, 4.0, 0.0, SPUI, 0.04, &mut g7);
    println!(
        "    same line (Gen6 4 dB): Gen6 worst eye={g6eye:+.4} V  ->  Gen7 ({:.2} dB) worst eye={:+.4} V",
        g7.nyquist_loss_db, g7.worst_eye_v
    );
    report("Test 2: the Gen7 worst PAM4 eye is more closed than Gen6 on the same line", g7.worst_eye_v < g6eye);

    // 3. PAM4 DFE opens the Gen7 eye
    let mut g7nodfe = SiGen7Result::default();
    let mut g7dfe = SiGen7Result::default();
    si_gen7_eval(&mut sn, LANE, 5.0, 0.00, SPUI, 0.03, &mut g7nodfe);
    si_gen7_eval(&mut sn, LANE, 5.0, 0.12, SPUI, 0.03, &mut g7dfe);
    println!("    Gen7 @ Gen6-5 dB: worst eye no-DFE={:+.4} V  ->  +DFE={:+.4} V", g7nodfe.worst_eye_v, g7dfe.worst_eye_v);
    report("Test 3: the PAM4 DFE opens the Gen7 worst eye vs no-DFE", g7dfe.worst_eye_v > g7nodfe.worst_eye_v);

    // 4. Gen7 raw BER > Gen6 at the same noise
    let mut g7b = SiGen7Result::default();
    let (_, g6b) = pam4_eval(&mut sn, LANE, 4.0, 0.0, 0.06);
    si_gen7_eval(&mut sn, LANE, 4.0, 0.0, SPUI, 0.06, &mut g7b);
    println!("    same noise: Gen6 BER={g6b:.3e}   Gen7 BER={:.3e}", g7b.ber);
    report("Test 4: the Gen7 raw PAM4 BER exceeds Gen6 at the same noise (motivates FEC)", g7b.ber > g6b);

    println!("SUMMARY: PASS (all 4 tests passed)");
}
