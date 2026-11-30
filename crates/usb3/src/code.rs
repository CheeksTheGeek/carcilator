// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Coding primitives of the Enhanced SuperSpeed physical / link layers: 8b/10b (USB 3.2 6.3.1, App. A), the Gen 1 scrambler (6.3.1.3, App. B.1) and the
//! three packet CRCs (7.2.1.1.2, 7.2.1.1.3, 7.2.1.2.2). Code groups are 10-bit values in `abcdei fghj` order with `a` as the most significant bit (the
//! order of Tables A-1 / A-2); on the line they are sent `a` first.

use std::sync::LazyLock;

/// Running disparity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Rd {
    #[default]
    Minus,
    Plus,
}

impl Rd {
    fn idx(self) -> usize {
        self as usize
    }
    pub fn flip(self) -> Rd {
        match self {
            Rd::Minus => Rd::Plus,
            Rd::Plus => Rd::Minus,
        }
    }
}

/// 5b/6b table, `[RD-, RD+]` per `EDCBA` value (derived from Table A-1 column `D<x>.1`).
pub const D6: [[u8; 2]; 32] = [
    [0b100111, 0b011000], [0b011101, 0b100010], [0b101101, 0b010010], [0b110001, 0b110001], [0b110101, 0b001010], [0b101001, 0b101001], [0b011001, 0b011001],
    [0b111000, 0b000111], [0b111001, 0b000110], [0b100101, 0b100101], [0b010101, 0b010101], [0b110100, 0b110100], [0b001101, 0b001101], [0b101100, 0b101100],
    [0b011100, 0b011100], [0b010111, 0b101000], [0b011011, 0b100100], [0b100011, 0b100011], [0b010011, 0b010011], [0b110010, 0b110010], [0b001011, 0b001011],
    [0b101010, 0b101010], [0b011010, 0b011010], [0b111010, 0b000101], [0b110011, 0b001100], [0b100110, 0b100110], [0b010110, 0b010110], [0b110110, 0b001001],
    [0b001110, 0b001110], [0b101110, 0b010001], [0b011110, 0b100001], [0b101011, 0b010100],
];
/// 3b/4b table, `[RD-, RD+]` per `HGF` value (from `D3.y`, whose 6b block is neutral); y = 7 is the primary P7 form.
pub const D4: [[u8; 2]; 8] = [[0b1011, 0b0100], [0b1001, 0b1001], [0b0101, 0b0101], [0b1100, 0b0011], [0b1101, 0b0010], [0b1010, 0b1010], [0b0110, 0b0110], [0b1110, 0b0001]];
/// Alternate A7 form (`[RD-, RD+]`), used for x = 17, 18, 20 at RD- and x = 11, 13, 14 at RD+.
const A7: [u8; 2] = [0b0111, 0b1000];
/// K codes: (x, y, RD- group, RD+ group), Table A-2.
pub const KCODES: [(u8, u8, u16, u16); 12] = [
    (28, 0, 0b0011110100, 0b1100001011), (28, 1, 0b0011111001, 0b1100000110), (28, 2, 0b0011110101, 0b1100001010), (28, 3, 0b0011110011, 0b1100001100),
    (28, 4, 0b0011110010, 0b1100001101), (28, 5, 0b0011111010, 0b1100000101), (28, 6, 0b0011110110, 0b1100001001), (28, 7, 0b0011111000, 0b1100000111),
    (23, 7, 0b1110101000, 0b0001010111), (27, 7, 0b1101101000, 0b0010010111), (29, 7, 0b1011101000, 0b0100010111), (30, 7, 0b0111101000, 0b1000010111),
];

fn ones(v: u32) -> i32 {
    v.count_ones() as i32
}

