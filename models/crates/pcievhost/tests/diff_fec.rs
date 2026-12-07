// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `fec`: the C `FecEncode`/`FecDecode` (through `pcievhost-cref`) against the Rust port on the same
//! deterministic pseudo-random blocks, with injected byte errors (correctable and uncorrectable) and out-of-range lengths.
#![allow(clippy::needless_range_loop)]
mod a2_common;
use a2_common::Rng;
use pcievhost::fec::{fec_decode, fec_encode};
use pcievhost_cref::fec as c;

const BUF: usize = 800;

fn rand_len(r: &mut Rng) -> i32 {
    match r.below(10) {
        0..=4 => 256,
        5 => r.range(-3, 14),
        6 => r.range(760, 790),
        _ => r.range(13, 765),
    }
}

/// Inject `n` random byte errors at random positions of the first `len` bytes (positions may repeat).
fn inject(r: &mut Rng, buf: &mut [u8], len: i32, n: u32) {
    if len <= 0 {
        return;
    }
    for _ in 0..n {
        let pos = r.below(len as u32) as usize;
        buf[pos] ^= r.byte() | 1;
    }
}

#[test]
fn diff_encode_every_length() {
    // every length in range, several data patterns each
    let mut r = Rng::new(0xFEC0);
    for len in -2..=(BUF as i32 - 4) {
        for pat in 0..4 {
            let mut a = [0u8; BUF];
            match pat {
                0 => {}
                1 => a.fill(0xFF),
                _ => r.fill(&mut a),
            }
            let mut b = a;
            unsafe { c::FecEncode(a.as_mut_ptr(), len) };
            fec_encode(&mut b, len);
            assert_eq!(a[..], b[..], "encode len {len} pat {pat}");
        }
    }
}

#[test]
fn diff_encode_decode_random() {
    let mut r = Rng::new(0xFEC1);
    let mut n_corr = 0;
    let mut n_unc = 0;
    for case in 0..30_000 {
        let len = rand_len(&mut r);
        let mut base = [0u8; BUF];
        r.fill(&mut base);

        let mut a = base;
        let mut b = base;
        unsafe { c::FecEncode(a.as_mut_ptr(), len) };
        fec_encode(&mut b, len);
        assert_eq!(a[..], b[..], "encode case {case} len {len}");

        // decode: clean, then with 0..=9 injected errors over the whole block (parity included)
        let nerr = match r.below(4) {
            0 => 0,
            1 => r.below(3),
            2 => r.below(7),
            _ => r.below(10),
        };
        inject(&mut r, &mut a, len, nerr);
        b = a;
        let (mut ca, mut cb) = (-9, -9);
        let ra = unsafe { c::FecDecode(a.as_mut_ptr(), len, &mut ca) };
        let rb = fec_decode(&mut b, len, Some(&mut cb));
        assert_eq!((ra, ca), (rb, cb), "decode case {case} len {len} nerr {nerr}");
        assert_eq!(a[..], b[..], "decode buffer case {case} len {len} nerr {nerr}");
        if ra == 0 && ca > 0 {
            n_corr += 1;
        }
        if ra != 0 {
            n_unc += 1;
        }

        // the NULL `corrected` pointer
        let mut a2 = a;
        let mut b2 = a;
        inject(&mut r, &mut a2, len, 2);
        b2.copy_from_slice(&a2);
        let ra = unsafe { c::FecDecode(a2.as_mut_ptr(), len, std::ptr::null_mut()) };
        let rb = fec_decode(&mut b2, len, None);
        assert_eq!(ra, rb, "decode(NULL) case {case}");
        assert_eq!(a2[..], b2[..], "decode(NULL) buffer case {case}");
    }
    println!("diff_fec: {n_corr} corrected cases, {n_unc} uncorrectable cases");
    assert!(n_corr > 1000 && n_unc > 1000, "the generator must reach both outcomes");
}

#[test]
fn diff_decode_structured_errors() {
    // 256-byte flits, 1..=3 errors confined to one interleave (the RS t=2 boundary), burst errors, and error-in-parity
    let mut r = Rng::new(0xFEC2);
    for case in 0..20_000 {
        let mut a = [0u8; BUF];
        r.fill(&mut a[..256]);
        unsafe { c::FecEncode(a.as_mut_ptr(), 256) };
        let mut b = a;
        match r.below(3) {
            0 => {
                // k errors in one interleave
                let ilv = r.below(3) as usize;
                let k = 1 + r.below(4);
                for _ in 0..k {
                    let sym = r.below(81) as usize; // data symbols of the interleave
                    let pos = sym * 3 + ilv;
                    a[pos] ^= r.byte() | 1;
                }
            }
            1 => {
                // burst of 1..=8 consecutive bytes anywhere
                let n = 1 + r.below(8) as usize;
                let at = r.below(256 - n as u32) as usize;
                for i in 0..n {
                    a[at + i] ^= r.byte() | 1;
                }
            }
            _ => {
                // errors in the parity tail
                let k = 1 + r.below(5);
                for _ in 0..k {
                    a[244 + r.below(12) as usize] ^= r.byte() | 1;
                }
            }
        }
        b.copy_from_slice(&a);
        let (mut ca, mut cb) = (-9, -9);
        let ra = unsafe { c::FecDecode(a.as_mut_ptr(), 256, &mut ca) };
        let rb = fec_decode(&mut b, 256, Some(&mut cb));
        assert_eq!((ra, ca), (rb, cb), "case {case}");
        assert_eq!(a[..], b[..], "buffer case {case}");
    }
}
