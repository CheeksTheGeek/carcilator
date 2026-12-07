// SPDX-License-Identifier: GPL-3.0-or-later
//! C: si_noise.c/.h. Port: group A4 (PORTING.md).
//!
//! Phase E deterministic PRNG and Gaussian generator of the signal-integrity substrate. A per-lane xorshift32 PRNG
//! (seeded by the `codec_si` per-lane seed) is the single entropy source, so every impairment is deterministic given the
//! seed and replayable bit-for-bit. The state is a plain `u32` owned by the caller (`SiLaneState::rng`).

use crate::libm;

/// 2^32 as a double, for mapping a 32-bit word to the unit interval.
const SI_NOISE_TWO32: f64 = 4294967296.0;

/// pi as written in the C source (`M_PI`).
const M_PI: f64 = std::f64::consts::PI;

// C: si_noise.c:SiNoiseRandU32
/// Advance an xorshift32 state in place and return the next 32-bit word (Marsaglia; a zero state falls back to the
/// golden-ratio constant).
pub fn si_noise_rand_u32(state: &mut u32) -> u32 {
    let mut x = *state;
    if x == 0 {
        x = 0x9E37_79B9; // golden-ratio fallback; should never be needed
    }
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *state = x;
    x
}

// C: si_noise.c:SiNoiseUniform
/// Uniform deviate in the OPEN interval (0,1): the +0.5 / 2^32 mapping keeps `log()` of it finite.
pub fn si_noise_uniform(state: &mut u32) -> f64 {
    let r = si_noise_rand_u32(state);
    (r as f64 + 0.5) * (1.0 / SI_NOISE_TWO32)
}

// C: si_noise.c:SiNoiseGaussian
/// Zero-mean, unit-variance Gaussian deviate (Box-Muller, cosine branch; two uniforms per call).
pub fn si_noise_gaussian(state: &mut u32) -> f64 {
    let u1 = si_noise_uniform(state);
    let u2 = si_noise_uniform(state);
    let mag = (-2.0 * libm::log(u1)).sqrt();
    mag * libm::cos(2.0 * M_PI * u2)
}