/// Encode one symbol (`d`, `k`) at running disparity `rd`; returns the code group and the new disparity, or `None` for a K symbol that is not defined.
pub fn encode(d: u8, k: bool, rd: Rd) -> Option<(u16, Rd)> {
    if k {
        let (x, y) = (d & 31, d >> 5);
        let e = KCODES.iter().find(|e| e.0 == x && e.1 == y)?;
        let g = if rd == Rd::Minus { e.2 } else { e.3 };
        let disp = 2 * ones(g as u32) - 10;
        return Some((g, if disp == 0 { rd } else { rd.flip() }));
    }
    let (x, y) = ((d & 31) as usize, (d >> 5) as usize);
    let s6 = D6[x][rd.idx()];
    let rd1 = if 2 * ones(s6 as u32) - 6 == 0 { rd } else { rd.flip() };
    let a7 = y == 7 && ((rd1 == Rd::Minus && matches!(x, 17 | 18 | 20)) || (rd1 == Rd::Plus && matches!(x, 11 | 13 | 14)));
    let s4 = if a7 { A7[rd1.idx()] } else { D4[y][rd1.idx()] };
    let rd2 = if 2 * ones(s4 as u32) - 4 == 0 { rd1 } else { rd1.flip() };
    Some((((s6 as u16) << 4) | s4 as u16, rd2))
}

/// Outcome of decoding one code group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dec {
    /// A valid symbol; disparity correct.
    Ok { d: u8, k: bool },
    /// A valid group in the wrong running-disparity column (disparity error, 6.3.1.2 / 7.3.11); the symbol is still returned.
    Disp { d: u8, k: bool },
    /// Not a valid group at all (8b/10b decode error: substituted by K28.4 SUB, 6.3.1.4).
    Invalid,
}

struct DecTab {
    /// `[rd][group]` -> (d, k)
    t: [Vec<Option<(u8, bool)>>; 2],
}

static DEC: LazyLock<DecTab> = LazyLock::new(|| {
    let mut t = [vec![None; 1024], vec![None; 1024]];
    for rd in [Rd::Minus, Rd::Plus] {
        for d in 0..=255u8 {
            let (g, _) = encode(d, false, rd).unwrap();
            t[rd.idx()][g as usize] = Some((d, false));
        }
        for e in KCODES {
            let d = e.1 << 5 | e.0;
            let (g, _) = encode(d, true, rd).unwrap();
            t[rd.idx()][g as usize] = Some((d, true));
        }
    }
    DecTab { t }
});

/// Decode `g` expecting running disparity `rd`; returns the result and the disparity after it (unchanged on `Invalid`).
pub fn decode(g: u16, rd: Rd) -> (Dec, Rd) {
    let g = g & 0x3ff;
    let own = DEC.t[rd.idx()][g as usize];
    let other = DEC.t[rd.flip().idx()][g as usize];
    match (own, other) {
        (Some((d, k)), _) => {
            let nrd = encode(d, k, rd).map(|e| e.1).unwrap_or(rd);
            (Dec::Ok { d, k }, nrd)
        }
        (None, Some((d, k))) => {
            let nrd = encode(d, k, rd.flip()).map(|e| e.1).unwrap_or(rd);
            (Dec::Disp { d, k }, nrd)
        }
        (None, None) => (Dec::Invalid, rd),
    }
}

// ---- special symbols (Table 6-2), Gen 1 K codes as (value, k) ----
pub const SKP: u8 = 0x3c; // K28.1
pub const COM: u8 = 0xbc; // K28.5
pub const SDP: u8 = 0x5c; // K28.2
pub const EDB: u8 = 0x7c; // K28.3
pub const SUB: u8 = 0x9c; // K28.4
pub const BRST: u8 = 0xfc; // K28.7
pub const SHP: u8 = 0xfb; // K27.7
pub const END: u8 = 0xfd; // K29.7
pub const SLC: u8 = 0xfe; // K30.7
pub const EPF: u8 = 0xf7; // K23.7

/// The Gen 1 scrambler (App. B.1 reference algorithm, 16-bit LFSR `x^16 + x^5 + x^4 + x^3 + 1`, seed FFFFh). The same object descrambles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scr1 {
    pub lfsr: u16,
    /// Scrambling disabled (Disable Scrambling, 6.3.1.3, Table 6-6 bit 3): D codes pass unchanged, the LFSR still advances.
    pub off: bool,
}

