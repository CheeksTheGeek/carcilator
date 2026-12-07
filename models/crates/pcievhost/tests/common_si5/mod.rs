// SPDX-License-Identifier: GPL-3.0-or-later
//! Shared helpers of the A5 differential tests (G2): C/Rust node synchronisation on top of `common_si` (the A4 helpers).
//! Declared next to it in each test: `#[path = "common_si/mod.rs"] mod common;` then `#[path = "common_si5/mod.rs"] mod common5;`.
#![allow(dead_code)]

use crate::common::*;
use pcievhost::si::codec_si::*;

/// Configure C node `sn.node` and the Rust state identically (`None` = defaults).
pub fn sync_configure(sn: &mut SiNodeState, p: Option<&SiParams>) {
    c_configure(sn.node, p);
    si_configure(sn, p);
}

/// `n` fresh Rust node states with indices `base..base + n`. The C library keeps the same indices in its statics, so a test
/// owns its range of nodes for its whole lifetime (each test binary is its own process).
pub fn pool(base: usize, n: usize) -> Vec<SiNodeState> {
    (base..base + n).map(SiNodeState::new).collect()
}

/// Random SI parameters biased to be cheap (small oversample factor) and to exercise noise, jitter and loss.
pub fn cheap_params(r: &mut Rng) -> SiParams {
    let spui = if r.chance(1, 80) { r.pick(&[0, -3, 33, 64]) } else { r.pick(&[1, 2, 2, 3, 4, 4, 5, 8]) };
    let loss = match r.below(8) {
        0 => 0.0,
        1 => 0.0,
        2 => -1.5,
        3 => f64::NAN,
        _ => r.range_f(0.5, 14.0),
    };
    let noise = match r.below(5) {
        0 => 0.0,
        1 => -0.1,
        _ => r.range_f(0.005, 0.5),
    };
    let rj = if r.chance(1, 2) { 0.0 } else { r.range_f(0.001, 0.2) };
    let dj = if r.chance(1, 2) { 0.0 } else { r.range_f(0.001, 0.15) };
    SiParams {
        samples_per_ui: spui,
        levels: r.pick(&[2, 2, 2, 4, 3, 0]),
        rng_seed: if r.chance(1, 2) { 0 } else { r.next() as u32 },
        ch_loss_nyquist_db: loss,
        noise_rms_v: noise,
        rj_rms_ui: rj,
        dj_pk_ui: dj,
    }
}

/// A lane index: usually valid, sometimes out of range.
pub fn rand_lane(r: &mut Rng) -> usize {
    if r.chance(1, 14) { SI_MAX_LANES + r.below(5) as usize } else { r.below(SI_MAX_LANES as u64) as usize }
}

/// `f64` slice as bit patterns.
pub fn bits_of(v: &[f64]) -> Vec<u64> {
    v.iter().map(|x| x.to_bits()).collect()
}
