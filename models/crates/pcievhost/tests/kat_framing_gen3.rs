// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_framing_gen3.c`: host KAT (round-trip / self-consistency) tests for the Gen3 128b/130b token framing
//! and block-format ordered sets (Gate G3a). Same vectors, same expected values.

use pcievhost::consts::{
    GEN3_EDB_TOKEN, GEN3_EDB_TOKEN_BYTES, GEN3_IDL_TOKEN, GEN3_SDP_DLLP_BYTES, GEN3_SDP_TOKEN_BYTES, GEN3_SKP_SYM,
    GEN3_STP_LEN_MASK, GEN3_STP_TOKEN_BYTES,
};
use pcievhost::framing_gen3::*;

// Test 1: STP token build->parse round-trip across many lengths, plus corruption detection.
#[test]
fn test1_stp_token_round_trip_and_single_bit_corruption() {
    // Round-trip every representable 11-bit length.
    for len in 0..=(GEN3_STP_LEN_MASK as u32) {
        let mut tok = [0u8; 4];
        let mut got = 0xFFFF_FFFFu32;
        gen3_build_stp_token(len, &mut tok);
        assert!(gen3_parse_stp_token(&tok, Some(&mut got)) == 0 && got == len, "len {len}");
    }

    // Corruption detection: flip every single bit of the 4-symbol token and require the parse to FAIL.
    for &l in &[0u32, 1, 2, 16, 255, 256, 1023, 1024, 2047] {
        let mut good = [0u8; 4];
        gen3_build_stp_token(l, &mut good);
        for bit in 0..32 {
            let mut bad = good;
            bad[bit / 8] ^= 1u8 << (bit % 8);
            let mut got = 0;
            assert_ne!(gen3_parse_stp_token(&bad, Some(&mut got)), 0, "len {l} bit {bit}");
        }
    }
}

// Test 2: SDP token round-trip + corruption.
#[test]
fn test2_sdp_token_round_trip_and_corruption() {
    let mut tok = [0u8; 2];
    gen3_build_sdp_token(&mut tok);
    assert_eq!(gen3_parse_sdp_token(&tok), 0);

    // Any single-bit corruption must be rejected.
    for bit in 0..16 {
        let mut bad = tok;
        bad[bit / 8] ^= 1u8 << (bit % 8);
        assert_ne!(gen3_parse_sdp_token(&bad), 0, "bit {bit}");
    }
}

// Helpers: append a length-delimited TLP (STP token + len_dw*4 body bytes), a DLLP, an IDL run, an EDB.
fn put_tlp(buf: &mut [u8], mut pos: usize, len_dw: u32) -> usize {
    gen3_build_stp_token(len_dw, &mut buf[pos..]);
    pos += GEN3_STP_TOKEN_BYTES as usize;
    for i in 0..len_dw * 4 {
        buf[pos] = (0x40 + (i & 0x3F)) as u8; // arbitrary body
        pos += 1;
    }
    pos
}

fn put_dllp(buf: &mut [u8], pos: usize) -> usize {
    gen3_build_sdp_token(&mut buf[pos..]);
    for i in GEN3_SDP_TOKEN_BYTES as usize..GEN3_SDP_DLLP_BYTES as usize {
        buf[pos + i] = (0x80 + i) as u8;
    }
    pos + GEN3_SDP_DLLP_BYTES as usize
}

fn put_idl(buf: &mut [u8], mut pos: usize, n: usize) -> usize {
    for _ in 0..n {
        buf[pos] = GEN3_IDL_TOKEN as u8;
        pos += 1;
    }
    pos
}

fn put_edb(buf: &mut [u8], mut pos: usize) -> usize {
    for _ in 0..GEN3_EDB_TOKEN_BYTES {
        buf[pos] = GEN3_EDB_TOKEN as u8;
        pos += 1;
    }
    pos
}

