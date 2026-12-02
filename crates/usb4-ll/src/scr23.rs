// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 2 / Gen 3 scrambler, PRBS11 and the symbol-lock ordered sets SLOS1 / SLOS2 (USB4 4.3.1.5, 4.2.1.3.4.1, Tables 4-35 .. 4-38, App. A.4).
//!
//! **Payload representation** (defined here, used by the whole crate): a payload is a `u128` in *wire order*: bit `k` is the `k`-th bit on the wire, so byte
//! `B0` of a Symbol is bits 7:0 with its bit 0 first (USB4 Figures 4-24, 4-25). A value `v` written in the specification's 63:0 notation (B0 in bits 63:56)
//! is `v.swap_bytes()`.

/// Seed of the scrambler on Training / CL0s exit (USB4 4.3.1.5 item 1, 2).
pub const SEED_TRAIN: u32 = 0x1F_EEDD;
/// Seed of lane 0 / lane 1 when a Symmetric Link enters CL0 (4.3.1.5 item 3).
pub const SEED_LANE0: u32 = 0x1D_BFBC;
pub const SEED_LANE1: u32 = 0x06_07BB;
/// SCR field of a scrambled / not scrambled Ordered Set (Table 4-54), bits 9:0.
pub const SCR_SCRAMBLED: u64 = 0x0F2;
pub const SCR_PLAIN: u64 = 0x30D;

/// The 23-bit LFSR G(X) = X^23 + X^21 + X^16 + X^8 + X^5 + X^2 + 1 (USB4 4.3.1.5 pseudocode: poly 210124h, output = the bit shifted out of bit 22).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scr23 {
    pub lfsr: u32,
}

impl Scr23 {
    pub fn new(seed: u32) -> Scr23 {
        Scr23 { lfsr: seed & 0x7F_FFFF }
    }

    pub fn next_bit(&mut self) -> u64 {
        let msb = (self.lfsr >> 22) & 1;
        self.lfsr = (self.lfsr << 1) & 0x7F_FFFF;
        if msb == 1 {
            self.lfsr ^= 0x21_0124;
        }
        self.lfsr |= msb;
        msb as u64
    }

    /// 64 LFSR output bits, the first one in bit 0 (wire order).
    pub fn next64(&mut self) -> u64 {
        let mut v = 0u64;
        for i in 0..64 {
            v |= self.next_bit() << i;
        }
        v
    }

    /// Advance without producing output (the LFSR advances for the bits of a scrambled Ordered Set that are themselves not scrambled).
    pub fn skip(&mut self, n: usize) {
        for _ in 0..n {
            self.next_bit();
        }
    }

    /// Scramble / de-scramble the payload of a Data Symbol of `bits` (64 or 128) bits: every bit is XORed (Table 4-57).
    pub fn data(&mut self, v: u128, bits: usize) -> u128 {
        let mut o = v;
        for i in 0..bits {
            o ^= (self.next_bit() as u128) << i;
        }
        o
    }

    /// Scramble / de-scramble one 64-bit Ordered Set copy: bits 63:10 are scrambled when `scr` says so, the 10 SCR bits are never scrambled but the LFSR
    /// advances over them (Table 4-57).
    pub fn os64(&mut self, v: u64, scrambled: bool) -> u64 {
        if !scrambled {
            return v;
        }
        let mut o = v;
        for i in 0..64 {
            let b = self.next_bit();
            // SCR = spec bits 9:0 = wire bits 48..55 (B6[1:0] is spec 9:8 = wire 49:48 .. careful: B7 = spec 7:0 = wire 56..63, B6 bits 1:0 = wire 48..49)
            if !is_scr_wire_bit(i) {
                o ^= b << i;
            }
        }
        o
    }
}

/// Whether wire bit `i` of a 64-bit Ordered Set belongs to the SCR field (spec bits 9:0: B7 = wire 56..63, B6[1:0] = wire 48,49).
pub fn is_scr_wire_bit(i: usize) -> bool {
    (56..64).contains(&i) || i == 48 || i == 49
}

/// Whether an Ordered Set copy (wire order) declares its contents scrambled (SCR = 0F2h) or not (30Dh). Single-bit errors in SCR are corrected (4.3.1.5):
/// `Some(true/false)` when the field is within one bit of a valid value, `None` when it is uncorrectable (an OSE, 4.4.2).
pub fn scr_of(v: u64) -> Option<bool> {
    let spec = v.swap_bytes();
    let scr = spec & 0x3FF;
    let d1 = (scr ^ SCR_SCRAMBLED).count_ones();
    let d0 = (scr ^ SCR_PLAIN).count_ones();
    if d1 <= 1 {
        Some(true)
    } else if d0 <= 1 {
        Some(false)
    } else {
        None
    }
}

/// PRBS11, G(x) = x^11 + x^9 + 1, initial state 400h (USB4 4.2.1.3.4.1): the output bit is bit 10 of the state.
#[derive(Clone, Copy, Debug)]
pub struct Prbs11 {
    pub s: u32,
}

impl Prbs11 {
    pub fn new(seed: u32) -> Prbs11 {
        Prbs11 { s: seed & 0x7FF }
    }
    pub fn next_bit(&mut self) -> u8 {
        let o = ((self.s >> 10) & 1) as u8;
        let fb = ((self.s >> 10) ^ (self.s >> 8)) & 1;
        self.s = ((self.s << 1) | fb) & 0x7FF;
        o
    }
}

/// The 2048 bits of SLOS1: `0b` followed by 2047 bits of PRBS11 (first bit = index 0, wire order). SLOS2 is `1b` followed by the inverted PRBS11.
pub fn slos_bits(two: bool) -> Vec<u8> {
    let mut g = Prbs11::new(0x400);
    // the SLOS pattern is the feedback bit of the generator (the sequence A.9 prints starts with the seed, the SLOS tables start 11 bits later; verified against all of Tables 4-35 .. 4-38)
    for _ in 0..11 {
        g.next_bit();
    }
    let mut v = Vec::with_capacity(2048);
    v.push(two as u8);
    for _ in 0..2047 {
        v.push(g.next_bit() ^ two as u8);
    }
    v
}

/// The 64-bit words (payload, wire order, bit 0 = first bit) of an SLOS: 32 words for 64b/66b, paired into 16 128-bit Symbols for 128b/132b.
pub fn slos_words(two: bool) -> Vec<u64> {
    slos_bits(two).chunks(64).map(|c| c.iter().enumerate().fold(0u64, |a, (i, &b)| a | ((b as u64) << i))).collect()
}

/// The 128-bit Symbols of an SLOS for 128b/132b (symbol n = words 2n, 2n+1).
pub fn slos_symbols128(two: bool) -> Vec<u128> {
    slos_words(two).chunks(2).map(|c| c[0] as u128 | ((c[1] as u128) << 64)).collect()
}
