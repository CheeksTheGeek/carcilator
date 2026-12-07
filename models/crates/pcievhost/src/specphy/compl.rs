// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Polling.Compliance patterns of PCI Express Base 6.0 (4.2.9 .. 4.2.17, pp.542-550) and the compliance setting sequence of Table 4-49 (p.459):
//! the 8b/10b Compliance and Modified Compliance Pattern, the 128b/130b Compliance, Modified Compliance and Jitter Measurement Pattern, and the
//! 1b/1b Compliance, Modified Compliance, Jitter Measurement and Toggle Patterns. Everything here is a pure function of (lane, position in the
//! pattern): the lane codecs of `trainnode.rs` put the symbols on the pins, `checker.rs` / `checker8.rs` compare the pins with these functions (the
//! known-answer tests below pin them to the text of the specification).
#![allow(clippy::needless_range_loop, clippy::manual_is_multiple_of)]

use super::enc8::k;
use super::train::RateIx;

/// D21.5 and D10.2 (4.2.9).
pub const D21_5: u8 = 0xB5;
pub const D10_2: u8 = 0x4A;

/// Which pattern a lane transmits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pat {
    Compliance,
    /// Modified Compliance Pattern (carries the per-lane error status).
    Modified,
    /// Jitter Measurement Pattern (128b/130b 4.2.13, 1b/1b 4.2.16).
    Jitter,
    /// High / Low Swing Toggle Pattern (1b/1b 4.2.17).
    ToggleHigh,
    ToggleLow,
}

/// One row of Table 4-49: the data rate, the preset / de-emphasis, and what the lanes send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Setting {
    pub number: u32,
    pub rate: RateIx,
    /// Transmitter preset 0..10 at 8.0 GT/s and above; at 2.5 / 5.0 GT/s 0 = -3.5 dB, 1 = -6 dB.
    pub preset: u8,
    /// The special pattern and the lane (modulo 8) it is on; `None` as a lane: all lanes. Other lanes send the Compliance Pattern.
    pub special: Option<(Pat, Option<u8>)>,
}

/// Table 4-49 up to the Port's highest rate (settings above it do not exist for the Port, 4.2.7.2.2 p.459: "based on the component's maximum
/// supported data rate").
pub fn sequence(max_rate: RateIx) -> Vec<Setting> {
    let mut v = vec![Setting { number: 1, rate: 0, preset: 0, special: None }];
    if max_rate >= 1 {
        v.push(Setting { number: 2, rate: 1, preset: 0, special: None });
        v.push(Setting { number: 3, rate: 1, preset: 1, special: None });
    }
    // (first setting number, rate, presets 0..10 from it, jitter settings from it)
    let rows: [(u32, RateIx, Pat, u32); 4] = [(4, 2, Pat::Jitter, 0), (15, 3, Pat::Jitter, 26), (35, 4, Pat::Jitter, 46), (55, 5, Pat::Jitter, 66)];
    for (first, rate, _, jit) in rows {
        if max_rate < rate {
            continue;
        }
        for p in 0..=10u8 {
            v.push(Setting { number: first + u32::from(p), rate, preset: p, special: None });
        }
        if jit != 0 {
            // preset 4 (rate 5: preset 0 per the text) with the Jitter Measurement Pattern on all lanes (#26, #46, #66), then on lanes 0/8 .. 7/15
            let preset = if rate == 5 { 0 } else { 4 };
            v.push(Setting { number: jit, rate, preset, special: Some((Pat::Jitter, None)) });
            for l in 0..8u8 {
                v.push(Setting { number: jit + 1 + u32::from(l), rate, preset, special: Some((Pat::Jitter, Some(l))) });
            }
        }
    }
    if max_rate >= 5 {
        // 64.0 GT/s: #75 High Swing Toggle on all lanes, #76..#83 on lanes 0/8 .. 7/15, #84 Low Swing Toggle on all lanes (rate 5, preset 0)
        v.push(Setting { number: 75, rate: 5, preset: 0, special: Some((Pat::ToggleHigh, None)) });
        for l in 0..8u8 {
            v.push(Setting { number: 76 + u32::from(l), rate: 5, preset: 0, special: Some((Pat::ToggleHigh, Some(l))) });
        }
        v.push(Setting { number: 84, rate: 5, preset: 0, special: Some((Pat::ToggleLow, None)) });
    }
    v
}

