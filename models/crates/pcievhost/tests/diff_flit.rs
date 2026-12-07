// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `flit`: C `FlitPack`/`FlitUnpack` against the Rust port on random payloads of every length (in and out
//! of range), with injected byte errors, random garbage flits, and every optional output present or NULL.
#![allow(clippy::needless_range_loop)]
mod a2_common;
use a2_common::Rng;
use pcievhost::flit as rs;
use pcievhost_cref::flit as c;

#[test]
fn diff_pack_every_length() {
    let mut r = Rng::new(0xF117);
    for len in -3..=240 {
        for variant in 0..3 {
            let mut payload = [0u8; 256];
            r.fill(&mut payload);
            let (mut a, mut b) = ([0xA5u8; 256], [0xA5u8; 256]);
            let (ra, rb);
            if variant == 2 {
                // NULL payload pointer
                ra = unsafe { c::FlitPack(std::ptr::null(), len, a.as_mut_ptr()) };
                rb = rs::flit_pack(None, len, &mut b);
            } else {
                ra = unsafe { c::FlitPack(payload.as_ptr(), len, a.as_mut_ptr()) };
                rb = rs::flit_pack(Some(&payload), len, &mut b);
            }
            assert_eq!(ra, rb, "pack rc len {len}");
            assert_eq!(a[..], b[..], "pack flit len {len} variant {variant}");
        }
    }
}

#[test]
fn diff_unpack_with_errors() {
    let mut r = Rng::new(0xF118);
    let (mut n_good, mut n_bad) = (0, 0);
    for case in 0..30_000 {
        let len = if r.chance(1, 3) { 234 } else { r.range(0, 234) };
        let mut payload = [0u8; 256];
        r.fill(&mut payload);
        let mut flit = [0u8; 256];
        let rc = unsafe { c::FlitPack(payload.as_ptr(), len, flit.as_mut_ptr()) };
        assert_eq!(rc, 0);

        match r.below(8) {
            0 => {} // clean
            1 => r.fill(&mut flit), // garbage (length header too)
            2 => {
                // corrupt the length header only
                flit[0] = r.byte();
                flit[1] = r.byte();
            }
            3 => {
                // mutate payload, keep stale CRC, re-ECC is not done (so ECC sees errors too)
                flit[r.below(236) as usize] ^= r.byte() | 1;
                flit[r.below(236) as usize] ^= r.byte() | 1;
            }
            _ => {
                let n = 1 + r.below(5);
                for _ in 0..n {
                    flit[r.below(256) as usize] ^= r.byte() | 1;
                }
            }
        }

        let mut fa = flit;
        let mut fb = flit;
        let (mut oa, mut ob) = ([0x5Au8; 256], [0x5Au8; 256]);
        let (mut la, mut lb) = (-77, -77);
        let (mut ca, mut cb) = (-77, -77);
        let (mut ka, mut kb) = (-77, -77);
        // present/NULL combinations of the four optional outputs
        let mask = r.below(16);
        let pa = |m: u32, bit: u32, p: *mut i32| if m & bit != 0 { p } else { std::ptr::null_mut() };
        let ra = unsafe {
            c::FlitUnpack(
                fa.as_mut_ptr(),
                if mask & 1 != 0 { oa.as_mut_ptr() } else { std::ptr::null_mut() },
                pa(mask, 2, &mut la),
                pa(mask, 4, &mut ca),
                pa(mask, 8, &mut ka),
            )
        };
        let rb = rs::flit_unpack(
            &mut fb,
            if mask & 1 != 0 { Some(&mut ob[..]) } else { None },
            if mask & 2 != 0 { Some(&mut lb) } else { None },
            if mask & 4 != 0 { Some(&mut cb) } else { None },
            if mask & 8 != 0 { Some(&mut kb) } else { None },
        );
        assert_eq!(ra, rb, "unpack rc case {case}");
        assert_eq!((la, ca, ka), (lb, cb, kb), "unpack outputs case {case} mask {mask}");
        assert_eq!(oa[..], ob[..], "unpack payload case {case} mask {mask}");
        assert_eq!(fa[..], fb[..], "unpack flit-after case {case}");
        if ra == 0 {
            n_good += 1;
        } else {
            n_bad += 1;
        }
    }
    println!("diff_flit: {n_good} good, {n_bad} bad unpacks");
    assert!(n_good > 5000 && n_bad > 5000);
}
