// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Compliance Mode (USB 3.2 7.5.5, 6.4.4, Table 6-14): the Gen 1 patterns CP0..CP8 and the Gen 2 patterns CP9..CP16, the pattern classifier shared by the line checker's rules
//! `U3-Q1` / `U3-Q2` and the symbol sources of the models and tests. A pattern is a function of the number of Ping.LFPS the transmitter has received since it entered Compliance
//! Mode (`pings mod 9` for a port that stops at CP8, `pings mod 17` for a Gen 2 capable port: 7.5.5.1 sends the first pattern again after the final one).
//!
//! | CP | line | here (defined where the table is silent) |
//! |----|------|------|
//! | 0 | scrambled D0.0, no SKP (exactly logical idle) | Gen 1 LFSR started at FFFFh with the first symbol of the pattern (scrambling is otherwise disabled in compliance patterns, Table 6-14 note) |
//! | 1 | D10.2 | repeated |
//! | 2 | D24.3 | repeated |
//! | 3 | K28.5 | repeated |
//! | 4 | LFPS | Polling.LFPS bursts (1 us every 10 us) |
//! | 5, 6 | K28.7 | the same symbol; de-emphasis is a TxDeemph setting of the PHY, not a symbol difference |
//! | 7, 8 | 50-250 ones then 50-250 zeros | PIPE `TxOnesZeros` (PHY Tx Control1, bit 0): 100 ones and 100 zeros per half period, i.e. runs of ten all-ones / all-zeros 10-bit groups; the data symbols are ignored |
//! | 9 | SYNC ordered set, then 00h scrambled, 65,536 symbols (Table 6-15) | 128b/132b blocks at 10 GT/s: a SYNC control block (00h FFh x 8), the 23-bit scrambler (lane 0 seed 1DBFBCh, 6.13.9) reseeded after it, 4095 data blocks of scrambled 00h, repeated; no SKP ordered set |
//! | 10..16 | AAh Nyquist, CCh Nyquist/2, LFSR15, 64 ones / 64 zeros with pre-shoot / de-emphasis (Table 6-14) | "not 128b132b encoded": PIPE 7.1 has no pin or register for them. **Defined here**: with `TxOnesZeros` set at 10 GT/s the PHY sends the unencoded pattern whose number (10..16) is on TxData[4:0], one line item `LineItem::Pat(n)` per symbol time; pre-shoot / de-emphasis (CP13..CP16) are TxDeemph settings of the PHY, not line differences |

use crate::code::*;
use std::sync::LazyLock;

/// Number of Gen 1 compliance patterns (CP0..CP8).
pub const NPAT: usize = 9;
/// Number of compliance patterns of a Gen 2 capable port (CP0..CP16).
pub const NPAT2: usize = 17;
/// Symbols in the period of CP9 (Table 6-15): the SYNC ordered set (16) and 4095 data blocks.
pub const CP9_PERIOD: u32 = 65_536;
/// A run of ones / zeros (CP7 / CP8) in 10-bit groups: 100 bits (the specification allows 50..250).
pub const ONES_RUN: usize = 10;
/// Line code group of ten ones / ten zeros (not valid 8b/10b groups: the PHY sends them for TxOnesZeros).
pub const GROUP_ONES: u16 = 0x3ff;
pub const GROUP_ZEROS: u16 = 0x000;
/// D10.2 and D24.3 as data byte values.
pub const D10_2: u8 = 0x4a;
pub const D24_3: u8 = 0x78;

/// Bit `i` (in transmission order: the first bit on the line is bit 0) of the unencoded Gen 2 pattern CP`n`, `n` in 10..=16 (Table 6-14). **Defined here** where the table is silent:
/// the bytes of CP10 (AAh) and CP11 (CCh) go out LSb first as every other symbol (6.3.2.2: bits go LSB first), so CP10 is 0101... and CP11 is 00110011...; CP12 is the PRBS
/// `x^15 + x^14 + 1` of a 15-bit shift register that starts at all ones, the output being its most significant bit, 32,767 bits per period; CP13..CP16 are 64 ones and then 64
/// zeros (ones first). Pre-shoot and de-emphasis (CP13..CP16) are transmitter settings, not line differences.
pub fn cp_bit(n: u8, i: u64) -> bool {
    match n {
        10 => (0xaau8 >> (i % 8)) & 1 == 1,
        11 => (0xccu8 >> (i % 8)) & 1 == 1,
        12 => CP12[(i % 32_767) as usize],
        13..=16 => (i / 64) % 2 == 0,
        _ => false,
    }
}