// ============================================================================================================================ 8b/10b

/// Symbol `n` of lane `lane` of the 8b/10b Compliance Pattern (`modified` = false, 4.2.9: K28.5 D21.5 K28.5 D10.2, every eighth lane delayed by
/// four symbols, in eight symbol slots) or Modified Compliance Pattern (4.2.10: K28.5 D21.5 K28.5 D10.2 ERR ERR K28.5 K28.5, the delayed lane moved
/// by eight, in sixteen symbol slots: four K28.5 before and four K28.7 after). `err` is the lane's error status symbol. Returns (byte, K flag).
pub fn sym8(lane: usize, n: u64, modified: bool, err: u8) -> (u8, bool) {
    if !modified {
        let (slot, pos) = (n / 8, (n % 8) as usize);
        if (slot % 8) as usize == lane % 8 {
            // D D K28.5 D21.5 K28.5 D10.2 D D, D = K28.5
            return match pos {
                0 | 1 | 2 | 4 | 6 | 7 => (k::COM, true),
                3 => (D21_5, false),
                _ => (D10_2, false),
            };
        }
        return seq4(pos % 4);
    }
    let (slot, pos) = (n / 16, (n % 16) as usize);
    let seq8 = |p: usize| -> (u8, bool) {
        match p {
            0 | 2 | 6 | 7 => (k::COM, true),
            1 => (D21_5, false),
            3 => (D10_2, false),
            _ => (err, false),
        }
    };
    if (slot % 8) as usize == lane % 8 {
        match pos {
            0..=3 => (k::COM, true),
            4..=11 => seq8(pos - 4),
            _ => (k::EIE, true),
        }
    } else {
        seq8(pos % 8)
    }
}

fn seq4(p: usize) -> (u8, bool) {
    match p {
        0 | 2 => (k::COM, true),
        1 => (D21_5, false),
        _ => (D10_2, false),
    }
}

// ============================================================================================================================ 128b/130b

/// Block 2 of the 128b/130b Compliance Pattern (4.2.11 p.545): symbols 0..15 for lane modulo 8 = 0..7; symbol 7 is `{P, ~P}`.
const BLK2: [[u8; 8]; 16] = [
    [0x55, 0xFF, 0xFF, 0xFF, 0x55, 0xFF, 0xFF, 0xFF],
    [0x55, 0xFF, 0xFF, 0xFF, 0x55, 0xFF, 0xFF, 0xFF],
    [0x55, 0x00, 0xFF, 0xFF, 0x55, 0xFF, 0xFF, 0xFF],
    [0x55, 0x00, 0xFF, 0xFF, 0x55, 0xFF, 0xF0, 0xF0],
    [0x55, 0x00, 0xFF, 0xC0, 0x55, 0xFF, 0x00, 0x00],
    [0x55, 0x00, 0xC0, 0x00, 0x55, 0xE0, 0x00, 0x00],
    [0x55, 0x00, 0x00, 0x00, 0x55, 0x00, 0x00, 0x00],
    [0; 8],
    [0x00, 0x1E, 0x2D, 0x3C, 0x4B, 0x5A, 0x69, 0x78],
    [0x00, 0x55, 0x00, 0x00, 0x00, 0x55, 0x00, 0xF0],
    [0x00, 0x55, 0x00, 0x00, 0x00, 0x55, 0x00, 0x00],
    [0x00, 0x55, 0x00, 0x00, 0x00, 0x55, 0x00, 0x00],
    [0x00, 0x55, 0x0F, 0x0F, 0x00, 0x55, 0x07, 0x00],
    [0x00, 0x55, 0xFF, 0xFF, 0x00, 0x55, 0xFF, 0x00],
    [0x00, 0x55, 0xFF, 0xFF, 0x7F, 0x55, 0xFF, 0x00],
    [0x00, 0x55, 0xFF, 0xFF, 0xFF, 0x55, 0xFF, 0x00],
];