impl Default for Scr1 {
    fn default() -> Self {
        Scr1 { lfsr: 0xffff, off: false }
    }
}

impl Scr1 {
    /// Process one symbol: a COM resets the LFSR and passes, a SKP does nothing; every other symbol advances the LFSR by eight shifts and a D code (not a K code) is
    /// XORed with the LFSR byte when `apply`. Returns the output symbol value.
    pub fn step(&mut self, d: u8, k: bool, apply: bool) -> u8 {
        if k && d == COM {
            self.lfsr = 0xffff;
            return d;
        }
        if k && d == SKP {
            return d;
        }
        let b = |i: u32| ((self.lfsr >> i) & 1) as u16;
        let mut out = d;
        if !k && apply && !self.off {
            // D0 ^ D15 .. D7 ^ D8 : the serial data is the reversed upper byte of the LFSR
            let mut m = 0u8;
            for i in 0..8 {
                m |= (b(15 - i) as u8) << i;
            }
            out ^= m;
        }
        let o = [
            b(8), b(9), b(10), b(11) ^ b(8), b(12) ^ b(9) ^ b(8), b(13) ^ b(10) ^ b(9) ^ b(8), b(14) ^ b(11) ^ b(10) ^ b(9), b(15) ^ b(12) ^ b(11) ^ b(10),
            b(0) ^ b(13) ^ b(12) ^ b(11), b(1) ^ b(14) ^ b(13) ^ b(12), b(2) ^ b(15) ^ b(14) ^ b(13), b(3) ^ b(15) ^ b(14), b(4) ^ b(15), b(5), b(6), b(7),
        ];
        self.lfsr = o.iter().enumerate().fold(0u16, |a, (i, v)| a | (v << i));
        out
    }
}

/// CRC-5 of the 11 low bits of `v` (link control word / link command word, 7.2.1.1.3): polynomial 00101b, init 11111b, bit 0 first, complemented, MSb to bit 11 ..
/// LSb to bit 15; the return value is the 5-bit field value to be placed in bits 15:11.
pub fn crc5(v: u16) -> u16 {
    let mut c: u16 = 0x1f;
    for i in 0..11 {
        let bit = (v >> i) & 1;
        let fb = ((c >> 4) & 1) ^ bit;
        c = (c << 1) & 0x1f;
        if fb == 1 {
            c ^= 0x05;
        }
    }
    let r = !c & 0x1f;
    // result MSb (bit 4) -> field bit 11 (field value bit 0) ... LSb -> field bit 15 (field bit 4)
    let mut f = 0;
    for i in 0..5 {
        f |= ((r >> (4 - i)) & 1) << i;
    }
    f
}

/// CRC-16 of the 12 header bytes (7.2.1.1.2): polynomial 100Bh, init FFFFh, bit 0 first, complemented, result bit k to field bit 15-k (Table 7-1).
pub fn crc16(bytes: &[u8]) -> u16 {
    let mut c: u16 = 0xffff;
    for &by in bytes {
        for i in 0..8 {
            let fb = ((c >> 15) & 1) ^ ((by >> i) & 1) as u16;
            c <<= 1;
            if fb == 1 {
                c ^= 0x100b;
            }
        }
    }
    (!c).reverse_bits()
}

/// CRC-32 of a DPP's data bytes (7.2.1.2.2): polynomial 04C11DB7h, init FFFFFFFFh, bit 0 first, complemented, result bit k to field bit 31-k (Table 7-2).
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut c: u32 = 0xffff_ffff;
    for &by in bytes {
        for i in 0..8 {
            let fb = ((c >> 31) & 1) ^ ((by >> i) & 1) as u32;
            c <<= 1;
            if fb == 1 {
                c ^= 0x04c1_1db7;
            }
        }
    }
    (!c).reverse_bits()
}

/// Residual constants (7.2.1.1.2, 7.2.1.1.3, 7.2.1.2.2).
pub const RESIDUAL16: u16 = 0xf6aa;
pub const RESIDUAL5: u16 = 0b01100;
pub const RESIDUAL32: u32 = 0xc704_dd7b;
