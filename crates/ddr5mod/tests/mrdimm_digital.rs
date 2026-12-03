// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! MRCD DCA scrambler LFSR and DCA bus CRC against the numbers of JESD82-542 (Table 17: the first 32 scrambler outputs; 3.7.1: the terms of
//! the CRC8 D64 logic equation).

use ddr5mod::mrdimm::{CsMode, MdbCmd, Scrambler, crc8_d64, cs_mode, lfsr8_next, lfsr_next, mdb_bcom_decode, ranks_per_pseudo_channel, rank_mode_qcs};

/// JESD82-542 Table 17, the LFSR output bits [15:0] for "Default" (all ones) and +1 ... +32.
const TABLE17: [u16; 33] = [
    0xFFFF, 0xEC77, 0xE5B3, 0xE151, 0xE320, 0x7190, 0x38C8, 0x1C64, 0x0E32, 0x0719, 0x9004, 0x4802, 0x2401, 0x8188, 0x40C4, 0x2062, 0x1031, 0x9B90, 0x4DC8,
    0x26E4, 0x1372, 0x09B9, 0x9754, 0x4BAA, 0x25D5, 0x8162, 0x40B1, 0xB3D0, 0x59E8, 0x2CF4, 0x167A, 0x0B3D, 0x9616,
];

#[test]
fn lfsr_reproduces_table_17() {
    let mut s = 0xFFFFu16;
    for (i, &want) in TABLE17.iter().enumerate() {
        assert_eq!(s, want, "iteration {i}");
        s = lfsr_next(s);
    }
}

#[test]
fn scrambler_masks_follow_table_16_and_are_self_inverse() {
    let mut s = Scrambler::from_seed_words(0xFF, 0xFF);
    // the first UI of the all-ones seed: both sub-channels are inverted
    assert_eq!(s.mask(), (0xFF, 0xFF));
    let (a, b) = s.apply(0b1010_1010, 0b0101_0101);
    assert_eq!((a, b), (!0b1010_1010, !0b0101_0101));
    // the second UI: state 0xEC77 -> A mask 0xEC, B mask 0x77
    assert_eq!(s.mask(), (0xEC, 0x77));
    let mut tx = Scrambler::from_seed_words(0x5A, 0xA5);
    let mut rx = tx;
    for k in 0..200u16 {
        let (x, y) = (k as u8, (k >> 1) as u8);
        let (sx, sy) = tx.apply(x, y);
        assert_eq!(rx.apply(sx, sy), (x, y), "UI {k}");
    }
    tx.reset(0xFF, 0xFF);
    assert_eq!(tx.state, 0xFFFF);
}

/// The D indices of each NewCRC[i] term of the spec's `nextCRC8_D64` equations.
const TERMS: [&[u8]; 8] = [
    &[63, 60, 56, 54, 53, 52, 50, 49, 48, 45, 43, 40, 39, 35, 34, 31, 30, 28, 23, 21, 19, 18, 16, 14, 12, 8, 7, 6, 0],
    &[63, 61, 60, 57, 56, 55, 52, 51, 48, 46, 45, 44, 43, 41, 39, 36, 34, 32, 30, 29, 28, 24, 23, 22, 21, 20, 18, 17, 16, 15, 14, 13, 12, 9, 6, 1, 0],
    &[63, 62, 61, 60, 58, 57, 54, 50, 48, 47, 46, 44, 43, 42, 39, 37, 34, 33, 29, 28, 25, 24, 22, 17, 15, 13, 12, 10, 8, 6, 2, 1, 0],
    &[63, 62, 61, 59, 58, 55, 51, 49, 48, 47, 45, 44, 43, 40, 38, 35, 34, 30, 29, 26, 25, 23, 18, 16, 14, 13, 11, 9, 7, 3, 2, 1],
    &[63, 62, 60, 59, 56, 52, 50, 49, 48, 46, 45, 44, 41, 39, 36, 35, 31, 30, 27, 26, 24, 19, 17, 15, 14, 12, 10, 8, 4, 3, 2],
    &[63, 61, 60, 57, 53, 51, 50, 49, 47, 46, 45, 42, 40, 37, 36, 32, 31, 28, 27, 25, 20, 18, 16, 15, 13, 11, 9, 5, 4, 3],
    &[62, 61, 58, 54, 52, 51, 50, 48, 47, 46, 43, 41, 38, 37, 33, 32, 29, 28, 26, 21, 19, 17, 16, 14, 12, 10, 6, 5, 4],
    &[63, 62, 59, 55, 53, 52, 51, 49, 48, 47, 44, 42, 39, 38, 34, 33, 30, 29, 27, 22, 20, 18, 17, 15, 13, 11, 7, 6, 5],
];

