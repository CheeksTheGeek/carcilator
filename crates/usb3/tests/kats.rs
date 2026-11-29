// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::unusual_byte_groupings)]
//! Known-answer tests taken from the USB 3.2 Revision 1.1 text: Appendix A (8b/10b), Appendix B.1 (scrambler), Appendix D (sample packets), Table 6-3 (TSEQ),
//! the CRC residuals of 7.2.1.

use usb3::code::*;

const TABLE_A: &str = include_str!("../../../docs/ref/usb3/table_a.txt");
const KAT_LFSR: &str = include_str!("../../../docs/ref/usb3/kat_lfsr.txt");
const KAT_ZERO: &str = include_str!("../../../docs/ref/usb3/kat_scrambled_zero.txt");

#[test]
fn table_a_all_d_and_k_codes_both_disparities() {
    let mut n = 0;
    for l in TABLE_A.lines() {
        let p: Vec<&str> = l.split_whitespace().collect();
        let (name, hex) = (p[0], u8::from_str_radix(p[1], 16).unwrap());
        let k = name.starts_with('K');
        let rdm = u16::from_str_radix(&format!("{}{}", p[4], p[5]), 2).unwrap();
        let rdp = u16::from_str_radix(&format!("{}{}", p[6], p[7]), 2).unwrap();
        assert_eq!(encode(hex, k, Rd::Minus).unwrap().0, rdm, "{name} RD-");
        assert_eq!(encode(hex, k, Rd::Plus).unwrap().0, rdp, "{name} RD+");
        assert_eq!(decode(rdm, Rd::Minus).0, Dec::Ok { d: hex, k }, "{name} dec RD-");
        assert_eq!(decode(rdp, Rd::Plus).0, Dec::Ok { d: hex, k }, "{name} dec RD+");
        n += 1;
    }
    assert_eq!(n, 268);
}

#[test]
fn disparity_and_invalid_groups() {
    // K28.5 at RD- is 001111 1010; decoding it at RD+ is a disparity error, a group that exists in no column is invalid
    assert_eq!(decode(0b0011111010, Rd::Plus).0, Dec::Disp { d: COM, k: true });
    assert_eq!(decode(0b0000000000, Rd::Minus).0, Dec::Invalid);
    assert_eq!(decode(0b1111111111, Rd::Plus).0, Dec::Invalid);
    // running disparity propagates through a stream: encode 256 bytes then decode them, no errors
    let (mut e, mut d) = (Rd::Minus, Rd::Minus);
    for b in (0..=255u8).cycle().take(2048) {
        let (g, ne) = encode(b, false, e).unwrap();
        e = ne;
        let (r, nd) = decode(g, d);
        d = nd;
        assert_eq!(r, Dec::Ok { d: b, k: false });
    }
}

fn hexrows(s: &str) -> Vec<u32> {
    let mut v = Vec::new();
    for l in s.lines().filter(|l| !l.starts_with('#')) {
        for t in l.split_whitespace().skip(1) {
            v.push(u32::from_str_radix(t, 16).unwrap());
        }
    }
    v
}

#[test]
fn scrambler_lfsr_states_and_scrambled_zero_sequence() {
    let want = hexrows(KAT_LFSR);
    assert_eq!(want.len(), 128);
    let mut s = Scr1::default();
    for (i, w) in want.iter().enumerate() {
        assert_eq!(s.lfsr as u32, *w, "LFSR state before advance {i}");
        s.step(0, false, true);
    }
    let zero = hexrows(KAT_ZERO);
    assert_eq!(zero.len(), 0x130);
    let mut s = Scr1::default();
    for (i, w) in zero.iter().enumerate() {
        assert_eq!(s.step(0, false, true) as u32, *w, "scrambled zero byte {i}");
    }
}

#[test]
fn scrambler_comma_reset_skip_and_k_advance() {
    let mut s = Scr1::default();
    let a: Vec<u8> = (0..4).map(|_| s.step(0, false, true)).collect();
    assert_eq!(a, [0xff, 0x17, 0xc0, 0x14]);
    // SKP does not advance, COM resets, a K code other than SKP / COM advances without being scrambled
    assert_eq!(s.step(SKP, true, true), SKP);
    assert_eq!(s.step(0, false, true), 0xb2);
    assert_eq!(s.step(COM, true, true), COM);
    assert_eq!(s.step(0, false, true), 0xff);
    assert_eq!(s.step(SHP, true, true), SHP);
    // D (0xff, index 0) then the K code consumed index 1: the next D sees sequence byte 2 (0xc0)
    assert_eq!(s.step(0, false, true), 0xc0);
    // descrambling is the same operation
    let mut tx = Scr1::default();
    let mut rx = Scr1::default();
    for b in 0..=255u8 {
        let x = tx.step(b, false, true);
        assert_eq!(rx.step(x, false, true), b);
    }
}

