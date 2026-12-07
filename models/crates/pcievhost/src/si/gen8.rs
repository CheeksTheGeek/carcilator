// SPDX-License-Identifier: GPL-3.0-or-later
//! PCIe Gen8 (256 GT/s PAM4) signal-integrity evaluation on the Gen6 PAM4 substrate. NEW (no C counterpart); see
//! `docs/design/pcie-gen8.md`. Same method as `si::gen7`: the Gen8 Nyquist is four times the Gen6 one (twice Gen7's), so the
//! loss of the same channel scales by `IL(4fN)/IL(fN)` of the `si_channel` loss model.

#![allow(clippy::needless_range_loop)]

use super::codec_si::SiNodeState;
use super::pam4::{
    si_pam4_ber_reset, si_pam4_configure, si_pam4_eye_reset, si_pam4_eyes, si_pam4_get_ber, si_pam4_process_block,
    si_pam4_reset_lane, si_pam4_set_dfe, SI_PAM4_BLK_UI, SI_PAM4_EYES,
};

/// PCIe 8.0 data rate (PAM4) = 2x Gen7 = 4x Gen6.
pub const SI_GEN8_GT_PER_S: f64 = 256.0;

/// Result of [`si_gen8_eval`] (same fields as `SiGen7Result`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SiGen8Result {
    /// Effective Gen8 Nyquist loss on this channel.
    pub nyquist_loss_db: f64,
    /// Smallest of the 3 PAM4 eyes (V).
    pub worst_eye_v: f64,
    /// Ratio of level mismatch.
    pub rlm: f64,
    /// PAM4 symbol error rate.
    pub ser: f64,
    /// PAM4 bit error rate.
    pub ber: f64,
}

/// `IL(4fN)/IL(fN)` for the si_channel loss model `IL(f)=L*(0.6*sqrt(f/fN)+0.4*f/fN)`: `0.6*2 + 0.4*4 = 2.8` (relative to
/// Gen6; Gen7's factor is ~1.6485, so Gen8/Gen7 = 2.8/1.6485 ~ 1.698, NOT the square of the Gen7 factor).
pub fn si_gen8_loss_scale() -> f64 {
    0.6 * 4.0f64.sqrt() + 0.4 * 4.0
}

/// The Gen8 Nyquist loss (dB) of a channel with `gen6_loss_db` at the Gen6 Nyquist.
pub fn si_gen8_nyquist_loss_db(gen6_loss_db: f64) -> f64 {
    gen6_loss_db * si_gen8_loss_scale()
}

/// One block of pseudo-random Gray symbols from the xorshift32 state.
fn fill_block(st: &mut u32, blk: &mut [i32; SI_PAM4_BLK_UI]) {
    for i in 0..SI_PAM4_BLK_UI {
        *st ^= *st << 13;
        *st ^= *st >> 17;
        *st ^= *st << 5;
        blk[i] = (*st & 3) as i32;
    }
}

/// Evaluate a lane at Gen8 on a channel with `gen6_loss_db` at the Gen6 Nyquist (as `si_gen7_eval`, with the Gen8 scale and
/// its own PRBS seed).
pub fn si_gen8_eval(
    sn: &mut SiNodeState,
    lane: usize,
    gen6_loss_db: f64,
    dfe_tap: f64,
    samples_per_ui: i32,
    noise_rms_v: f64,
    out: &mut SiGen8Result,
) {
    let loss = si_gen8_nyquist_loss_db(gen6_loss_db);
    out.nyquist_loss_db = loss;

    si_pam4_configure(sn, loss, samples_per_ui, noise_rms_v);
    si_pam4_reset_lane(sn, lane);
    si_pam4_set_dfe(sn, lane, dfe_tap);

    let mut st: u32 = 0x8E57u32 ^ ((sn.node * 16 + lane) as u32);
    let mut blk = [0i32; SI_PAM4_BLK_UI];
    for _ in 0..64 {
        fill_block(&mut st, &mut blk);
        si_pam4_process_block(sn, &blk, None, lane);
    }
    si_pam4_eye_reset(sn, lane);
    si_pam4_ber_reset(sn, lane);
    for _ in 0..6000 {
        fill_block(&mut st, &mut blk);
        si_pam4_process_block(sn, &blk, None, lane);
    }

    let (eyes, rlm) = si_pam4_eyes(sn, lane);
    let mut worst = eyes[0];
    for i in 1..SI_PAM4_EYES {
        if eyes[i] < worst {
            worst = eyes[i];
        }
    }
    out.worst_eye_v = worst;
    out.rlm = rlm;
    let (ser, ber, _, _, _) = si_pam4_get_ber(sn, lane);
    out.ser = ser;
    out.ber = ber;
}
