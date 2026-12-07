// SPDX-License-Identifier: GPL-3.0-or-later
//! G2 differential test of `tlp_prefix`: the header-only C `TlpPrefixSkip` (through the `a2_*` wrapper in `shims.c`) against the
//! Rust port on random element buffers rich in Local/End-End prefixes, END and TERM codes, and every `maxelems` from 4 up.
#![allow(clippy::needless_range_loop)]
mod a2_common;
use a2_common::Rng;
use pcievhost::tlp_prefix as rs;
use pcievhost_cref::tlp_prefix as c;

/// First element of a DW: prefix of either kind, a normal header byte, END, TERM, or any 16-bit value.
fn first_elem(r: &mut Rng) -> u16 {
    match r.below(10) {
        0..=2 => (rs::TLP_PREFIX_FMT << 5) | (r.below(32) as u16), // any prefix, Type[4:0] random
        3 | 4 => 0x80,                                              // Local prefix
        5 => 0x90,                                                  // End-End prefix
        6 => rs::TLP_PREFIX_END_CODE,
        7 => rs::TLP_PREFIX_TERM_CODE,
        8 => r.below(0x100) as u16,
        _ => r.u32() as u16,
    }
}

#[test]
fn diff_skip_random() {
    let mut r = Rng::new(0x71B0);
    let (mut n_ok, mut n_bad, mut n_pfx) = (0, 0, 0);
    for case in 0..60_000 {
        let mut a = [0u16; 96];
        for dw in 0..24 {
            a[dw * 4] = first_elem(&mut r);
            for k in 1..4 {
                a[dw * 4 + k] = if r.chance(1, 2) { 0 } else { r.u32() as u16 };
            }
        }
        // bias: a run of prefixes of random length at the start, then a normal header
        if r.chance(1, 2) {
            let n = r.below(11) as usize;
            for dw in 0..n {
                a[dw * 4] = if r.chance(3, 4) { 0x80 } else { 0x90 };
            }
            if r.chance(3, 4) {
                a[n * 4] = r.below(0x80) as u16;
            }
        }
        let maxelems = if r.chance(1, 2) { 64 } else { r.range(4, 96) };
        let mut b = a;
        let (mut na, mut nb) = (-5, -5);
        let (ra, rb);
        if r.chance(1, 8) {
            ra = unsafe { c::a2_TlpPrefixSkip(a.as_mut_ptr(), maxelems, std::ptr::null_mut()) };
            rb = rs::tlp_prefix_skip(&mut b, maxelems, None);
            assert_eq!(ra, rb, "rc (NULL npfx) case {case}");
        } else {
            ra = unsafe { c::a2_TlpPrefixSkip(a.as_mut_ptr(), maxelems, &mut na) };
            rb = rs::tlp_prefix_skip(&mut b, maxelems, Some(&mut nb));
            assert_eq!((ra, na), (rb, nb), "rc/npfx case {case} maxelems {maxelems}");
        }
        assert_eq!(a[..], b[..], "buffer case {case} maxelems {maxelems}");
        if ra == 0 {
            n_ok += 1;
        } else {
            n_bad += 1;
        }
        if na > 0 {
            n_pfx += 1;
        }
    }
    println!("diff_tlp_prefix: {n_ok} well-formed, {n_bad} malformed, {n_pfx} with prefixes");
    assert!(n_ok > 5000 && n_bad > 5000 && n_pfx > 5000);
}