/// Block 3 (4.2.11 pp.545-546).
const BLK3: [[u8; 8]; 16] = [
    [0xFF, 0xFF, 0x55, 0xFF, 0xFF, 0xFF, 0x55, 0xFF],
    [0xFF, 0xFF, 0x55, 0xFF, 0xFF, 0xFF, 0x55, 0xFF],
    [0xFF, 0xFF, 0x55, 0xFF, 0xFF, 0xFF, 0x55, 0xFF],
    [0xF0, 0xF0, 0x55, 0xF0, 0xF0, 0xF0, 0x55, 0xF0],
    [0x00, 0x00, 0x55, 0x00, 0x00, 0x00, 0x55, 0x00],
    [0x00, 0x00, 0x55, 0x00, 0x00, 0x00, 0x55, 0x00],
    [0x00, 0x00, 0x55, 0x00, 0x00, 0x00, 0x55, 0x00],
    [0; 8],
    [0x00, 0x1E, 0x2D, 0x3C, 0x4B, 0x5A, 0x69, 0x78],
    [0x00, 0x00, 0x00, 0x55, 0x00, 0x00, 0x00, 0x55],
    [0x00, 0x00, 0x00, 0x55, 0x00, 0x00, 0x00, 0x55],
    [0x00, 0x00, 0x00, 0x55, 0x00, 0x00, 0x00, 0x55],
    [0xFF, 0x0F, 0x0F, 0x55, 0x0F, 0x0F, 0x0F, 0x55],
    [0xFF, 0xFF, 0xFF, 0x55, 0xFF, 0xFF, 0xFF, 0x55],
    [0xFF, 0xFF, 0xFF, 0x55, 0xFF, 0xFF, 0xFF, 0x55],
    [0xFF, 0xFF, 0xFF, 0x55, 0xFF, 0xFF, 0xFF, 0x55],
];

/// What one 128b/130b block of a compliance-type pattern is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blk128 {
    /// An Ordered Set block with this unscrambled payload (sync header 01b); LFSR advances, EIEOS resets it.
    Os([u8; 16]),
    /// An EIEOS block.
    Eieos,
    /// A Data Block of 16 idle (00h) symbols, scrambled.
    Idle,
    /// A SKP Ordered Set carrying `AAh, Error_Status, ~Error_Status` after the SKP_END (Polling.Compliance, Table 4-52).
    Skp,
}

/// Blocks per period of the 128b/130b Compliance Pattern: 36 (37 at 32.0 GT/s with a two-EIEOS EIEOSQ).
pub fn comp128_period(rate: RateIx) -> u32 {
    if rate == 4 { 37 } else { 36 }
}

/// Block `i` (modulo the period) of the 128b/130b Compliance Pattern of `lane` with transmitter preset `preset`: one block of 64 ones and 64 zeros,
/// the two tables with `{P, ~P}` in symbol 7, an EIEOSQ, 32 idle Data Blocks (4.2.11).
pub fn comp128_block(lane: usize, i: u32, rate: RateIx, preset: u8) -> Blk128 {
    let i = i % comp128_period(rate);
    let pp = (preset & 0xF) << 4 | (!preset & 0xF);
    let mk = |t: &[[u8; 8]; 16]| {
        let mut b = [0u8; 16];
        for (s, x) in b.iter_mut().enumerate() {
            *x = if s == 7 { pp } else { t[s][lane % 8] };
        }
        Blk128::Os(b)
    };
    match i {
        0 => {
            let mut b = [0u8; 16];
            b[..8].fill(0xFF);
            Blk128::Os(b)
        }
        1 => mk(&BLK2),
        2 => mk(&BLK3),
        3 => Blk128::Eieos,
        4 if rate == 4 => Blk128::Eieos,
        _ => Blk128::Idle,
    }
}