// Test 3: tokenizer over a synthesized data-block stream with a mix of TLPs (various lengths), DLLPs, an EDB-nullified TLP and
// IDL runs. Assert exact record kinds, offsets and (length-derived) spans.
#[test]
fn test3_tokenizer_boundaries_are_length_derived() {
    let mut buf = [0u8; 1024];
    let mut pos = 0usize;
    let mut exp: Vec<(Gen3TokenKind, usize, usize)> = Vec::new();

    let mut o = pos;
    pos = put_idl(&mut buf, pos, 3); // IDL run (3)
    exp.push((Gen3TokenKind::Idl, o, pos - o));
    o = pos;
    pos = put_tlp(&mut buf, pos, 3); // TLP len=3 DW
    exp.push((Gen3TokenKind::Tlp, o, pos - o));
    o = pos;
    pos = put_dllp(&mut buf, pos); // DLLP
    exp.push((Gen3TokenKind::Dllp, o, pos - o));
    o = pos;
    pos = put_tlp(&mut buf, pos, 1); // TLP len=1 DW
    exp.push((Gen3TokenKind::Tlp, o, pos - o));
    o = pos;
    pos = put_idl(&mut buf, pos, 5); // IDL run (5)
    exp.push((Gen3TokenKind::Idl, o, pos - o));
    o = pos;
    pos = put_tlp(&mut buf, pos, 7); // TLP len=7 DW, immediately followed by EDB -> nullified TLP
    exp.push((Gen3TokenKind::Tlp, o, pos - o));
    o = pos;
    pos = put_edb(&mut buf, pos);
    exp.push((Gen3TokenKind::Edb, o, pos - o));
    o = pos;
    pos = put_dllp(&mut buf, pos); // DLLP again
    exp.push((Gen3TokenKind::Dllp, o, pos - o));
    o = pos;
    pos = put_idl(&mut buf, pos, 4); // trailing IDL run (4)
    exp.push((Gen3TokenKind::Idl, o, pos - o));

    let mut got = [Gen3Token::default(); 32];
    let n = gen3_tokenize(&buf, pos as i32, &mut got, 32);

    assert_eq!(n as usize, exp.len());
    for (i, e) in exp.iter().enumerate() {
        assert!(
            got[i].kind == e.0 && got[i].byte_offset as usize == e.1 && got[i].length_bytes as usize == e.2,
            "record {i}: {:?} vs {:?}",
            got[i],
            e
        );
    }

    // Cross-check: each TLP record span equals STP token (4) + length*4, i.e. the end was derived from the STP length with no
    // END delimiter.
    for g in got.iter().take(n as usize) {
        if g.kind == Gen3TokenKind::Tlp {
            let mut len_dw = 0u32;
            assert_eq!(gen3_parse_stp_token(&buf[g.byte_offset as usize..], Some(&mut len_dw)), 0);
            assert_eq!(g.length_bytes, GEN3_STP_TOKEN_BYTES as i32 + len_dw as i32 * 4);
        }
    }

    // A truncated TLP body (STP claims more bytes than present) must error.
    let mut t = [0u8; 8];
    gen3_build_stp_token(10, &mut t); // claims 40 body bytes, give only 4
    let mut r = [Gen3Token::default(); 4];
    assert!(gen3_tokenize(&t, 8, &mut r, 4) < 0);
}

// Test 4: SKP OS build->parse round-trip, recovering the exact 23-bit LFSR value and parity bit.
#[test]
fn test4_skp_os_round_trip() {
    let lfsrs = [0x000000u32, 0x000001, 0x7FFFFF, 0x123456, 0x0ABCDE, 0x555555, 0x2AAAAA, 0x400001];

    for &lfsr in &lfsrs {
        for par in 0..=1 {
            let mut buf = [0u8; 64];
            let mut len = 0;
            assert_eq!(gen3_build_skp_os(lfsr, par, &mut buf, &mut len), 0);
            assert_eq!(gen3_classify_os(&buf, len), Gen3OsType::Skp);

            let mut rl = 0xFFFF_FFFFu32;
            let mut rp = -1;
            assert_eq!(gen3_parse_skp_os(&buf, len, Some(&mut rl), Some(&mut rp)), 0);
            assert_eq!(rl, lfsr & 0x7FFFFF);
            assert_eq!(rp, par);
        }
    }

    // A malformed SKP OS (no SKP_END terminator) must be rejected.
    let s = GEN3_SKP_SYM as u8;
    let bad = [s, s, s, s, 0x11, 0x22, 0x33, 0x44];
    let (mut rl, mut rp) = (0u32, 0i32);
    assert_ne!(gen3_parse_skp_os(&bad, 8, Some(&mut rl), Some(&mut rp)), 0);
}

