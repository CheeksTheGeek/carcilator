// SPDX-License-Identifier: GPL-3.0-or-later
//! Differential test (G2) of `framing_gen3` against the C functions: token build/parse over every length and random and
//! mutated tokens, the tokenizer and the EDS sequencing check over random token streams (valid pieces, random corruption,
//! truncation), SKP OS build/parse, the block-format OS builders and the classifier. Return values and every output buffer
//! compared.

mod common;
use common::Rng;
use pcievhost::consts::{GEN3_EDB_TOKEN, GEN3_IDL_TOKEN, GEN3_SDP_TOKEN, GEN3_SDP_TOKEN1, GEN3_SKP_END_SYM, GEN3_SKP_SYM};
use pcievhost::framing_gen3 as rf;
use pcievhost_cref::framing_gen3 as cf;

fn rand_bytes(r: &mut Rng, n: usize) -> Vec<u8> {
    (0..n).map(|_| r.byte()).collect()
}

#[test]
fn stp_token_matches_c_for_every_length_and_random_tokens() {
    for len in 0..=0x1000u32 {
        let (mut a, mut c) = ([0u8; 4], [0u8; 4]);
        rf::gen3_build_stp_token(len, &mut a);
        unsafe { cf::Gen3BuildStpToken(len, c.as_mut_ptr()) };
        assert_eq!(a, c, "build {len}");
    }
    let mut r = Rng::new(0x57);
    for _ in 0..50_000 {
        let len = r.u32();
        let (mut a, mut c) = ([0u8; 4], [0u8; 4]);
        rf::gen3_build_stp_token(len, &mut a);
        unsafe { cf::Gen3BuildStpToken(len, c.as_mut_ptr()) };
        assert_eq!(a, c);

        // parse: the valid token, a mutated one, and a random one; the length out-parameter only when parse succeeds
        let mut tok = a;
        match r.below(3) {
            0 => {}
            1 => tok[r.below(4) as usize] ^= 1 << r.below(8),
            _ => tok = [r.byte(), r.byte(), r.byte(), r.byte()],
        }
        let (mut al, mut cl) = (0xDEAD_BEEFu32, 0xDEAD_BEEFu32);
        let ar = rf::gen3_parse_stp_token(&tok, Some(&mut al));
        let cr = unsafe { cf::Gen3ParseStpToken(tok.as_ptr(), &mut cl) };
        assert_eq!((ar, al), (cr, cl), "parse {tok:x?}");
        assert_eq!(rf::gen3_parse_stp_token(&tok, None), cr);
    }
}

#[test]
fn sdp_and_eds_tokens_match_c() {
    let (mut a, mut c) = ([0u8; 2], [0u8; 2]);
    rf::gen3_build_sdp_token(&mut a);
    unsafe { cf::Gen3BuildSdpToken(c.as_mut_ptr()) };
    assert_eq!(a, c);
    let (mut a, mut c) = ([0u8; 4], [0u8; 4]);
    rf::gen3_build_eds_token(&mut a);
    unsafe { cf::Gen3BuildEdsToken(c.as_mut_ptr()) };
    assert_eq!(a, c);

    let mut r = Rng::new(0x5D);
    for _ in 0..20_000 {
        let mut t = [0u8; 4];
        rf::gen3_build_eds_token(&mut t);
        if r.below(2) == 0 {
            t[r.below(4) as usize] ^= 1 << r.below(8);
        }
        if r.below(8) == 0 {
            t = [r.byte(), r.byte(), r.byte(), r.byte()];
        }
        assert_eq!(rf::gen3_parse_eds_token(&t), unsafe { cf::Gen3ParseEdsToken(t.as_ptr()) }, "{t:x?}");

        let mut s = [GEN3_SDP_TOKEN as u8, GEN3_SDP_TOKEN1 as u8];
        if r.below(2) == 0 {
            s[r.below(2) as usize] ^= 1 << r.below(8);
        }
        assert_eq!(rf::gen3_parse_sdp_token(&s), unsafe { cf::Gen3ParseSdpToken(s.as_ptr()) }, "{s:x?}");
    }
}