/// Blocks per period of the Modified Compliance Pattern, not SRIS (4.2.12): EIEOSQ, 256 Data Blocks, 255 x (SKP, 256 Data Blocks): 65792 (65793 at 32.0).
pub fn mod128_period(rate: RateIx) -> u32 {
    if rate == 4 { 65_793 } else { 65_792 }
}

/// Block `i` of the Modified Compliance Pattern (not SRIS).
pub fn mod128_block(i: u32, rate: RateIx) -> Blk128 {
    let i = i % mod128_period(rate);
    let q = if rate == 4 { 2 } else { 1 };
    if i < q {
        return Blk128::Eieos;
    }
    let j = i - q;
    // 256 data blocks, then (SKP + 256 data) x 255
    if j < 256 {
        return Blk128::Idle;
    }
    if (j - 256) % 257 == 0 { Blk128::Skp } else { Blk128::Idle }
}

/// The Jitter Measurement Pattern block (4.2.13): sync 01b, 16 symbols of 55h.
pub const JITTER128: [u8; 16] = [0x55; 16];

// ============================================================================================================================ 1b/1b

/// Blocks of the 1b/1b Compliance Pattern (4.2.14): 137.
pub const COMP1B_PERIOD: u32 = 137;
/// Blocks of the 1b/1b Modified Compliance Pattern (4.2.15), not SRIS: EIEOS, 256 blocks, 255 x (SKP, 256 blocks).
pub const MOD1B_PERIOD: u32 = 65_792;

/// Blocks 5 and 6 of the 1b/1b Compliance Pattern for lane modulo 8 (4.2.14 p.548); hex, most significant symbol first in the text, listed here as
/// the text lists them (the symbol sent first is the last).
const C1B_5: [[u8; 16]; 8] = [
    [0xFF; 16],
    [0x38, 0xDA, 0xCC, 0xC4, 0xE2, 0x3F, 0x1D, 0x35, 0x3B, 0x25, 0x63, 0xCC, 0xB2, 0xCC, 0xFF, 0xFF],
    [0x52, 0x3D, 0xD4, 0x99, 0xEC, 0x0F, 0x3C, 0x4E, 0x56, 0, 0, 0, 0, 0, 0, 0],
    [0xE8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0x93, 0x6C, 0xC8, 0x3A, 0x63, 0x93, 0x70, 0xF6, 0x6F, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF],
    [0x33, 0xC3, 0x9C, 0x6D, 0x60, 0xCF, 0x71, 0x8D, 0xC3, 0x35, 0xD2, 0x8E, 0x3C, 0x6D, 0x0D, 0xDD],
    [0; 16],
    [0xD9, 0xC3, 0x33, 0xCC, 0xA0, 0xD3, 0xDC, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF],
];

const C1B_6: [[u8; 16]; 8] = [
    [0x5F, 0x26, 0xCC, 0x65, 0xC2, 0x3B, 0xC5, 0x3F, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF],
    [0xB1, 0xCB, 0x0D, 0x33, 0xC5, 0xD4, 0xEC, 0x32, 0xA2, 0xAC, 0xCC, 0x53, 0xDC, 0xC6, 0x38, 0xB4],
    [0xA5, 0x2A, 0x69, 0xC3, 0xC9, 0xC3, 0x93, 0x2F, 0x30, 0xCF, 0x1C, 0xC3, 0x37, 0xC0, 0xD8, 0xED],
    [0xAC, 0x71, 0x6C, 0x3C, 0xCC, 0x93, 0x73, 0x52, 0x8E, 0x6C, 0xDC, 0x0C, 0xE7, 0xC4, 0xE2, 0xD0],
    [0x6A, 0x65, 0xDC, 0x1D, 0xA4, 0xDD, 0x28, 0xF1, 0xC3, 0x2E, 0x4F, 0x2C, 0x5C, 0x2D, 0xD6, 0xC2],
    [0x5E, 0xC4, 0x8C, 0xED, 0x6C, 0x4E, 0x53, 0x33, 0x6D, 0xC2, 0xD5, 0x3C, 0x33, 0x28, 0xFC, 0x53],
    [0x63, 0x6B, 0x31, 0x37, 0x20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0x5D, 0x2D, 0xCD, 0x0E, 0xC3, 0x23, 0xE1, 0xF0, 0x8F, 0x1D, 0x32, 0x8E, 0xB3, 0x31, 0x39, 0xC2],
];

