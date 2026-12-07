// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `flit6_codec`: C `Flit6CrcCalc`/`Flit6EccEncode`/`Flit6EccDecode`/`Flit6EccAlphaPower`/`Flit6EccLog`
//! against the Rust port on the same deterministic inputs.
#![allow(clippy::needless_range_loop)]
mod a2_common;
use a2_common::Rng;
use pcievhost::flit6_codec as rs;
use pcievhost_cref::flit6_codec as c;

#[test]
fn diff_gf_tables_exhaustive() {
    for i in -700..700 {
        assert_eq!(unsafe { c::Flit6EccAlphaPower(i) }, rs::flit6_ecc_alpha_power(i), "alpha^{i}");
    }
    for v in 0..=255u8 {
        assert_eq!(unsafe { c::Flit6EccLog(v) }, rs::flit6_ecc_log(v), "log {v}");
    }
}

#[test]
fn diff_crc_random_and_unit() {
    let mut r = Rng::new(0xC4C1);
    // every unit message (all 1936 single-bit messages), then random ones
    for byte in 0..242 {
        for bit in 0..8 {
            let mut m = [0u8; 242];
            m[byte] = 1 << bit;
            let (mut a, mut b) = ([0u8; 8], [0u8; 8]);
            unsafe { c::Flit6CrcCalc(m.as_ptr(), a.as_mut_ptr()) };
            rs::flit6_crc_calc(&m, &mut b);
            assert_eq!(a, b, "unit message ({byte},{bit})");
        }
    }
    for case in 0..20_000 {
        let mut m = [0u8; 256];
        match r.below(4) {
            0 => {}
            1 => m.fill(0xFF),
            _ => r.fill(&mut m),
        }
        let (mut a, mut b) = ([0u8; 8], [0u8; 8]);
        unsafe { c::Flit6CrcCalc(m.as_ptr(), a.as_mut_ptr()) };
        rs::flit6_crc_calc(&m, &mut b);
        assert_eq!(a, b, "crc case {case}");
    }
}

#[test]
fn diff_ecc_encode_decode() {
    let mut r = Rng::new(0xC4C2);
    let (mut n_ok, mut n_unc) = (0, 0);
    for case in 0..30_000 {
        let mut a = [0u8; 256];
        match r.below(6) {
            0 => {}
            1 => a.fill(0xFF),
            _ => r.fill(&mut a),
        }
        let mut b = a;
        unsafe { c::Flit6EccEncode(a.as_mut_ptr()) };
        rs::flit6_ecc_encode(&mut b);
        assert_eq!(a[..], b[..], "encode case {case}");

        // errors: none, 1, 2 (same or different interleave), 3, up to 8; any position 0..=255 (check/parity included)
        let nerr = match r.below(6) {
            0 => 0,
            1 | 2 => 1,
            3 => 2,
            4 => 3,
            _ => r.below(9),
        };
        let first_ilv = r.below(3);
        for k in 0..nerr {
            let pos = if r.chance(1, 2) && k < 2 {
                // pair inside one interleave's data symbols
                (3 * r.below(83) + first_ilv) as usize
            } else {
                r.below(256) as usize
            };
            a[pos] ^= r.byte() | 1;
        }
        b = a;
        let (mut ca, mut cb) = (-9, -9);
        let ra = unsafe { c::Flit6EccDecode(a.as_mut_ptr(), &mut ca) };
        let rb = rs::flit6_ecc_decode(&mut b, Some(&mut cb));
        assert_eq!((ra, ca), (rb, cb), "decode case {case} nerr {nerr}");
        assert_eq!(a[..], b[..], "decode buffer case {case}");
        if ra == 0 {
            n_ok += 1;
        } else {
            n_unc += 1;
        }

        // NULL corrected pointer
        let mut a2 = a;
        let mut b2 = a;
        a2[r.below(256) as usize] ^= r.byte() | 1;
        b2.copy_from_slice(&a2);
        let ra = unsafe { c::Flit6EccDecode(a2.as_mut_ptr(), std::ptr::null_mut()) };
        let rb = rs::flit6_ecc_decode(&mut b2, None);
        assert_eq!(ra, rb);
        assert_eq!(a2[..], b2[..]);
    }
    println!("diff_flit6_codec: {n_ok} decodable, {n_unc} flagged uncorrectable");
    assert!(n_ok > 1000 && n_unc > 100);
}

#[test]
fn diff_ecc_decode_every_single_and_double_error() {
    // exhaustive: every position x a few magnitudes for single errors; every pair of positions for double errors
    let mut r = Rng::new(0xC4C3);
    let mut base = [0u8; 256];
    r.fill(&mut base);
    unsafe { c::Flit6EccEncode(base.as_mut_ptr()) };
    for p in 0..256 {
        for &e in &[1u8, 2, 0x55, 0x80, 0xFF, r.byte() | 1] {
            let mut a = base;
            a[p] ^= e;
            let mut b = a;
            let (mut ca, mut cb) = (-9, -9);
            let ra = unsafe { c::Flit6EccDecode(a.as_mut_ptr(), &mut ca) };
            let rb = rs::flit6_ecc_decode(&mut b, Some(&mut cb));
            assert_eq!((ra, ca), (rb, cb), "single ({p},{e})");
            assert_eq!(a[..], b[..]);
        }
    }
    for p in 0..256 {
        for q in (p + 1)..256 {
            let mut a = base;
            a[p] ^= r.byte() | 1;
            a[q] ^= r.byte() | 1;
            let mut b = a;
            let (mut ca, mut cb) = (-9, -9);
            let ra = unsafe { c::Flit6EccDecode(a.as_mut_ptr(), &mut ca) };
            let rb = rs::flit6_ecc_decode(&mut b, Some(&mut cb));
            assert_eq!((ra, ca), (rb, cb), "double ({p},{q})");
            assert_eq!(a[..], b[..]);
        }
    }
}
