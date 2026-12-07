// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `si::noise` against the C `si_noise.c`: the PRNG word, the open-interval uniform and the Box-Muller
//! Gaussian are compared bit for bit (`f64::to_bits`) together with the advanced state.
#![allow(clippy::needless_range_loop)]
#[path = "common_si/mod.rs"]
mod common;

use common::*;
use pcievhost::si::noise::*;
use pcievhost_cref::si_noise as cn;

fn seeds(r: &mut Rng, n: usize) -> Vec<u32> {
    let mut v = vec![0u32, 1, 2, 0x9E37_79B9, 0xFFFF_FFFF, 0x8000_0000, 0x7FFF_FFFF, 0xDEAD_BEEF];
    for _ in 0..n {
        v.push(r.next() as u32);
    }
    v
}

#[test]
fn rand_u32_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(1);
    let mut cases = 0;
    for seed in seeds(&mut r, 400) {
        let (mut cs, mut rs) = (seed, seed);
        for _ in 0..64 {
            // SAFETY: `cs` is a valid state pointer.
            let c = unsafe { cn::SiNoiseRandU32(&mut cs) };
            let x = si_noise_rand_u32(&mut rs);
            assert_eq!((c, cs), (x, rs), "seed {seed:#x}");
            cases += 1;
        }
    }
    assert!(cases >= 10_000);
}

#[test]
fn uniform_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(2);
    let mut cases = 0;
    for seed in seeds(&mut r, 400) {
        let (mut cs, mut rs) = (seed, seed);
        for _ in 0..64 {
            // SAFETY: `cs` is a valid state pointer.
            let c = unsafe { cn::SiNoiseUniform(&mut cs) };
            let x = si_noise_uniform(&mut rs);
            assert_eq!((bits(c), cs), (bits(x), rs), "seed {seed:#x}");
            assert!(x > 0.0 && x < 1.0);
            cases += 1;
        }
    }
    assert!(cases >= 10_000);
}

#[test]
fn gaussian_matches_c() {
    let _g = c_lock();
    let mut r = Rng::new(3);
    let mut cases = 0;
    for seed in seeds(&mut r, 400) {
        let (mut cs, mut rs) = (seed, seed);
        for _ in 0..64 {
            // SAFETY: `cs` is a valid state pointer.
            let c = unsafe { cn::SiNoiseGaussian(&mut cs) };
            let x = si_noise_gaussian(&mut rs);
            assert_eq!((bits(c), cs), (bits(x), rs), "seed {seed:#x}");
            cases += 1;
        }
    }
    assert!(cases >= 10_000);
}

/// A long single stream from a codec_si style seed (the lane seed is `node*16 + lane + 1`).
#[test]
fn gaussian_long_stream_matches_c() {
    let _g = c_lock();
    for seed in [1u32, 17, 64 * 16] {
        let (mut cs, mut rs) = (seed, seed);
        for i in 0..200_000 {
            // SAFETY: `cs` is a valid state pointer.
            let c = unsafe { cn::SiNoiseGaussian(&mut cs) };
            let x = si_noise_gaussian(&mut rs);
            assert_eq!(bits(c), bits(x), "seed {seed} draw {i}");
        }
        assert_eq!(cs, rs);
    }
}