#[test]
fn crc8_matches_the_terms_of_the_specs_logic_equation() {
    assert_eq!(crc8_d64(0), 0);
    for (bit, want) in TERMS.iter().enumerate() {
        let mut got: Vec<u8> = (0..64u8).filter(|&j| crc8_d64(1u64 << j) >> bit & 1 == 1).collect();
        got.sort_unstable_by(|a, b| b.cmp(a));
        assert_eq!(&got[..], *want, "NewCRC[{bit}]");
    }
    // linearity (the CRC of an XOR is the XOR of the CRCs)
    let (a, b) = (0x0123_4567_89AB_CDEFu64, 0xFEDC_BA98_7654_3210u64);
    assert_eq!(crc8_d64(a ^ b), crc8_d64(a) ^ crc8_d64(b));
}

#[test]
fn table_7_cs_modes_and_table_8_rank_mapping() {
    // Table 7: RW09[2], PG70RW60[3], ranks per pseudo-channel, DRAM width
    assert_eq!(cs_mode(false, false, false), Some(CsMode::A));
    assert_eq!(cs_mode(false, false, true), Some(CsMode::A));
    assert_eq!(cs_mode(false, true, false), Some(CsMode::B));
    assert_eq!(cs_mode(true, true, true), Some(CsMode::C));
    assert_eq!(cs_mode(false, true, true), Some(CsMode::D));
    assert_eq!(cs_mode(true, false, true), None);
    assert_eq!(cs_mode(true, true, false), None);
    assert_eq!([CsMode::A, CsMode::B, CsMode::C, CsMode::D].map(ranks_per_pseudo_channel), [1, 2, 1, 2]);
    // Table 8: CA13 of the first UI selects QACS (0) or QBCS (1); DCS0_n -> rank 0 / 2, DCS1_n -> rank 1 / 3
    assert_eq!(rank_mode_qcs(false, 0), (0, 0, 0));
    assert_eq!(rank_mode_qcs(false, 1), (0, 1, 1));
    assert_eq!(rank_mode_qcs(true, 0), (1, 0, 2));
    assert_eq!(rank_mode_qcs(true, 1), (1, 1, 3));
}

#[test]
fn table_17_bcom_commands_of_the_mdb() {
    use MdbCmd::*;
    // 1st cycle encoding, 2nd cycle encoding, command, total length (nBCK)
    for (f, s, want, len) in [
        (0b000, 0b111, Wr, Some(2)),
        (0b010, 0b000, Wr, Some(2)),
        (0b001, 0b101, Rd, Some(2)),
        (0b011, 0b010, Rd, Some(2)),
        (0b100, 0b000, Mrw, Some(8)),
        (0b100, 0b011, Mrw, Some(8)),
        (0b100, 0b100, Mrr, Some(5)),
        (0b100, 0b111, Mrr, Some(5)),
        (0b101, 0b001, Sre, Some(2)),
        (0b101, 0b110, Rfu, None),
        (0b110, 0b101, Mpc, Some(4)),
        (0b111, 0b000, Nop, Some(1)),
    ] {
        assert_eq!(mdb_bcom_decode(false, f, s), (want, len), "{f:03b} {s:03b}");
    }
    assert_eq!(mdb_bcom_decode(true, 0b101, 0), (Des, Some(1)));
}

#[test]
fn eight_bit_dfe_lfsr_has_period_255() {
    // x^8 + x^6 + x^5 + x^4 + 1 is primitive: every nonzero state is visited once before the seed comes back
    let mut s = 1u8;
    let mut seen = std::collections::HashSet::new();
    for _ in 0..255 {
        assert!(seen.insert(s), "state {s:#04x} repeated early");
        s = lfsr8_next(s);
    }
    assert_eq!(s, 1);
    assert_eq!(lfsr8_next(0), 0);
}