static CP12: LazyLock<Vec<bool>> = LazyLock::new(|| {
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

/// The bits of an unencoded pattern per symbol time: a symbol time is 825 ps = 8.25 bits at 10 Gb/s, carried as 8, 8, 8 and 9 bits in turn (33 bits per four symbol times).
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
        let len = if self.tick % 4 == 3 { 9u8 } else { 8 };
        let bits = (0..u64::from(len)).fold(0u16, |a, j| a | (u16::from(cp_bit(n, self.pos + j)) << j));
        self.pos += u64::from(len);
        self.tick += 1;
        (bits, len)
    }
    /// The pattern is not being sent (a different item went on the line).
    pub fn stop(&mut self) {
        self.n = 0;
    }
}

/// The compliance pattern a received item is consistent with (a bit mask over CP0..CP8; 0 = none).
/// `g` is the raw 10-bit group, `dec` the decoded symbol when the group is a valid 8b/10b group.
pub fn classify(g: u16, dec: Option<(u8, bool)>) -> u32 {
    if g == GROUP_ONES || g == GROUP_ZEROS {
        return (1 << 7) | (1 << 8);
    }
    match dec {
        // a scrambled D0.0 byte of CP0 can equal either value: CP0 is always a candidate for a data symbol
        Some((D10_2, false)) => (1 << 0) | (1 << 1),
        Some((D24_3, false)) => (1 << 0) | (1 << 2),
        Some((COM, true)) => 1 << 3,
        Some((BRST, true)) => (1 << 5) | (1 << 6),
        Some((_, false)) => 1 << 0,
        _ => 0,
    }
}

/// The CP0 expected-symbol generator: scrambled 00h from the Gen 1 LFSR seed.
#[derive(Clone, Debug, Default)]
pub struct Cp0 {
    scr: Scr1,
}

impl Cp0 {
    /// Start CP0 with the LFSR at `seed` (FFFFh on lane 0, 8000h on lane 1 of a Gen 1x2 port, 6.13.5).
    pub fn restart(&mut self, seed: u16) {
        self.scr = Scr1 { lfsr: seed, off: false };
    }
    /// The next symbol of CP0.
    pub fn next_sym(&mut self) -> u8 {
        self.scr.step(0, false, true)
    }
}

/// The CP9 expected-symbol generator (Table 6-15): symbols 0..15 are the SYNC ordered set (control symbols 00h FFh x 8), symbols 16..65535 are 00h scrambled with the 23-bit scrambler
/// reseeded after the SYNC (lane 0: 1DBFBCh; `with_seed` for another lane, 6.13.9 / 6.13.5).
#[derive(Clone, Debug)]
pub struct Cp9 {
    pos: u32,
    seed: u32,
    scr: crate::gen2::Scr2,
}

impl Default for Cp9 {
    fn default() -> Self {
        Cp9::with_seed(crate::gen2::SEED_LANE0)
    }
}

impl Cp9 {
    pub fn with_seed(seed: u32) -> Cp9 {
        Cp9 { pos: 0, seed, scr: crate::gen2::Scr2::new(seed) }
    }
    /// The pattern starts again with its SYNC ordered set.
    pub fn restart(&mut self) {
        self.pos = 0;
        self.scr = crate::gen2::Scr2::new(self.seed);
    }
    /// Index in the 65,536 symbol period of the next symbol.
    pub fn pos(&self) -> u32 {
        self.pos
    }
    /// The next symbol of the pattern as `(value on the line, control symbol)`.
    pub fn next_sym(&mut self) -> (u8, bool) {
        let p = self.pos;
        self.pos = (p + 1) % CP9_PERIOD;
        if p < 16 {
            if p == 15 {
                self.scr = crate::gen2::Scr2::new(self.seed);
            }
            (if p % 2 == 0 { 0x00 } else { 0xff }, true)
        } else {
            (self.scr.byte(0), false)
        }
    }
}
