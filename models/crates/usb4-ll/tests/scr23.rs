// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Gen 2 / Gen 3 scrambler known answers (USB4 App. A.4 Table A-4), PRBS11 (App. A.9) and the SLOS tables 4-35 .. 4-38.
use usb4_ll::scr23::*;

const ROWS: [(bool, u32, u64, u64); 8] = [
    (false, 0x17_8225, 0x1001_1CB6_8000_26F9, 0x742E_57A6_CFBF_FAAC),
    (false, 0x7F_0A42, 0x0000_020E_000B_0782, 0x33A5_96AB_5625_6764),
    (false, 0x25_B41B, 0x000D_0DCA_000E_05CD, 0x3ADA_28D9_392D_6F77),
    (false, 0x74_9989, 0x0011_097D_0013_016F, 0xFB4B_D87E_A250_5964),
    (true, 0x1F_EEDD, 0x0100_0110_0400_98F2, 0xCDC6_B616_282A_68F2),
    (true, 0x70_A001, 0x0100_0110_0400_98F2, 0xAA11_4439_2C23_3CF2),
    (true, 0x27_8D0D, 0x0100_0110_0400_98F2, 0x9B7B_542E_1ED7_88F2),
    (true, 0x23_E363, 0x0100_0110_0400_98F2, 0xCB81_DDDE_8CA3_58F2),
];

#[test]
fn a4_scrambler_examples() {
    for (os, seed, inp, out) in ROWS {
        let mut s = Scr23::new(seed);
        let w = inp.swap_bytes();
        let got = if os { s.os64(w, true) } else { s.data(w as u128, 64) as u64 };
        assert_eq!(got.swap_bytes(), out, "seed {seed:06x} os={os}");
        // descrambling is the same operation
        let mut d = Scr23::new(seed);
        let back = if os { d.os64(got, true) } else { d.data(got as u128, 64) as u64 };
        assert_eq!(back, w);
    }
}

#[test]
fn lfsr_period_is_maximal_for_the_polynomial_sample() {
    let mut s = Scr23::new(SEED_TRAIN);
    let first = s.lfsr;
    let mut n = 0u32;
    loop {
        s.next_bit();
        n += 1;
        if s.lfsr == first || n > (1 << 23) {
            break;
        }
    }
    assert_eq!(n, (1 << 23) - 1);
}

#[test]
fn prbs11_examples() {
    // USB4 A.9: seed 11111111111b begins 11111111 11100000 00001100 00000111 ; seed 11101110000b begins 11101110 00001010 11000100
    let bits = |seed: u32, n: usize| {
        let mut g = Prbs11::new(seed);
        (0..n).map(|_| g.next_bit()).fold(String::new(), |mut a, b| {
            a.push(if b == 1 { '1' } else { '0' });
            a
        })
    };
    assert_eq!(bits(0x7FF, 32), "11111111111000000000110000000111");
    assert_eq!(bits(0x770, 24), "111011100000101011000100");
}

#[test]
fn slos_tables() {
    let w = slos_words(false);
    assert_eq!(w.len(), 32);
    let s = |x: u64| format!("{:064b}", x.reverse_bits()); // wire bit 0 first = leftmost character
    assert_eq!(s(w[0]), "0100000000101000000100010000101010100100000001101000001110010001");
    assert_eq!(s(w[1]), "1011101011101010001010000101000100100010101101010000110000100111");
    assert_eq!(s(w[31]), "0110111100111010011110100111001001110111011101010101010000000000");
    let w2 = slos_words(true);
    assert_eq!(s(w2[0]), "1011111111010111111011101111010101011011111110010111110001101110");
    assert_eq!(s(w2[31]), "1001000011000101100001011000110110001000100010101010101111111111");
    for i in 0..32 {
        assert_eq!(w[i] ^ w2[i], u64::MAX);
    }
    let sy = slos_symbols128(false);
    assert_eq!(sy.len(), 16);
    assert_eq!(sy[0] as u64, w[0]);
    assert_eq!((sy[15] >> 64) as u64, w[31]);
}

#[test]
fn scr_field_single_bit_correction() {
    let ts1 = 0x0100_0110_0400_98F2u64.swap_bytes();
    assert_eq!(scr_of(ts1), Some(true));
    for b in 0..10 {
        // a flip of any single SCR bit is corrected, USB4 4.3.1.5
        let spec = (ts1.swap_bytes() ^ (1 << b)).swap_bytes();
        assert_eq!(scr_of(spec), Some(true));
    }
    let two = (ts1.swap_bytes() ^ 0b11).swap_bytes();
    assert_eq!(scr_of(two), None);
}