#[test]
fn tseq_symbols_equal_the_scrambled_zero_prefix() {
    // Table 6-3 symbols 1..15 (unscrambled constants) = bytes 0..14 of the scrambled zero sequence
    let tseq = [0xffu32, 0x17, 0xc0, 0x14, 0xb2, 0xe7, 0x02, 0x82, 0x72, 0x6e, 0x28, 0xa6, 0xbe, 0x6d, 0xbf];
    let zero = hexrows(KAT_ZERO);
    assert_eq!(&zero[..15], &tseq);
}

#[test]
fn crc_residuals() {
    // CRC-16: residual F6AAh when the field is appended; CRC-32: C704DD7Bh; CRC-5: 01100b. Verified by running the check (not by trusting the encoder only).
    let body: Vec<u8> = (1..=12u8).collect();
    let c = crc16(&body);
    let mut all = body.clone();
    all.extend_from_slice(&c.to_le_bytes());
    // residual = the register content after processing body + field, the complemented-and-reflected field makes it constant
    assert_eq!(residual16(&all), RESIDUAL16);
    let data: Vec<u8> = (0..37u8).map(|i| i.wrapping_mul(7)).collect();
    let c = crc32(&data);
    let mut all = data.clone();
    all.extend_from_slice(&c.to_le_bytes());
    assert_eq!(residual32(&all), RESIDUAL32);
    for v in [0u16, 0x2a, 0x7ff, 0x123] {
        let w = v | (crc5(v) << 11);
        assert_eq!(residual5(w), RESIDUAL5);
    }
}

/// The receiver-side CRC register after a whole word: process the 16 field bits like data (bit 0 first), as the receiver does.
fn residual16(all: &[u8]) -> u16 {
    let mut c: u16 = 0xffff;
    for &by in all {
        for i in 0..8 {
            let fb = ((c >> 15) & 1) ^ ((by >> i) & 1) as u16;
            c <<= 1;
            if fb == 1 {
                c ^= 0x100b;
            }
        }
    }
    c
}

fn residual32(all: &[u8]) -> u32 {
    let mut c: u32 = 0xffff_ffff;
    for &by in all {
        for i in 0..8 {
            let fb = ((c >> 31) & 1) ^ ((by >> i) & 1) as u32;
            c <<= 1;
            if fb == 1 {
                c ^= 0x04c1_1db7;
            }
        }
    }
    c
}

fn residual5(w: u16) -> u16 {
    let mut c: u16 = 0x1f;
    for i in 0..16 {
        let fb = ((c >> 4) & 1) ^ ((w >> i) & 1);
        c = (c << 1) & 0x1f;
        if fb == 1 {
            c ^= 0x05;
        }
    }
    c
}

#[test]
fn appendix_d_sample_erdy_and_data_packet() {
    // Figure D-1: ERDY TP, device address 1, NumP 1, link control word F042h (crc5 11110b, DL 0, DF 0, hub depth 1, seq 2), CRC-16 8F4Eh
    let dw = [0x0200_0004u32, 0x0001_0003, 0];
    let bytes: Vec<u8> = dw.iter().flat_map(|d| d.to_le_bytes()).collect();
    assert_eq!(crc16(&bytes), 0x8f4e, "Figure D-1 CRC-16");
    let lcw_info = 0b0_0_001_000_010u16;
    assert_eq!(crc5(lcw_info), 0b11110, "Figure D-1 CRC-5");
    assert_eq!(lcw_info | (crc5(lcw_info) << 11), 0xf042);
    // Figure D-2: data packet, device address 4, route string 21h, seq 2, EOB, ep 1, data length 9, PP; link control word 5881h; CRC-16 18EDh; data 10 32 54 76 98 BA DC FE 10; CRC-32 8B F3 62 07
    let dw = [0x0800_0428u32, 0x0009_0142, 0x0800_0000];
    let bytes: Vec<u8> = dw.iter().flat_map(|d| d.to_le_bytes()).collect();
    assert_eq!(crc16(&bytes), 0x18ed, "Figure D-2 CRC-16");
    let info = 0b0_0_010_000_001u16;
    assert_eq!(info | (crc5(info) << 11), 0x5881, "Figure D-2 LCW (crc5 01011b, hub depth 010b, seq 001b)");
    let data = [0x10u8, 0x32, 0x54, 0x76, 0x98, 0xba, 0xdc, 0xfe, 0x10];
    assert_eq!(crc32(&data).to_le_bytes(), [0x8b, 0xf3, 0x62, 0x07], "Figure D-2 CRC-32");
}