/// What one 16-symbol (128 bit) block of a 1b/1b compliance-type pattern is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blk1b {
    /// Unscrambled, the symbols are PAM4 levels (four to a byte, bits 2k+1:2k = level of UI k): the raw pin bytes of the block.
    Raw([u8; 16]),
    /// An EIEOS block (resets the scrambler).
    Eieos,
    /// 16 symbols of 00h, scrambled.
    Idle,
    /// A SKP Ordered Set.
    Skp,
}

/// The pin bytes of the 16 symbols the text writes in hex, most significant symbol first (symbol 0 is the last one listed: "in Lane 1, Block 5
/// (38_DA_..._FF_FF), Symbol 0 is FFh and Symbol 15 is 38"); the symbols are unscrambled and go out as PAM4 levels without Gray coding
/// (defined here: the text gives the block in UIs of voltage levels, 4.2.14 items 1 to 3, 7 and 8, and calls items 4 "unscrambled").
fn raw_block(hex: &[u8; 16]) -> [u8; 16] {
    let mut o = [0u8; 16];
    for i in 0..16 {
        o[i] = hex[15 - i];
    }
    o
}

/// Block `i` (modulo 137) of the 1b/1b Compliance Pattern of `lane` (4.2.14): all UIs level 3, all UIs level 0, two toggle blocks (level pairs 0 3
/// repeated), the two per-lane payload blocks, an EIEOS, 64 idle blocks, a block of level 2 UIs, a block of level 1 UIs, 64 idle blocks.
pub fn comp1b_block(lane: usize, i: u32) -> Blk1b {
    match i % COMP1B_PERIOD {
        0 => Blk1b::Raw([0xFF; 16]),
        1 => Blk1b::Raw([0x00; 16]),
        2 | 3 => Blk1b::Raw([0xCC; 16]),
        4 => Blk1b::Raw(raw_block(&C1B_5[lane % 8])),
        5 => Blk1b::Raw(raw_block(&C1B_6[lane % 8])),
        6 => Blk1b::Eieos,
        7..=70 => Blk1b::Idle,
        71 => Blk1b::Raw([0xAA; 16]),
        72 => Blk1b::Raw([0x55; 16]),
        _ => Blk1b::Idle,
    }
}

/// Block `i` of the 1b/1b Modified Compliance Pattern (not SRIS, 4.2.15).
pub fn mod1b_block(i: u32) -> Blk1b {
    let i = i % MOD1B_PERIOD;
    if i == 0 {
        return Blk1b::Eieos;
    }
    let j = i - 1;
    if j < 256 {
        return Blk1b::Idle;
    }
    if (j - 256) % 257 == 0 { Blk1b::Skp } else { Blk1b::Idle }
}

/// The 1b/1b Jitter Measurement Pattern (4.2.16): 52 UIs of levels `0 1 0 3 0 2 1 2 3 1 3 2 2 | 0 1 0 3 0 2 1 2 3 1 3 2 0 | 0 1 0 3 0 2 1 2 3 1 3 3 2 |
/// 0 1 0 3 0 2 1 2 3 1 1 3 2` (the four sets of thirteen), the level of UI `u`.
pub fn jitter1b_level(u: u64) -> u8 {
    const P: [u8; 52] = [
        0, 1, 0, 3, 0, 2, 1, 2, 3, 1, 3, 2, 2, //
        0, 1, 0, 3, 0, 2, 1, 2, 3, 1, 3, 2, 0, //
        0, 1, 0, 3, 0, 2, 1, 2, 3, 1, 3, 3, 2, //
        0, 1, 0, 3, 0, 2, 1, 2, 3, 1, 1, 3, 2,
    ];
    P[(u % 52) as usize]
}

