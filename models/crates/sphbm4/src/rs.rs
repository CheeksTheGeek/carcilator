// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CA bus FEC: two RS(11,9) codes over GF(16), p(x) = x^4 + x + 1 (JESD330-4 §6.4 (p.118); choice M2).
//!
//! The 88-bit codeword of one frame is 11 lane bytes (lane j = UI 0..7 of CA[j], UI 0 = bit 0). Bytes 0-8 carry the 72 data
//! bits `CA[71:0]` (byte j = bits 8j+7..8j), bytes 9-10 the parity. The low nibbles (UI 0-3) of the 11 bytes form one codeword of
//! 11 four-bit symbols, the high nibbles (UI 4-7) a second one. Each code is the standard narrow-sense RS(15,13) shortened to
//! (11,9), generator `g(x) = (x + a)(x + a^2)` (the standard names the field polynomial only; narrow-sense roots a^1, a^2 are
//! the textbook RS(15,13) choice, defined here). Polynomial position of lane m is x^(10-m): data lanes are the high-order
//! coefficients, the two parity lanes are x^1 and x^0.

/// exp/log tables of GF(16), primitive polynomial x^4 + x + 1.
const EXP: [u8; 30] = {
    let mut t = [0u8; 30];
    let mut v: u8 = 1;
    let mut i = 0;
    while i < 30 {
        t[i] = v;
        v <<= 1;
        if v & 0x10 != 0 {
            v ^= 0x13;
        }
        i += 1;
    }
    t
};
const LOG: [u8; 16] = {
    let mut t = [0u8; 16];
    let mut i = 0;
    while i < 15 {
        t[EXP[i] as usize] = i as u8;
        i += 1;
    }
    t
};

pub fn gf_mul(a: u8, b: u8) -> u8 {
    if a == 0 || b == 0 {
        0
    } else {
        EXP[(LOG[a as usize] as usize + LOG[b as usize] as usize) % 15]
    }
}
pub fn gf_div(a: u8, b: u8) -> u8 {
    assert!(b != 0);
    if a == 0 { 0 } else { EXP[(LOG[a as usize] as usize + 15 - LOG[b as usize] as usize) % 15] }
}
pub fn gf_exp(i: usize) -> u8 {
    EXP[i % 15]
}
pub fn gf_log(a: u8) -> usize {
    assert!(a != 0);
    LOG[a as usize] as usize
}

/// g(x) = x^2 + g1 x + g0 with roots a^1 and a^2: (x + a)(x + a^2) = x^2 + (a + a^2) x + a^3.
const G1: u8 = EXP[1] ^ EXP[2];
const G0: u8 = EXP[3];

/// Parity symbols (p1 at x^1, p0 at x^0) of nine data symbols (index 0 = lane 0 = x^10 ... index 8 = x^2).
pub fn parity9(d: &[u8; 9]) -> (u8, u8) {
    // Synthetic division of d(x) x^2 by g(x): LFSR over the data symbols, high order first.
    let (mut r1, mut r0) = (0u8, 0u8);
    for &s in d {
        let fb = s ^ r1;
        r1 = r0 ^ gf_mul(fb, G1);
        r0 = gf_mul(fb, G0);
    }
    (r1, r0)
}

/// Result of decoding one 11-symbol codeword.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decode {
    /// Syndromes zero.
    Clean([u8; 11]),
    /// One symbol corrected at lane `lane`.
    Corrected([u8; 11], usize),
    /// Non-zero syndromes that do not describe one symbol error.
    Uncorrectable,
}

/// Syndromes S1 = c(a), S2 = c(a^2) of an 11-symbol word (lane m = coefficient of x^(10-m)).
pub fn syndromes(c: &[u8; 11]) -> (u8, u8) {
    let (mut s1, mut s2) = (0u8, 0u8);
    for &sym in c {
        // Horner: s = s * a^k + sym
        s1 = gf_mul(s1, EXP[1]) ^ sym;
        s2 = gf_mul(s2, EXP[2]) ^ sym;
    }
    (s1, s2)
}

