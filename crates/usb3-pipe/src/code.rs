// SPDX-License-Identifier: GPL-3.0-or-later
//! 8b/10b coding of the Enhanced SuperSpeed Gen 1 physical layer, written from the USB 3.2 specification (Revision 1.1, June 2022): clause 6.3.1 (encoding, running disparity) and
//! Appendix A, Tables A-1 (data symbols) and A-2 (special symbols). The code groups come from `code_tab.rs`, which `tools/usb3/gen_8b10b_tab.py` generates from the tables' text.
//! Code groups are 10-bit values in `abcdei fghj` order with `a` as the most significant bit; on the line they are sent `a` first.

use crate::code_tab::{DATA, SPECIAL};
use std::sync::LazyLock;

/// Running disparity (Appendix A: "RD-" and "RD+", the column of Tables A-1 / A-2 to use for the next symbol of the lane).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Rd {
    #[default]
    Minus,
    Plus,
}

impl Rd {
    fn col(self) -> usize {
        match self {
            Rd::Minus => 0,
            Rd::Plus => 1,
        }
    }
    pub fn flip(self) -> Rd {
        match self {
            Rd::Minus => Rd::Plus,
            Rd::Plus => Rd::Minus,
        }
    }
}

/// Special symbol byte values (Table 6-2): K28.5 (COM), K28.1 (SKP) and K28.4 (SUB, the decode error substitution of 6.3.1.4).
pub const COM: u8 = 0xbc;
pub const SKP: u8 = 0x3c;
pub const SUB: u8 = 0x9c;
/// The other special symbols of Table 6-2 (K28.2 SDP, K28.3 EDB, K28.7 BRST, K27.7 SHP, K29.7 END, K30.7 SLC, K23.7 EPF).
pub const SDP: u8 = 0x5c;
pub const EDB: u8 = 0x7c;
pub const BRST: u8 = 0xfc;
pub const SHP: u8 = 0xfb;
pub const END: u8 = 0xfd;
pub const SLC: u8 = 0xfe;
pub const EPF: u8 = 0xf7;

/// Running disparity after a code group sent at running disparity `rd`: each of the 6b and the 4b sub-block that has more ones than zeros makes it positive, more zeros negative,
/// and a balanced sub-block leaves it (Appendix A; the columns of Table A-1 are built on that rule).
fn after(g: u16, rd: Rd) -> Rd {
    let sub = |bits: u16, n: u32, rd: Rd| {
        let ones = (bits & ((1 << n) - 1)).count_ones() * 2;
        if ones > n {
            Rd::Plus
        } else if ones < n {
            Rd::Minus
        } else {
            rd
        }
    };
    let r6 = sub(g >> 4, 6, rd);
    sub(g, 4, r6)
}

/// Encode symbol (`d`, `k`) at running disparity `rd`: the code group of Table A-1 (D) or A-2 (K) for that column and the disparity after it; `None` for a K symbol that Table A-2
/// does not define.
pub fn encode(d: u8, k: bool, rd: Rd) -> Option<(u16, Rd)> {
    let (x, y) = (d & 31, d >> 5);
    let g = if k {
        let e = SPECIAL.iter().find(|e| e.0 == x && e.1 == y)?;
        if rd == Rd::Minus { e.2 } else { e.3 }
    } else {
        DATA[y as usize][x as usize][rd.col()]
    };
    Some((g, after(g, rd)))
}

/// Result of decoding one code group (6.3.1.2, 6.3.1.4, 7.3.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dec {
    /// A defined group in the column of the expected running disparity.
    Ok { d: u8, k: bool },
    /// A defined group of the other column: a disparity error; the symbol is still returned.
    Disp { d: u8, k: bool },
    /// Not a defined group (an 8b/10b decode error: the receiver substitutes K28.4, 6.3.1.4).
    Invalid,
}

/// `[column][group]` -> the symbol the group stands for in that column.
static INV: LazyLock<[Vec<Option<(u8, bool)>>; 2]> = LazyLock::new(|| {
    let mut t = [vec![None; 1024], vec![None; 1024]];
    for (y, row) in DATA.iter().enumerate() {
        for (x, cols) in row.iter().enumerate() {
            for (c, col) in t.iter_mut().enumerate() {
                col[cols[c] as usize] = Some((((y as u8) << 5) | x as u8, false));
            }
        }
    }
    for &(x, y, m, p) in SPECIAL.iter() {
        t[0][m as usize] = Some(((y << 5) | x, true));
        t[1][p as usize] = Some(((y << 5) | x, true));
    }
    t
});

/// Decode `g` received while expecting running disparity `rd`; returns the result and the disparity after it (`rd` unchanged for an invalid group; for a group of the other column
/// the disparity the group leaves when sent from that column).
pub fn decode(g: u16, rd: Rd) -> (Dec, Rd) {
    let g = g & 0x3ff;
    let own = INV[rd.col()][g as usize];
    let other = INV[rd.flip().col()][g as usize];
    match (own, other) {
        (Some((d, k)), _) => (Dec::Ok { d, k }, after(g, rd)),
        (None, Some((d, k))) => (Dec::Disp { d, k }, after(g, rd.flip())),
        (None, None) => (Dec::Invalid, rd),
    }
}