/// A random data-block byte stream built from valid pieces, then maybe corrupted or truncated.
fn rand_stream(r: &mut Rng) -> Vec<u8> {
    let mut s: Vec<u8> = Vec::new();
    for _ in 0..r.below(8) {
        match r.below(6) {
            0 => s.extend(std::iter::repeat_n(GEN3_IDL_TOKEN as u8, 1 + r.below(6) as usize)),
            1 => {
                let len = r.below(12);
                let mut t = [0u8; 4];
                rf::gen3_build_stp_token(len, &mut t);
                s.extend_from_slice(&t);
                s.extend(rand_bytes(r, len as usize * 4));
            }
            2 => {
                s.extend_from_slice(&[GEN3_SDP_TOKEN as u8, GEN3_SDP_TOKEN1 as u8]);
                s.extend(rand_bytes(r, 6));
            }
            3 => s.extend(std::iter::repeat_n(GEN3_EDB_TOKEN as u8, 4)),
            4 => s.extend_from_slice(&[0x1F, 0x80, 0x90, 0x00]),
            _ => {
                let n = 1 + r.below(5) as usize;
                s.extend(rand_bytes(r, n))
            }
        }
    }
    match r.below(6) {
        0 if !s.is_empty() => {
            let i = r.below(s.len() as u32) as usize;
            s[i] ^= 1 << r.below(8);
        }
        1 if !s.is_empty() => {
            let n = r.below(s.len() as u32) as usize;
            s.truncate(n);
        }
        _ => {}
    }
    s
}

#[test]
fn tokenize_and_eds_check_match_c_over_random_streams() {
    let mut r = Rng::new(0x70C);
    let mut kinds = [0usize; 12];
    for case in 0..60_000 {
        let s = rand_stream(&mut r);
        let nbytes = s.len() as i32;
        let max_out = [-1, 0, 1, 2, 4, 16, 32][r.below(7) as usize];
        let mut aout = [rf::Gen3Token::default(); 32];
        let mut cout = [cf::Gen3Token::default(); 32];
        let an = rf::gen3_tokenize(&s, nbytes, &mut aout, max_out);
        let cn = unsafe { cf::Gen3Tokenize(s.as_ptr(), nbytes, cout.as_mut_ptr(), max_out) };
        assert_eq!(an, cn, "case {case} {s:x?} max_out {max_out}");
        if an >= 0 {
            kinds[an.min(11) as usize] += 1;
        }
        for i in 0..32 {
            let a = (aout[i].kind as i32, aout[i].byte_offset, aout[i].length_bytes);
            let c = (cout[i].kind, cout[i].byte_offset, cout[i].length_bytes);
            assert_eq!(a, c, "case {case} record {i} {s:x?}");
        }
        for fo in 0..2 {
            assert_eq!(
                rf::gen3_validate_eds_before_os(&s, nbytes, fo),
                unsafe { cf::Gen3ValidateEdsBeforeOs(s.as_ptr(), nbytes, fo) },
                "validate case {case} fo {fo} {s:x?}"
            );
        }
    }
    assert!(kinds.iter().skip(2).any(|&k| k > 100), "the streams never produced multi-record tokenizations: {kinds:?}");
}

#[test]
fn tokenize_error_codes_are_all_reached_and_match_c() {
    // Every negative code of the C tokenizer, by construction.
    let mut stp10 = [0u8; 4];
    rf::gen3_build_stp_token(10, &mut stp10);
    let mut stp1 = [0u8; 4];
    rf::gen3_build_stp_token(1, &mut stp1);
    let mut corrupt = stp1;
    corrupt[3] ^= 1;
    let cases: Vec<(Vec<u8>, i32)> = vec![
        (vec![GEN3_EDB_TOKEN as u8; 3], -3),
        (vec![GEN3_EDB_TOKEN as u8, GEN3_EDB_TOKEN as u8, 0, GEN3_EDB_TOKEN as u8], -4),
        (vec![GEN3_SDP_TOKEN as u8, GEN3_SDP_TOKEN1 as u8, 0], -5),
        (vec![GEN3_SDP_TOKEN as u8, 0, 0, 0, 0, 0, 0, 0], -6),
        (vec![0xF0, 0, 0], -7),
        (corrupt.to_vec(), -8),
        (stp10.to_vec(), -9),
        (vec![0x55], -10),
        (vec![0x1F, 0x80], -11),
        (vec![0x1F, 0x80, 0x90, 0x01], -12),
        (vec![0x1F, 0x80, 0x90, 0x00, 0x00], -13),
    ];
    for (s, want) in cases {
        let mut aout = [rf::Gen3Token::default(); 4];
        let mut cout = [cf::Gen3Token::default(); 4];
        let an = rf::gen3_tokenize(&s, s.len() as i32, &mut aout, 4);
        let cn = unsafe { cf::Gen3Tokenize(s.as_ptr(), s.len() as i32, cout.as_mut_ptr(), 4) };
        assert_eq!((an, cn), (want, want), "{s:x?}");
    }
    // -2: record buffer overflow
    let s = [0u8, 0xC0, 0xC0, 0xC0, 0xC0, 0, 0xC0, 0xC0, 0xC0, 0xC0, 0];
    let mut aout = [rf::Gen3Token::default(); 2];
    let mut cout = [cf::Gen3Token::default(); 2];
    assert_eq!(rf::gen3_tokenize(&s, s.len() as i32, &mut aout, 2), -2);
    assert_eq!(unsafe { cf::Gen3Tokenize(s.as_ptr(), s.len() as i32, cout.as_mut_ptr(), 2) }, -2);
}

