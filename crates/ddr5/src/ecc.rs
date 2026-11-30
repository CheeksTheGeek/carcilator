// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! On-die ECC code (JESD79-5 2020 Jul 4.35): 128 data bits and 8 check bits per code word, single error correction.
//!
//! The 2020 text specifies the architecture (128 data + 8 check bits, "Zero Syndrome => No Error; Non-Zero Syndrome matches one of the
//! columns of the H matrix => Flip Corresponding bit; otherwise DUE", correction on reads without write-back, scrub by ECS) but NOT the
//! H matrix: it is vendor specific. The matrix below is **defined here**: the 136 columns are distinct and non-zero, the 8 check
//! columns are the unit vectors, the 128 data columns are all 8-bit values of weight 3 (56, ascending), weight 5 (56), weight 7 (8) and
//! the first 8 of weight 2. Properties the tests check: every single-bit error (data or check) is corrected, no two columns are equal
//! (so a double error never has a zero syndrome), and a syndrome that matches no column is a DUE (detected, uncorrected).

pub const DATA_BITS: usize = 128;
pub const CHECK_BITS: usize = 8;

const fn build_columns() -> [u8; DATA_BITS] {
    let mut cols = [0u8; DATA_BITS];
    let mut n = 0;
    let order = [3u32, 5, 7, 2];
    let mut o = 0;
    while o < order.len() {
        let mut v = 1u32;
        while v < 256 && n < DATA_BITS {
            if v.count_ones() == order[o] {
                cols[n] = v as u8;
                n += 1;
            }
            v += 1;
        }
        o += 1;
    }
    cols
}

/// The H matrix column of every data bit (the check bit columns are `1 << j`).
pub const COLUMNS: [u8; DATA_BITS] = build_columns();

/// The 8 check bits of 128 data bits: check bit j is the XOR of the data bits whose column has bit j set.
pub fn check_bits(data: u128) -> u8 {
    let mut c = 0u8;
    let mut d = data;
    let mut i = 0;
    while d != 0 {
        if d & 1 != 0 {
            c ^= COLUMNS[i];
        }
        d >>= 1;
        i += 1;
    }
    c
}

/// What the syndrome decode finds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Zero syndrome.
    Clean,
    /// A data bit matched a column: that bit flips back.
    DataBit(usize),
    /// A check bit matched a unit column: the check bit flips back, the data is unchanged.
    CheckBit(usize),
    /// Non-zero syndrome that matches no column: detected, uncorrected.
    Due,
}

/// Syndrome decode of stored data and check bits.
pub fn decode(data: u128, chk: u8) -> Outcome {
    let s = chk ^ check_bits(data);
    if s == 0 {
        return Outcome::Clean;
    }
    if s.count_ones() == 1 {
        return Outcome::CheckBit(s.trailing_zeros() as usize);
    }
    match COLUMNS.iter().position(|&c| c == s) {
        Some(i) => Outcome::DataBit(i),
        None => Outcome::Due,
    }
}

/// Correct `data` / `chk` according to the decode; returns the outcome.
pub fn correct(data: &mut u128, chk: &mut u8) -> Outcome {
    let o = decode(*data, *chk);
    match o {
        Outcome::DataBit(i) => *data ^= 1u128 << i,
        Outcome::CheckBit(j) => *chk ^= 1 << j,
        _ => {}
    }
    o
}