pub fn decode(c: &[u8; 11]) -> Decode {
    let (s1, s2) = syndromes(c);
    if s1 == 0 && s2 == 0 {
        return Decode::Clean(*c);
    }
    if s1 == 0 || s2 == 0 {
        return Decode::Uncorrectable;
    }
    // Error e at polynomial position p: S1 = e a^p, S2 = e a^(2p) -> a^p = S2 / S1.
    let ap = gf_div(s2, s1);
    let p = gf_log(ap);
    if p > 10 {
        return Decode::Uncorrectable;
    }
    let e = gf_div(s1, ap);
    let lane = 10 - p;
    let mut o = *c;
    o[lane] ^= e;
    Decode::Corrected(o, lane)
}

/// Encode 72 data bits (byte j = bits 8j+7..8j) into the 11 lane bytes.
pub fn encode_frame(data72: u128) -> [u8; 11] {
    let mut b = [0u8; 11];
    for (j, byte) in b.iter_mut().enumerate().take(9) {
        *byte = ((data72 >> (8 * j)) & 0xFF) as u8;
    }
    let lo: [u8; 9] = std::array::from_fn(|j| b[j] & 0xF);
    let hi: [u8; 9] = std::array::from_fn(|j| b[j] >> 4);
    let (l1, l0) = parity9(&lo);
    let (h1, h0) = parity9(&hi);
    b[9] = l1 | (h1 << 4);
    b[10] = l0 | (h0 << 4);
    b
}

/// What the frame decoder saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameStatus {
    /// No error (ER[0] = 00000000).
    Ne,
    /// One symbol per code corrected (ER[0] = 00001111).
    Ce,
    /// Uncorrectable (ER[0] = 11111111).
    Ue,
}

/// Decode 11 lane bytes into the 72 data bits and the status.
pub fn decode_frame(b: &[u8; 11]) -> (u128, FrameStatus) {
    let mut out = [0u8; 11];
    let mut status = FrameStatus::Ne;
    for half in 0..2 {
        let sh = 4 * half;
        let w: [u8; 11] = std::array::from_fn(|j| (b[j] >> sh) & 0xF);
        match decode(&w) {
            Decode::Clean(v) => {
                for j in 0..11 {
                    out[j] |= v[j] << sh;
                }
            }
            Decode::Corrected(v, _) => {
                if status == FrameStatus::Ne {
                    status = FrameStatus::Ce;
                }
                for j in 0..11 {
                    out[j] |= v[j] << sh;
                }
            }
            Decode::Uncorrectable => status = FrameStatus::Ue,
        }
    }
    let mut d: u128 = 0;
    for (j, byte) in out.iter().enumerate().take(9) {
        d |= (*byte as u128) << (8 * j);
    }
    (d, status)
}

/// ER[0] bit pattern of a status over one frame (UI 0 first), Table 51 (p.118).
pub fn severity_bits(s: FrameStatus) -> u8 {
    match s {
        FrameStatus::Ne => 0x00,
        FrameStatus::Ce => 0xF0, // UI 4..7 high
        FrameStatus::Ue => 0xFF,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_is_gf16_x4_x_1() {
        assert_eq!(EXP[4], 3); // a^4 = a + 1
        for a in 1..16u8 {
            assert_eq!(gf_mul(a, gf_div(1, a)), 1);
        }
    }

    #[test]
    fn encode_has_zero_syndromes_and_corrects_any_single_lane() {
        for seed in 0..200u128 {
            let data = seed.wrapping_mul(0x9E3779B97F4A7C15F39CC0605CEDC835) & ((1u128 << 72) - 1);
            let b = encode_frame(data);
            let (d, s) = decode_frame(&b);
            assert_eq!((d, s), (data, FrameStatus::Ne));
            for lane in 0..11 {
                let mut e = b;
                e[lane] ^= 0xFF; // a whole failing lane: one symbol in each nibble code
                let (d, s) = decode_frame(&e);
                assert_eq!(d, data, "lane {lane}");
                assert_eq!(s, FrameStatus::Ce);
            }
        }
    }
}
