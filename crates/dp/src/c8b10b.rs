// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! 8b/10b channel coding for DisplayPort (DP2 3.1.7: ANSI INCITS 230, the same code as the USB 3 Gen 1 coding; the standard table in `abcdei fghj` order, `a` the most
//! significant bit). Code groups are 10-bit values; on the line `a` is sent first.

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

