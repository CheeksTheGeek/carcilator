// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Logical main-link symbols (a data byte and the K flag), the control symbols of Table 3-9, the 8b/10b scrambler (DP2 3.1.6) and the 128b/132b scrambler (DP2 3.5.2.10).

/// One 8b/10b link symbol before 8b/10b coding: a data byte (`k` false) or a special character (`k` true, value `y << 5 | x` for Kx.y).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub struct Sym {
    pub d: u8,
    pub k: bool,
}

impl Sym {
    pub const fn d(d: u8) -> Sym {
        Sym { d, k: false }
    }
    pub const fn k(d: u8) -> Sym {
        Sym { d, k: true }
    }
}

// Control link symbols (Table 3-9, non-FEC column), as K codes `y << 5 | x`.
pub const FE: u8 = 0xf7; // K23.7
pub const BE: u8 = 0xfb; // K27.7
pub const SR: u8 = 0x1c; // K28.0
pub const CP: u8 = 0x3c; // K28.1
pub const SS: u8 = 0x5c; // K28.2
pub const BF: u8 = 0x7c; // K28.3
pub const K28_4: u8 = 0x9c; // reserved
pub const BS: u8 = 0xbc; // K28.5
pub const EOC: u8 = 0xdc; // K28.6
pub const K28_7: u8 = 0xfc; // reserved
pub const SE: u8 = 0xfd; // K29.7
pub const FS: u8 = 0xfe; // K30.7

/// `true` when `d` is a special character DisplayPort uses (Table 3-9).
pub fn k_defined(d: u8) -> bool {
    matches!(d, FE | BE | SR | CP | SS | BF | BS | EOC | SE | FS)
}

/// The 8b/10b scrambler (DP2 3.1.6): `G(x) = x^16 + x^5 + x^4 + x^3 + 1`, seed FFFFh, the LFSR advances on every symbol, only data symbols are XORed with the reversed upper LFSR
/// byte, `reset` (the last symbol of an SR sequence) reloads FFFFh. The same object descrambles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scr8 {
    pub lfsr: u16,
}

impl Default for Scr8 {
    fn default() -> Self {
        Scr8 { lfsr: 0xffff }
    }
}

impl Scr8 {
    pub fn reset(&mut self) {
        self.lfsr = 0xffff;
    }

    /// Advance by eight shifts and return the byte the LFSR output masks the data with.
    pub fn next_mask(&mut self) -> u8 {
        let b = |i: u32| (self.lfsr >> i) & 1;
        let mut m = 0u8;
        for i in 0..8 {
            m |= (b(15 - i) as u8) << i;
        }
        let o = [
            b(8), b(9), b(10), b(11) ^ b(8), b(12) ^ b(9) ^ b(8), b(13) ^ b(10) ^ b(9) ^ b(8), b(14) ^ b(11) ^ b(10) ^ b(9), b(15) ^ b(12) ^ b(11) ^ b(10),
            b(0) ^ b(13) ^ b(12) ^ b(11), b(1) ^ b(14) ^ b(13) ^ b(12), b(2) ^ b(15) ^ b(14) ^ b(13), b(3) ^ b(15) ^ b(14), b(4) ^ b(15), b(5), b(6), b(7),
        ];
        self.lfsr = o.iter().enumerate().fold(0u16, |a, (i, v)| a | (v << i));
        m
    }

    /// Process one symbol of a lane: the LFSR advances on data and special symbols, a data symbol is XORed with the mask when `apply`.
    /// An SR special symbol does NOT reset here: the caller resets after the last symbol of the SR sequence (`reset`).
    pub fn step(&mut self, s: Sym, apply: bool) -> Sym {
        let m = self.next_mask();
        if s.k || !apply { s } else { Sym::d(s.d ^ m) }
    }
}

/// The 128b/132b scrambler of one lane (DP2 3.5.2.10): `G(x) = x^23 + x^21 + x^16 + x^8 + x^5 + x^2 + 1`, seed `1DBFBCh + lane`. The first LFSR output bit is bit 0 of byte 0 of the
/// 32-bit symbol. The same object descrambles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scr128 {
    lane: u8,
    lfsr: u32,
}

impl Scr128 {
    pub fn new(lane: u8) -> Scr128 {
        Scr128 { lane, lfsr: 0x1d_bfbc + u32::from(lane) }
    }

    /// Reload the seed (LT_SCRAMBLER_RESET and POST_LT_SCRAMBLER_RESET).
    pub fn reset(&mut self) {
        self.lfsr = 0x1d_bfbc + u32::from(self.lane);
    }

    /// One LFSR output bit (Galois form: the bit leaving the register is the output, the taps x^21, x^16, x^8, x^5, x^2 and x^0 fold it back).
    fn bit(&mut self) -> u32 {
        // 23-bit register, bit 0 = x^0 end; output = bit 22 (the x^23 term), feedback into x^21 x^16 x^8 x^5 x^2 x^0.
        let out = (self.lfsr >> 22) & 1;
        self.lfsr = (self.lfsr << 1) & 0x7f_ffff;
        if out != 0 {
            self.lfsr ^= (1 << 21) | (1 << 16) | (1 << 8) | (1 << 5) | (1 << 2) | 1;
        }
        out
    }

    /// The 32 mask bits of the next link symbol (bit 0 of the result is the first LFSR output bit).
    pub fn next_mask(&mut self) -> u32 {
        let mut m = 0u32;
        for i in 0..32 {
            m |= self.bit() << i;
        }
        m
    }

    /// PHY_SYNC_ONLY symbols advance the LFSR without being scrambled.
    pub fn advance(&mut self) {
        let _ = self.next_mask();
    }

    /// Scramble (or descramble) a 32-bit control or data link symbol.
    pub fn apply(&mut self, v: u32) -> u32 {
        v ^ self.next_mask()
    }
}