#[test]
fn skp_os_matches_c() {
    let mut r = Rng::new(0x5C9);
    for _ in 0..20_000 {
        let (lfsr, parity) = (r.u32(), r.u32() as i32);
        let (mut abuf, mut cbuf) = ([0xEEu8; 16], [0xEEu8; 16]);
        let (mut alen, mut clen) = (-1, -1);
        let ar = rf::gen3_build_skp_os(lfsr, parity, &mut abuf, &mut alen);
        let cr = unsafe { cf::Gen3BuildSkpOs(lfsr, parity, cbuf.as_mut_ptr(), &mut clen) };
        assert_eq!((ar, alen, abuf), (cr, clen, cbuf));

        // parse: the valid OS, a mutated/truncated one, or random bytes biased to SKP symbols
        let mut buf: Vec<u8> = abuf[..alen as usize].to_vec();
        match r.below(5) {
            0 => {}
            1 => {
                let i = r.below(buf.len() as u32) as usize;
                buf[i] ^= 1 << r.below(8)
            }
            2 => buf.truncate(r.below(buf.len() as u32 + 1) as usize),
            3 => {
                let run = r.below(10) as usize;
                let tail = r.below(6) as usize;
                buf = std::iter::repeat_n(GEN3_SKP_SYM as u8, run)
                    .chain(std::iter::once(GEN3_SKP_END_SYM as u8))
                    .chain(rand_bytes(&mut r, tail))
                    .collect();
            }
            _ => {
                let n = r.below(14) as usize;
                buf = rand_bytes(&mut r, n);
                for b in buf.iter_mut() {
                    if r.below(2) == 0 {
                        *b = GEN3_SKP_SYM as u8;
                    }
                }
            }
        }
        // the length argument may also be smaller than the buffer
        let len = if r.below(4) == 0 && !buf.is_empty() { r.below(buf.len() as u32 + 1) as i32 } else { buf.len() as i32 };
        let (mut al, mut cl, mut ap, mut cp) = (0xAAAA_AAAAu32, 0xAAAA_AAAAu32, -77, -77);
        let ar = rf::gen3_parse_skp_os(&buf, len, Some(&mut al), Some(&mut ap));
        let cr = unsafe { cf::Gen3ParseSkpOs(buf.as_ptr(), len, &mut cl, &mut cp) };
        assert_eq!((ar, al, ap), (cr, cl, cp), "{buf:x?} len {len}");
        assert_eq!(rf::gen3_parse_skp_os(&buf, len, None, None), cr);
    }
}

#[test]
fn block_ordered_sets_and_classifier_match_c() {
    type RustBuilder = fn(&mut [u8], &mut i32) -> i32;
    type CBuilder = unsafe extern "C" fn(*mut u8, *mut i32) -> i32;
    let builders: [(RustBuilder, CBuilder); 4] = [
        (rf::gen3_build_sds, cf::Gen3BuildSds),
        (rf::gen3_build_eios, cf::Gen3BuildEios),
        (rf::gen3_build_fts, cf::Gen3BuildFts),
        (rf::gen3_build_eieos, cf::Gen3BuildEieos),
    ];
    for (ab, cb) in builders {
        let (mut a, mut c) = ([0xEEu8; 24], [0xEEu8; 24]);
        let (mut al, mut cl) = (-1, -1);
        let ar = ab(&mut a, &mut al);
        let cr = unsafe { cb(c.as_mut_ptr(), &mut cl) };
        assert_eq!((ar, al, a), (cr, cl, c));
    }

    // classifier: every first symbol with every second symbol, and a range of lengths
    for first in 0..=255u8 {
        for second in [0u8, 0xFF, 0x55, 0x01] {
            for len in [-1, 0, 1, 2, 3, 16] {
                let buf = [first, second, 0, 0];
                let l = len.min(4);
                let a = rf::gen3_classify_os(&buf, l) as i32;
                let c = unsafe { cf::Gen3ClassifyOs(buf.as_ptr(), l) };
                assert_eq!(a, c, "{first:x} {second:x} {len}");
            }
        }
    }
}
