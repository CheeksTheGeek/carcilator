// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Selectable Link ECC/EDC of JESD209-6 7.8.21: one H-matrix over the 256 payload bits D0-D255 and the 16 system meta bits M0-M15
//! with 16 check bits CB0-CB15 (a (288,272) SEC code). ECC mode corrects a single bit error, EDC mode flags any non-zero syndrome.

pub use crate::link_ecc_table::COLS;

/// Payload bit `n` (0..255) of a 32-byte payload: bit `n % 8` of byte `n / 8` (this is the numbering of the data packet tables, defined here for the byte view).
pub fn payload_bit(p: &[u8; 32], n: usize) -> bool {
    (p[n / 8] >> (n % 8)) & 1 == 1
}

/// The 16 check bits (bit k = CBk) of a payload and system meta word.
pub fn check_bits(p: &[u8; 32], meta: u16) -> u16 {
    let mut cb = 0u16;
    for n in 0..256 {
        if payload_bit(p, n) {
            cb ^= COLS[n];
        }
    }
    for m in 0..16 {
        if (meta >> m) & 1 == 1 {
            cb ^= COLS[256 + m];
        }
    }
    cb
}

/// Where a single-bit error was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    Clean,
    Data(usize),
    Meta(usize),
    Check(usize),
    /// Non-zero syndrome that matches no single column: detected, not correctable.
    Multi,
}

/// Syndrome of a received (payload, meta, check bits) triple and its classification.
pub fn decode(p: &[u8; 32], meta: u16, cb: u16) -> (u16, Fix) {
    let syn = check_bits(p, meta) ^ cb;
    if syn == 0 {
        return (0, Fix::Clean);
    }
    if syn.count_ones() == 1 {
        return (syn, Fix::Check(syn.trailing_zeros() as usize));
    }
    match COLS.iter().position(|c| *c == syn) {
        Some(i) if i < 256 => (syn, Fix::Data(i)),
        Some(i) => (syn, Fix::Meta(i - 256)),
        None => (syn, Fix::Multi),
    }
}

/// Apply a correction to a payload / meta pair.
pub fn correct(p: &mut [u8; 32], meta: &mut u16, fix: Fix) {
    match fix {
        Fix::Data(i) => p[i / 8] ^= 1 << (i % 8),
        Fix::Meta(i) => *meta ^= 1 << i,
        _ => {}
    }
}
