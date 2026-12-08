// SPDX-License-Identifier: GPL-3.0-or-later
//! Compliance pattern primitives of the PIPE PHY model, written from USB 3.2 6.4.4 and Table 6-14 (Compliance Pattern Sequences).
//! Where the table gives a range or is silent the choice is marked **defined here**.

use std::sync::LazyLock;

/// A run of ones / zeros of CP7 / CP8 in 10-bit groups. Table 6-14: "Repeating 50-250 1's and then 50-250 0's"; **defined here**: 100 bits, i.e. ten groups.
pub const ONES_RUN: usize = 10;
/// The code group of ten ones / ten zeros the PHY sends for TxOnesZeros (not valid 8b/10b groups).
pub const GROUP_ONES: u16 = 0x3ff;
pub const GROUP_ZEROS: u16 = 0x000;

/// Bit `i` (the first bit on the line is bit 0) of the unencoded Gen 2 pattern CP`n`, `n` in 10..=16 (Table 6-14). **Defined here** where the table is silent: bytes go out LSb first
/// (6.3.2.2), so CP10 (AAh) is 0101... and CP11 (CCh) 00110011...; CP12 is the LFSR15 of the polynomial x^15 + x^14 + 1 as a 15-bit register that starts at all ones, the output
/// being its most significant bit (period 32,767 bits); CP13..CP16 are 64 ones then 64 zeros ("Repeating 64 1's and then 64 0's"), ones first.
pub fn cp_bit(n: u8, i: u64) -> bool {
    match n {
        10 => (0xaau8 >> (i % 8)) & 1 == 1,
        11 => (0xccu8 >> (i % 8)) & 1 == 1,
        12 => LFSR15[(i % 32_767) as usize],
        13..=16 => (i >> 6) & 1 == 0,
        _ => false,
    }
}

/// One period of the LFSR15 sequence (register shifts left, feedback `s14 ^ s13`, output `s14`).
static LFSR15: LazyLock<Vec<bool>> = LazyLock::new(|| {
    let mut s = 0x7fffu16;
    (0..32_767)
        .map(|_| {
            let out = (s >> 14) & 1 == 1;
            let fb = ((s >> 14) ^ (s >> 13)) & 1;
            s = ((s << 1) | fb) & 0x7fff;
            out
        })
        .collect()
});

/// The bits of an unencoded pattern per symbol time. A symbol time at 10 Gb/s is 825 ps = 8.25 bits (**defined here**: 8, 8, 8 and 9 bits in turn, 33 bits per four symbol times).
#[derive(Clone, Debug, Default)]
pub struct PatGen {
    n: u8,
    pos: u64,
    tick: u64,
}

impl PatGen {
    /// The bits of pattern `n` for the next symbol time: (bits, 8 or 9 of them, the first on the line in bit 0). A new pattern number starts the pattern afresh.
    pub fn next(&mut self, n: u8) -> (u16, u8) {
        if n != self.n {
            *self = PatGen { n, pos: 0, tick: 0 };
        }
        let len: u8 = if self.tick % 4 == 3 { 9 } else { 8 };
        let mut bits = 0u16;
        for j in 0..u64::from(len) {
            if cp_bit(n, self.pos + j) {
                bits |= 1 << j;
            }
        }
        self.pos += u64::from(len);
        self.tick += 1;
        (bits, len)
    }
    /// The pattern is not being sent (a different item went on the line).
    pub fn stop(&mut self) {
        self.n = 0;
    }
}
