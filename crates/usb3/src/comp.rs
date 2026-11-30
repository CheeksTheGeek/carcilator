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
    pub fn restart(&mut self) {
        self.scr = Scr1::default();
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