// Test 5: SDS + EIOS/FTS/EIEOS classify correctly.
#[test]
fn test5_os_classification() {
    let mut buf = [0u8; 64];
    let mut len = 0;

    assert!(gen3_build_sds(&mut buf, &mut len) == 0 && gen3_classify_os(&buf, len) == Gen3OsType::Sds);
    assert!(gen3_build_eios(&mut buf, &mut len) == 0 && gen3_classify_os(&buf, len) == Gen3OsType::Eios);
    assert!(gen3_build_fts(&mut buf, &mut len) == 0 && gen3_classify_os(&buf, len) == Gen3OsType::Fts);
    assert!(gen3_build_eieos(&mut buf, &mut len) == 0 && gen3_classify_os(&buf, len) == Gen3OsType::Eieos);

    // SKP OS must classify distinctly from all of the above.
    assert!(gen3_build_skp_os(0x123456, 1, &mut buf, &mut len) == 0 && gen3_classify_os(&buf, len) == Gen3OsType::Skp);
}

// Test 6: EDS token, byte-exact against the spec literal (PCIe Base Spec 6.0, Table 4-4 p.322 and Figure 4-13 p.323:
// EDS = 1Fh 80h 90h 00h; the STP format with TLP Length = 1, Frame Parity = 1 and Frame CRC = 1001b, p.324).
#[test]
fn test6_eds_token_byte_exact_vs_spec_and_perturbation_rejected() {
    // (a) byte-exact emit vs the spec literal (Figure 4-13 p.323).
    let spec_eds = [0x1Fu8, 0x80, 0x90, 0x00];
    let mut tok = [0xDEu8, 0xAD, 0xBE, 0xEF];
    gen3_build_eds_token(&mut tok);
    assert_eq!(tok, spec_eds);

    // Exact parse accepts the spec literal.
    assert_eq!(gen3_parse_eds_token(&spec_eds), 0);

    // Cross-check the p.324 spec equations at TLP Length = 1, encoded in the STP field positions.
    assert_eq!((spec_eds[0] >> 4) & 0xF, 0x1); // TLP Length[3:0] = 1
    assert_eq!(spec_eds[0] & 0xF, 0xF); // STP signature nibble
    assert_eq!((spec_eds[1] >> 7) & 0x1, 0x1); // Frame Parity = 1
    assert_eq!(spec_eds[1] & 0x7F, 0x00); // TLP Length[10:4] = 0
    assert_eq!((spec_eds[2] >> 4) & 0xF, 0x9); // Frame CRC = 1001b
    assert_eq!(spec_eds[2] & 0xF, 0x0);
    assert_eq!(spec_eds[3], 0x00);

    // (d) NON-VACUITY: every single-bit flip of the token must be rejected by the parse.
    for bit in 0..32 {
        let mut bad = spec_eds;
        bad[bit / 8] ^= 1u8 << (bit % 8);
        assert_ne!(gen3_parse_eds_token(&bad), 0, "bit {bit}");
    }
}