/// The pin byte of the 1b/1b Toggle Pattern (4.2.17): High Swing alternates levels 0 and 3, Low Swing levels 1 and 2 (33h / 66h as symbols,
/// raw level pairs): UI order 0 3 0 3 -> byte 0xCC; 1 2 1 2 -> 0x99.
pub fn toggle1b_byte(high: bool) -> u8 {
    if high { 0xCC } else { 0x99 }
}

/// Error status symbol of a lane (4.2.10 p.545): Pattern Lock in bit 7, Receiver Error Count (saturating at 127) in bits 6:0.
pub fn error_status(locked: bool, errors: u32) -> u8 {
    (u8::from(locked) << 7) | errors.min(127) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_8b10b_compliance_pattern_has_the_delay_slot_of_every_eighth_lane() {
        let seq = |lane: usize, modified: bool, n: u64| (0..n).map(|i| sym8(lane, i, modified, 0x90)).collect::<Vec<_>>();
        let c = (k::COM, true);
        let (a, b) = ((D21_5, false), (D10_2, false));
        // Lane 0 of 4.2.9's illustration: D D K28.5 D21.5 K28.5 D10.2 D D, then the plain sequence
        assert_eq!(seq(0, false, 12), vec![c, c, c, a, c, b, c, c, c, a, c, b]);
        // Lane 1: two plain sequences, then its delay slot
        assert_eq!(seq(1, false, 16), vec![c, a, c, b, c, a, c, b, c, c, c, a, c, b, c, c]);
        // lanes 0 and 8 are delayed together, and again after the delay has been through all eight lanes (64 symbols)
        assert_eq!(seq(8, false, 8), seq(0, false, 8));
        assert_eq!(sym8(0, 64, false, 0), (k::COM, true));
        assert_eq!(seq(0, false, 72)[64..], seq(0, false, 8)[..]);
        // 4.2.10 / Table 4-59: Lane 0 = D D D D K28.5 D21.5 K28.5 D10.2 ERR | ERR K28.5 K28.5 K28.7 K28.7 K28.7 K28.7 (the delayed lane, 16 symbols),
        // Lane 1 = K28.5 D21.5 K28.5 D10.2 ERR ERR K28.5 K28.5, twice
        let e = (0x90, false);
        let x = (k::EIE, true);
        assert_eq!(seq(0, true, 16), vec![c, c, c, c, c, a, c, b, e, e, c, c, x, x, x, x]);
        assert_eq!(seq(1, true, 16), vec![c, a, c, b, e, e, c, c, c, a, c, b, e, e, c, c]);
        assert_eq!(seq(1, true, 32)[16..], vec![c, c, c, c, c, a, c, b, e, e, c, c, x, x, x, x][..]);
    }

    #[test]
    fn the_128b_compliance_pattern_is_36_or_37_blocks_with_the_preset_in_symbol_7() {
        assert_eq!((comp128_period(2), comp128_period(4)), (36, 37));
        let Blk128::Os(b1) = comp128_block(0, 0, 2, 4) else { panic!() };
        assert_eq!(b1, [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0]);
        // lane 1, block 2: FF FF 00 00 00 00 00 {P,~P} 1E 55 55 55 55 55 55 55 with P = 4 -> 4Bh
        let Blk128::Os(b2) = comp128_block(1, 1, 2, 4) else { panic!() };
        assert_eq!(b2, [0xFF, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x4B, 0x1E, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55]);
        // lane 3, block 3 (the second table): FF FF FF F0 00 00 00 {P,~P} 3C 55 55 55 55 55 55 55
        let Blk128::Os(b3) = comp128_block(3, 2, 2, 10) else { panic!() };
        assert_eq!(b3, [0xFF, 0xFF, 0xFF, 0xF0, 0x00, 0x00, 0x00, 0xA5, 0x3C, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55, 0x55]);
        assert_eq!(comp128_block(0, 3, 2, 0), Blk128::Eieos);
        assert_eq!(comp128_block(0, 4, 2, 0), Blk128::Idle);
        assert_eq!(comp128_block(0, 4, 4, 0), Blk128::Eieos);
        assert_eq!(comp128_block(0, 36, 2, 0), comp128_block(0, 0, 2, 0));
        // the number of Data Blocks is 32 in the period
        let idle = (0..36).filter(|&i| comp128_block(0, i, 2, 0) == Blk128::Idle).count();
        assert_eq!(idle, 32);
        // Modified: EIEOSQ, 256 data, 255 x (SKP + 256 data)
        assert_eq!(mod128_block(0, 2), Blk128::Eieos);
        assert_eq!(mod128_block(256, 2), Blk128::Idle);
        assert_eq!(mod128_block(257, 2), Blk128::Skp);
        let skps = (0..mod128_period(2)).filter(|&i| mod128_block(i, 2) == Blk128::Skp).count();
        assert_eq!(skps, 255);
        assert_eq!(mod128_period(4), 65_793);
    }

    #[test]
    fn the_1b1b_compliance_pattern_is_137_blocks() {
        let n = |f: &dyn Fn(Blk1b) -> bool| (0..COMP1B_PERIOD).filter(|&i| f(comp1b_block(1, i))).count();
        assert_eq!(n(&|b| b == Blk1b::Idle), 128);
        assert_eq!(n(&|b| b == Blk1b::Eieos), 1);
        assert_eq!(n(&|b| matches!(b, Blk1b::Raw(_))), 8);
        // Lane 1 Block 5 "38_DA_..._FF_FF": symbol 0 is FFh and symbol 15 is 38h
        let Blk1b::Raw(b) = comp1b_block(1, 4) else { panic!() };
        assert_eq!((b[0], b[1], b[15]), (0xFF, 0xFF, 0x38));
        let Blk1b::Raw(b) = comp1b_block(0, 5) else { panic!() };
        assert_eq!((b[0], b[7], b[15]), (0xFF, 0xFF, 0x5F));
        // the jitter pattern: 52 UI, DC balanced (levels sum to 78 = 52 x 1.5)
        assert_eq!((0..52).map(jitter1b_level).map(u32::from).sum::<u32>(), 78);
        assert_eq!((toggle1b_byte(true), toggle1b_byte(false)), (0xCC, 0x99));
        assert_eq!(mod1b_block(0), Blk1b::Eieos);
        assert_eq!((0..MOD1B_PERIOD).filter(|&i| mod1b_block(i) == Blk1b::Skp).count(), 255);
    }

    #[test]
    fn table_4_49_numbers_the_settings_in_order() {
        let s = sequence(5);
        assert_eq!(s.len(), 84);
        for (i, x) in s.iter().enumerate() {
            assert_eq!(x.number as usize, i + 1, "{x:?}");
        }
        assert_eq!((s[0].rate, s[1].rate, s[2].rate, s[2].preset), (0, 1, 1, 1));
        assert_eq!((s[3].rate, s[3].preset, s[13].preset), (2, 0, 10));
        assert_eq!((s[14].rate, s[24].preset, s[25].special), (3, 10, Some((Pat::Jitter, None))));
        assert_eq!(s[26].special, Some((Pat::Jitter, Some(0))));
        assert_eq!(s[74].special, Some((Pat::ToggleHigh, None)));
        assert_eq!(s[83].special, Some((Pat::ToggleLow, None)));
        // a 16.0 GT/s Port ends after setting #34
        assert_eq!(sequence(3).len(), 34);
        assert_eq!(sequence(0).len(), 1);
    }

    #[test]
    fn the_error_status_symbol_saturates() {
        assert_eq!(error_status(true, 3), 0x83);
        assert_eq!(error_status(false, 500), 0x7F);
    }
}