// Test 7: tokenizer recognizes EDS as end-of-data-stream (Table 4-4 p.322): it sits in the last DW of the Data Block, so it
// must be the FINAL record and nothing may follow it.
#[test]
fn test7_tokenizer_eds_recognition() {
    let mut buf = [0u8; 256];
    let mut pos = 0usize;

    // TLP + DLLP + IDLs + EDS: EDS must parse as the last record.
    pos = put_tlp(&mut buf, pos, 2);
    pos = put_dllp(&mut buf, pos);
    pos = put_idl(&mut buf, pos, 4);
    let eds_off = pos;
    gen3_build_eds_token(&mut buf[pos..]);
    pos += GEN3_EDS_TOKEN_BYTES as usize;

    let mut got = [Gen3Token::default(); 16];
    let n = gen3_tokenize(&buf, pos as i32, &mut got, 16);

    assert_eq!(n, 4);
    let last = got[(n - 1) as usize];
    assert_eq!(last.kind, Gen3TokenKind::Eds);
    assert_eq!(last.byte_offset as usize, eds_off);
    assert_eq!(last.length_bytes, GEN3_EDS_TOKEN_BYTES);

    // Symbols AFTER an EDS violate "last DW of the Data Block": rejected.
    let mut bad = [0u8; 64];
    let mut p = 0usize;
    gen3_build_eds_token(&mut bad[p..]);
    p += GEN3_EDS_TOKEN_BYTES as usize;
    p = put_idl(&mut bad, p, 4); // data stream continues past EDS
    assert!(gen3_tokenize(&bad, p as i32, &mut got, 16) < 0);

    // A perturbed EDS body (leader byte intact) must be rejected by the tokenizer too, not silently skipped.
    let mut bad4 = [0u8; 4];
    gen3_build_eds_token(&mut bad4);
    bad4[2] ^= 0x10; // corrupt the FCRC nibble
    assert!(gen3_tokenize(&bad4, 4, &mut got, 16) < 0);
}

// Test 8: EDS-before-OS validity check (spec 4.2.2.3.3 p.330).
#[test]
fn test8_data_stream_without_eds_before_an_os_is_flagged() {
    let mut buf = [0u8; 256];

    // Well-formed: data stream terminating in EDS, followed by an OS -> OK.
    let mut pos = 0usize;
    pos = put_tlp(&mut buf, pos, 3);
    pos = put_idl(&mut buf, pos, 4);
    gen3_build_eds_token(&mut buf[pos..]);
    pos += GEN3_EDS_TOKEN_BYTES as usize;
    assert_eq!(gen3_validate_eds_before_os(&buf, pos as i32, 1 /* OS follows */), 0);

    // (c) MALFORMED: the same data stream WITHOUT the EDS token, followed by an OS -> Framing Error (MISSING).
    let mut pos = 0usize;
    pos = put_tlp(&mut buf, pos, 3);
    pos = put_idl(&mut buf, pos, 4); // ... no EDS ...
    assert_eq!(gen3_validate_eds_before_os(&buf, pos as i32, 1 /* OS follows */), GEN3_EDS_ERR_MISSING);

    // Converse rule (p.330): EDS present but a DATA block follows -> flagged.
    let mut pos = 0usize;
    pos = put_idl(&mut buf, pos, 4);
    gen3_build_eds_token(&mut buf[pos..]);
    pos += GEN3_EDS_TOKEN_BYTES as usize;
    assert_eq!(gen3_validate_eds_before_os(&buf, pos as i32, 0 /* data follows */), GEN3_EDS_ERR_UNEXPECTED);

    // No EDS and no OS following: legal mid-stream data -> OK.
    let mut pos = 0usize;
    pos = put_tlp(&mut buf, pos, 1);
    pos = put_idl(&mut buf, pos, 4);
    assert_eq!(gen3_validate_eds_before_os(&buf, pos as i32, 0), 0);

    // (d) NON-VACUITY at the stream level: perturb one byte of the EDS in an otherwise well-formed stream -> the OS-follows
    // check must no longer pass.
    let mut pos = 0usize;
    pos = put_idl(&mut buf, pos, 4);
    gen3_build_eds_token(&mut buf[pos..]);
    buf[pos + 1] ^= 0x01; // perturb one EDS byte
    pos += GEN3_EDS_TOKEN_BYTES as usize;
    assert_ne!(gen3_validate_eds_before_os(&buf, pos as i32, 1), 0);
}
